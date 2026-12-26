//! The CPU layout computed from the CPU count (dasio#128).

use super::super::*;

#[test]
fn the_layout_is_what_foh_mbc_and_dsg_proved() {
    // FOH: 32 CPUs, band and master; the NIC's own core is 2-3 (dasio#333).
    let foh = Layout::of(32, 2);
    assert_eq!(foh.system_mask(), 0x3);
    assert_eq!(foh.nic_own_mask(), 0xC);
    assert_eq!(foh.nic_irq_mask(), 0x4);
    assert_eq!(foh.rxd_cpu(), 3);
    assert_eq!(foh.card_irq_mask(), 0x80);
    assert_eq!(foh.dasio_mask(1), Ok(0xF0));
    assert_eq!(foh.dasio_mask(2), Ok(0xF00));
    assert_eq!(foh.daw_mask(), Ok(0xFFFF_F000));
    // mbc: 12 CPUs, one timer-waiting instance.
    let mbc = Layout::of(12, 1);
    assert_eq!(mbc.system_mask(), 0x3);
    assert_eq!(mbc.nic_own_mask(), 0);
    assert_eq!(mbc.nic_irq_mask(), 0x3);
    assert_eq!(mbc.card_irq_mask(), 0x3);
    assert_eq!(mbc.rxd_cpu(), 1);
    assert_eq!(mbc.dasio_mask(1), Ok(0xC));
    assert_eq!(mbc.daw_mask(), Ok(0xFF0));
    // dsg: 4 CPUs, the bridge.
    let dsg = Layout::of(4, 1);
    assert_eq!(dsg.system_mask(), 0x1);
    assert_eq!(dsg.nic_irq_mask(), 0x1);
    assert_eq!(dsg.card_irq_mask(), 0x1);
    assert_eq!(dsg.rxd_cpu(), 0);
    assert_eq!(dsg.dasio_mask(1), Ok(0x6));
    assert_eq!(dsg.daw_mask(), Ok(0x8));
}

#[test]
fn the_system_takes_one_cpu_per_eight_and_an_instance_four_from_sixteen() {
    assert_eq!(Layout::of(8, 1).system, 1);
    assert_eq!(Layout::of(9, 1).system, 2);
    assert_eq!(Layout::of(16, 1).system, 2);
    // Whole cores: dasio's first CPU is never the NIC core's other thread.
    assert_eq!(Layout::of(17, 1).system, 4);
    assert_eq!(Layout::of(24, 1).dasio_mask(1), Ok(0xF0));
    assert_eq!(Layout::of(33, 1).system, 6);
    assert_eq!(Layout::of(15, 1).per_instance, 2);
    assert_eq!(Layout::of(16, 1).per_instance, 4);
    // No CPU count read: one CPU, never zero system CPUs.
    assert_eq!(Layout::of(0, 1).system, 1);
    assert_eq!(Layout::of(0, 1).cpus, 1);
    // One processor group at most: the masks are 64 bits.
    let big = Layout::of(128, 1);
    assert_eq!(big.cpus, 64);
    assert_eq!(big.system_mask(), 0xF3);
    assert_eq!(big.nic_own_mask(), 0xC);
    assert_eq!(big.rxd_cpu(), 3);
    assert_eq!(big.daw_mask(), Ok(u64::MAX << 12));
}

#[test]
fn an_instance_or_a_daw_that_does_not_fit_is_named() {
    let small = Layout::of(4, 2);
    assert_eq!(small.dasio_mask(1), Ok(0x6));
    assert_eq!(
        small.dasio_mask(2),
        Err("dasio:2 needs CPUs 3-4, the PC has 4".into())
    );
    assert_eq!(
        small.daw_mask(),
        Err("no CPU is left for the DAW: 1 system and 2 x 2 dasio CPUs of 4".into())
    );
    let one = Layout::of(32, 1);
    assert_eq!(
        one.dasio_mask(2),
        Err("dasio:2: the profile has instances = 1 (1 to 1)".into())
    );
    assert!(one.dasio_mask(0).is_err());
    // Exactly full: the last instance fits, the DAW has none.
    let full = Layout::of(5, 2);
    assert_eq!(full.dasio_mask(2), Ok(0x18));
    assert!(full.daw_mask().is_err());
}

#[test]
fn the_layout_reads_as_one_line() {
    assert_eq!(
        Layout::of(32, 2).describe(),
        "system 0-1, the Dante NIC 2-3 (interrupts 2, rxd 3), dasio:1 4-7, dasio:2 8-11, DAW 12-31"
    );
    assert_eq!(
        Layout::of(4, 1).describe(),
        "system 0 (NIC interrupts, rxd 0), dasio:1 1-2, DAW 3"
    );
    assert_eq!(
        Layout::of(4, 2).describe(),
        "system 0 (NIC interrupts, rxd 0), dasio:1 1-2, dasio:2 needs CPUs 3-4, the PC has 4, no CPU left for the DAW"
    );
    // The instances take the last CPU: none is left for the DAW.
    assert_eq!(
        Layout::of(5, 2).describe(),
        "system 0 (NIC interrupts, rxd 0), dasio:1 1-2, dasio:2 3-4, no CPU left for the DAW"
    );
}

#[test]
fn placeholders_stand_for_the_layout_s_masks() {
    let l = Layout::of(32, 2);
    assert_eq!(l.placeholder("{system}"), Some(Ok(0x3)));
    assert_eq!(l.placeholder(" {daw} "), Some(Ok(0xFFFF_F000)));
    assert_eq!(l.placeholder("{dasio:2}"), Some(Ok(0xF00)));
    assert!(matches!(l.placeholder("{dasio:3}"), Some(Err(_))));
    assert_eq!(l.placeholder("{dasio:x}"), None);
    assert_eq!(l.placeholder("{other}"), None);
    assert_eq!(l.placeholder("0xF0"), None);
    assert_eq!(l.placeholder("{system"), None);
    assert!(layout::affinity_ok("0xF0"));
    assert!(layout::affinity_ok("{dasio:2}"));
    assert!(!layout::affinity_ok("{cpu}"));
    assert!(!layout::affinity_ok("cpus 4-7"));
}

const COMPUTED: &str = r#"
name = "pc"
nic_guid = "{G}"
instances = 2

[[registry]]
key = 'HKLM\SYSTEM\CurrentControlSet\Services\dasiopacer\Parameters'
name = "RxdCpu"
computed = "rxd_cpu"

[[registry]]
key = '{nic_device}\Interrupt Management\Affinity Policy'
name = "AssignmentSetOverride"
computed = "system_cpus"

[[process]]
exe = "dasio-band.exe"
affinity = "{dasio:1}"

[[process]]
exe = "Live.exe"
affinity = "{daw}"

[[process]]
exe = "dsync.exe"
affinity = "0xF"
"#;

#[test]
fn resolve_puts_the_layout_s_values_in() {
    let mut p = parse_with(COMPUTED, false).unwrap();
    assert_eq!(p.instances, Some(2));
    resolve(&mut p, 32).unwrap();
    let rxd = &p.registry[0];
    assert_eq!((rxd.dword, rxd.computed.as_deref()), (Some(3), None));
    assert_eq!(want_reg(rxd), Some(Value::Dword(3)));
    let irq = &p.registry[1];
    assert_eq!(irq.binary.as_deref(), Some("0300000000000000"));
    assert_eq!(
        want_reg(irq),
        Some(Value::Binary(vec![0x03, 0, 0, 0, 0, 0, 0, 0]))
    );
    let aff: Vec<_> = p.process.iter().map(|e| e.affinity.clone()).collect();
    assert_eq!(
        aff,
        [
            Some("0xF0".into()),
            Some("0xFFFFF000".into()),
            Some("0xF".into())
        ]
    );
}

#[test]
fn resolve_names_what_the_layout_cannot_fill() {
    let mut p = parse_with(COMPUTED, false).unwrap();
    assert_eq!(
        resolve(&mut p, 4),
        Err(
            "process Live.exe: no CPU is left for the DAW: 1 system and 2 x 2 dasio CPUs of 4"
                .into()
        )
    );
    // An unknown name parse refuses, resolve refuses too.
    let mut q: Profile = toml::from_str(
        "name = \"x\"\n[[registry]]\nkey = 'HKLM\\A'\nname = \"B\"\ncomputed = \"cpu\"\n",
    )
    .unwrap();
    assert!(
        resolve(&mut q, 8)
            .unwrap_err()
            .contains("computed cpu is not one of")
    );
}

#[test]
fn parse_checks_computed_values_and_placeholders() {
    let err = |t: &str| parse_with(&format!("name = \"x\"\n{t}"), false).unwrap_err();
    assert!(
        err("[[registry]]\nkey = 'HKLM\\A'\nname = \"B\"\ncomputed = \"cpu\"\n")
            .contains("computed cpu is not one of")
    );
    assert!(
        err("[[registry]]\nkey = 'HKLM\\A'\nname = \"B\"\ncomputed = \"rxd_cpu\"\ndword = 3\n")
            .contains("not both")
    );
    assert!(err("instances = 0\n").contains("instances must be 1 or more"));
    assert!(
        err("[[process]]\nexe = \"a.exe\"\naffinity = \"{cpus}\"\n")
            .contains("{system}, {dasio:N} or {daw}")
    );
    assert!(
        parse_with(
            "name = \"x\"\ninstances = 1\n[[process]]\nexe = \"a.exe\"\naffinity = \"{daw}\"\n",
            false
        )
        .is_ok()
    );
}

#[test]
fn the_shipped_baseline_computes_foh_s_nic_interrupts_and_rxd_cpu() {
    let mut b = baseline().unwrap();
    resolve(&mut b, 32).unwrap();
    let get = |name: &str| {
        b.registry
            .iter()
            .find(|e| e.name == name)
            .and_then(want_reg)
            .unwrap()
    };
    assert_eq!(get("RxdCpu"), Value::Dword(3));
    assert_eq!(
        get("AssignmentSetOverride"),
        Value::Binary(vec![0x04, 0, 0, 0, 0, 0, 0, 0])
    );
    assert_eq!(get("DevicePolicy"), Value::Dword(4));
    // Only on the PCIe Realtek: a USB NIC's interrupts are its xHCI's
    // (other devices' pins are `{device:...}` entries, dasio#26).
    assert!(
        b.registry
            .iter()
            .filter(|e| e.key.starts_with("{nic_device}") && e.key.contains("Affinity Policy"))
            .all(|e| e.nic_service.as_deref() == Some("rt640x64"))
    );
}

#[test]
fn load_resolves_the_layout_for_the_pc_s_cpu_count() {
    let dir = std::env::temp_dir().join(format!("dasio-layout-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("pc.toml");
    std::fs::write(&file, COMPUTED).unwrap();
    let p = load(&file, 12).unwrap();
    assert!(p.registry.iter().all(|e| e.computed.is_none()));
    let rxd = p.registry.iter().find(|e| e.name == "RxdCpu").unwrap();
    assert_eq!(rxd.dword, Some(1), "mbc's 12 CPUs: system 0-1");
    // Two instances on 4 CPUs leave the DAW none: refused, named.
    assert!(
        load(&file, 4)
            .unwrap_err()
            .contains("no CPU is left for the DAW")
    );
    std::fs::remove_dir_all(&dir).unwrap();
}

/// A PC profile written before the layout (FOH's and dsg's until 0.1.107):
/// its own RxdCpu, NIC interrupt mask and hex affinities, no `instances`.
const OLDER: &str = r#"
name = "older"
nic_guid = "{G}"

[[registry]]
key = 'HKLM\SYSTEM\CurrentControlSet\Services\dasiopacer\Parameters'
name = "RxdCpu"
dword = 2

[[registry]]
key = '{nic_device}\Interrupt Management\Affinity Policy'
name = "AssignmentSetOverride"
binary = "0300000000000000"

[[process]]
exe = "Live.exe"
affinity = "0xFFFFF000"
"#;

#[test]
fn an_older_profile_s_own_values_win_over_the_computed_ones() {
    let dir = std::env::temp_dir().join(format!("dasio-older-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("pc.toml");
    std::fs::write(&file, OLDER).unwrap();
    let p = load(&file, 32).unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    assert_eq!(p.instances, None);
    let one = |name: &str| {
        // The site's and the Dante NIC's entries; other devices' pins
        // are `{device:...}` entries of the same names (dasio#26).
        let all: Vec<_> = p
            .registry
            .iter()
            .filter(|e| e.name == name && !e.key.starts_with("{device:"))
            .collect();
        assert_eq!(
            all.len(),
            1,
            "{name}: the site's entry replaces the baseline's"
        );
        all[0]
    };
    // The site's values, not the layout's (rxd 3, mask 0x4 on 32 CPUs).
    assert_eq!(want_reg(one("RxdCpu")), Some(Value::Dword(2)));
    assert_eq!(
        want_reg(one("AssignmentSetOverride")),
        Some(Value::Binary(vec![3, 0, 0, 0, 0, 0, 0, 0]))
    );
    // The baseline's other computed-free entries still come in.
    assert_eq!(want_reg(one("DevicePolicy")), Some(Value::Dword(4)));
    let live = p.process.iter().find(|e| e.exe == "Live.exe").unwrap();
    assert_eq!(live.affinity.as_deref(), Some("0xFFFFF000"));
    assert!(p.registry.iter().all(|e| e.computed.is_none()));
}

#[test]
fn the_reserved_cpus_are_every_instance_s_cpus_and_the_nic_s_own() {
    assert_eq!(Layout::of(32, 2).reserved_mask(), 0xFFC, "FOH");
    assert_eq!(Layout::of(12, 1).reserved_mask(), 0xC, "mbc");
    assert_eq!(Layout::of(4, 1).reserved_mask(), 0x6, "dsg");
    // An instance that does not fit adds nothing: the profile still loads
    // (its placeholder names the problem); none fits, nothing reserved.
    assert_eq!(Layout::of(4, 2).reserved_mask(), 0x6);
    assert_eq!(Layout::of(2, 1).reserved_mask(), 0);
    // The instance does not fit, the NIC's core stays reserved.
    assert_eq!(Layout::of(32, 8).reserved_mask(), 0xFFFF_FFFC);
    // Every CPU of a full processor group is laid out.
    assert_eq!(Layout::of(64, 14).reserved_mask(), !0xF3);
}

#[test]
fn the_shipped_baseline_reserves_dasio_s_cpus_after_a_reboot() {
    let get = |cpus: usize, instances: usize| {
        let mut b = baseline().unwrap();
        b.instances = Some(instances);
        resolve(&mut b, cpus).unwrap();
        let all: Vec<_> = b
            .registry
            .iter()
            .filter(|e| e.name == "ReservedCpuSets")
            .collect();
        assert_eq!(all.len(), 1);
        let e = all[0];
        assert_eq!(
            e.key,
            r"HKLM\SYSTEM\CurrentControlSet\Control\Session Manager\kernel"
        );
        // Checked and applied, never a reason to refuse the start.
        assert!(!e.must && !e.check_only && !e.absent_ok);
        assert!(e.computed.is_none());
        want_reg(e).unwrap()
    };
    assert_eq!(
        get(32, 2),
        Value::Binary(vec![0xfc, 0x0f, 0, 0, 0, 0, 0, 0])
    );
    assert_eq!(get(12, 1), Value::Binary(vec![0x0c, 0, 0, 0, 0, 0, 0, 0]));
    assert_eq!(get(4, 1), Value::Binary(vec![0x06, 0, 0, 0, 0, 0, 0, 0]));
    // A too small PC loads (nothing reserved), never refuses the profile.
    assert_eq!(get(2, 1), Value::Binary(vec![0; 8]));
    // apply says it takes a reboot.
    let a = Action::Reg {
        key: r"HKLM\SYSTEM\CurrentControlSet\Control\Session Manager\kernel".into(),
        name: "ReservedCpuSets".into(),
        value: get(4, 1),
    };
    assert_eq!(takes_effect(&a), "a reboot");
}

#[test]
fn a_site_s_own_reserved_cpus_win_over_the_baseline_s() {
    let dir = std::env::temp_dir().join(format!("dasio-reserved-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("pc.toml");
    std::fs::write(
        &file,
        "name = \"foh\"\ninstances = 2\n[[registry]]\nkey = 'HKLM\\SYSTEM\\CurrentControlSet\\Control\\Session Manager\\kernel'\nname = \"ReservedCpuSets\"\nbinary = \"f0ffffff00000000\"\n",
    )
    .unwrap();
    let p = load(&file, 32).unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    let all: Vec<_> = p
        .registry
        .iter()
        .filter(|e| e.name == "ReservedCpuSets")
        .collect();
    assert_eq!(all.len(), 1, "the site's entry replaces the baseline's");
    assert_eq!(
        want_reg(all[0]),
        Some(Value::Binary(vec![0xf0, 0xff, 0xff, 0xff, 0, 0, 0, 0]))
    );
}

#[test]
fn site_instances_reads_the_site_file_or_one() {
    let dir = std::env::temp_dir().join(format!("dasio-instances-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("pc.toml");
    assert_eq!(site_instances(&file), Ok(1), "no profile: one instance");
    std::fs::write(&file, "name = \"foh\"\ninstances = 2\n").unwrap();
    assert_eq!(site_instances(&file), Ok(2));
    std::fs::write(&file, "name = \"mbc\"\n").unwrap();
    assert_eq!(site_instances(&file), Ok(1));
    std::fs::write(&file, "name = \"x\"\ninstances = 0\n").unwrap();
    assert!(
        site_instances(&file)
            .unwrap_err()
            .contains("instances must be 1")
    );
    // A profile path that cannot be read (a directory): an error, not 1.
    assert!(site_instances(&dir).is_err());
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn the_nic_gets_the_second_system_core_where_there_is_one() {
    // The edge: 16 CPUs = 2 system CPUs (one core, shared), 17 = 4.
    let own = |cpus| {
        let l = Layout::of(cpus, 1);
        (l.nic_own_mask(), l.rss_cpu(), l.rxd_cpu(), l.nic_irq_mask())
    };
    assert_eq!(own(16), (0, 0, 1, 0x3));
    assert_eq!(own(17), (0xC, 2, 3, 0x4));
    // Never more than that core; no CPU count read: CPU 0 alone.
    assert_eq!(own(64), (0xC, 2, 3, 0x4));
    assert_eq!(own(0), (0, 0, 0, 0x1));
    // No instance to take a CPU of: the card stays with the system's.
    assert_eq!(Layout::of(32, 0).card_irq_mask(), 0x3);
}

#[test]
fn the_nic_s_work_never_reaches_a_program_s_dasio_s_or_the_daw_s_cpus() {
    // Windows uses only a core's first thread for RSS and moves a range
    // holding none up to the next one: the songs PC (12 CPUs) with CPU 1
    // ran its receive DPCs on CPU 2, dasio's pump (dasio#296, 19.12.2026).
    for cpus in 1..=64 {
        for instances in 1..=3 {
            let l = Layout::of(cpus, instances);
            let at = format!("{cpus}/{instances}");
            assert_eq!(l.rss_cpu() % 2, 0, "{at}");
            let work = 1 << l.rss_cpu() | 1 << l.rxd_cpu() | l.nic_irq_mask();
            let shared = l.nic_own_mask() == 0;
            // A PCI audio card never interrupts where the NIC or the filter
            // works, once the NIC has a core: one of dasio:1's CPUs then
            // (dasio#207, 26.12.2026).
            let card = l.card_irq_mask();
            assert_eq!(card & work == 0, !shared, "{at}");
            if shared {
                assert_eq!(card, l.system_mask(), "{at}");
            } else {
                assert_eq!(card.count_ones(), 1, "{at}");
                assert_eq!(card & !l.dasio_mask(1).unwrap(), 0, "{at}");
            }
            assert_eq!(shared, l.system <= 2, "{at}");
            assert_eq!(work & l.system_mask() != 0, shared, "{at}");
            assert_eq!(work & !(l.system_mask() | l.nic_own_mask()), 0, "{at}");
            // The programs keep a CPU, and no CPU is given twice.
            assert_ne!(l.system_mask(), 0, "{at}");
            assert_eq!(l.system_mask() & l.nic_own_mask(), 0, "{at}");
            let dasio = l.reserved_mask() & !l.nic_own_mask();
            assert_eq!(work & dasio, 0, "{at}");
            assert_eq!(l.system_mask() & dasio, 0, "{at}");
            if let Ok(daw) = l.daw_mask() {
                assert_eq!((l.reserved_mask() | l.system_mask()) & daw, 0, "{at}");
            }
        }
    }
}

#[test]
fn resolve_puts_the_rss_cpu_in_as_a_string() {
    let text = "name = \"x\"\n[[registry]]\nkey = '{nic_class}'\nname = \"*RssBaseProcNumber\"\ncomputed = \"rss_cpu\"\n";
    let value = |cpus: usize| {
        let mut p = parse_with(text, false).unwrap();
        resolve(&mut p, cpus).unwrap();
        let e = &p.registry[0];
        assert!(e.computed.is_none() && e.dword.is_none() && e.binary.is_none());
        want_reg(e).unwrap()
    };
    assert_eq!(value(32), Value::String("2".into()));
    assert_eq!(value(12), Value::String("0".into()));
}

#[test]
fn the_shipped_baseline_puts_the_dante_nic_s_rss_on_one_cpu() {
    let get = |cpus: usize, instances: usize| {
        let mut b = baseline().unwrap();
        b.instances = Some(instances);
        resolve(&mut b, cpus).unwrap();
        [
            "*RssBaseProcNumber",
            "*RssMaxProcNumber",
            "*MaxRssProcessors",
        ]
        .map(|name| {
            let all: Vec<_> = b.registry.iter().filter(|e| e.name == name).collect();
            assert_eq!(all.len(), 1, "{name}");
            let e = all[0];
            assert_eq!(e.key, "{nic_class}");
            // Only the PCIe Realtek: mbc's USB NIC has no RSS.
            assert_eq!(e.nic_service.as_deref(), Some("rt640x64"));
            // Checked and applied like the NIC's other properties, never
            // a reason to refuse the start.
            assert!(!e.must && !e.check_only && !e.absent_ok);
            want_reg(e).unwrap()
        })
    };
    let s = |v: &str| Value::String(v.into());
    assert_eq!(get(32, 2), [s("2"), s("2"), s("1")], "FOH");
    assert_eq!(get(12, 1), [s("0"), s("0"), s("1")], "mbc, the songs PC");
    assert_eq!(get(4, 1), [s("0"), s("0"), s("1")], "dsg");
    // apply says it restarts the NIC, as for every NIC property.
    let a = Action::Reg {
        key: "{nic_class}".into(),
        name: "*RssMaxProcNumber".into(),
        value: s("3"),
    };
    assert_eq!(takes_effect(&a), "a restart of the Dante NIC");
}

#[test]
fn a_site_s_own_rss_values_win_over_the_computed_ones() {
    let dir = std::env::temp_dir().join(format!("dasio-rss-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("pc.toml");
    std::fs::write(
        &file,
        "name = \"foh\"\nnic_guid = \"{G}\"\n[[registry]]\nkey = '{nic_class}'\nname = \"*RssBaseProcNumber\"\nstring = \"0\"\n",
    )
    .unwrap();
    let p = load(&file, 32).unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    let one = |name: &str| {
        // The site's and the Dante NIC's entries; other devices' pins
        // are `{device:...}` entries of the same names (dasio#26).
        let all: Vec<_> = p
            .registry
            .iter()
            .filter(|e| e.name == name && !e.key.starts_with("{device:"))
            .collect();
        assert_eq!(all.len(), 1, "{name}");
        want_reg(all[0]).unwrap()
    };
    assert_eq!(one("*RssBaseProcNumber"), Value::String("0".into()));
    assert_eq!(one("*RssMaxProcNumber"), Value::String("2".into()));
    assert_eq!(one("*MaxRssProcessors"), Value::String("1".into()));
}

#[test]
fn the_shipped_baseline_gives_the_dante_nic_a_core_of_its_own() {
    // dasio#333 (FOH, 23.12.2026): a program that hands Windows 1.6 MB in
    // one send holds its CPU for 1.4 ms at DISPATCH_LEVEL. On the CPU of
    // the NIC's DPC that made our packets late in both directions.
    let of = |cpus: usize, instances: usize| {
        let mut b = baseline().unwrap();
        b.instances = Some(instances);
        resolve(&mut b, cpus).unwrap();
        b
    };
    let reg = |b: &Profile, key: &str, name: &str| {
        let e = b
            .registry
            .iter()
            .find(|e| e.key.starts_with(key) && e.name == name)
            .unwrap_or_else(|| panic!("{key} {name}"));
        want_reg(e).unwrap()
    };
    let mask = |m: u64| Value::Binary(m.to_le_bytes().to_vec());
    let text = |v: &str| Value::String(v.into());
    let dsync = |b: &Profile| {
        let e = b.process.iter().find(|e| e.exe == "dsync.exe").unwrap();
        e.affinity.clone().unwrap()
    };
    // FOH: 0-1 Windows and the programs, 2-3 the NIC, 4-7 dasio.
    let foh = of(32, 1);
    let pin = "AssignmentSetOverride";
    assert_eq!(reg(&foh, "{nic_device}", pin), mask(0x4));
    assert_eq!(reg(&foh, "{nic_class}", "*RssBaseProcNumber"), text("2"));
    assert_eq!(reg(&foh, "{nic_class}", "*RssMaxProcNumber"), text("2"));
    assert_eq!(reg(&foh, "{nic_class}", "*MaxRssProcessors"), text("1"));
    assert_eq!(reg(&foh, "HKLM", "RxdCpu"), Value::Dword(3));
    assert_eq!(reg(&foh, "HKLM", "ReservedCpuSets"), mask(0xFC));
    assert_eq!(dsync(&foh), "0x3");
    // A PCI audio card on dasio's last CPU: a NIC interrupt inside the
    // Yamaha card's DPC made it play two blocks in the wrong order, and the
    // filter holds CPU 3 for up to 0.5 ms (dasio#207, 26.12.2026).
    assert_eq!(reg(&foh, "{device:class=MEDIA}", pin), mask(0x80));
    for other in [
        "{device:class=Display}",
        "{device:service=HDAudBus}",
        "{device:service=stornvme}",
    ] {
        assert_eq!(reg(&foh, other, pin), mask(0x3), "{other}");
    }
    // mbc has one system core: the NIC shares it, nothing changes.
    let mbc = of(12, 1);
    assert_eq!(reg(&mbc, "{nic_device}", pin), mask(0x3));
    assert_eq!(reg(&mbc, "{device:class=MEDIA}", pin), mask(0x3));
    assert_eq!(reg(&mbc, "HKLM", "RxdCpu"), Value::Dword(1));
    assert_eq!(reg(&mbc, "HKLM", "ReservedCpuSets"), mask(0xC));
    assert_eq!(dsync(&mbc), "0x3");
}
