//! The Dante NIC's driver is must-have (dasio#298, owner 18.12.2026: a
//! RTL8168 on Realtek's NetAdapterCx driver `rt68cx21x64` ran on a new PC
//! as one silent WARN): a NIC a `[[nic_driver]]` entry takes on any other
//! driver than the entry's `service` stops the device, unless the PC's
//! site profile names that driver with its reason
//! (`[[nic_driver_deviation]]`). Another version of the pinned driver
//! stays a WARN (newer Realtek releases are wanted, owner 18.11.2026).

use super::super::nic_driver::{
    Deviation, Verdict, check, command, judge, site_services, validate_deviations,
};
use super::super::*;
use super::Pc;
use super::nic_driver_kind::{DSG_ID, FOH_ID, args, entry, pc};

const FAMILY: &str = "Realtek PCIe (rt640x64)";
const CX: &str = "rt68cx21x64";
const WANT: &str = "rt640x64 10.79.50.1003 from Realtek (rt640x64.inf)";
const MUST_WHY: &str = "measured best; a NIC of this family on another driver is must-have (dasio#298): put the pinned one with install.ps1 -NicDriver <folder> (FOH's driver store)";

fn deviation(family: &str, service: &str) -> Deviation {
    Deviation {
        family: family.into(),
        service: service.into(),
        why: "Realtek's NetAdapterCx driver measured here first".into(),
    }
}

/// A RTL8168 on Realtek's NetAdapterCx driver (songs-snv 18.12.2026).
fn cx_pc() -> Pc {
    let mut p = pc(&[DSG_ID], Some("1168.21.903.2024"), Some("Realtek"));
    p.nic_service = Some(CX.into());
    p
}

fn ids(a: &[&str]) -> Vec<String> {
    a.iter().map(|s| s.to_string()).collect()
}

#[test]
fn judge_tells_the_pinned_driver_a_stated_deviation_and_any_other_apart() {
    let e = [entry()];
    let d = [deviation(FAMILY, CX)];
    let nic = ids(&[DSG_ID]);
    assert_eq!(
        judge(&e, &d, &nic, Some("rt640x64")),
        Verdict::Pinned(&e[0])
    );
    // Case is no difference, for the service and for the family.
    assert_eq!(
        judge(&e, &d, &nic, Some("RT640X64")),
        Verdict::Pinned(&e[0])
    );
    assert_eq!(
        judge(&e, &d, &nic, Some(CX)),
        Verdict::Deviates(&e[0], &d[0])
    );
    let upper = [deviation("REALTEK PCIE (RT640X64)", "RT68CX21X64")];
    assert_eq!(
        judge(&e, &upper, &nic, Some(CX)),
        Verdict::Deviates(&e[0], &upper[0])
    );
    // A deviation names one driver of one family: no other.
    assert_eq!(judge(&e, &d, &nic, Some("rtcx21")), Verdict::Other(&e[0]));
    assert_eq!(judge(&e, &[], &nic, Some(CX)), Verdict::Other(&e[0]));
    let other_family = [deviation("Intel", CX)];
    assert_eq!(
        judge(&e, &other_family, &nic, Some(CX)),
        Verdict::Other(&e[0])
    );
    // A driver not read is not known to be the pinned one.
    assert_eq!(judge(&e, &d, &nic, None), Verdict::Other(&e[0]));
    // No family of these entries takes the NIC (a USB one): any driver.
    assert_eq!(
        judge(
            &e,
            &d,
            &ids(&[r"USB\VID_0BDA&PID_8156"]),
            Some("rtu56cx22x64")
        ),
        Verdict::NoFamily
    );
    assert_eq!(judge(&e, &d, &[], Some(CX)), Verdict::NoFamily);
    // An entry that pins no driver service judges only its version.
    let mut open = entry();
    open.service = None;
    let open = [open];
    assert_eq!(judge(&open, &[], &nic, Some(CX)), Verdict::Pinned(&open[0]));
    assert_eq!(judge(&open, &[], &nic, None), Verdict::Pinned(&open[0]));
}

#[test]
fn another_driver_is_must_have_naming_both_ways_out() {
    let got = check(&[entry()], &[], &cx_pc());
    let why = format!(
        "{MUST_WHY}, or say in this PC's site profile why it runs {CX}: [[nic_driver_deviation]] family = \"{FAMILY}\", service = \"{CX}\", why = \"...\""
    );
    assert_eq!(
        got,
        vec![Problem {
            what: format!("the Dante NIC's driver ({FAMILY})"),
            found: format!("{CX} (1168.21.903.2024 from Realtek)"),
            want: WANT.into(),
            why: why.clone(),
            must: true,
        }]
    );
    assert_eq!(
        got[0].to_string(),
        format!(
            "must-have: the Dante NIC's driver ({FAMILY}): {CX} (1168.21.903.2024 from Realtek) (the profile wants {WANT}) — {why}"
        )
    );
}

#[test]
fn a_driver_not_read_is_must_have_without_a_deviation_hint() {
    let mut r = cx_pc();
    r.nic_service = None;
    // A deviation cannot name a driver nobody read.
    let got = check(&[entry()], &[deviation(FAMILY, CX)], &r);
    assert_eq!(
        got[0],
        Problem {
            what: format!("the Dante NIC's driver ({FAMILY})"),
            found: "a driver whose service could not be read (1168.21.903.2024 from Realtek)"
                .into(),
            want: WANT.into(),
            why: MUST_WHY.into(),
            must: true,
        }
    );
}

#[test]
fn a_stated_deviation_is_a_warn_that_says_why() {
    let d = [deviation(FAMILY, CX)];
    assert_eq!(
        check(&[entry()], &d, &cx_pc()),
        vec![Problem {
            what: format!("the Dante NIC's driver ({FAMILY})"),
            found: format!("{CX} (1168.21.903.2024 from Realtek)"),
            want: WANT.into(),
            why: "on purpose, this PC's site profile says: Realtek's NetAdapterCx driver measured here first"
                .into(),
            must: false,
        }]
    );
}

#[test]
fn a_deviation_that_does_nothing_says_remove_it() {
    let want = "a deviation only for the driver a NIC of its family runs instead of the pinned one: remove it";
    let unused = |d: &Deviation, found: &str| Problem {
        what: format!(
            "the site profile's nic_driver_deviation ({} on {})",
            d.family, d.service
        ),
        found: found.into(),
        want: want.into(),
        why: d.why.clone(),
        must: false,
    };
    let d = deviation(FAMILY, CX);
    // The NIC runs the pinned driver again (the deviation left behind).
    let fine = pc(&[DSG_ID], Some("10.79.50.1003"), Some("Realtek"));
    assert_eq!(
        check(&[entry()], std::slice::from_ref(&d), &fine),
        vec![unused(
            &d,
            &format!("the Dante NIC ({FAMILY}) runs rt640x64")
        )]
    );
    // A third driver: must-have, and the deviation does not cover it.
    let mut inbox = cx_pc();
    inbox.nic_service = Some("rtcx21".into());
    let got = check(&[entry()], std::slice::from_ref(&d), &inbox);
    assert_eq!(got.len(), 2, "{got:#?}");
    assert!(got[0].must);
    assert_eq!(
        got[1],
        unused(&d, &format!("the Dante NIC ({FAMILY}) runs rtcx21"))
    );
    // A NIC of no family of these entries (a USB one).
    let mut usb = pc(
        &[r"USB\VID_0BDA&PID_8156"],
        Some("1156.21"),
        Some("Realtek"),
    );
    usb.nic_service = Some("rtu56cx22x64".into());
    assert_eq!(
        check(&[entry()], std::slice::from_ref(&d), &usb),
        vec![unused(
            &d,
            "the Dante NIC (no pinned family) runs rtu56cx22x64"
        )]
    );
    // Another family's deviation beside the one in use.
    let intel = deviation("Intel", "e1d");
    let got = check(&[entry()], &[d.clone(), intel.clone()], &cx_pc());
    assert_eq!(got.len(), 2, "{got:#?}");
    assert!(!got[0].must);
    assert_eq!(
        got[1],
        unused(&intel, &format!("the Dante NIC ({FAMILY}) runs {CX}"))
    );
    // A driver not read.
    let mut unread = pc(&[DSG_ID], Some("10.79.50.1003"), Some("Realtek"));
    unread.nic_service = None;
    let got = check(&[entry()], std::slice::from_ref(&d), &unread);
    assert_eq!(
        got.last(),
        Some(&unused(
            &d,
            &format!("the Dante NIC ({FAMILY}) runs a driver whose service could not be read")
        ))
    );
    // No NIC found: its own problem says so, nothing is judged here.
    assert_eq!(
        check(&[entry()], std::slice::from_ref(&d), &pc(&[], None, None)),
        Vec::new()
    );
}

#[test]
fn newer_versions_of_the_pinned_driver_stay_a_warn() {
    // Realtek's later releases: owner wants newer Realtek versions.
    for v in ["10.79.60.1003", "10.80.20.407"] {
        let got = check(&[entry()], &[], &pc(&[FOH_ID], Some(v), Some("Realtek")));
        assert_eq!(got.len(), 1);
        assert!(!got[0].must, "{v}");
    }
}

#[test]
fn the_service_s_must_have_reaches_the_device_start() {
    // The whole check of a baseline-only PC whose RTL8168 runs the Cx
    // driver (test signing on, the baseline's other must-have item): the
    // service's start refuses on the driver alone (must_have_failure).
    let mut p = baseline_only(&baseline().unwrap());
    p.registry.clear();
    let signed = || {
        let mut r = cx_pc();
        r.bcd = vec![("testsigning".into(), "Yes".into())];
        r
    };
    let texts: Vec<String> = super::super::check(&p, &signed())
        .iter()
        .map(ToString::to_string)
        .collect();
    let why = must_have_failure(&texts).expect("must-have");
    assert!(
        why.starts_with(&format!(
            "the PC misses 1 must-have item(s) of dasio's baseline (dasio#128): the Dante NIC's driver ({FAMILY}): {CX} "
        )),
        "{why}"
    );
    // The same PC with the site profile's stated deviation starts: no
    // must-have item, the driver a WARN naming the reason.
    p.nic_driver_deviation = vec![deviation(FAMILY, CX)];
    let texts: Vec<String> = super::super::check(&p, &signed())
        .iter()
        .map(ToString::to_string)
        .collect();
    assert_eq!(must_have_failure(&texts), None, "{texts:#?}");
    assert!(
        texts.iter().any(
            |t| t.starts_with(&format!("the Dante NIC's driver ({FAMILY}): {CX} "))
                && t.ends_with(
                    "on purpose, this PC's site profile says: Realtek's NetAdapterCx driver measured here first"
                )
        ),
        "{texts:#?}"
    );
}

#[test]
fn a_deviation_needs_its_family_driver_and_reason_once_per_family() {
    assert_eq!(validate_deviations(&[deviation(FAMILY, CX)]), Ok(()));
    let refused = |d: Deviation, why: &str| {
        assert_eq!(validate_deviations(&[d]), Err(why.to_string()));
    };
    refused(
        deviation(" ", CX),
        "nic_driver_deviation \" \": family must not be empty",
    );
    refused(
        deviation(FAMILY, ""),
        &format!("nic_driver_deviation \"{FAMILY}\": service must not be empty"),
    );
    let mut d = deviation(FAMILY, CX);
    d.why = " ".into();
    refused(
        d,
        &format!("nic_driver_deviation \"{FAMILY}\": why must not be empty"),
    );
    // One PC runs one driver per family.
    assert_eq!(
        validate_deviations(&[
            deviation(FAMILY, CX),
            deviation("Intel", "e1d"),
            deviation("REALTEK PCIE (RT640X64)", "rtcx21"),
        ]),
        Err("nic_driver_deviation \"REALTEK PCIE (RT640X64)\" is named twice".into())
    );
}

#[test]
fn an_entry_s_service_when_given_is_not_empty() {
    let mut e = entry();
    e.service = Some(" ".into());
    assert_eq!(
        super::super::nic_driver::validate(&e),
        Err(format!(
            "nic_driver \"{FAMILY}\": service must not be empty"
        ))
    );
    e.service = None;
    assert_eq!(super::super::nic_driver::validate(&e), Ok(()));
}

#[test]
fn a_site_profile_states_a_deviation_and_a_broken_one_does_not_load() {
    let site = parse(&format!(
        "name = \"x\"\n[[nic_driver_deviation]]\nfamily = \"{FAMILY}\"\nservice = \"{CX}\"\nwhy = \"measured here\"\n"
    ))
    .unwrap();
    assert_eq!(
        site.nic_driver_deviation,
        vec![Deviation {
            family: FAMILY.into(),
            service: CX.into(),
            why: "measured here".into(),
        }]
    );
    assert_eq!(
        parse(&format!(
            "name = \"x\"\n[[nic_driver_deviation]]\nfamily = \"{FAMILY}\"\nservice = \"{CX}\"\nwhy = \"\"\n"
        )),
        Err(format!(
            "nic_driver_deviation \"{FAMILY}\": why must not be empty"
        ))
    );
    // Its reason is required, its fields are these three.
    assert!(
        parse(&format!(
            "name = \"x\"\n[[nic_driver_deviation]]\nfamily = \"{FAMILY}\"\nservice = \"{CX}\"\n"
        ))
        .is_err()
    );
    assert!(
        parse(&format!(
            "name = \"x\"\n[[nic_driver_deviation]]\nfamily = \"{FAMILY}\"\nservice = \"{CX}\"\nwhy = \"w\"\nuntil = \"x\"\n"
        ))
        .is_err()
    );
    // Merged: the site's alone (site data, never the baseline's), counted,
    // kept for the in-process check.
    let base = baseline().unwrap();
    assert!(base.nic_driver_deviation.is_empty());
    let mut with_base_one = base.clone();
    with_base_one.nic_driver_deviation = vec![deviation("Intel", "e1d")];
    let merged = merge(&with_base_one, &site);
    assert_eq!(merged.nic_driver_deviation, site.nic_driver_deviation);
    assert_eq!(
        merged.entries(),
        merge(&base, &parse("name = \"x\"\n").unwrap()).entries() + 1
    );
    assert_eq!(
        in_process(&merged).nic_driver_deviation,
        merged.nic_driver_deviation
    );
    assert!(
        baseline_only(&with_base_one)
            .nic_driver_deviation
            .is_empty()
    );
}

#[test]
fn a_site_entry_of_the_family_keeps_the_baseline_s_driver_unless_it_names_one() {
    let mut base = baseline_only(&baseline().unwrap());
    base.nic_driver = vec![entry()];
    let mut site = parse("name = \"dsg\"\n").unwrap();
    // A site entry of the family (a newer release measured on one PC),
    // written before entries named their driver.
    let mut dsg = entry();
    dsg.family = "REALTEK PCIE (RT640X64)".into();
    dsg.version = "10.80.20.407".into();
    dsg.service = None;
    let mut own = entry();
    own.family = "Intel".into();
    own.service = None;
    site.nic_driver = vec![dsg.clone(), own.clone()];
    let merged = merge(&base, &site);
    assert_eq!(merged.nic_driver[0].service.as_deref(), Some("rt640x64"));
    assert_eq!(merged.nic_driver[0].version, "10.80.20.407");
    // A family the baseline does not pin stays without one.
    assert_eq!(merged.nic_driver[1], own);
    // A site entry naming another driver never re-pins the family: the
    // baseline's driver stays (review of dasio#298), and such a site file
    // does not load (site_services, below).
    dsg.service = Some("rt68cx21x64".into());
    site.nic_driver = vec![dsg];
    assert_eq!(
        merge(&base, &site).nic_driver[0].service.as_deref(),
        Some("rt640x64")
    );
}

#[test]
fn a_site_entry_may_not_re_pin_a_baseline_family_to_another_driver() {
    let base = [entry()];
    let mut site = entry();
    site.family = "REALTEK PCIE (RT640X64)".into();
    site.service = Some(CX.into());
    assert_eq!(
        site_services(&base, std::slice::from_ref(&site)),
        Err(format!(
            "nic_driver \"REALTEK PCIE (RT640X64)\": service {CX} is not the baseline's rt640x64; a PC that runs another driver says why in [[nic_driver_deviation]] (family, service, why)"
        ))
    );
    // The same driver (case ignored), none, or a family of its own: fine.
    site.service = Some("RT640X64".into());
    assert_eq!(site_services(&base, std::slice::from_ref(&site)), Ok(()));
    site.service = None;
    assert_eq!(site_services(&base, std::slice::from_ref(&site)), Ok(()));
    site.family = "Intel".into();
    site.service = Some("e1d".into());
    assert_eq!(site_services(&base, std::slice::from_ref(&site)), Ok(()));
    // A baseline entry that pins no driver takes any.
    let mut open = entry();
    open.service = None;
    site.family = FAMILY.into();
    site.service = Some(CX.into());
    assert_eq!(site_services(&[open], std::slice::from_ref(&site)), Ok(()));
}

#[test]
fn load_merged_refuses_a_site_file_re_pinning_the_driver() {
    let dir = std::env::temp_dir().join(format!("dasio-nicdrv-repin-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let base = baseline().unwrap();
    let e = &base.nic_driver[0];
    let files: String = e
        .files
        .iter()
        .map(|f| {
            format!(
                "[[nic_driver.files]]\nname = \"{}\"\nsha256 = \"{}\"\n",
                f.name, f.sha256
            )
        })
        .collect();
    let entry_text = |service: &str| {
        format!(
            "name = \"x\"\n[[nic_driver]]\nfamily = \"{FAMILY}\"\nhardware_ids = ['PCI\\VEN_10EC&DEV_8168']\nversion = \"1\"\nprovider = \"p\"\ninf = \"{}\"\nsigner = \"s\"\nsource = \"there\"\nwhy = \"w\"\n{service}{files}",
            e.inf
        )
    };
    let site = dir.join("pc-profile.toml");
    std::fs::write(&site, entry_text(&format!("service = \"{CX}\"\n"))).unwrap();
    let refused = load_merged(&site);
    std::fs::write(&site, entry_text("")).unwrap();
    let kept = load_merged(&site);
    std::fs::remove_dir_all(&dir).unwrap();
    let why = refused.unwrap_err();
    assert!(why.starts_with(&site.display().to_string()), "{why}");
    assert!(
        why.ends_with(&format!(
            "nic_driver \"{FAMILY}\": service {CX} is not the baseline's rt640x64; a PC that runs another driver says why in [[nic_driver_deviation]] (family, service, why)"
        )),
        "{why}"
    );
    let kept = kept.unwrap();
    let of_family: Vec<_> = kept
        .nic_driver
        .iter()
        .filter(|e| e.family == FAMILY)
        .collect();
    assert_eq!(of_family.len(), 1);
    assert_eq!(of_family[0].service.as_deref(), Some("rt640x64"));
    assert_eq!(of_family[0].version, "1");
}

/// `nic-driver --hardware-id <id>... --service <driver>`: install.ps1's
/// step without `-NicDriver`.
fn running(service: &str) -> Vec<String> {
    args(&["--hardware-id", DSG_ID, "--service", service])
}

#[test]
fn nic_driver_command_judges_the_running_driver() {
    let e = [entry()];
    let d = [deviation(FAMILY, CX)];
    assert_eq!(
        command(&e, &[], &running("rt640x64")),
        (
            vec![format!("the Dante NIC runs rt640x64, {FAMILY}'s driver")],
            0
        )
    );
    assert_eq!(
        command(&e, &d, &running(CX)),
        (
            vec![format!(
                "the Dante NIC runs {CX}, not {FAMILY}'s pinned rt640x64: on purpose, this PC's site profile says: Realtek's NetAdapterCx driver measured here first"
            )],
            0
        )
    );
    assert_eq!(
        command(&e, &[], &running(CX)),
        (
            vec![format!(
                "REFUSED the Dante NIC runs {CX}, not {FAMILY}'s pinned rt640x64 (rt640x64.inf 10.79.50.1003), a must-have item (dasio#298): put the pinned one with install.ps1 -NicDriver <folder> (FOH's driver store), or say in this PC's site profile why it runs {CX}: [[nic_driver_deviation]] family = \"{FAMILY}\", service = \"{CX}\", why = \"...\""
            )],
            2
        )
    );
    // install.ps1 passes "none" for a service it could not read.
    assert_eq!(
        command(&e, &d, &running("none")),
        (
            vec![format!(
                "REFUSED the Dante NIC runs a driver whose service could not be read, not {FAMILY}'s pinned rt640x64 (rt640x64.inf 10.79.50.1003), a must-have item (dasio#298): put the pinned one with install.ps1 -NicDriver <folder> (FOH's driver store)"
            )],
            2
        )
    );
    let usb = args(&[
        "--hardware-id",
        r"USB\VID_0BDA&PID_8156&REV_3100",
        "--service",
        "rtu56cx22x64",
    ]);
    assert_eq!(
        command(&e, &d, &usb),
        (
            vec![r"the Dante NIC (USB\VID_0BDA&PID_8156&REV_3100) is of no family the baseline pins a driver for".to_string()],
            0
        )
    );
}

#[test]
fn nic_driver_command_takes_the_running_driver_or_a_package_not_both() {
    let e = [entry()];
    let bad = |a: &[&str], why: &str| {
        assert_eq!(command(&e, &[], &args(a)), (vec![why.to_string()], 64));
    };
    let both = "give --service alone, or the package's --file, --signature and --signer";
    bad(
        &[
            "--hardware-id",
            FOH_ID,
            "--service",
            "rt640x64",
            "--file",
            "a=b",
        ],
        both,
    );
    bad(
        &[
            "--hardware-id",
            FOH_ID,
            "--service",
            "rt640x64",
            "--signature",
            "Valid",
        ],
        both,
    );
    bad(
        &[
            "--hardware-id",
            FOH_ID,
            "--service",
            "rt640x64",
            "--signer",
            "CN=x",
        ],
        both,
    );
    bad(
        &["--service", "rt640x64"],
        "give --hardware-id with --service",
    );
    bad(&["--service"], "--service: needs a value");
}
