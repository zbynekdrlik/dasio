//! `dasio --version`: which dasio lies on this PC (dasio#346).

use std::process::Command;

#[test]
fn it_says_the_version_of_the_workspace() {
    let out = Command::new(env!("CARGO_BIN_EXE_dasio"))
        .arg("--version")
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    let said = String::from_utf8(out.stdout).unwrap();
    // The number the release is made with stands in one place.
    let manifest = include_str!("../../../../Cargo.toml");
    let version = manifest
        .split("[workspace.package]")
        .nth(1)
        .and_then(|t| t.lines().find_map(|l| l.strip_prefix("version = ")))
        .unwrap()
        .trim_matches('"');
    assert_eq!(said.trim(), format!("dasio {version}"));
}
