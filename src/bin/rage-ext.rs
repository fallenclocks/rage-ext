mod observations;
use rage_ext_host::{
    streaming::{ResourceStreamLedger, StreamResourceKind::Model},
    AnimDictStatus::Loaded,
};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    env,
    fs::{self, File, Metadata},
    io::{self, Read},
    path::{Path, PathBuf},
    process::ExitCode,
};

type Result<T> = std::result::Result<T, &'static str>;
const USAGE: &str = "usage: rage-ext check --game PATH --project PATH [--framework DIR] [--json]";

fn inspect(path: &Path) -> Result<Metadata> {
    for part in path.ancestors().filter(|p| !p.as_os_str().is_empty()) {
        let m = fs::symlink_metadata(part).map_err(|_| "missing or inaccessible input")?;
        if m.is_symlink() {
            return Err("linked input");
        }
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt;
            if m.file_attributes() & 0x400 != 0 {
                return Err("reparse point");
            }
        }
    }
    fs::symlink_metadata(path).map_err(|_| "missing input")
}
fn select(mut p: PathBuf, name: &str) -> Result<PathBuf> {
    if inspect(&p)?.is_dir() {
        p.push(name)
    }
    if !p.file_name().is_some_and(|n| n.eq_ignore_ascii_case(name)) {
        return Err("expected RDR2.exe or project.json");
    }
    Ok(p)
}
fn open(path: &Path, limit: u64) -> Result<(File, Metadata)> {
    let m = inspect(path)?;
    if !m.is_file() || m.len() == 0 || m.len() > limit {
        return Err("expected bounded, nonempty regular input");
    }
    let f = File::open(path).map_err(|_| "cannot open input")?;
    if !f
        .metadata()
        .is_ok_and(|v| v.is_file() && v.len() == m.len())
    {
        return Err("input changed");
    }
    Ok((f, m))
}
fn read(p: &Path, limit: u64) -> Result<Vec<u8>> {
    let (f, m) = open(p, limit)?;
    let mut bytes = vec![];
    f.take(limit + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| "cannot read input")?;
    if bytes.len() as u64 != m.len() {
        return Err("input changed");
    }
    Ok(bytes)
}
fn digest(b: &[u8]) -> String {
    format!("{:x}", Sha256::digest(b))
}
fn parse(b: &[u8]) -> Result<Value> {
    serde_json::from_slice(b).map_err(|_| "invalid JSON")
}
fn sha(v: &Value) -> Result<&str> {
    v.as_str()
        .filter(|s| {
            s.len() == 64
                && s.bytes()
                    .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        })
        .ok_or("invalid digest")
}
fn sources(root: &Path, p: &Value, build: &str, rev: &str) -> Result<(usize, String)> {
    let bytes = read(
        &root.join("revisions").join(rev).join("sources.jsonl"),
        128 << 20,
    )?;
    let mut h = Sha256::new();
    h.update(1u32.to_le_bytes());
    h.update(b"disk-v1");
    h.update(build);
    if !p["observation_digest"].is_null() {
        h.update(b"observations/1\0");
        h.update(sha(&p["observation_digest"])?);
    }
    if !p["trace_digest"].is_null() {
        if p["observation_digest"].is_null() {
            return Err("missing observations");
        }
        h.update(b"trace/1\0");
        h.update(sha(&p["trace_digest"])?);
    }
    h.update(&bytes);
    if format!("{:x}", h.finalize()) != rev {
        return Err("source revision mismatch");
    }
    let mut indexed = 0;
    let mut found = None;
    for line in bytes
        .strip_suffix(b"\n")
        .unwrap_or(&bytes)
        .split(|b| *b == b'\n')
    {
        let s = parse(line)?;
        let locator = s["locator"].as_str().ok_or("missing locator")?;
        match s["status"].as_str() {
            Some("indexed") => {
                indexed += 1;
                if sha(&s["sha256"])? == build
                    && s["kind"] == "exe"
                    && locator.eq_ignore_ascii_case("RDR2.exe")
                {
                    found = Some(locator.to_owned());
                }
            }
            Some("metadata" | "skipped") => {}
            _ => return Err("incomplete source inventory"),
        }
    }
    Ok((indexed, found.ok_or("no indexed RDR2.exe")?))
}
fn snapshot(project: &Path, framework: &Path, build: &str) -> Result<Value> {
    Ok(verified_report(project, framework, build)?.0)
}
fn verified_report(
    project: &Path,
    framework: &Path,
    build: &str,
) -> Result<(Value, Value, String)> {
    let root = project.parent().ok_or(USAGE)?;
    if read(&root.join(".sledgehammer-project"), 1)? != b"1" {
        return Err("invalid project marker");
    }
    let manifest = read(project, 4096)?;
    let p = parse(&manifest)?;
    if p["schema"] != 1 || p["reader"] != "disk-v1" || p["main_sha256"] != build {
        return Err("unsupported project or executable mismatch");
    }
    let rev = sha(&p["revision"])?;
    let (indexed, locator) = sources(root, &p, build, rev)?;
    let entry = read(&root.join("report.html"), 1 << 20)?;
    let (name, pin) = std::str::from_utf8(&entry)
        .ok()
        .and_then(|s| s.trim_end().lines().next_back())
        .and_then(|s| {
            s.strip_prefix("<!-- sledgehammer-report ")?
                .strip_suffix(" -->")?
                .split_once(' ')
        })
        .filter(|(n, _)| {
            n.starts_with("snapshot-")
                && n.len() > 9
                && n.len() < 256
                && n.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
        })
        .ok_or("invalid report marker")?;
    let bytes = read(
        &root.join("reports").join(name).join("manifest.json"),
        64 << 20,
    )?;
    if digest(&bytes) != pin {
        return Err("report digest mismatch");
    }
    let m = parse(&bytes)?;
    let run = &m["offline_run"];
    if m["schema"] != "sledgehammer.explorer/1"
        || m["run"]["partial"] != false
        || run.get("partial").is_some_and(|flag| flag != false)
        || m["total"].as_u64().is_none()
        || run["schema"] != "sledgehammer.offline-run/1"
        || run["stages"]["index"] != true
        || run["stages"]["publish"] != true
        || [run, &m]
            .iter()
            .any(|v| v["build"] != build || v["revision"] != rev)
    {
        return Err("partial, stale or unsupported report");
    }
    // The saved project records the digests of the two framework files it was run
    // with. The files in this checkout must match those records exactly. The
    // checker holds no digests of its own, so a Backlot update needs no rebuild.
    let mut pins = [String::new(), String::new()];
    for (slot, (key, path)) in pins.iter_mut().zip([
        ("engine_pack", "engine-packs/rage.json"),
        ("directions", "run-directions/rdr2-story.json"),
    ]) {
        let expected = sha(&run["inputs_sha256"][key])?;
        let bytes = read(&framework.join(path), 1 << 20)?;
        if digest(&bytes) != expected {
            return Err("framework profile or saved run pin mismatch");
        }
        // Without compiled-in digests, check that the files are the right kind.
        let doc = parse(&bytes)?;
        let right = if key == "engine_pack" {
            doc["schema"] == "sledgehammer.engine-pack/1" && doc["id"] == "rage"
        } else {
            doc["schema"] == "sledgehammer.run-directions/1"
                && doc["game"] == json!({"title":"rdr2","exe":"RDR2.exe","pack":"rage"})
        };
        if !right {
            return Err("unsupported framework profile");
        }
        *slot = expected.to_owned();
    }
    let [pack, directions] = pins;
    if manifest != read(project, 4096)? || entry != read(&root.join("report.html"), 1 << 20)? {
        return Err("project or report marker changed");
    }
    Ok((
        json!({"schema":"rage-ext.project-check/1","scope":"offline","status":"matched","title":"rdr2","build":build,"revision":rev,"report_sha256":pin,"engine_pack_sha256":pack,"directions_sha256":directions,"indexed_sources":indexed}),
        m,
        locator,
    ))
}

fn readiness(
    ledger: &mut ResourceStreamLedger,
    session: u64,
    event: (u64, u64, rage_ext_host::AnimDictStatus),
) {
    let (origin, key, status) = event;
    if origin == session && ledger.refs(Model, key) > 0 {
        ledger.set_status(Model, key, status);
    }
}

// A fixed synthetic trace. It does not read the project, so it only shows that
// this build's ledger behaves as the trace expects.
fn replay() -> Result<()> {
    let mut ledger = ResourceStreamLedger::new();
    if !ledger.request(Model, 1, Some("fixture"), 1)
        || ledger.request(Model, 1, None, 2)
        || ledger.refs(Model, 1) != 2
        || ledger.release(Model, 1)
    {
        return Err("shared cancellation failed");
    }
    readiness(&mut ledger, 1, (1, 1, Loaded));
    if ledger.loaded_of_kind(Model) != [1]
        || ledger.release_taking_name(Model, 1) != Some(Some("fixture".into()))
        || ledger.release(Model, 1)
    {
        return Err("unload failed");
    }
    // The raw ledger caches names and accepts unsolicited status. Replace it
    // on reset and filter stale completions at the simulated host boundary.
    ledger.request(Model, 2, None, 3);
    let pending = (1, 2, Loaded);
    ledger = ResourceStreamLedger::new();
    let session = 2;
    ledger.request(Model, 2, None, 4);
    readiness(&mut ledger, session, pending);
    if ledger.name(Model, 1).is_some()
        || ledger.status(Model, 2) == Loaded
        || !ledger.release(Model, 2)
        || !ledger.is_empty()
    {
        return Err("reset or teardown failed");
    }
    Ok(())
}

fn hash_game(game: &Path) -> Result<(String, Metadata)> {
    let limit = 2u64 << 30;
    let (file, m) = open(game, limit)?;
    let mut hash = Sha256::new();
    if io::copy(&mut file.take(limit + 1), &mut hash).map_err(|_| "cannot hash executable")?
        != m.len()
    {
        return Err("executable changed");
    }
    let build = format!("{:x}", hash.finalize());
    Ok((build, m))
}

fn run() -> Result<()> {
    let mut args = env::args_os().skip(1);
    let command = args.next();
    if command.is_none() {
        eprintln!("{USAGE}");
        return Err(observations::USAGE);
    }
    if command.as_deref() == Some("observations".as_ref()) {
        return observations::run(args);
    }
    if command.as_deref() != Some("check".as_ref()) {
        return Err(USAGE);
    }
    let (mut game, mut project, mut framework, mut json) = (None, None, None, false);
    while let Some(flag) = args.next() {
        let slot = match flag.to_str() {
            Some("--game") => &mut game,
            Some("--project") => &mut project,
            Some("--framework") => &mut framework,
            Some("--json") if !json => {
                json = true;
                continue;
            }
            _ => return Err(USAGE),
        };
        if slot
            .replace(PathBuf::from(args.next().ok_or(USAGE)?))
            .is_some()
        {
            return Err(USAGE);
        }
    }
    let game = select(game.ok_or(USAGE)?, "RDR2.exe")?;
    let project = select(project.ok_or(USAGE)?, "project.json")?;
    let framework = framework.unwrap_or_else(|| PathBuf::from("."));
    let (build, m) = hash_game(&game)?;
    let mut result = snapshot(&project, &framework, &build)?;
    replay()?;
    let current = inspect(&game)?;
    if !current.is_file()
        || current.len() != m.len()
        || current.modified().ok() != m.modified().ok()
        || snapshot(&project, &framework, &build)? != result
    {
        return Err("inputs changed");
    }
    result["ledger_self_test"] = json!("passed");
    if json {
        println!("{result}")
    } else {
        println!("Offline RDR2 Story Mode inputs matched\nBuild {build}\nRevision {}\nIndexed sources {}\nSynthetic ledger self-test passed (fixed trace, not a check of this project). Disk, build, framework and active report consistency only. Recording imports and live support are unverified.",result["revision"],result["indexed_sources"])
    }
    Ok(())
}
fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("rage-ext: {e}");
            ExitCode::FAILURE
        }
    }
}
