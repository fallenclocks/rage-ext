use super::{destination, digest, json, read, Export, Path, PathBuf, Result, Value};
use crate::{open, parse, sha, verified_report};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    io::{self, Read},
};

pub(super) struct Previous {
    pub project: PathBuf,
    pub recordings: PathBuf,
    pub framework: PathBuf,
}

#[derive(PartialEq)]
pub(super) struct Evidence {
    snapshot: Value,
    locator: String,
    import: String,
    pairs: BTreeSet<(u32, u32)>,
    sources: usize,
}

impl Evidence {
    pub fn append(&self, export: &mut Export, build: &str) -> Result<(usize, usize, usize)> {
        let mut locations = BTreeSet::new();
        for &(a, b) in &self.pairs {
            locations.extend([a, b]);
            export.record(
                "static",
                &format!("{build}+0x{a:X}"),
                "calls",
                &format!("{build}+0x{b:X}"),
                build,
            )?;
        }
        export.sources.push(json!({
            "id": "static", "kind": "access", "locator": self.locator,
            "sha256": build, "reader": "derived.rage-ext.static-harvest",
            "version": "1", "domain": format!("rage.static.calls.{}", self.import)
        }));
        Ok((locations.len(), self.pairs.len(), self.sources))
    }
}

#[derive(Deserialize)]
struct Harvest {
    format: u32,
    exe_sha256: String,
    catalog: Catalog,
    graph: Graph,
}
#[derive(Deserialize)]
struct Catalog {
    format: u32,
}
#[derive(Deserialize)]
struct Graph {
    calls: Vec<(u32, u32)>,
}

fn original(root: &Path, row: &Value) -> Result<PathBuf> {
    let locator = row["locator"].as_str().ok_or("missing recording locator")?;
    if locator.len() > 4096
        || locator.split('/').count() > 16
        || locator.split('/').any(|part| {
            part.is_empty()
                || part.ends_with(['.', ' '])
                || part.contains(['\\', ':', '\0'])
                || !matches!(
                    Path::new(part).components().next(),
                    Some(std::path::Component::Normal(_))
                )
        })
    {
        return Err("unsafe recording locator");
    }
    Ok(root.join(locator))
}

fn selection(report: &Value) -> Result<BTreeSet<u32>> {
    let queue = &report["investigation"];
    let rows = queue["rvas"].as_array().ok_or("missing investigation")?;
    if rows.is_empty() || rows.len() > 65536 || queue["total"] != rows.len() {
        return Err("invalid investigation total");
    }
    let mut selected = BTreeSet::new();
    for r in rows {
        let r = r
            .as_u64()
            .and_then(|n| u32::try_from(n).ok())
            .ok_or("invalid location")?;
        if !selected.insert(r) {
            return Err("duplicate location");
        }
    }
    Ok(selected)
}

type Links = BTreeSet<(u32, u32)>;
impl Previous {
    pub fn load(&self, build: &str, out: &Path) -> Result<Evidence> {
        let root = self.project.parent().ok_or("invalid project")?;
        for dir in [root, &self.recordings, &self.framework] {
            destination(dir, out)?;
        }
        let (snapshot, report, locator) = verified_report(&self.project, &self.framework, build)?;
        let summary = parse(&read(&root.join("recordings/summary.json"), 4 << 20)?)?;
        let rows = read(&root.join("recordings/sessions.jsonl"), 16 << 20)?;
        let import = digest(&rows);
        let run = &report["offline_run"];
        if report["mode"] != "Disk + recordings"
            || summary != report["import"]
            || summary["schema"] != 1
            || summary["exe_sha256"] != build
            || summary["revision"] != report["revision"]
            || summary["import_sha256"] != import
            || run["import_sha256"] != import
            || run["stages"]["import"] != true
        {
            return Err("stale or incomplete recordings import");
        }
        let selected = selection(&report)?;
        let (pairs, sources) = self.links(&rows, &selected, build)?;
        Ok(Evidence {
            snapshot,
            locator,
            import,
            pairs,
            sources,
        })
    }

    fn links(&self, rows: &[u8], selected: &BTreeSet<u32>, build: &str) -> Result<(Links, usize)> {
        let mut sessions = BTreeMap::new();
        let mut harvests = Vec::new();
        let mut hashes = BTreeSet::new();
        for (index, line) in rows
            .strip_suffix(b"\n")
            .unwrap_or(rows)
            .split(|b| *b == b'\n')
            .enumerate()
        {
            if index >= 65536 {
                return Err("too many recording rows");
            }
            let row = parse(line)?;
            if let Some(h) = row.get("harvest") {
                if h["role"] == "context" {
                    continue;
                }
                let hash = sha(&h["sha256"])?.to_owned();
                if h["role"] != "paired" || !hashes.insert(hash.clone()) || harvests.len() >= 4096 {
                    return Err("invalid paired harvest");
                }
                harvests.push((hash, h.clone()));
            } else if row.get("skipped").is_none() {
                match row["identity"].as_str() {
                    Some("verified") if row["exe_sha256"] == build => {
                        if row["harvest_sha256"].is_null() {
                            continue;
                        }
                        if sessions
                            .insert(sha(&row["trace_sha256"])?.to_owned(), row)
                            .is_some()
                        {
                            return Err("duplicate session");
                        }
                    }
                    Some("unverified" | "unchecked") => continue,
                    _ => return Err("invalid recording identity"),
                }
            }
        }
        let sources = harvests.len();
        if sources == 0 || sources > 4096 || sessions.len() > sources {
            return Err("missing or excessive recording pairs");
        }
        let mut remaining = 4u64 << 30;
        let mut pairs = BTreeSet::new();
        // The session pins the first harvest in import order. Hash a shared trace once.
        let mut verified = BTreeSet::new();
        for (hash, h) in harvests {
            let trace = sha(&h["trace_sha256"])?;
            let session = sessions.get(trace).ok_or("missing paired session")?;
            if ["run", "stem"]
                .iter()
                .any(|&k| h[k].as_str().is_none_or(str::is_empty) || h[k] != session[k])
            {
                return Err("recording pair mismatch");
            }
            if verified.insert(trace.to_owned()) {
                if session["harvest_sha256"] != hash {
                    return Err("first harvest mismatch");
                }
                let (file, m) = open(
                    &original(&self.recordings, session)?,
                    remaining.min(2 << 30),
                )?;
                let mut hasher = Sha256::new();
                if io::copy(&mut file.take(m.len() + 1), &mut hasher)
                    .map_err(|_| "cannot hash trace")?
                    != m.len()
                    || format!("{:x}", hasher.finalize()) != trace
                {
                    return Err("trace digest mismatch");
                }
                remaining -= m.len();
            }
            let bytes = read(&original(&self.recordings, &h)?, remaining.min(128 << 20))?;
            remaining -= bytes.len() as u64;
            if digest(&bytes) != hash {
                return Err("harvest digest mismatch");
            }
            let data: Harvest =
                serde_json::from_slice(&bytes).map_err(|_| "invalid static harvest")?;
            if data.format != 1
                || data.catalog.format != 1
                || !data.exe_sha256.eq_ignore_ascii_case(build)
            {
                return Err("unsupported or stale harvest");
            }
            for (a, b) in data.graph.calls {
                if selected.contains(&a) && selected.contains(&b) {
                    pairs.insert((a, b));
                    if pairs.len() > 65535 {
                        return Err("too many static links");
                    }
                }
            }
        }
        if sessions.len() != verified.len() {
            return Err("missing paired harvest");
        }
        if pairs.is_empty() {
            return Err("no paired static links in investigation");
        }
        Ok((pairs, sources))
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn shared_trace_verifies_every_harvest_in_import_order() {
        let root = std::env::temp_dir().join(format!("rage-shared-{}", std::process::id()));
        std::fs::create_dir(&root).unwrap();
        let previous = Previous {
            recordings: root.clone(),
            project: PathBuf::new(),
            framework: PathBuf::new(),
        };
        let build = "ab".repeat(32);
        let trace = digest(b"trace");
        std::fs::write(root.join("trace"), b"trace").unwrap();
        let make = |name: &str, a: u32| {
            let data = json!({
                "format":1,"catalog":{"format":1},"exe_sha256":build.to_uppercase(),
                "graph":{"calls":[[a,3]]}
            })
            .to_string();
            std::fs::write(root.join(name), &data).unwrap();
            json!({"harvest":{
                "role":"paired","sha256":digest(data.as_bytes()),"trace_sha256":trace,
                "locator":name,"run":".","stem":"sample"
            }})
        };
        let first = make("one", 1);
        let second = make("two", 2);
        let session = json!({
            "identity":"verified","exe_sha256":build,"trace_sha256":trace,
            "harvest_sha256":first["harvest"]["sha256"],"run":".","stem":"sample","locator":"trace"
        });
        let load = |a: &Value, b: &Value| {
            let rows = format!("{session}\n{a}\n{b}\n");
            previous.links(rows.as_bytes(), &BTreeSet::from([1, 2, 3]), &build)
        };
        assert_eq!(
            load(&first, &second).unwrap(),
            (BTreeSet::from([(1, 3), (2, 3)]), 2)
        );
        assert!(load(&second, &first).is_err());
        for (field, value) in [
            ("trace_sha256", json!("f".repeat(64))),
            ("run", json!("other")),
            ("stem", json!("other")),
        ] {
            let mut orphan = second.clone();
            orphan["harvest"][field] = value;
            assert!(load(&first, &orphan).is_err());
        }
        std::fs::write(root.join("two"), b"corrupt").unwrap();
        assert!(load(&first, &second).is_err());
        std::fs::remove_dir_all(root).unwrap();
    }
}
