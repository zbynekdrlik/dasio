//! Where cargo put the dstack version Cargo.lock pins (dasio#298).

use std::path::PathBuf;
use std::process::Command;

/// `tools/windows/<name>` of the pinned dstack.
pub fn script(name: &str) -> PathBuf {
    let out = Command::new(env!("CARGO"))
        .args(["metadata", "--locked", "--offline", "--format-version", "1"])
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let meta: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    let manifest = meta["packages"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["name"] == "dstack")
        .and_then(|p| p["manifest_path"].as_str())
        .expect("dstack is a dependency");
    // <checkout>/crates/dstack/Cargo.toml
    let root = PathBuf::from(manifest)
        .ancestors()
        .nth(3)
        .unwrap()
        .to_path_buf();
    root.join("tools").join("windows").join(name)
}
