//! A dasio PC wakes by a magic packet from a full shutdown (dasio#26): FOH
//! hangs in a warm restart at its RAM's EXPO speed, so a remote restart is a
//! shutdown plus Wake-on-LAN, and the baseline must not turn either off.
//! Since dstack v0.6.254 (NIC standard v11) the values come from dstack's
//! standard, not from dasio's own rows (dasio#278).

use super::super::*;

fn wanted(name: &str) -> Option<String> {
    baseline()
        .unwrap()
        .registry
        .into_iter()
        .find(|e| e.key == "{nic_class}" && e.name == name)
        .and_then(|e| e.string)
}

#[test]
fn the_baseline_keeps_wake_on_magic_packet_on() {
    assert_eq!(wanted("*WakeOnMagicPacket").as_deref(), Some("1"));
}

#[test]
fn the_baseline_keeps_wake_from_shutdown_on() {
    assert_eq!(wanted("S5WakeOnLan").as_deref(), Some("1"));
}

#[test]
fn the_baseline_still_keeps_wake_on_pattern_off() {
    // Only the magic packet wakes the PC; any other pattern on the Dante
    // network must not.
    assert_eq!(wanted("*WakeOnPattern").as_deref(), Some("0"));
}
