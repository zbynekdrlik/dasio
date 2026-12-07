//! `single_nic` (dstack two-networks standard §6 item 1, dasio#26) on a
//! GitHub-hosted Windows runner: the adapters dasio reads match
//! `Get-NetAdapter -Physical -IncludeHidden`, and `dasio pc-profile check` names every
//! physical adapter up beside the Dante NIC while `apply --plan` plans
//! nothing for them. Read only: no adapter is touched.
#![cfg(windows)]

use std::process::Command;

use dasio::pc_profile::single_nic::same_guid;
use dasio::pc_profile::windows::links;

/// One physical adapter as PowerShell sees it.
#[derive(Debug)]
struct Ps {
    guid: String,
    name: String,
    description: String,
    up: bool,
}

/// `Get-NetAdapter -Physical -IncludeHidden` (dasio reads hidden adapters
/// too), one `guid|name|description|status` line each.
fn physical_by_powershell() -> Vec<Ps> {
    let out = Command::new("powershell")
        .args([
            "-NoProfile",
            "-Command",
            "Get-NetAdapter -Physical -IncludeHidden | Sort-Object ifIndex | ForEach-Object { \"$($_.InterfaceGuid)|$($_.Name)|$($_.InterfaceDescription)|$($_.Status)\" }",
        ])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(|l| {
            let f: Vec<&str> = l.split('|').collect();
            assert_eq!(f.len(), 4, "{l}");
            Ps {
                guid: f[0].into(),
                name: f[1].into(),
                description: f[2].into(),
                up: f[3] == "Up",
            }
        })
        .collect()
}

#[test]
fn the_physical_adapters_read_match_get_netadapter_physical() {
    let read = links::read().unwrap();
    let ps = physical_by_powershell();
    let physical: Vec<_> = read.iter().filter(|l| l.physical).collect();
    assert!(!ps.is_empty(), "the runner lists no physical adapter");
    assert_eq!(physical.len(), ps.len(), "read {read:?}\npowershell {ps:?}");
    for p in &ps {
        let l = physical
            .iter()
            .find(|l| same_guid(&l.guid, &p.guid))
            .unwrap_or_else(|| panic!("{p:?} not read: {read:?}"));
        assert_eq!(l.name, p.name, "{p:?}");
        assert_eq!(l.description, p.description, "{p:?}");
        assert_eq!(l.up, p.up, "{p:?}");
    }
    // A GUID reads as Windows writes a NetCfgInstanceId.
    assert!(
        read.iter()
            .all(|l| l.guid.len() == 38 && l.guid.starts_with('{') && l.guid.ends_with('}')),
        "{read:?}"
    );
}

/// `dasio pc-profile <args> --profile <a profile with this single_nic>`'s
/// output.
fn run(tag: &str, guid: &str, single: bool, args: &[&str]) -> String {
    let dir = std::env::temp_dir().join(format!("dasio-single-{tag}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("pc-profile.toml");
    std::fs::write(
        &file,
        format!("name = \"ci\"\nnic_guid = \"{guid}\"\nsingle_nic = {single}\n"),
    )
    .unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_dasio"))
        .arg("pc-profile")
        .args(args)
        .arg("--profile")
        .arg(&file)
        .output()
        .unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    String::from_utf8_lossy(&out.stdout).into_owned()
}

fn single_lines(text: &str) -> Vec<&str> {
    text.lines()
        .filter(|l| l.starts_with("PROBLEM single NIC"))
        .collect()
}

#[test]
fn check_names_every_other_physical_adapter_up_and_plan_touches_none() {
    // The runner's first physical adapter up stands for the Dante NIC; every
    // other physical adapter up must be named (none on a one-NIC runner).
    let ps = physical_by_powershell();
    let nic = ps
        .iter()
        .find(|p| p.up)
        .expect("no physical adapter up on the runner");
    let check = run("check", &nic.guid, true, &["check"]);
    let lines = single_lines(&check);
    let others: Vec<String> = ps
        .iter()
        .filter(|p| p.up && !same_guid(&p.guid, &nic.guid))
        .map(|p| format!("{} ({})", p.name, p.description))
        .collect();
    if others.is_empty() {
        assert!(lines.is_empty(), "{check}");
    } else {
        // Named in the order Windows lists them, so each on its own.
        assert_eq!(lines.len(), 1, "{check}");
        assert!(lines[0].contains("also up: "), "{check}");
        for o in &others {
            assert!(lines[0].contains(o.as_str()), "{o} not named:\n{check}");
        }
        assert_eq!(lines[0].matches("), ").count() + 1, others.len(), "{check}");
    }
    // Check only: the plan is the same with and without it.
    let plan = run("plan", &nic.guid, true, &["apply", "--plan"]);
    let without = run("plan-off", &nic.guid, false, &["apply", "--plan"]);
    assert!(plan.lines().any(|l| !l.is_empty()), "{plan}");
    assert_eq!(plan, without);
    // Off, nothing is said.
    let off = run("check-off", &nic.guid, false, &["check"]);
    assert!(single_lines(&off).is_empty(), "{off}");
}

#[test]
fn check_says_when_the_dante_nic_is_not_there() {
    let guid = "{00000000-DA51-0000-0000-000000000026}";
    let check = run("gone", guid, true, &["check"]);
    let lines = single_lines(&check);
    assert!(
        lines
            .iter()
            .any(|l| l.contains(&format!("the Dante NIC {guid} is not there"))),
        "{check}"
    );
}
