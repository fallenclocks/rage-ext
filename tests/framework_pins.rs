//! The pack and run directions are copies of files Backlot owns. This fails when a
//! copy changes without the record in `framework-pins.json` changing with it.
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{fs, path::Path};

#[test]
fn copies_match_recorded_backlot_pins() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let pins: Value =
        serde_json::from_slice(&fs::read(root.join("framework-pins.json")).unwrap()).unwrap();
    assert_eq!(pins["schema"], "rage-ext.framework-pins/1");
    let commit = pins["commit"].as_str().unwrap();
    assert!(commit.len() == 40 && commit.bytes().all(|b| b.is_ascii_hexdigit()));
    let files = pins["files"].as_array().unwrap();
    assert_eq!(files.len(), 2);
    for f in files {
        let path = f["path"].as_str().unwrap();
        let bytes = fs::read(root.join(path)).unwrap();
        assert!(!bytes.contains(&b'\r'), "{path} must keep LF line endings");
        assert_eq!(
            format!("{:x}", Sha256::digest(&bytes)),
            f["sha256"].as_str().unwrap(),
            "{path} differs from the copy recorded for Backlot {commit}. Copy the file from Backlot and update framework-pins.json together."
        );
    }
}
