//! The Dante NIC's values from dstack's one NIC standard (dasio#278): dstack
//! owns the values, dasio sets and checks them and keeps its own must-have.

use dstack::lso::standard::Standard;

use super::super::nic_standard::{
    Row, differences, must, rows, rows_from, service_of, skipped, standard_rows,
};
use super::super::*;
use super::Pc;

/// A small standard: two Windows chips (one with two drivers), a Linux
/// entry and a VLAN adapter without values; every value kind the rows
/// take or leave.
const FAKE: &str = r#"{
  "version": 42,
  "eee": {
    "name": "EEE off",
    "windows": {"keywords": ["*EEE", "GreenX"], "off": ["0"],
                "display_name": "eee", "display_off": "off", "display_on": "on"},
    "linux": {"off": ["disabled"]},
    "evidence": "owner rule"
  },
  "every_nic": {
    "name": "power off",
    "windows": {"keywords": ["*FlowControl", "GigaLite", "*SelectiveSuspend"], "off": ["0"],
                "display_name": "flow", "display_off": "off", "display_on": "on"},
    "linux": {"keys": ["pause:rx"], "off": ["off"]},
    "evidence": "songplayer"
  },
  "adapters": [
    {"id": "pcie-windows", "chip": "PCIE", "os": "windows", "match": {"hardware_id": ["PCI\\VEN_1"]},
     "driver": {"allowed": [{"file": "rt640x64.sys"}], "status": "settled", "evidence": "e"},
     "values": [
       {"key": "*ReceiveBuffers", "name": "Receive Buffers", "expected": "4096", "evidence": "dasio#1"},
       {"key": "*FlowControl", "name": "Flow Control", "expected": "0", "evidence": "f"},
       {"key": "GigaLite", "name": "Gigabit Lite", "expected": "0", "evidence": "g"},
       {"key": "*WakeOnMagicPacket", "name": "WoL", "expected": "0", "evidence": "w"},
       {"key": "PnPCapabilities", "name": "PnP", "expected": "8", "compare": "bits", "evidence": "p"},
       {"key": "link:speed", "name": "Speed", "expected": "1 Gbps", "evidence": "l"},
       {"key": "*PriorityVlanTag", "name": "VLAN", "expected": null, "status": "report", "evidence": "r"},
       {"key": "Listed", "name": "L", "expected": ["1", "2"], "evidence": "x"},
       {"key": "Reported", "name": "R", "expected": "5", "status": "report", "evidence": "x"},
       {"key": "Open", "name": "O", "expected": "7", "status": "open", "compare": "equals", "evidence": "o"}
     ]},
    {"id": "usb-windows", "chip": "USB", "os": "windows", "match": {"hardware_id": ["USB\\VID_1"]},
     "driver": {"allowed": [{"file": "rtucx22x64.sys", "min_version": "1"}, {"file": "rtu56cx22x64.sys"}],
                "status": "settled", "evidence": "e"},
     "values": [
       {"key": "PendingTransmits", "name": "Transmit URBs", "expected": "8", "evidence": "dstack 425"},
       {"key": "*InterruptModeration", "name": "IM", "expected": "0", "absent": "pass", "evidence": "i"},
       {"key": "*EEE", "name": "EEE", "expected": "0", "evidence": "e"},
       {"key": "*SelectiveSuspend", "name": "SS", "expected": "0", "evidence": "s"}
     ]},
    {"id": "usb-linux", "chip": "USB", "os": "linux", "match": {},
     "driver": {"status": "open", "evidence": "e"},
     "values": [{"key": "ring:rx", "name": "RX ring", "expected": "4096", "evidence": "x"}]},
    {"id": "vlan-windows", "chip": "VLAN", "os": "windows", "match": {"hardware_id": ["RTK"]},
     "driver": {"allowed": [{"file": "RtVlan640.sys"}], "status": "settled", "evidence": "e"},
     "values": []},
    {"id": "bare-windows", "chip": "BARE", "os": "windows", "match": {},
     "driver": {"status": "settled", "evidence": "e"}}
  ]
}"#;

fn fake() -> Standard {
    Standard::parse(FAKE).unwrap()
}

fn own(text: &str) -> Vec<RegEntry> {
    parse_with(&format!("name = \"b\"\n{text}"), false)
        .unwrap()
        .registry
}

fn row<'a>(rows: &'a [RegEntry], service: Option<&str>, name: &str) -> Option<&'a RegEntry> {
    rows.iter()
        .find(|e| e.name == name && e.nic_service.as_deref() == service)
}

#[test]
fn a_driver_file_names_its_service() {
    assert_eq!(service_of("rt640x64.sys"), "rt640x64");
    assert_eq!(service_of("a.b.sys"), "a.b");
    assert_eq!(service_of("noext"), "noext");
}

#[test]
fn every_value_with_one_decided_string_is_a_row_per_allowed_driver() {
    let got = standard_rows(&fake(), FAKE).unwrap();
    let names: Vec<(Option<&str>, &str, &str, bool)> = got
        .iter()
        .map(|r| {
            (
                r.service.as_deref(),
                r.name.as_str(),
                r.value.as_str(),
                r.absent_pass,
            )
        })
        .collect();
    assert_eq!(
        names,
        vec![
            (Some("rt640x64"), "*ReceiveBuffers", "4096", false),
            (Some("rt640x64"), "*FlowControl", "0", false),
            (Some("rt640x64"), "GigaLite", "0", false),
            (Some("rt640x64"), "*WakeOnMagicPacket", "0", false),
            (Some("rt640x64"), "Open", "7", false),
            (Some("rtucx22x64"), "PendingTransmits", "8", false),
            (Some("rtu56cx22x64"), "PendingTransmits", "8", false),
            (Some("rtucx22x64"), "*InterruptModeration", "0", true),
            (Some("rtu56cx22x64"), "*InterruptModeration", "0", true),
            (Some("rtucx22x64"), "*EEE", "0", false),
            (Some("rtu56cx22x64"), "*EEE", "0", false),
            (Some("rtucx22x64"), "*SelectiveSuspend", "0", false),
            (Some("rtu56cx22x64"), "*SelectiveSuspend", "0", false),
            (None, "*EEE", "0", true),
            (None, "GreenX", "0", true),
            (None, "*FlowControl", "0", true),
            (None, "GigaLite", "0", true),
            (None, "*SelectiveSuspend", "0", true),
        ]
    );
    assert_eq!(
        got[0],
        Row {
            service: Some("rt640x64".into()),
            name: "*ReceiveBuffers".into(),
            value: "4096".into(),
            absent_pass: false,
            why: "dstack's NIC standard v42 (pcie-windows, Receive Buffers): dasio#1".into(),
        }
    );
    assert_eq!(
        got[13].why,
        "dstack's NIC standard v42 (EEE off): owner rule"
    );
    assert_eq!(
        got[15].why,
        "dstack's NIC standard v42 (power off): songplayer"
    );
}

#[test]
fn a_standard_it_cannot_scope_or_set_is_an_error() {
    let unscoped = FAKE.replace(
        r#""driver": {"status": "settled", "evidence": "e"}}"#,
        r#""driver": {"status": "settled", "evidence": "e"}, "values": [{"key": "K", "expected": "1"}]}"#,
    );
    assert_eq!(
        standard_rows(&fake(), &unscoped),
        Err(
            "dstack's NIC standard: bare-windows has values but no allowed driver to scope them to"
                .into()
        )
    );
    let mut no_off = fake();
    no_off.every_nic.windows.off.clear();
    assert_eq!(
        standard_rows(&no_off, FAKE),
        Err(
            "dstack's NIC standard: the rule \"power off\" has 0 off values, dasio sets one".into()
        )
    );
    // Two off values: dasio would read the second, which passes the
    // standard, as a mismatch.
    let mut two = fake();
    two.eee.windows.off.push("off".into());
    assert_eq!(
        standard_rows(&two, FAKE),
        Err("dstack's NIC standard: the rule \"EEE off\" has 2 off values, dasio sets one".into())
    );
    // One driver held at two values by two entries.
    let clash = FAKE.replace(
        r#"{"file": "RtVlan640.sys"}], "status": "settled", "evidence": "e"},
     "values": []}"#,
        r#"{"file": "RT640X64.sys"}], "status": "settled", "evidence": "e"},
     "values": [{"key": "*wakeonmagicpacket", "expected": "1"}]}"#,
    );
    assert_ne!(clash, FAKE);
    assert_eq!(
        standard_rows(&fake(), &clash),
        Err("dstack's NIC standard: RT640X64 *wakeonmagicpacket is held as 0 and as 1".into())
    );
    assert!(
        standard_rows(&fake(), "{")
            .unwrap_err()
            .starts_with("dstack's NIC standard: ")
    );
}

#[test]
fn dasio_keeps_its_own_must_haves() {
    let s = fake();
    // Its present-must Realtek PCIe timing values, absent a problem.
    assert_eq!(must(&s, Some("rt640x64"), "*ReceiveBuffers"), (true, true));
    assert_eq!(must(&s, Some("RT640X64"), "gigalite"), (true, true));
    assert_eq!(
        must(&s, Some("rtucx22x64"), "*ReceiveBuffers"),
        (false, false)
    );
    assert_eq!(must(&s, None, "GigaLite"), (false, false));
    // Flow control and every EEE keyword of the standard on every NIC.
    assert_eq!(must(&s, None, "*flowcontrol"), (true, false));
    assert_eq!(must(&s, Some("rtucx22x64"), "*FlowControl"), (true, false));
    assert_eq!(must(&s, None, "greenx"), (true, false));
    assert_eq!(must(&s, Some("rt640x64"), "*EEE"), (true, false));
    assert_eq!(must(&s, None, "PendingTransmits"), (false, false));
    // Flow control stays must-have, never stopping on an absent keyword,
    // even were the standard's every-NIC rule to drop it.
    let mut fewer = fake();
    fewer
        .every_nic
        .windows
        .keywords
        .retain(|k| k != "*FlowControl");
    let r = rows_from(&fewer, FAKE, &[]).unwrap();
    let fc = row(&r, Some("rt640x64"), "*FlowControl").unwrap();
    assert!(fc.must && fc.absent_ok, "{fc:?}");
    assert!(row(&r, None, "*FlowControl").is_none());
}

#[test]
fn the_rows_carry_dasio_s_must_and_absent_rules() {
    let r = rows_from(&fake(), FAKE, &[]).unwrap();
    assert!(
        r.iter()
            .all(|e| e.key == "{nic_class}" && e.dword.is_none())
    );
    let get = |s: Option<&str>, n: &str| row(&r, s, n).unwrap().clone();
    // A present-must value: must-have, an absent value a problem.
    let rb = get(Some("rt640x64"), "*ReceiveBuffers");
    assert!(rb.must && !rb.absent_ok && !rb.check_only, "{rb:?}");
    assert_eq!(rb.string.as_deref(), Some("4096"));
    assert!(rb.not_on.is_empty());
    // A must-have that is not present-must never stops on an absent key.
    let fc = get(Some("rt640x64"), "*FlowControl");
    assert!(fc.must && fc.absent_ok, "{fc:?}");
    // A wired rule's keyword on a chip: fine where the driver lacks it.
    let ss = get(Some("rtu56cx22x64"), "*SelectiveSuspend");
    assert!(!ss.must && ss.absent_ok, "{ss:?}");
    // `absent: pass`.
    let im = get(Some("rtucx22x64"), "*InterruptModeration");
    assert!(!im.must && im.absent_ok, "{im:?}");
    // Anything else: a WARN, an absent value a problem.
    let pt = get(Some("rtu56cx22x64"), "PendingTransmits");
    assert!(!pt.must && !pt.absent_ok, "{pt:?}");
    assert_eq!(
        pt.why,
        "dstack's NIC standard v42 (usb-windows, Transmit URBs): dstack 425"
    );
    let open = get(Some("rt640x64"), "Open");
    assert!(!open.must && !open.absent_ok, "{open:?}");
    // The wired rows: every NIC, absent fine, left to a chip holding it.
    let eee = get(None, "*EEE");
    assert!(eee.must && eee.absent_ok, "{eee:?}");
    assert_eq!(eee.not_on, vec!["rtucx22x64", "rtu56cx22x64"]);
    let green = get(None, "GreenX");
    assert!(
        green.must && green.absent_ok && green.not_on.is_empty(),
        "{green:?}"
    );
    let gl = get(None, "GigaLite");
    assert!(!gl.must && gl.absent_ok, "{gl:?}");
    assert_eq!(gl.not_on, vec!["rt640x64"]);
    let fc = get(None, "*FlowControl");
    assert_eq!(fc.not_on, vec!["rt640x64"]);
    assert_eq!(r.len(), 18);
}

#[test]
fn dasio_s_own_row_wins_on_an_overlapping_driver() {
    let mine = own(
        "[[registry]]\nkey = '{nic_class}'\nname = \"*wakeonmagicpacket\"\nstring = \"1\"\nnic_service = \"RT640X64\"\n\
         [[registry]]\nkey = '{nic_class}'\nname = \"PendingTransmits\"\nstring = \"8\"\nnic_service = \"rtucx22x64\"\n\
         [[registry]]\nkey = '{nic_class}'\nname = \"GigaLite\"\nstring = \"0\"\n\
         [[registry]]\nkey = '{nic_class}'\nname = \"*SelectiveSuspend\"\nstring = \"0\"\nnic_service = \"e1d68x64\"\n\
         [[registry]]\nkey = '{nic_class}'\nname = \"*EEE\"\nstring = \"0\"\nnic_service = \"rtucx22x64\"\n\
         [[registry]]\nkey = 'HKLM\\X'\nname = \"*ReceiveBuffers\"\nstring = \"1\"\n\
         [[registry]]\nkey = 'HKLM\\Y'\nname = \"*SelectiveSuspend\"\nstring = \"0\"\nnic_service = \"other\"\n",
    );
    let r = rows_from(&fake(), FAKE, &mine).unwrap();
    // The same driver (any case): not added; another driver: added.
    assert!(row(&r, Some("rt640x64"), "*WakeOnMagicPacket").is_none());
    assert!(row(&r, Some("rtucx22x64"), "PendingTransmits").is_none());
    assert!(row(&r, Some("rtu56cx22x64"), "PendingTransmits").is_some());
    // A driver-free own row covers every driver and the wired row.
    assert!(r.iter().all(|e| e.name != "GigaLite"), "{r:?}");
    // Another key is another value.
    assert!(row(&r, Some("rt640x64"), "*ReceiveBuffers").is_some());
    // A scoped own row leaves the wired row on, minus its driver, once.
    let ss = row(&r, None, "*SelectiveSuspend").unwrap();
    assert_eq!(ss.not_on, vec!["rtucx22x64", "rtu56cx22x64", "e1d68x64"]);
    let eee = row(&r, None, "*EEE").unwrap();
    assert_eq!(eee.not_on, vec!["rtucx22x64", "rtu56cx22x64"]);
    assert!(row(&r, Some("rtucx22x64"), "*EEE").is_none());
}

#[test]
fn a_value_dasio_holds_otherwise_is_named_once() {
    let mine = own(
        "[[registry]]\nkey = '{nic_class}'\nname = \"*WakeOnMagicPacket\"\nstring = \"1\"\nnic_service = \"rt640x64\"\n\
         [[registry]]\nkey = '{nic_class}'\nname = \"*ReceiveBuffers\"\nstring = \"4096\"\nnic_service = \"rt640x64\"\n\
         [[registry]]\nkey = '{nic_class}'\nname = \"Open\"\ncomputed = \"rss_cpus\"\nnic_service = \"rt640x64\"\n\
         [[registry]]\nkey = '{nic_class}'\nname = \"PendingTransmits\"\ndword = 5\n\
         [[registry]]\nkey = '{nic_class}'\nname = \"GreenX\"\nstring = \"0\"\n",
    );
    assert_eq!(
        differences(&fake(), FAKE, &mine).unwrap(),
        vec![
            "rt640x64 *WakeOnMagicPacket: dasio 1, standard 0",
            "rt640x64 Open: dasio computed rss_cpus, standard 7",
            "rtucx22x64 PendingTransmits: dasio 5 (0x5), standard 8",
            "rtu56cx22x64 PendingTransmits: dasio 5 (0x5), standard 8",
        ]
    );
    // An absent value judged otherwise than the chip's entry, beside or
    // without another value.
    let absent = own(
        "[[registry]]\nkey = '{nic_class}'\nname = \"*InterruptModeration\"\nstring = \"0\"\n\
         [[registry]]\nkey = '{nic_class}'\nname = \"*ReceiveBuffers\"\nstring = \"512\"\nabsent_ok = true\n",
    );
    assert_eq!(
        differences(&fake(), FAKE, &absent).unwrap(),
        vec![
            "rt640x64 *ReceiveBuffers: dasio 512, standard 4096",
            "rt640x64 *ReceiveBuffers: dasio absent fine, standard absent a problem",
            "rtucx22x64 *InterruptModeration: dasio absent a problem, standard absent fine",
            "rtu56cx22x64 *InterruptModeration: dasio absent a problem, standard absent fine",
        ]
    );
    // Two entries holding the same value for one driver: one line.
    let twice = FAKE.replace(
        r#"{"file": "RtVlan640.sys"}], "status": "settled", "evidence": "e"},
     "values": []}"#,
        r#"{"file": "rt640x64.sys"}], "status": "settled", "evidence": "e"},
     "values": [{"key": "*WakeOnMagicPacket", "expected": "0"}]}"#,
    );
    assert_ne!(twice, FAKE);
    assert_eq!(
        differences(&fake(), &twice, &mine[..1]).unwrap(),
        vec!["rt640x64 *WakeOnMagicPacket: dasio 1, standard 0"]
    );
    let wired = own("[[registry]]\nkey = '{nic_class}'\nname = \"GigaLite\"\nstring = \"1\"\n");
    assert_eq!(
        differences(&fake(), FAKE, &wired).unwrap(),
        vec![
            "rt640x64 GigaLite: dasio 1, standard 0",
            "every NIC GigaLite: dasio 1, standard 0",
        ]
    );
}

#[test]
fn every_value_dasio_leaves_is_named_with_its_reason() {
    assert_eq!(
        skipped(FAKE).unwrap(),
        vec![
            "pcie-windows PnPCapabilities: compare is not equals",
            "pcie-windows link:speed: a reading of the running adapter",
            "pcie-windows *PriorityVlanTag: expected is not one string",
            "pcie-windows Listed: expected is not one string",
            "pcie-windows Reported: report",
        ]
    );
    assert!(
        skipped("[")
            .unwrap_err()
            .starts_with("dstack's NIC standard: ")
    );
}

#[test]
fn a_wired_row_is_left_to_a_driver_holding_the_keyword() {
    let r = rows_from(&fake(), FAKE, &[]).unwrap();
    let p = Profile {
        registry: vec![row(&r, None, "*SelectiveSuspend").unwrap().clone()],
        ..parse("name = \"pc\"\nnic_guid = \"{G}\"\n").unwrap()
    };
    let on = |service: Option<&str>| {
        let mut pc = Pc {
            nic_service: service.map(Into::into),
            ..Pc::default()
        };
        pc.reg.insert(
            ("{nic_class}".into(), "*SelectiveSuspend".into()),
            Value::String("1".into()),
        );
        (check(&p, &pc).len(), plan(&p, &pc).len())
    };
    assert_eq!(on(Some("RTU56CX22X64")), (0, 0));
    assert_eq!(on(Some("rtucx22x64")), (0, 0));
    assert_eq!(on(Some("e1d68x64")), (1, 1));
    // A driver not read: the row holds, as any driver-free one.
    assert_eq!(on(None), (1, 1));
}

/// The shipped standard: dstack's v10 or newer, and every row of it the
/// baseline holds (dasio#278).
#[test]
fn the_shipped_standard_gives_the_baseline_its_nic_values() {
    let s = dstack::lso::standard::embedded().unwrap();
    assert!(s.version >= 10, "{}", s.version);
    let b = baseline().unwrap();
    let wants = |service: Option<&str>, name: &str, value: &str| {
        let e = row(&b.registry, service, name).unwrap_or_else(|| panic!("{service:?} {name}"));
        assert_eq!(e.string.as_deref(), Some(value), "{e:?}");
        assert!(e.why.starts_with("dstack's NIC standard v"), "{e:?}");
    };
    // mbc's and the 11.19 RTL8156B drivers, alex-nb's RTL8153.
    for d in ["rtucx22x64", "rtu56cx22x64", "rtu53cx22x64"] {
        wants(Some(d), "PendingTransmits", "8");
        wants(Some(d), "TransmitBufferLen", "64");
        wants(Some(d), "*FlowControl", "0");
        wants(Some(d), "EnableExtraPowerSaving", "0");
    }
    // FOH's and dsg's Realtek PCIe.
    for (name, value) in [
        ("*ReceiveBuffers", "4096"),
        ("*TransmitBuffers", "4096"),
        ("*InterruptModeration", "0"),
        ("*JumboPacket", "1514"),
        ("*RSS", "1"),
        ("*SpeedDuplex", "0"),
        ("GigaLite", "0"),
        ("PowerSavingMode", "0"),
        ("*EEE", "0"),
        ("AdvancedEEE", "0"),
        ("EnableGreenEthernet", "0"),
    ] {
        wants(Some("rt640x64"), name, value);
    }
    // Every wired rule's keyword on every other NIC.
    for k in s.wired_windows_keywords() {
        let e = row(&b.registry, None, k).unwrap_or_else(|| panic!("{k}"));
        assert!(e.absent_ok, "{e:?}");
    }
    // dasio's present-must PCIe values stay must-have, absent a problem.
    for name in [
        "*InterruptModeration",
        "*JumboPacket",
        "*ReceiveBuffers",
        "*TransmitBuffers",
        "*RSS",
        "*SpeedDuplex",
        "GigaLite",
        "PowerSavingMode",
    ] {
        let e = row(&b.registry, Some("rt640x64"), name).unwrap_or_else(|| panic!("{name}"));
        assert!(e.must && !e.absent_ok, "{e:?}");
    }
}

/// Where dasio holds a value the standard holds otherwise. Each is dasio's
/// own decision, listed on dasio#278; a new difference fails here, so a
/// standard change never passes silently into or past the baseline.
#[test]
fn the_baseline_differs_from_the_standard_only_where_dasio_decided() {
    let own = parse_with(BASELINE, false).unwrap().registry;
    let s = dstack::lso::standard::embedded().unwrap();
    assert_eq!(
        differences(s, dstack::lso::standard::FILE, &own).unwrap(),
        vec![
            // LSO is held off on every Dante NIC, a NIC without the keyword
            // fine (dasio#24), where these two chips' entries want it there.
            "rt640x64 *LsoV2IPv4: dasio absent fine, standard absent a problem",
            "rt640x64 *LsoV2IPv6: dasio absent fine, standard absent a problem",
            // A PC hanging in a warm restart restarts as a shutdown plus a
            // magic packet (FOH, dasio#26).
            "rt640x64 *WakeOnMagicPacket: dasio 1, standard 0",
            "rt640x64 S5WakeOnLan: dasio 1, standard 0",
            "rtu53cx22x64 *LsoV2IPv4: dasio absent fine, standard absent a problem",
            "rtu53cx22x64 *LsoV2IPv6: dasio absent fine, standard absent a problem",
        ]
    );
    // What the standard holds that dasio does not set, and why.
    assert_eq!(
        skipped(dstack::lso::standard::FILE).unwrap(),
        vec![
            "rtl8156b-windows PnPCapabilities: compare is not equals",
            "rtl8156b-windows link:speed: a reading of the running adapter",
            "rtl8156b-windows link:duplex: a reading of the running adapter",
            "rtl8156b-windows *RscIPv4: expected is not one string",
            "rtl8156b-windows *WakeOnMagicPacket: expected is not one string",
            "rtl8125-rtl8168-windows PnPCapabilities: compare is not equals",
            "rtl8125-rtl8168-windows link:speed: expected is not one string",
            "rtl8125-rtl8168-windows link:duplex: a reading of the running adapter",
            "rtl8125-rtl8168-windows *PriorityVlanTag: expected is not one string",
            "rtl8125-rtl8168-windows CLKREQ: expected is not one string",
            "rtl8153-windows PnPCapabilities: compare is not equals",
            "rtl8153-windows link:speed: a reading of the running adapter",
            "rtl8153-windows link:duplex: a reading of the running adapter",
            "rtl8153-windows *RscIPv4: expected is not one string",
            "rtl8153-windows *WakeOnMagicPacket: expected is not one string",
        ]
    );
    assert_eq!(
        rows(&own).unwrap(),
        rows_from(s, dstack::lso::standard::FILE, &own).unwrap()
    );
}
