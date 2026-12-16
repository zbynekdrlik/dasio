//! Where cargo put the dstack version Cargo.lock pins (dasio#298).

use std::path::{Path, PathBuf};

/// `tools/windows/<name>` of the pinned dstack: in cargo's checkout of the
/// revision Cargo.lock names. Not through `cargo metadata`: offline it asks
/// for every platform's packages, which a fresh runner's cache does not hold.
pub fn script(name: &str) -> PathBuf {
    let revision = revision();
    let checkouts = cargo_home().join("git").join("checkouts");
    // <checkouts>/dstack-<hash of the URL>/<the revision's first digits>
    subfolders(&checkouts)
        .into_iter()
        .filter(|d| file_name(d).starts_with("dstack-"))
        .flat_map(|d| subfolders(&d))
        .find(|d| revision.starts_with(&file_name(d)))
        .unwrap_or_else(|| panic!("no dstack {revision} in {}", checkouts.display()))
        .join("tools")
        .join("windows")
        .join(name)
}

/// The revision of the `dstack` package in Cargo.lock.
fn revision() -> String {
    let lock = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../Cargo.lock");
    let lock: toml::Table = std::fs::read_to_string(lock).unwrap().parse().unwrap();
    let source = lock["package"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["name"].as_str() == Some("dstack"))
        .and_then(|p| p["source"].as_str())
        .expect("dstack is a git dependency");
    source.split_once('#').unwrap().1.to_string()
}

/// cargo's own folder: `CARGO_HOME`, else `.cargo` in the user's.
fn cargo_home() -> PathBuf {
    std::env::var_os("CARGO_HOME").map_or_else(
        || std::env::home_dir().unwrap().join(".cargo"),
        PathBuf::from,
    )
}

fn subfolders(dir: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(dir)
        .unwrap_or_else(|e| panic!("{}: {e}", dir.display()))
        .map(|f| f.unwrap().path())
        .filter(|p| p.is_dir())
        .collect()
}

fn file_name(p: &Path) -> String {
    p.file_name().unwrap().to_string_lossy().into_owned()
}
