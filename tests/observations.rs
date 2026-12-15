use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
};

struct Fixture(PathBuf);
impl Fixture {
    fn new(label: &str) -> Self {
        let p = std::env::temp_dir().join(format!("rage-export-{}-{label}", std::process::id()));
        fs::create_dir(&p).unwrap();
        fs::create_dir_all(p.join("game/x64/data/errorcodes")).unwrap();
        fs::write(p.join("game/RDR2.exe"), b"sample").unwrap();
        Self(p)
    }
    fn put(&self, name: &str, data: impl AsRef<[u8]>) {
        fs::write(self.0.join("game/x64/data/errorcodes").join(name), data).unwrap()
    }
    fn run(&self, game: &str, out: &str) -> Output {
        Command::new(env!("CARGO_BIN_EXE_rage-ext"))
            .current_dir(&self.0)
            .args([
                "observations",
                "export",
                "--game",
                game,
                "--out",
                out,
                "--json",
            ])
            .output()
            .unwrap()
    }
    fn reject(&self, out: &str) {
        let r = self.run("game", out);
        assert!(!r.status.success() && r.stdout.is_empty());
        assert!(!self.0.join(out).exists())
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap()
    }
}
const SAMPLE: &str = "\u{feff}{hidden}\r\n\r\n[ERR_SYNTHETIC_42]\r\n{reference}\r\nSample 🦉\r\n";

#[test]
fn deterministic_private_export() {
    let f = Fixture::new("ok");
    f.put("american.txt", SAMPLE);
    f.put("french.txt", "[ERR_SYNTHETIC_42]\nÉchantillon");
    f.put("other.txt", b"ignored");
    let r = f.run("game", "one.json");
    assert!(r.status.success(), "{:?}", r.stderr);
    let summary: Value = serde_json::from_slice(&r.stdout).unwrap();
    assert_eq!(summary["files"], 2);
    assert_eq!(summary["unique_keys"], 1);
    assert_eq!(summary["observations"], 2);
    assert!(!String::from_utf8(r.stdout).unwrap().contains("Sample"));
    let load = |name: &str| fs::read(f.0.join(Path::new(name))).unwrap();
    let bytes = load("one.json");
    assert!(f.run("game/RDR2.exe", "two.json").status.success());
    assert_eq!(bytes, load("two.json"));
    assert!(!f.run("game", "one.json").status.success());
    assert_eq!(bytes, load("one.json"));
    let doc: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(doc["schema"], "sledgehammer.observations/1");
    assert_eq!(doc["fixture"], false);
    assert_eq!(doc["build"], format!("{:x}", Sha256::digest(b"sample")));
    assert_eq!(
        doc["sources"][0]["sha256"],
        format!("{:x}", Sha256::digest(SAMPLE))
    );
    assert_eq!(
        doc["sources"][0]["locator"],
        "x64/data/errorcodes/american.txt"
    );
    let a = &doc["records"][0];
    let b = &doc["records"][1];
    assert_eq!(a["subject"], "ERR_SYNTHETIC_42");
    assert_eq!(a["object"], "Sample 🦉");
    assert_eq!(a["scope"], "en-US");
    assert_eq!(a["source"], doc["sources"][0]["id"]);
    assert_eq!(a["predicate"], "display_text");
    assert_ne!(a["id"], b["id"]);
    assert_eq!(b["scope"], "fr");
    assert!(!doc.to_string().contains("hidden"));
}

#[test]
fn rejects_missing_or_malformed_catalogs() {
    let f = Fixture::new("bad");
    f.reject("out");
    f.put("american.txt", SAMPLE);
    for data in [
        "",
        "{note}",
        "[ERR_SYNTH]\n",
        "[ERR_lower]\nx",
        "[ERR_SYNTH]\nx\ny",
        "[ERR_SYNTH]\nx\n[ERR_SYNTH]\ny",
        "[ERR_SYNTH]\n\0",
        "orphan",
        &format!("[ERR_SYNTH]\n{}", "x".repeat(4097)),
    ] {
        f.put("german.txt", data);
        f.reject("out")
    }
    f.put("german.txt", [0xff]);
    f.reject("out");
    fs::File::create(f.0.join("game/x64/data/errorcodes/german.txt"))
        .unwrap()
        .set_len((16 << 20) + 1)
        .unwrap();
    f.reject("out");
}

#[test]
fn rejects_unsafe_destinations() {
    let f = Fixture::new("paths");
    f.put("american.txt", SAMPLE);
    for path in ["game/out", "game/x64/out", "game/../out"] {
        f.reject(path)
    }
    #[cfg(windows)]
    for path in ["GAME/out", "game/RDR2.exe:stream"] {
        assert!(!f.run("game", path).status.success())
    }
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink("game", f.0.join("alias")).unwrap();
        f.reject("alias/out");
        std::os::unix::fs::symlink(
            "american.txt",
            f.0.join("game/x64/data/errorcodes/french.txt"),
        )
        .unwrap();
        f.reject("out");
    }
}

#[test]
fn preserves_catalog_spelling_and_rejects_ambiguity() {
    let f = Fixture::new("spelling");
    f.put("American.TXT", SAMPLE);
    let game = f.0.join("game");
    for (from, to) in [
        ("x64/data/errorcodes", "x64/data/ErrorCodes"),
        ("x64/data", "x64/Data"),
        ("x64", "X64"),
    ] {
        fs::rename(game.join(from), game.join(to)).unwrap();
    }
    let result = f.run("game", "mixed");
    assert!(result.status.success(), "{result:?}");
    let doc: Value = serde_json::from_slice(&fs::read(f.0.join("mixed")).unwrap()).unwrap();
    assert_eq!(
        doc["sources"][0]["locator"],
        "X64/Data/ErrorCodes/American.TXT"
    );
    let duplicate = game.join("X64/Data/ErrorCodes/american.txt");
    if !duplicate.exists() {
        fs::write(duplicate, SAMPLE).unwrap();
        f.reject("ambiguous");
    }
}

#[test]
fn refuses_output_inside_a_repository_checkout() {
    let f = Fixture::new("repo");
    f.put("american.txt", SAMPLE);
    fs::create_dir_all(f.0.join("checkout/.git")).unwrap();
    fs::create_dir_all(f.0.join("checkout/exports")).unwrap();
    f.reject("checkout/out.json");
    f.reject("checkout/exports/out.json");
    // A worktree or submodule marks its root with a .git file.
    fs::remove_dir(f.0.join("checkout/.git")).unwrap();
    fs::write(f.0.join("checkout/.git"), "gitdir: elsewhere").unwrap();
    f.reject("checkout/exports/out.json");
}
