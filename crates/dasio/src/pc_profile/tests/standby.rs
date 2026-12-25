//! A written `PlatformAoAcOverride` takes Modern Standby away only from the
//! next boot on (dasio#351).

use super::*;

const KEY: &str = r"HKLM\SYSTEM\CurrentControlSet\Control\Power";
const NAME: &str = "PlatformAoAcOverride";

/// A site profile with one dword entry on `key`, named `name`.
fn profile(key: &str, name: &str, dword: u32) -> Profile {
    parse_with(
        &format!(
            "name = \"nb\"\nnic_guid = \"{{G}}\"\n[[registry]]\nkey = '{key}'\nname = \"{name}\"\ndword = {dword}\n"
        ),
        false,
    )
    .unwrap()
}

/// A PC whose `key`\`name` reads `value`, running with Modern Standby or not.
fn pc(key: &str, name: &str, value: u32, standby: Option<bool>) -> Pc {
    let mut pc = Pc::default();
    pc.reg
        .insert((key.into(), name.into()), Value::Dword(value));
    pc.standby = standby;
    pc
}

fn standby_lines(p: &Profile, pc: &Pc) -> Vec<String> {
    check(p, pc)
        .iter()
        .filter(|x| x.what.starts_with("no Modern Standby"))
        .map(ToString::to_string)
        .collect()
}

#[test]
fn a_written_override_windows_has_not_booted_with_is_a_pending_reboot() {
    let p = profile(KEY, NAME, 0);
    assert_eq!(
        standby_lines(&p, &pc(KEY, NAME, 0, Some(true))),
        vec![
            "no Modern Standby (PlatformAoAcOverride): written, but Windows still runs with Modern Standby: it reads the value at boot, so a reboot is pending (the profile wants a reboot after the write; if this stays after one, the PC ignores the value (dasio#351)) — until then `display off` puts this PC to sleep and off the network".to_string()
        ]
    );
    // A WARN, not a must-have.
    assert!(
        check(&p, &pc(KEY, NAME, 0, Some(true)))
            .iter()
            .all(|x| !x.must)
    );
}

#[test]
fn an_override_windows_booted_with_is_no_problem() {
    let p = profile(KEY, NAME, 0);
    for now in [Some(false), None] {
        assert_eq!(
            standby_lines(&p, &pc(KEY, NAME, 0, now)),
            Vec::<String>::new(),
            "{now:?}"
        );
    }
}

#[test]
fn only_the_override_read_as_wanted_is_judged() {
    let none = Vec::<String>::new();
    // Another value on the PC, or none: its own problem, not a pending reboot.
    let p = profile(KEY, NAME, 0);
    assert_eq!(standby_lines(&p, &pc(KEY, NAME, 1, Some(true))), none);
    let absent = Pc {
        standby: Some(true),
        ..Pc::default()
    };
    assert_eq!(standby_lines(&p, &absent), none);
    // A site that wants the standby, the same name elsewhere, another value
    // of the same key.
    let on = profile(KEY, NAME, 1);
    assert_eq!(standby_lines(&on, &pc(KEY, NAME, 1, Some(true))), none);
    let other = r"HKLM\SYSTEM\CurrentControlSet\Control\Other";
    let p = profile(other, NAME, 0);
    assert_eq!(standby_lines(&p, &pc(other, NAME, 0, Some(true))), none);
    let p = profile(KEY, "HibernateEnabled", 0);
    let on = pc(KEY, "HibernateEnabled", 0, Some(true));
    assert_eq!(standby_lines(&p, &on), none);
}

#[test]
fn a_standby_that_cannot_be_read_is_said() {
    let mut pc = pc(KEY, NAME, 0, None);
    pc.standby_err = Some("no answer".into());
    let lines = standby_lines(&profile(KEY, NAME, 0), &pc);
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(
        lines[0].contains("unreadable (no answer): cannot tell whether the written value"),
        "{lines:?}"
    );
}

#[test]
fn a_value_of_the_power_key_takes_effect_at_a_reboot() {
    // `apply` said "nothing more", and "display off" was still the standby.
    for name in [NAME, "HibernateEnabled"] {
        let a = Action::Reg {
            key: KEY.into(),
            name: name.into(),
            value: Value::Dword(0),
        };
        assert_eq!(takes_effect(&a), "a reboot", "{name}");
    }
}
