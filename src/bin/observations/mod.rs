mod calls;
use super::{digest, hash_game, inspect, read, select, Result};
use serde_json::{json, Value};
use std::{
    collections::HashSet,
    ffi::OsString,
    fs,
    io::Write,
    path::{Component, Path, PathBuf},
};

pub(super) const USAGE: &str = "usage: rage-ext observations export --game PATH --out FILE [--project PATH --recordings DIR [--framework DIR] [--calls-only]] [--json]";
const LIMIT: usize = 16 << 20;
const CATALOGS: &[(&str, &str)] = &[
    ("american", "en-US"),
    ("chinese", "zh-Hant"),
    ("chinesesimp", "zh-Hans"),
    ("french", "fr"),
    ("german", "de"),
    ("italian", "it"),
    ("japanese", "ja"),
    ("korean", "ko"),
    ("mexican", "es-MX"),
    ("polish", "pl"),
    ("portuguese", "pt-BR"),
    ("russian", "ru"),
    ("spanish", "es-ES"),
];

fn local(path: PathBuf) -> Result<PathBuf> {
    if path.as_os_str().is_empty() {
        return Err(USAGE);
    }
    for c in path.components() {
        match c {
            Component::ParentDir => return Err("parent traversal"),
            Component::Prefix(p)
                if !matches!(p.kind(), std::path::Prefix::Disk(_)) || !path.is_absolute() =>
            {
                return Err("expected local path")
            }
            Component::Normal(n) if n.to_string_lossy().contains([':', '\\']) => {
                return Err("invalid path")
            }
            _ => {}
        }
    }
    std::path::absolute(path).map_err(|_| "invalid path")
}

fn destination(root: &Path, out: &Path) -> Result<PathBuf> {
    let parent = out.parent().ok_or(USAGE)?;
    if !inspect(parent)?.is_dir() {
        return Err("missing output directory");
    }
    let dir = fs::canonicalize(parent).map_err(|_| "invalid output directory")?;
    let root = fs::canonicalize(root).map_err(|_| "invalid game directory")?;
    #[cfg(windows)]
    let inside = Path::new(&dir.to_string_lossy().to_uppercase())
        .starts_with(root.to_string_lossy().to_uppercase());
    #[cfg(not(windows))]
    let inside = dir.starts_with(root);
    if inside {
        return Err("output inside installation");
    }
    // Exports hold game text. Never write one into a checkout, where it could be committed.
    if dir.ancestors().any(|a| a.join(".git").exists()) {
        return Err("output inside a repository checkout");
    }
    Ok(dir.join(out.file_name().ok_or(USAGE)?))
}

// Resolve only the allowlisted components. The disk inventory retains original spelling.
fn catalogs(root: &Path, mut export: Option<&mut Export>) -> Result<Vec<(String, String)>> {
    let mut dir = root.to_owned();
    let mut prefix = String::new();
    for component in ["x64", "data", "errorcodes"] {
        let mut found = None;
        for name in names(&dir)? {
            if name.eq_ignore_ascii_case(component) && found.replace(name).is_some() {
                return Err("ambiguous catalog directory");
            }
        }
        let Some(name) = found else {
            return Ok(Vec::new());
        };
        dir.push(&name);
        prefix.push_str(&name);
        prefix.push('/');
    }
    let entries = names(&dir)?;
    let mut inputs = Vec::new();
    for &(name, scope) in CATALOGS {
        let target = format!("{name}.txt");
        let mut matching = entries
            .iter()
            .filter(|entry| entry.eq_ignore_ascii_case(&target));
        let Some(actual) = matching.next() else {
            continue;
        };
        if matching.next().is_some() {
            return Err("ambiguous catalog filename");
        }
        let locator = format!("{prefix}{actual}");
        let bytes = read(&dir.join(actual), LIMIT as u64)?;
        if let Some(output) = export.as_deref_mut() {
            output.add(name, scope, &locator, &bytes)?;
        }
        inputs.push((locator, digest(&bytes)));
    }
    Ok(inputs)
}

fn names(dir: &Path) -> Result<Vec<String>> {
    if !inspect(dir)?.is_dir() {
        return Err("invalid catalog directory");
    }
    let mut names = Vec::new();
    for (index, entry) in fs::read_dir(dir)
        .map_err(|_| "inaccessible catalog directory")?
        .enumerate()
    {
        if index >= 65536 {
            return Err("excessive directory entries");
        }
        let name = entry
            .map_err(|_| "inaccessible directory entry")?
            .file_name();
        if let Some(text) = name.to_str().filter(|s| s.is_ascii()) {
            names.push(text.to_owned());
        }
    }
    Ok(names)
}
#[derive(Default)]
struct Export {
    sources: Vec<Value>,
    records: Vec<u8>,
    alias_growth: usize,
    keys: HashSet<String>,
    count: usize,
}

impl Export {
    fn add(&mut self, name: &str, scope: &str, locator: &str, bytes: &[u8]) -> Result<()> {
        let text = std::str::from_utf8(bytes).map_err(|_| "expected UTF-8")?;
        if text.contains('\0') {
            return Err("invalid catalog");
        }
        let mut pending = None;
        let mut seen = HashSet::new();
        for raw in text.strip_prefix('\u{feff}').unwrap_or(text).lines() {
            let line = raw.trim();
            if line.is_empty() || (line.starts_with('{') && line.ends_with('}')) {
                continue;
            }
            if raw.contains('\r') || line.starts_with('{') || line.ends_with('}') {
                return Err("malformed catalog");
            }
            if line.starts_with('[') {
                let key = line
                    .strip_prefix('[')
                    .and_then(|s| s.strip_suffix(']'))
                    .ok_or("invalid key")?;
                if pending.is_some()
                    || key.len() > 4096
                    || !key.starts_with("ERR_")
                    || key.len() == 4
                    || !key
                        .bytes()
                        .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_')
                    || !seen.insert(key)
                {
                    return Err("invalid or duplicate key");
                }
                pending = Some(key);
                continue;
            }
            let key = pending.take().ok_or("unexpected value")?;

            if raw.len() > 4096 {
                return Err("observation limit exceeded");
            }
            self.keys.insert(key.to_owned());
            self.record(name, key, "display_text", raw, scope)?;
        }
        if pending.is_some() || seen.is_empty() {
            return Err("incomplete catalog");
        }
        self.sources.push(
            json!({"id":name,"kind":"content","locator":locator,"sha256":digest(bytes),
        "reader":"rage-ext-errorcodes","version":"1","domain":"rage.errorcodes"}),
        );
        Ok(())
    }

    fn record(
        &mut self,
        source: &str,
        subject: &str,
        predicate: &str,
        object: &str,
        scope: &str,
    ) -> Result<()> {
        self.count += 1;
        if self.count + self.sources.len() + 1 > 65536 {
            return Err("observation limit exceeded");
        }
        if self.count > 1 {
            self.records.push(b',')
        }
        let id = format!("r{}", self.count);
        self.alias_growth += 128 - source.len() - id.len();
        let row = json!({
            "id": id, "source": source, "subject": subject,
            "predicate": predicate, "object": object, "scope": scope
        });
        serde_json::to_writer(&mut self.records, &row).map_err(|_| "cannot encode record")?;
        if self.records.len() + self.alias_growth > LIMIT {
            return Err("export too large");
        }
        Ok(())
    }
    fn encode(&mut self, build: &str) -> Result<Vec<u8>> {
        let mut bytes =
            br#"{"schema":"sledgehammer.observations/1","fixture":false,"build":"#.to_vec();
        serde_json::to_writer(&mut bytes, build).map_err(|_| "cannot encode build")?;
        bytes.extend_from_slice(br#","sources":"#);
        serde_json::to_writer(&mut bytes, &self.sources).map_err(|_| "cannot encode sources")?;
        bytes.extend_from_slice(br#","records":["#);
        bytes.append(&mut self.records);
        bytes.extend_from_slice(b"]}");
        let growth: usize = self
            .sources
            .iter()
            .map(|s| 64 - s["id"].as_str().unwrap().len())
            .sum();
        if bytes.len() + self.alias_growth + growth > LIMIT {
            return Err("export too large");
        }
        Ok(bytes)
    }
}

fn write_new(path: &Path, bytes: &[u8]) -> Result<()> {
    let mut options = fs::OpenOptions::new();
    options.create_new(true).write(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options
        .open(path)
        .map_err(|_| "cannot create fresh output")?;
    if file.write_all(bytes).and_then(|_| file.sync_all()).is_err() {
        drop(file);
        let _ = fs::remove_file(path);
        return Err("cannot write export");
    }
    Ok(())
}

pub(super) fn run(mut args: impl Iterator<Item = OsString>) -> Result<()> {
    if args.next().as_deref() != Some("export".as_ref()) {
        return Err(USAGE);
    }
    let (mut game, mut out, mut json) = (None, None, false);
    let (mut project, mut recordings, mut framework, mut calls_only) = (None, None, None, false);
    while let Some(flag) = args.next() {
        let slot = match flag.to_str() {
            Some("--project") => &mut project,
            Some("--recordings") => &mut recordings,
            Some("--framework") => &mut framework,
            Some("--calls-only") if !calls_only => {
                calls_only = true;
                continue;
            }
            Some("--game") => &mut game,
            Some("--out") => &mut out,
            Some("--json") if !json => {
                json = true;
                continue;
            }
            _ => return Err(USAGE),
        };
        if slot
            .replace(local(args.next().ok_or(USAGE)?.into())?)
            .is_some()
        {
            return Err(USAGE);
        }
    }
    let game = select(game.ok_or(USAGE)?, "RDR2.exe")?;
    let root = game.parent().ok_or(USAGE)?;
    let out = out.ok_or(USAGE)?;
    let target = destination(root, &out)?;
    let previous = match (project, recordings, framework) {
        (None, None, None) if !calls_only => None,
        (Some(p), Some(r), f) => Some(calls::Previous {
            project: select(p, "project.json")?,
            recordings: r,
            framework: f.unwrap_or_else(|| PathBuf::from(".")),
        }),
        _ => return Err(USAGE),
    };
    let (build, metadata) = hash_game(&game)?;
    let mut export = Export::default();
    let inputs = if calls_only {
        Vec::new()
    } else {
        catalogs(root, Some(&mut export))?
    };
    let files = export.sources.len();
    if files == 0 && !calls_only {
        return Err("no supported catalogs");
    }
    let load = || previous.as_ref().map(|p| p.load(&build, &out)).transpose();
    let evidence = load()?;
    let (locations, links, verified_sources) = match &evidence {
        Some(data) => data.append(&mut export, &build)?,
        None => (0, 0, 0),
    };
    let bytes = export.encode(&build)?;
    let (current, m) = hash_game(&game)?;
    if current != build || m.modified().ok() != metadata.modified().ok() {
        return Err("executable changed");
    }
    if !calls_only && catalogs(root, None)? != inputs {
        return Err("catalogs changed");
    }
    if load()? != evidence {
        return Err("recordings changed");
    }
    if destination(root, &out)? != target {
        return Err("output directory changed");
    }
    write_new(&target, &bytes)?;
    let unique_keys = export.keys.len();
    let observations = export.count;
    if json {
        println!(
            "{}",
            json!({
                "files": files, "locations": locations, "links": links,
                "verified_sources": verified_sources, "unique_keys": unique_keys,
                "observations": observations, "build": build
            })
        );
    } else {
        println!(
            "Exported {observations} observations from {files} catalogs ({unique_keys} unique keys), {links} static links across {locations} locations from {verified_sources} paired sources"
        );
    }
    Ok(())
}
