//! The oldest graphics driver on a PC with two graphics cards (dasio#296).

use super::super::gpu_driver::GpuDriverEntry;
use super::*;

const AMD: &str = r"PCI\VEN_1002&DEV_1900&SUBSYS_1&REV_C6\4&1&0&0041";
const NVIDIA: &str = r"PCI\VEN_10DE&DEV_28E0&SUBSYS_1&REV_A1\4&2&0&0008";
const CLASS: &str = r"{4d36e968-e325-11ce-bfc1-08002be10318}";

fn card(instance: &str, class: &str) -> PciDevice {
    PciDevice {
        instance: instance.into(),
        service: Some("x".into()),
        class: Some(class.into()),
    }
}

fn profile() -> Profile {
    parse(
        "name = \"pc\"\n[[gpu_driver]]\nvendor = \"1002\"\nmin_version = \"32.0.32031.5009\"\nwhy = \"it writes past its buffer\"\n",
    )
    .unwrap()
}

/// A PC with `cards`, the AMD one on `amd`.
fn pc(cards: Vec<PciDevice>, amd: &str) -> Pc {
    let mut pc = Pc {
        pci: cards,
        ..Pc::default()
    };
    let mut set = |key: String, name: &str, v: &str| {
        pc.reg
            .insert((key, name.into()), Value::String(v.to_string()));
    };
    let class_key = r"HKLM\SYSTEM\CurrentControlSet\Control\Class\";
    let enum_key = r"HKLM\SYSTEM\CurrentControlSet\Enum\";
    // 0000 is an old card's key Windows kept: nothing present points at it.
    set(
        format!(r"{class_key}{CLASS}\0000"),
        "DriverVersion",
        "1.0.0.0",
    );
    set(
        format!("{enum_key}{AMD}"),
        "Driver",
        &format!(r"{CLASS}\0001"),
    );
    set(format!(r"{class_key}{CLASS}\0001"), "DriverVersion", amd);
    set(
        format!("{enum_key}{NVIDIA}"),
        "Driver",
        &format!(r"{CLASS}\0002"),
    );
    set(
        format!(r"{class_key}{CLASS}\0002"),
        "DriverVersion",
        "2.0.0.0",
    );
    pc
}

fn both() -> Vec<PciDevice> {
    vec![card(AMD, "Display"), card(NVIDIA, "Display")]
}

#[test]
fn an_older_driver_beside_a_second_card_is_one_warning_with_its_why() {
    let found = check(&profile(), &pc(both(), "32.0.21028.21"));
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(!found[0].must);
    assert_eq!(
        found[0].to_string(),
        format!(
            "the graphics driver of {AMD}: 32.0.21028.21 (the profile wants 32.0.32031.5009 or newer on a PC with 2 graphics cards) — it writes past its buffer"
        )
    );
}

#[test]
fn the_named_version_and_every_newer_one_are_fine() {
    // Numbers, not text: 100 is newer than 32, 5010 than 5009.
    for v in [
        "32.0.32031.5009",
        "32.0.32031.5010",
        "32.0.32032.0",
        "32.1.0.0",
        "100.0.0.0",
    ] {
        let found = check(&profile(), &pc(both(), v));
        assert!(found.is_empty(), "{v}: {found:?}");
    }
    for v in ["32.0.32031.5008", "32.0.32030.9999", "31.9.99999.9999"] {
        assert_eq!(check(&profile(), &pc(both(), v)).len(), 1, "{v}");
    }
}

#[test]
fn one_graphics_card_is_not_checked() {
    // Its HDMI sound device and another maker's network card do not count.
    let alone = vec![
        card(AMD, "Display"),
        card(r"PCI\VEN_1002&DEV_1640\4&1&0&0141", "MEDIA"),
        card(r"PCI\VEN_10EC&DEV_8168\4&3&0&0009", "Net"),
        PciDevice {
            class: None,
            ..card(NVIDIA, "")
        },
    ];
    assert!(check(&profile(), &pc(alone, "32.0.21028.21")).is_empty());
}

#[test]
fn only_the_makers_own_cards_are_held() {
    // NVIDIA's 2.0.0.0 is no problem of AMD's entry; two AMD cards are two.
    let second = r"pci\ven_1002&DEV_73FF\6&1&0&0008";
    let mut two = pc(
        vec![card(AMD, "display"), card(second, "Display")],
        "32.0.21028.21",
    );
    assert_eq!(
        check(&profile(), &pc(both(), "32.0.40000.1")).len(),
        0,
        "only NVIDIA's is old"
    );
    two.reg.insert(
        (
            format!(r"HKLM\SYSTEM\CurrentControlSet\Enum\{second}"),
            "Driver".into(),
        ),
        Value::String(format!(r"{CLASS}\0001")),
    );
    let found = check(&profile(), &two);
    assert_eq!(found.len(), 2, "{found:?}");
    assert!(found[1].what.contains(second), "{found:?}");
}

#[test]
fn what_was_not_read_is_named() {
    let p = profile();
    // No driver at all, a version that is no version, no list.
    let mut none = pc(both(), "32.0.21028.21");
    none.reg
        .retain(|(k, n), _| !(k.ends_with(AMD) && n == "Driver"));
    let found = check(&p, &none);
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(
        found[0].found.starts_with("unreadable (no Driver in "),
        "{found:?}"
    );
    let found = check(&p, &pc(both(), "32.0.32031"));
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].found, "32.0.32031");
    let found = check(
        &p,
        &Pc {
            pci_err: Some("CONFIGRET 1".into()),
            ..Pc::default()
        },
    );
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].what, "the PC's graphics cards");
    assert_eq!(found[0].found, "unreadable (CONFIGRET 1)");
}

#[test]
fn a_value_not_read_is_named_and_never_must_have() {
    let p = profile();
    let mut locked = pc(both(), "32.0.21028.21");
    locked
        .unreadable
        .push(format!(r"HKLM\SYSTEM\CurrentControlSet\Enum\{AMD}"));
    let mut no_version = pc(both(), "32.0.21028.21");
    no_version.reg.retain(|(k, _), _| !k.ends_with(r"\0001"));
    let no_list = Pc {
        pci_err: Some("CONFIGRET 1".into()),
        ..Pc::default()
    };
    for (pc, says) in [
        (locked, "unreadable (access denied)"),
        (no_version, "unreadable (no DriverVersion in "),
        (no_list, "unreadable (CONFIGRET 1)"),
    ] {
        let found = check(&p, &pc);
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(found[0].found.starts_with(says), "{found:?}");
        assert!(!found[0].must, "{found:?}");
    }
}

#[test]
fn an_unreadable_device_list_is_named_once() {
    // With a {device:...} entry its own problem already says so.
    let p = parse(
        "name = \"pc\"\n[[registry]]\nkey = '{device:class=Display}\\X'\nname = \"Y\"\ndword = 1\nwhy = \"z\"\n[[gpu_driver]]\nvendor = \"1002\"\nmin_version = \"1.0.0.0\"\nwhy = \"x\"\n",
    )
    .unwrap();
    let found = check(
        &p,
        &Pc {
            pci_err: Some("CONFIGRET 1".into()),
            ..Pc::default()
        },
    );
    assert_eq!(found.len(), 1, "{found:?}");
}

#[test]
fn a_card_its_makers_driver_does_not_run_is_not_judged() {
    let p = profile();
    let basic = vec![
        PciDevice {
            service: Some("basicdisplay".into()),
            ..card(AMD, "Display")
        },
        card(NVIDIA, "Display"),
    ];
    assert!(check(&p, &pc(basic, "10.0.26100.1")).is_empty());
    let state = |problem| DevState {
        present: true,
        problem,
        config_disabled: false,
    };
    for (problem, want) in [(Some(22), 0), (Some(14), 1), (Some(43), 1), (None, 1)] {
        let mut pc = pc(both(), "32.0.21028.21");
        pc.dev
            .devices
            .insert(AMD.to_ascii_uppercase(), state(problem));
        assert_eq!(check(&p, &pc).len(), want, "{problem:?}");
    }
    // A state not read: judged.
    let mut unread = pc(both(), "32.0.21028.21");
    unread.dev.device_err = Some("CONFIGRET 13".into());
    assert_eq!(check(&p, &unread).len(), 1);
    // NVIDIA's card off: two cards are there all the same.
    let mut off = pc(both(), "32.0.21028.21");
    off.dev
        .devices
        .insert(NVIDIA.to_ascii_uppercase(), state(Some(22)));
    assert_eq!(check(&p, &off).len(), 1);
}

#[test]
fn the_bridges_in_process_check_keeps_the_entry() {
    let p = profile();
    assert_eq!(in_process(&p).gpu_driver, p.gpu_driver);
}

#[test]
fn a_profile_without_the_entry_reads_no_devices() {
    let pc = pc(both(), "32.0.21028.21");
    assert!(check(&parse("name = \"pc\"\n").unwrap(), &pc).is_empty());
    assert_eq!(pc.pci_reads.get(), 0);
}

#[test]
fn a_wrong_entry_is_refused_and_a_right_one_counted() {
    assert_eq!(profile().entries(), 1);
    let with = |vendor: &str, min: &str, why: &str| {
        parse(&format!(
            "name = \"pc\"\n[[gpu_driver]]\nvendor = \"{vendor}\"\nmin_version = \"{min}\"\nwhy = \"{why}\"\n"
        ))
    };
    assert!(with("10de", "1.2.3.4", "x").is_ok());
    for (vendor, min, why, says) in [
        ("AMD", "1.2.3.4", "x", "vendor"),
        ("AMDx", "1.2.3.4", "x", "vendor"),
        ("10020", "1.2.3.4", "x", "vendor"),
        ("1002", "1.2.3", "x", "min_version"),
        ("1002", "1.2.3.4.5", "x", "min_version"),
        ("1002", "1.2.x.4", "x", "min_version"),
        ("1002", "1.2.3.4", " ", "why"),
    ] {
        let err = with(vendor, min, why).unwrap_err();
        assert!(
            err.contains(&format!("gpu_driver {vendor:?}: {says}")),
            "{err}"
        );
    }
}

#[test]
fn the_baseline_holds_amds_and_a_site_entry_replaces_it() {
    let base = baseline().unwrap();
    let amd: Vec<&GpuDriverEntry> = base
        .gpu_driver
        .iter()
        .filter(|e| e.vendor == "1002")
        .collect();
    assert_eq!(amd.len(), 1);
    assert_eq!(amd[0].min_version, "32.0.32031.5009");
    assert_eq!(baseline_only(&base).gpu_driver, base.gpu_driver);
    let site = parse(
        "name = \"pc\"\n[[gpu_driver]]\nvendor = \"1002\"\nmin_version = \"33.0.0.1\"\nwhy = \"newer here\"\n[[gpu_driver]]\nvendor = \"10DE\"\nmin_version = \"1.0.0.0\"\nwhy = \"y\"\n",
    )
    .unwrap();
    assert_eq!(merge(&base, &site).gpu_driver, site.gpu_driver);
    // Another maker's entry leaves AMD's alone, and the ID's case is one.
    let entry = |vendor: &str| GpuDriverEntry {
        vendor: vendor.into(),
        min_version: "1.0.0.0".into(),
        why: "x".into(),
    };
    let with = |entries: Vec<GpuDriverEntry>| Profile {
        gpu_driver: entries,
        ..parse("name = \"pc\"\n").unwrap()
    };
    let merged = merge(&base, &with(vec![entry("10DE")]));
    assert_eq!(merged.gpu_driver, vec![amd[0].clone(), entry("10DE")]);
    let merged = merge(&with(vec![entry("10de")]), &with(vec![entry("10DE")]));
    assert_eq!(merged.gpu_driver, vec![entry("10DE")]);
}
