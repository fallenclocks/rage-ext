use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{fs, path::Path, process::Command};
fn digest(data: &[u8]) -> String {
    format!("{:x}", Sha256::digest(data))
}
fn publish(root: &Path, report: &Value) {
    let body = report.to_string();
    fs::write(root.join("reports/snapshot-test/manifest.json"), &body).unwrap();
    fs::write(
        root.join("report.html"),
        format!(
            "<!-- sledgehammer-report snapshot-test {} -->",
            digest(body.as_bytes())
        ),
    )
    .unwrap();
}
#[test]
fn offline_handoff() {
    let root = std::env::temp_dir().join(format!(
        "rage-ext-fixture-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir(&root).unwrap();
    let game = root.join("RDR2.exe");
    fs::write(&game, b"fixture").unwrap();
    let build = digest(b"fixture");
    let sources = format!(
        "{}\n",
        json!({"locator":"RDR2.exe","kind":"exe","status":"indexed","sha256":build})
    );
    let rev = digest(
        &[
            &1u32.to_le_bytes()[..],
            b"disk-v1",
            build.as_bytes(),
            sources.as_bytes(),
        ]
        .concat(),
    );
    let dir = root.join("revisions").join(&rev);
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("sources.jsonl"), &sources).unwrap();
    fs::write(root.join(".sledgehammer-project"), b"1").unwrap();
    fs::write(
        root.join("project.json"),
        json!({"schema":1,"reader":"disk-v1","main_sha256":build,"revision":rev}).to_string(),
    )
    .unwrap();
    fs::create_dir_all(root.join("reports/snapshot-test")).unwrap();
    let pack = include_bytes!("../engine-packs/rage.json");
    let directions = include_bytes!("../run-directions/rdr2-story.json");
    let p: Value = serde_json::from_slice(pack).unwrap();
    let d: Value = serde_json::from_slice(directions).unwrap();
    assert_eq!(p["schema"], "sledgehammer.engine-pack/1");
    assert_eq!(p["id"], "rage");
    assert_eq!(d["schema"], "sledgehammer.run-directions/1");
    assert_eq!(
        d["game"],
        json!({"title":"rdr2","exe":"RDR2.exe","pack":"rage"})
    );
    let report = json!({"schema":"sledgehammer.explorer/1","total":0,"build":build,"revision":rev,"run":{"partial":false},"offline_run":{"schema":"sledgehammer.offline-run/1","build":build,"revision":rev,"stages":{"index":true,"publish":true},"inputs_sha256":{"engine_pack":digest(pack),"directions":digest(directions)}}});
    publish(&root, &report);
    let check = |exe: &Path| {
        Command::new(env!("CARGO_BIN_EXE_rage-ext"))
            .current_dir(&root)
            .args(["check", "--json", "--game"])
            .arg(exe)
            .arg("--project")
            .arg(root.join("project.json"))
            .arg("--framework")
            .arg(env!("CARGO_MANIFEST_DIR"))
            .output()
            .unwrap()
    };
    let ok = check(&root);
    assert!(ok.status.success(), "{:?}", ok);
    assert_eq!(
        serde_json::from_slice::<Value>(&ok.stdout).unwrap(),
        json!({"schema":"rage-ext.project-check/1","build":build,"revision":rev,"report_sha256":digest(report.to_string().as_bytes()),"engine_pack_sha256":digest(pack),"directions_sha256":digest(directions),"ledger_self_test":"passed","indexed_sources":1,"scope":"offline","status":"matched","title":"rdr2"})
    );
    fs::write(root.join("PlayRDR2.exe"), b"fixture").unwrap();
    assert!(!check(&root.join("PlayRDR2.exe")).status.success());
    let mut explicit = report.clone();
    explicit["offline_run"]["partial"] = json!(false);
    publish(&root, &explicit);
    assert!(check(&game).status.success());
    for (pointer, bad) in [
        ("/offline_run/partial", json!(true)),
        ("/offline_run/partial", Value::Null),
        ("/offline_run/partial", json!("false")),
        ("/run/partial", json!(true)),
        ("/offline_run/revision", json!(build)),
        ("/offline_run/inputs_sha256/directions", Value::Null),
        ("/offline_run/inputs_sha256/engine_pack", json!(rev)),
    ] {
        let mut invalid = explicit.clone();
        *invalid.pointer_mut(pointer).unwrap() = bad;
        publish(&root, &invalid);
        let failure = check(&game);
        assert!(!failure.status.success() && failure.stdout.is_empty());
    }
    publish(&root, &report);
    fs::write(dir.join("sources.jsonl"), format!("{sources}\n")).unwrap();
    assert!(!check(&game).status.success());
    fs::write(dir.join("sources.jsonl"), sources).unwrap();
    fs::write(&game, b"changed").unwrap();
    assert!(!check(&game).status.success());
    fs::remove_dir_all(root).unwrap();
}
#[test]
fn paired_static_references() {
    let base = std::env::temp_dir().join(format!("rage-pair-{}", std::process::id()));
    fs::create_dir(&base).unwrap();
    let project = base.join("project");
    let originals = base.join("originals");
    let game = base.join("game");
    fs::create_dir_all(project.join("reports/snapshot-test")).unwrap();
    fs::create_dir_all(project.join("recordings")).unwrap();
    fs::create_dir(&originals).unwrap();
    fs::create_dir(&game).unwrap();
    fs::write(game.join("RDR2.exe"), b"fixture").unwrap();
    let build = digest(b"fixture");
    let sources = format!(
        "{}\n",
        json!({"locator":"rdr2.EXE","kind":"exe","status":"indexed","sha256":build})
    );
    let rev = digest(
        &[
            &1u32.to_le_bytes()[..],
            b"disk-v1",
            build.as_bytes(),
            sources.as_bytes(),
        ]
        .concat(),
    );
    let dir = project.join("revisions").join(&rev);
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("sources.jsonl"), sources).unwrap();
    fs::write(project.join(".sledgehammer-project"), b"1").unwrap();
    fs::write(
        project.join("project.json"),
        json!({"schema":1,"reader":"disk-v1","main_sha256":build,"revision":rev}).to_string(),
    )
    .unwrap();
    let mut rows = Vec::new();
    for stem in ["a", "b"] {
        let trace = format!("{stem}.shtrace");
        let harvest = format!("harvest-{stem}.json");
        let data = json!({
            "format": 1, "catalog": {"format": 1}, "exe_sha256": build,
            "name": stem, "graph": {"calls": [[42,15],[15,42],[42,15],[42,99],[99,15]]}
        })
        .to_string();
        fs::write(originals.join(&trace), stem).unwrap();
        fs::write(originals.join(&harvest), &data).unwrap();
        let t = digest(stem.as_bytes());
        let h = digest(data.as_bytes());
        for row in [
            json!({
                "identity": "verified", "exe_sha256": build, "locator": trace,
                "trace_sha256": t, "harvest_sha256": h, "run": ".", "stem": stem
            }),
            json!({"harvest": {
                "role": "paired", "trace_sha256": t, "sha256": h,
                "locator": harvest, "run": ".", "stem": stem
            }}),
        ] {
            serde_json::to_writer(&mut rows, &row).unwrap();
            rows.push(b'\n');
        }
    }
    let rows = String::from_utf8(rows).unwrap();
    let pin_mode = |rows: &str, rvas: Value, mode: &str| {
        let import = digest(rows.as_bytes());
        let summary = json!({"schema":1,"exe_sha256":build,"revision":rev,"import_sha256":import});
        fs::write(project.join("recordings/sessions.jsonl"), rows).unwrap();
        fs::write(project.join("recordings/summary.json"), summary.to_string()).unwrap();
        publish(
            &project,
            &json!({
                "schema": "sledgehammer.explorer/1", "mode": mode, "total": 2,
                "investigation": {"total": 2, "rvas": rvas},
                "build": build, "revision": rev, "import": summary, "run": {"partial": false},
                "offline_run": {
                    "schema": "sledgehammer.offline-run/1", "import_sha256": import,
                    "build": build, "revision": rev,
                    "stages": {"index": true, "publish": true, "import": true},
                    "inputs_sha256": {
                        "engine_pack": digest(include_bytes!("../engine-packs/rage.json")),
                        "directions": digest(include_bytes!("../run-directions/rdr2-story.json"))
                    }
                }
            }),
        );
    };
    let pin = |rows: &str, rvas: Value| pin_mode(rows, rvas, "Disk + recordings");
    let run = |out: &str, only: bool| {
        let mut c = Command::new(env!("CARGO_BIN_EXE_rage-ext"));
        c.current_dir(&base).args([
            "observations",
            "export",
            "--game",
            "game",
            "--project",
            "project",
            "--recordings",
            "originals",
            "--framework",
            env!("CARGO_MANIFEST_DIR"),
            "--json",
            "--out",
            out,
        ]);
        if only {
            c.arg("--calls-only");
        }
        c.output().unwrap()
    };
    pin(&rows, json!([42, 15]));
    fs::write(project.join("recordings/harvest.json"), "untrusted").unwrap();
    let ok = run("one", true);
    assert!(ok.status.success(), "{ok:?}");
    let summary: Value = serde_json::from_slice(&ok.stdout).unwrap();
    assert_eq!(summary["links"], 2);
    assert_eq!(summary["verified_sources"], 2);
    let bytes = fs::read(base.join("one")).unwrap();
    let doc: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(doc["sources"][0]["locator"], "rdr2.EXE");
    assert_eq!(doc["records"][0]["subject"], format!("{build}+0xF"));
    assert_eq!(doc["records"][0]["object"], format!("{build}+0x2A"));
    assert!(run("two", true).status.success());
    assert_eq!(bytes, fs::read(base.join("two")).unwrap());
    assert!(!run("bad", false).status.success());
    fs::create_dir_all(game.join("x64/data/errorcodes")).unwrap();
    fs::write(
        game.join("x64/data/errorcodes/american.txt"),
        "[ERR_SYNTH]\nx",
    )
    .unwrap();
    assert!(run("combined", false).status.success());
    pin_mode(&rows, json!([42, 15]), "Disk");
    assert!(!run("bad", true).status.success());
    pin(&rows, json!([42, 15]));
    fs::write(
        project.join("recordings/sessions.jsonl"),
        rows.replace("a.shtrace", "b.shtrace"),
    )
    .unwrap();
    let stale = run("bad", true);
    assert!(!stale.status.success());
    assert!(
        String::from_utf8_lossy(&stale.stderr).contains("stale or incomplete recordings import")
    );
    pin(&rows, json!([42, 15]));
    for out in ["originals/bad", "project/bad"] {
        assert!(!run(out, true).status.success())
    }
    for invalid in [
        json!([42, 42]),
        json!([42]),
        json!([42, 4294967296u64]),
        json!([1, 2]),
    ] {
        pin(&rows, invalid);
        assert!(!run("bad", true).status.success());
    }
    for bad in ["../a.shtrace", "a//b", "C:/a", "a:b"] {
        pin(&rows.replace("a.shtrace", bad), json!([42, 15]));
        assert!(!run("bad", true).status.success());
    }
    pin(&rows, json!([42, 15]));
    fs::write(originals.join("a.shtrace"), "changed").unwrap();
    assert!(!run("bad", true).status.success());
    fs::write(originals.join("a.shtrace"), "a").unwrap();
    fs::write(originals.join("harvest-b.json"), "changed").unwrap();
    assert!(!run("bad", true).status.success());
    assert!(!base.join("bad").exists());
    fs::remove_dir_all(base).unwrap();
}
