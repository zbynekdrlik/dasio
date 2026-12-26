//! `{device:...}` keys: every matching PCI device's interrupt pin
//! (dasio#26).

use super::super::device_keys::{By, PciDevice, Selector, device_key, expand, split};
use super::*;

const HDA: &str = r"{device:service=HDAudBus}\Interrupt Management\Affinity Policy";
const ENUM: &str = r"HKLM\SYSTEM\CurrentControlSet\Enum\";

fn dev(instance: &str, service: Option<&str>, class: Option<&str>) -> PciDevice {
    PciDevice {
        instance: instance.into(),
        service: service.map(Into::into),
        class: class.map(Into::into),
    }
}

/// The literal key a device's entry for [`HDA`]'s subkey gets.
fn pin_key(instance: &str) -> String {
    format!(r"{ENUM}{instance}\Device Parameters\Interrupt Management\Affinity Policy")
}

fn entry(key: &str, name: &str, dword: u32) -> String {
    format!("[[registry]]\nkey = '{key}'\nname = \"{name}\"\ndword = {dword}\nwhy = \"ci\"\n")
}

fn profile(entries: &str) -> Profile {
    parse(&format!("name = \"pc\"\n{entries}")).unwrap()
}

/// Two HD Audio controllers, a GPU and an NVMe controller.
fn pc() -> Pc {
    Pc {
        pci: vec![
            dev(r"PCI\VEN_1022&DEV_15E3\B", Some("HDAudBus"), Some("System")),
            dev(
                r"PCI\VEN_1002&DEV_164E\G",
                Some("amdkmdag"),
                Some("Display"),
            ),
            dev(r"PCI\VEN_1002&DEV_1640\A", Some("hdaudbus"), Some("System")),
            dev(
                r"PCI\VEN_144D&DEV_A80A\N",
                Some("stornvme"),
                Some("SCSIAdapter"),
            ),
            dev(r"PCI\VEN_8086&DEV_0000\X", None, None),
        ],
        ..Pc::default()
    }
}

fn texts(problems: &[Problem]) -> Vec<String> {
    problems.iter().map(ToString::to_string).collect()
}

#[test]
fn a_selector_splits_into_what_it_matches_and_the_subkey() {
    assert_eq!(
        split(HDA).unwrap(),
        (
            Selector {
                by: By::Service,
                name: "HDAudBus"
            },
            r"\Interrupt Management\Affinity Policy"
        )
    );
    assert_eq!(
        split("{device:class=MEDIA}").unwrap(),
        (
            Selector {
                by: By::Class,
                name: "MEDIA"
            },
            ""
        )
    );
    assert_eq!(
        split(r"{device:service=yaic128-d.x_1}\A").unwrap().0.name,
        "yaic128-d.x_1"
    );
}

#[test]
fn a_malformed_selector_says_what_is_wrong() {
    let hint = r"; write {device:service=<driver service>} or {device:class=<setup class>} at the start, then \<subkey>";
    for (key, why) in [
        (
            r"HKLM\A\{device:class=X}",
            "the device selector must start the key",
        ),
        ("{device:class=X", "the selector has no closing brace"),
        (
            "{device:vendor=X}",
            "a selector is service=... or class=...",
        ),
        ("{device:classX}", "a selector is service=... or class=..."),
        (
            "{device:class=}",
            "the name holds letters, digits, '_', '-' or '.' only",
        ),
        (
            "{device:class=A B}",
            "the name holds letters, digits, '_', '-' or '.' only",
        ),
        (
            r"{device:class=A\B}",
            "the name holds letters, digits, '_', '-' or '.' only",
        ),
        (
            "{device:class=X}Y",
            r"after the selector comes \<subkey> or nothing",
        ),
        (
            r"{device:class=X}\{device:class=Y}",
            r"after the selector comes \<subkey> or nothing",
        ),
    ] {
        assert_eq!(split(key), Err(format!("{key}: {why}{hint}")), "{key}");
    }
}

#[test]
fn a_profile_with_a_malformed_selector_is_refused() {
    let key = "{device:vendor=1002}";
    let err = parse(&format!("name = \"pc\"\n{}", entry(key, "X", 1))).unwrap_err();
    assert_eq!(
        err,
        format!(
            r"registry {key}: a selector is service=... or class=...; write {{device:service=<driver service>}} or {{device:class=<setup class>}} at the start, then \<subkey>"
        )
    );
    // A valid one needs no nic_guid: it names no Dante NIC.
    profile(&entry(HDA, "DevicePolicy", 4));
}

#[test]
fn a_device_key_is_its_enum_device_parameters_key() {
    assert_eq!(
        device_key(r"PCI\V\1", r"\Interrupt Management"),
        r"HKLM\SYSTEM\CurrentControlSet\Enum\PCI\V\1\Device Parameters\Interrupt Management"
    );
    assert_eq!(
        device_key(r"PCI\V\1", ""),
        r"HKLM\SYSTEM\CurrentControlSet\Enum\PCI\V\1\Device Parameters"
    );
}

#[test]
fn each_matching_device_is_checked_on_its_own_key() {
    let p = profile(&entry(HDA, "DevicePolicy", 4));
    let mut pc = pc();
    // The onboard controller is set, the GPU's HDMI one is not; the
    // other services' devices are not the entry's.
    pc.reg.insert(
        (pin_key(r"PCI\VEN_1022&DEV_15E3\B"), "DevicePolicy".into()),
        Value::Dword(4),
    );
    assert_eq!(
        texts(&check(&p, &pc)),
        vec![format!(
            r"registry {}\DevicePolicy: absent (the profile wants 4 (0x4)) — ci",
            pin_key(r"PCI\VEN_1002&DEV_1640\A")
        )]
    );
    assert_eq!(pc.pci_reads.get(), 1);
    pc.reg.insert(
        (pin_key(r"PCI\VEN_1002&DEV_1640\A"), "DevicePolicy".into()),
        Value::Dword(1),
    );
    assert_eq!(
        texts(&check(&p, &pc)),
        vec![format!(
            r"registry {}\DevicePolicy: 1 (0x1) (the profile wants 4 (0x4)) — ci",
            pin_key(r"PCI\VEN_1002&DEV_1640\A")
        )]
    );
}

#[test]
fn a_class_selector_matches_the_setup_class_case_ignored() {
    let p = profile(&entry(r"{device:class=display}\P", "V", 1));
    assert_eq!(
        texts(&check(&p, &pc())),
        vec![format!(
            r"registry {ENUM}PCI\VEN_1002&DEV_164E\G\Device Parameters\P\V: absent (the profile wants 1 (0x1)) — ci"
        )]
    );
    // A service selector never matches on the class, nor the reverse.
    let p = profile(&entry(r"{device:service=Display}\P", "V", 1));
    assert!(check(&p, &pc()).is_empty());
    let p = profile(&entry(r"{device:class=stornvme}\P", "V", 1));
    assert!(check(&p, &pc()).is_empty());
}

#[test]
fn a_pc_without_such_a_device_has_no_problem_and_no_write() {
    let p = profile(&entry(r"{device:class=MEDIA}\P", "V", 1));
    let pc = pc();
    assert!(check(&p, &pc).is_empty());
    assert!(plan(&p, &pc).is_empty());
    let none = Pc::default();
    assert!(check(&p, &none).is_empty());
    assert!(plan(&p, &none).is_empty());
}

#[test]
fn a_profile_without_selectors_never_reads_the_devices() {
    let p = profile(&entry(r"HKLM\A", "B", 1));
    let pc = pc();
    check(&p, &pc);
    plan(&p, &pc);
    assert_eq!(pc.pci_reads.get(), 0);
}

#[test]
fn an_unreadable_device_list_is_one_problem_and_plans_nothing_for_its_entries() {
    let p = profile(&format!(
        "{}{}{}",
        entry(HDA, "DevicePolicy", 4),
        entry(r"{device:class=Display}\P", "V", 1),
        entry(r"HKLM\A", "B", 1)
    ));
    let pc = Pc {
        pci_err: Some("CR_FAILURE".into()),
        ..pc()
    };
    let problems = check(&p, &pc);
    assert_eq!(
        texts(&problems),
        vec![
            "the present PCI devices, for the profile's {device:...} entries: unreadable (CR_FAILURE) (the profile wants the list (each matching device's interrupt pin is then checked)) — dasio#26".to_string(),
            r"registry HKLM\A\B: absent (the profile wants 1 (0x1)) — ci".to_string(),
        ]
    );
    assert!(!problems[0].must);
    assert_eq!(pc.pci_reads.get(), 1);
    assert_eq!(
        plan(&p, &pc),
        vec![Action::Reg {
            key: r"HKLM\A".into(),
            name: "B".into(),
            value: Value::Dword(1),
        }]
    );
}

#[test]
fn plan_writes_each_device_that_differs_and_says_it_takes_a_device_restart() {
    let p = profile(&format!(
        "{}{}",
        entry(HDA, "DevicePolicy", 4),
        entry(r"HKLM\A", "B", 1)
    ));
    let mut pc = pc();
    pc.reg.insert(
        (pin_key(r"PCI\VEN_1002&DEV_1640\A"), "DevicePolicy".into()),
        Value::Dword(4),
    );
    pc.reg
        .insert((r"HKLM\A".into(), "B".into()), Value::Dword(1));
    let actions = plan(&p, &pc);
    assert_eq!(
        actions,
        vec![Action::Reg {
            key: pin_key(r"PCI\VEN_1022&DEV_15E3\B"),
            name: "DevicePolicy".into(),
            value: Value::Dword(4),
        }]
    );
    assert_eq!(
        takes_effect(&actions[0]),
        "a restart of that device (or a reboot)"
    );
    // Any key of a device's own Enum key, case ignored; nothing else.
    let reg = |key: &str| Action::Reg {
        key: key.into(),
        name: "X".into(),
        value: Value::Dword(1),
    };
    assert_eq!(
        takes_effect(&reg(
            r"hklm\system\currentcontrolset\enum\PCI\X\Device Parameters"
        )),
        "a restart of that device (or a reboot)"
    );
    assert_eq!(takes_effect(&reg(r"HKLM\SOFTWARE\Enum\X")), "nothing more");
}

#[test]
fn expanded_entries_keep_their_order_devices_by_instance_path() {
    let entries = profile(&format!(
        "{}{}{}",
        entry(r"HKLM\First", "A", 1),
        entry(HDA, "DevicePolicy", 4),
        entry(r"HKLM\Last", "A", 1)
    ))
    .registry;
    let (out, problem) = expand(&entries, &pc());
    assert_eq!(problem, None);
    let keys: Vec<&str> = out.iter().map(|e| e.key.as_str()).collect();
    assert_eq!(
        keys,
        vec![
            r"HKLM\First",
            pin_key(r"PCI\VEN_1002&DEV_1640\A").as_str(),
            pin_key(r"PCI\VEN_1022&DEV_15E3\B").as_str(),
            r"HKLM\Last",
        ]
    );
    // Everything but the key is the entry's.
    assert_eq!(out[1].dword, Some(4));
    assert_eq!(out[1].why, "ci");
}

#[test]
fn the_baseline_pins_gpu_hd_audio_nvme_and_audio_card_interrupts_off_the_audio_cpus() {
    let mut b = baseline().unwrap();
    let selectors = [
        "{device:class=Display}",
        "{device:service=HDAudBus}",
        "{device:service=stornvme}",
        "{device:class=MEDIA}",
    ];
    for s in selectors {
        let key = format!(r"{s}\Interrupt Management\Affinity Policy");
        let find = |name: &str| {
            b.registry
                .iter()
                .find(|e| e.key == key && e.name == name)
                .unwrap_or_else(|| panic!("{key} {name}"))
        };
        let policy = find("DevicePolicy");
        assert_eq!(policy.dword, Some(4));
        let mask = find("AssignmentSetOverride");
        // An audio card's beside the Dante NIC's, never on them (dasio#207).
        let cpus = match s {
            "{device:class=MEDIA}" => "card_cpus",
            _ => "system_cpus",
        };
        assert_eq!(mask.computed.as_deref(), Some(cpus));
        for e in [policy, mask] {
            assert!(!e.must && !e.absent_ok && e.nic_service.is_none(), "{e:?}");
            assert!(e.why.contains("dasio#26"), "{e:?}");
        }
    }
    // FOH's 32 CPUs: system CPUs 0-1, on each device found.
    resolve(&mut b, 32).unwrap();
    let pc = Pc {
        pci: vec![dev(
            r"PCI\VEN_1002&DEV_164E\G",
            Some("amdkmdag"),
            Some("Display"),
        )],
        ..Pc::default()
    };
    let (out, _) = expand(&b.registry, &pc);
    let gpu: Vec<&RegEntry> = out
        .iter()
        .filter(|e| e.key == pin_key(r"PCI\VEN_1002&DEV_164E\G"))
        .collect();
    assert_eq!(gpu.len(), 2, "{gpu:?}");
    assert_eq!(gpu[0].dword, Some(4));
    assert_eq!(gpu[1].binary.as_deref(), Some("0300000000000000"));
}

#[test]
fn a_device_two_selectors_match_gets_each_value_once_from_the_first() {
    let entries = profile(&format!(
        "{}{}{}",
        entry(HDA, "DevicePolicy", 4),
        entry(
            r"{device:class=system}\Interrupt Management\Affinity Policy",
            "DevicePolicy",
            5
        ),
        entry(
            r"{device:class=System}\Interrupt Management\Affinity Policy",
            "Other",
            6
        ),
    ))
    .registry;
    let (out, _) = expand(&entries, &pc());
    let got: Vec<(String, String, Option<u32>)> = out
        .iter()
        .map(|e| (e.key.clone(), e.name.clone(), e.dword))
        .collect();
    let a = pin_key(r"PCI\VEN_1002&DEV_1640\A");
    let b = pin_key(r"PCI\VEN_1022&DEV_15E3\B");
    assert_eq!(
        got,
        vec![
            (a.clone(), "DevicePolicy".into(), Some(4)),
            (b.clone(), "DevicePolicy".into(), Some(4)),
            (a, "Other".into(), Some(6)),
            (b, "Other".into(), Some(6)),
        ]
    );
}

/// FOH 7.12.2026: the site held a device's pin with a literal `Enum\...`
/// key while the baseline holds the same value through a selector; both
/// came out of the expansion, so `apply` wrote one value and `check`
/// wanted the other, forever. The site's literal entry wins, as merge
/// promises for the same key and name.
#[test]
fn a_literal_site_entry_wins_over_the_baseline_selector_on_the_same_device() {
    let b = pin_key(r"PCI\VEN_1022&DEV_15E3\B");
    let base = profile(&entry(HDA, "DevicePolicy", 4));
    let site = profile(&entry(&b, "DevicePolicy", 5));
    let merged = merge(&base, &site);
    let (out, _) = expand(&merged.registry, &pc());
    let on_b: Vec<Option<u32>> = out
        .iter()
        .filter(|e| e.key.eq_ignore_ascii_case(&b) && e.name == "DevicePolicy")
        .map(|e| e.dword)
        .collect();
    assert_eq!(on_b, vec![Some(5)], "{out:?}");
    // The other controller still gets the baseline's value.
    let a = pin_key(r"PCI\VEN_1002&DEV_1640\A");
    assert!(
        out.iter()
            .any(|e| e.key == a && e.name == "DevicePolicy" && e.dword == Some(4)),
        "{out:?}"
    );
}

/// The literal wins wherever it sits (before the selector too), only for
/// its own value name, and keeps a must-have selector's `must`.
#[test]
fn a_literal_wins_in_any_order_for_its_name_only_and_keeps_must() {
    let b = pin_key(r"PCI\VEN_1022&DEV_15E3\B");
    let mut entries = profile(&format!(
        "{}{}{}",
        entry(&b, "DevicePolicy", 5),
        entry(HDA, "DevicePolicy", 4),
        entry(HDA, "Other", 7),
    ))
    .registry;
    entries[1].must = true;
    let (out, _) = expand(&entries, &pc());
    let on_b: Vec<(&str, Option<u32>, bool)> = out
        .iter()
        .filter(|e| e.key.eq_ignore_ascii_case(&b))
        .map(|e| (e.name.as_str(), e.dword, e.must))
        .collect();
    assert_eq!(
        on_b,
        vec![("DevicePolicy", Some(5), true), ("Other", Some(7), false)],
        "{out:?}"
    );
    // A literal that beats no must-have selector stays as written.
    let plain = profile(&format!(
        "{}{}",
        entry(&b, "DevicePolicy", 5),
        entry(HDA, "DevicePolicy", 4)
    ))
    .registry;
    let (out, _) = expand(&plain, &pc());
    assert!(
        out.iter()
            .filter(|e| e.key.eq_ignore_ascii_case(&b))
            .all(|e| !e.must),
        "{out:?}"
    );
}
