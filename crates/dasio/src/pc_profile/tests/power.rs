//! Power-plan values go through powercfg (dasio#128): a value the active
//! scheme never stored stays absent after a plain registry write (mbc,
//! 16.11.2026: processor max, ASPM and hibernate).

use super::super::*;
use super::Pc;

const SCHEME: &str =
    r"HKLM\SYSTEM\CurrentControlSet\Control\Power\User\PowerSchemes\{active_scheme}";
const SUB: &str = "54533251-82be-4824-96c1-47b60b740d00";
const SET: &str = "bc5038f7-23e0-4960-96da-33abaf5935ec";

fn reg(key: &str, name: &str, value: Value) -> Action {
    Action::Reg {
        key: key.into(),
        name: name.into(),
        value,
    }
}

fn argv(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| s.to_string()).collect()
}

#[test]
fn an_ac_value_of_the_active_plan_parses_to_its_subgroup_and_setting() {
    let key = format!(r"{SCHEME}\{SUB}\{SET}");
    assert_eq!(
        power_setting(&key, "ACSettingIndex"),
        Some(PowerSetting {
            subgroup: SUB.into(),
            setting: SET.into(),
            ac: true,
        })
    );
    assert_eq!(
        power_setting(&key, "DCSettingIndex").map(|p| p.ac),
        Some(false)
    );
}

#[test]
fn anything_else_is_no_power_setting() {
    let key = format!(r"{SCHEME}\{SUB}\{SET}");
    // Another value name of the same key.
    assert_eq!(power_setting(&key, "Attributes"), None);
    // The subgroup alone, or one level deeper.
    assert_eq!(
        power_setting(&format!(r"{SCHEME}\{SUB}"), "ACSettingIndex"),
        None
    );
    assert_eq!(
        power_setting(&format!(r"{SCHEME}\{SUB}\{SET}\x"), "ACSettingIndex"),
        None
    );
    // A part that is not a GUID.
    assert_eq!(
        power_setting(&format!(r"{SCHEME}\{SUB}\not-a-guid"), "ACSettingIndex"),
        None
    );
    // GUID-shaped but not one: a part of the right length with a non-hex
    // digit, and all hex digits with a part one short.
    assert_eq!(
        power_setting(
            &format!(r"{SCHEME}\{SUB}\bc5038f7-23e0-4960-96da-33abaf5935eg"),
            "ACSettingIndex"
        ),
        None
    );
    assert_eq!(
        power_setting(
            &format!(r"{SCHEME}\{SUB}\bc5038f7-23e0-4960-96da-33abaf5935e"),
            "ACSettingIndex"
        ),
        None
    );
    // A literal scheme GUID is a plain registry entry, not the active plan.
    assert_eq!(
        power_setting(
            &format!(
                r"HKLM\SYSTEM\CurrentControlSet\Control\Power\User\PowerSchemes\8c5e7fda-e8bf-4a96-9a85-a6e23a8c635c\{SUB}\{SET}"
            ),
            "ACSettingIndex"
        ),
        None
    );
}

#[test]
fn apply_sets_a_power_value_with_powercfg_and_activates_the_plan() {
    let a = reg(
        &format!(r"{SCHEME}\{SUB}\{SET}"),
        "ACSettingIndex",
        Value::Dword(100),
    );
    assert_eq!(
        powercfg_commands(&a),
        Some(vec![
            argv(&["/setacvalueindex", "scheme_current", SUB, SET, "100"]),
            argv(&["/setactive", "scheme_current"]),
        ])
    );
    let dc = reg(
        &format!(r"{SCHEME}\{SUB}\{SET}"),
        "DCSettingIndex",
        Value::Dword(0),
    );
    assert_eq!(
        powercfg_commands(&dc).unwrap()[0],
        argv(&["/setdcvalueindex", "scheme_current", SUB, SET, "0"])
    );
}

#[test]
fn every_other_action_stays_a_registry_or_ini_write() {
    let other = reg(r"HKLM\SYSTEM\X", "ACSettingIndex", Value::Dword(1));
    assert_eq!(powercfg_commands(&other), None);
    // A power value that is not a DWORD: powercfg takes only an index.
    let s = reg(
        &format!(r"{SCHEME}\{SUB}\{SET}"),
        "ACSettingIndex",
        Value::String("1".into()),
    );
    assert_eq!(powercfg_commands(&s), None);
    let ini = Action::Ini {
        file: "a.ini".into(),
        key: "K".into(),
        value: "1".into(),
    };
    assert_eq!(powercfg_commands(&ini), None);
}

#[test]
fn apply_names_the_step_it_takes() {
    let a = reg(
        &format!(r"{SCHEME}\{SUB}\{SET}"),
        "ACSettingIndex",
        Value::Dword(100),
    );
    let d = describe(&a);
    assert!(
        d.contains(&format!(
            "powercfg /setacvalueindex scheme_current {SUB} {SET} 100"
        )),
        "{d}"
    );
    assert!(d.contains("powercfg /setactive scheme_current"), "{d}");
    assert!(takes_effect(&a).contains("powercfg /setactive"));
    assert!(!takes_effect(&a).contains("install.ps1"));
    let r = reg(r"HKLM\SYSTEM\X", "Y", Value::Dword(1));
    assert_eq!(describe(&r), r"registry HKLM\SYSTEM\X\Y = Dword(1)");
    let ini = Action::Ini {
        file: "a.ini".into(),
        key: "K".into(),
        value: "1".into(),
    };
    assert_eq!(describe(&ini), "a.ini K=1");
}

#[test]
fn every_power_value_of_the_baseline_goes_through_powercfg() {
    // A new baseline power entry cannot fall back to a raw registry write.
    let b = baseline().unwrap();
    let power: Vec<_> = b
        .registry
        .iter()
        .filter(|e| e.key.contains("{active_scheme}"))
        .collect();
    assert!(power.len() >= 7, "{}", power.len());
    for e in power {
        let a = Action::Reg {
            key: e.key.clone(),
            name: e.name.clone(),
            value: want_reg(e).unwrap(),
        };
        assert!(powercfg_commands(&a).is_some(), "{} {}", e.key, e.name);
    }
}

/// The plan a profile pins in the tests, and Windows' Balanced.
const PINNED: &str = "13bb38d3-5d86-4d51-8a7b-60281a094ef0";
const BALANCED: &str = "381b4222-f694-41f0-9685-ff5bb260df2e";
const SCHEMES: &str = r"HKLM\SYSTEM\CurrentControlSet\Control\Power\User\PowerSchemes";

/// One value of the active plan, wanted as 100, and the plan pinned.
fn pinning() -> Profile {
    parse(&format!(
        "name = \"pc\"\n[[registry]]\nkey = '{SCHEME}\\{SUB}\\{SET}'\nname = \"ACSettingIndex\"\ndword = 100\n[[registry]]\nkey = '{SCHEMES}'\nname = \"ActivePowerScheme\"\nstring = \"{PINNED}\"\n"
    ))
    .unwrap()
}

/// A PC on `plan` whose active plan holds the value as `index`.
fn on(plan: &str, index: u32) -> Pc {
    let mut pc = Pc::default();
    pc.reg.insert(
        (SCHEMES.into(), "ActivePowerScheme".into()),
        Value::String(plan.into()),
    );
    pc.reg.insert(
        (format!(r"{SCHEME}\{SUB}\{SET}"), "ACSettingIndex".into()),
        Value::Dword(index),
    );
    pc
}

#[test]
fn apply_activates_the_pinned_plan_before_it_sets_the_plan_s_values() {
    // dasio#348: a registry write of ActivePowerScheme activates nothing,
    // and values read right on another plan say nothing about the pinned.
    let p = pinning();
    let steps: Vec<_> = plan(&p, &on(BALANCED, 100))
        .iter()
        .flat_map(|a| powercfg_commands(a).expect("a power step goes through powercfg"))
        .collect();
    assert_eq!(
        steps,
        vec![
            argv(&["/setactive", PINNED]),
            argv(&["/setacvalueindex", "scheme_current", SUB, SET, "100"]),
            argv(&["/setactive", "scheme_current"]),
        ]
    );
    // On the pinned plan (Windows may write its GUID in capitals) only a
    // wrong value is set.
    assert_eq!(plan(&p, &on(&PINNED.to_uppercase(), 100)), Vec::new());
    assert_eq!(plan(&p, &on(PINNED, 5)).len(), 1);
}

#[test]
fn a_profile_with_values_of_the_active_plan_names_the_plan() {
    // dasio#348: a new PC without a pin reads as a problem, so the keeper
    // has a plan to hold everywhere.
    let p = pinning();
    assert_eq!(check(&p, &on(PINNED, 100)), Vec::new());
    let other = check(&p, &on(BALANCED, 100));
    assert_eq!(other.len(), 1, "{other:?}");
    assert!(other[0].found.contains(BALANCED), "{other:?}");
    // An entry that is only checked holds nothing.
    let mut checked = p.clone();
    checked.registry[1].check_only = true;
    let found = check(&checked, &on(PINNED, 100));
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].what, "the power plan");
    let mut without = p;
    without.registry.pop();
    let found = check(&without, &on(PINNED, 100));
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].what, "the power plan");
    assert!(found[0].found.contains(PINNED), "{found:?}");
    assert!(!found[0].must);
    // A profile without such values needs none.
    without.registry.clear();
    assert_eq!(check(&without, &on(PINNED, 100)), Vec::new());
}

/// The pin is one value: neither another value beside it nor the same name
/// under another key is a plan to activate.
#[test]
fn only_the_active_plan_s_own_value_is_the_pin() {
    const GUID: &str = "8c5e7fda-e8bf-4a96-9a85-a6e23a8c635c";
    for (key, name, pins) in [
        (power::SCHEMES, power::ACTIVE, true),
        (power::SCHEMES, "ActiveOverlayAcPowerScheme", false),
        (r"HKLM\SOFTWARE\Vendor", power::ACTIVE, false),
    ] {
        let p = parse(&format!(
            "name = \"pc\"\n[[registry]]\nkey = '{key}'\nname = \"{name}\"\nstring = \"{GUID}\"\n"
        ))
        .unwrap();
        assert_eq!(power::pinned(&p), pins.then_some(GUID), "{key}\\{name}");
        let a = reg(key, name, Value::String(GUID.into()));
        assert_eq!(power::activates(&a), pins, "{key}\\{name}");
        assert_eq!(powercfg_commands(&a).is_some(), pins, "{key}\\{name}");
    }
}

#[test]
fn a_pinned_plan_is_a_guid() {
    let e = parse(&format!(
        "name = \"pc\"\n[[registry]]\nkey = '{SCHEMES}'\nname = \"ActivePowerScheme\"\nstring = \"Bitsum\"\n"
    ))
    .unwrap_err();
    assert!(e.contains("Bitsum") && e.contains("GUID"), "{e}");
}

#[test]
fn the_baseline_never_turns_the_display_off_nor_sleeps() {
    // dasio#348: every dasio PC knows only Modern Standby (S0), which the
    // display's timeout starts: songs-snv 24.12.2026 01:41, four hours
    // after Balanced came back. A locked PC has a timeout of its own (30 to
    // 60 s), and a notebook without mains a third set.
    let b = baseline().unwrap();
    let video = "7516b95f-f776-4464-8c53-06167f40cc99";
    let sleep = "238c9fa8-0aad-41ed-83f4-97be242c8f20";
    for (sub, set) in [
        (video, "3c0bc021-c8a8-4e07-a973-6b14cbcb2b7e"),
        (video, "8ec4b3a5-6868-48c2-be75-4f3044be88a7"),
        (sleep, "29f6c1db-86da-48c5-9fdb-f2b67b1f44da"),
    ] {
        for index in ["ACSettingIndex", "DCSettingIndex"] {
            let key = format!(r"{SCHEME}\{sub}\{set}");
            let e = b
                .registry
                .iter()
                .find(|e| e.key == key && e.name == index)
                .unwrap_or_else(|| panic!("no {key} {index}"));
            assert_eq!(e.dword, Some(0), "{key} {index}");
        }
    }
}

#[test]
fn the_baseline_s_lasso_never_switches_the_plan() {
    // dasio#348: `true` with a gaming-mode program (songs-snv: arena.exe)
    // put Balanced back each time the program closed.
    let b = baseline().unwrap();
    let e = b
        .ini
        .iter()
        .find(|e| e.key == "GamingChangePowerPlan")
        .unwrap();
    assert_eq!(e.value, "false");
}

#[test]
fn the_baseline_leaves_windows_no_standby() {
    // dasio#351: with Modern Standby on, "display off" is the standby,
    // whoever says it. A command did on 25.12.2026 and songs-snv left the
    // network, its link down, until somebody pressed its button.
    let b = baseline().unwrap();
    let e = b
        .registry
        .iter()
        .find(|e| e.name == "PlatformAoAcOverride")
        .expect("no PlatformAoAcOverride");
    assert_eq!(e.key, r"HKLM\SYSTEM\CurrentControlSet\Control\Power");
    assert_eq!(e.dword, Some(0));
    // No Windows has the value by itself: an entry that lets it be absent,
    // or is only checked, would never be written.
    assert!(!e.absent_ok && !e.check_only);
}
