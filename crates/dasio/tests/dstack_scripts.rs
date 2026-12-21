//! dasio runs dstack's Windows scripts and knows them by a few names
//! (dasio#298). Those are held here to the scripts of the dstack version
//! Cargo.lock pins, in cargo's own checkout: the file CI's bundle job ships.

use dasio::pc_profile::networks::{LEG_GROUP, LEG_SCRIPT, Legs, SELF_HEAL_TASK};

mod pinned_dstack;

fn script(name: &str) -> String {
    let path = pinned_dstack::script(name);
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

#[test]
fn the_leg_script_has_the_group_the_modes_and_the_error_lines_dasio_reads() {
    let s = script(LEG_SCRIPT);
    assert!(s.contains(&format!("$script:Group = '{LEG_GROUP}'")));
    for legs in [Legs::One, Legs::Two] {
        assert!(
            s.contains(&format!("'{}' {{ Test-", legs.mode())),
            "{legs:?}"
        );
    }
    assert!(s.contains("[string]$InterfaceAlias"));
    assert!(s.contains(r#"foreach ($p in $all) { "ERROR $p" }"#));
    // The lines dasio says itself (`settle`).
    assert!(s.contains("\"the group holds $("));
    assert!(s.contains("\"the firewall profile '$($_.Name)' is off"));
    assert!(s.contains("exit [int]($lines | Select-Object -Last 1)"));
    // The repair a finding names for a left-over group.
    assert!(s.contains("'uninstall' { Uninstall-DanteLeg }"));
    assert!(s.contains("'mdns-cap' { Install-MdnsCapOnly -Interface $InterfaceAlias }"));
}

#[test]
fn the_self_heal_task_has_the_name_dasio_looks_for() {
    let s = script("lan-selfheal.ps1");
    assert!(s.contains(&format!("$script:TaskName = '{SELF_HEAL_TASK}'")));
    // The repair a finding names for a left-over task.
    assert!(s.contains("'uninstall' { Uninstall-SelfHeal "));
}
