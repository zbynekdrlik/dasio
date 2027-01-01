//! The Dante card's own threads under the running filter (dasio#396).

use super::super::card_threads::{
    Card, Filter, Rxd, filter_on, image_path, names_netadaptercx, steered_cpu,
};
use super::*;

const NIC: &str = "{65CC9138-1111-2222-3333-444455556666}";

fn with_nic() -> Profile {
    parse(&format!("name = \"pc\"\nnic_guid = \"{NIC}\"\n")).unwrap()
}

fn card(driver: &str, cx: bool, filter: Filter) -> Pc {
    Pc {
        card: Some(Card {
            driver: driver.into(),
            cx,
            filter,
            rxd: Rxd::On(1),
            irq_cpu: Some(0),
        }),
        ..Pc::default()
    }
}

fn lines(p: &Profile, pc: &Pc) -> Vec<String> {
    check(p, pc)
        .iter()
        .filter(|x| x.what.starts_with("the Dante card's threads"))
        .map(|x| {
            assert!(!x.must, "a warning only: {x}");
            x.to_string()
        })
        .collect()
}

/// One `DASIO_RXD_STATUS`: Version, IfIndex, then fields counted up from
/// 100, `wanted` at its place where the version has it.
fn record(version: u64, fields: usize, if_index: u64, wanted: u64) -> Vec<u8> {
    let mut words: Vec<u64> = (0..fields as u64).map(|i| 100 + i).collect();
    words[0] = version;
    words[1] = if_index;
    words[2] = 1;
    words[3] = 1;
    if fields > 12 {
        words[12] = wanted;
    }
    words.iter().flat_map(|w| w.to_le_bytes()).collect()
}

#[test]
fn the_wanted_priority_is_read_from_the_cards_own_record() {
    for (version, fields) in [(4, 17), (5, 18), (6, 19)] {
        let reply = [
            record(version, fields, 14, 1),
            record(version, fields, 4, 16),
            record(version, fields, 6, 2),
        ]
        .concat();
        assert_eq!(
            filter_on(&reply, 4),
            Ok((Filter::Wants(16), Rxd::On(1))),
            "{version}"
        );
        assert_eq!(
            filter_on(&reply, 6),
            Ok((Filter::Wants(2), Rxd::On(1))),
            "{version}"
        );
        assert_eq!(
            filter_on(&reply, 5),
            Ok((Filter::NotOnIt, Rxd::Off)),
            "{version}"
        );
    }
}

#[test]
fn an_older_filter_has_no_wanted_priority() {
    for (version, fields) in [(2, 11), (3, 12)] {
        let reply = [record(version, fields, 7, 0), record(version, fields, 4, 0)].concat();
        assert_eq!(
            filter_on(&reply, 4),
            Ok((Filter::Old, Rxd::On(1))),
            "{version}"
        );
        assert_eq!(
            filter_on(&reply, 9),
            Ok((Filter::NotOnIt, Rxd::Off)),
            "{version}"
        );
    }
}

#[test]
fn a_status_that_cannot_be_read_is_an_error_and_none_is_no_card() {
    assert_eq!(filter_on(&[], 4), Ok((Filter::NotOnIt, Rxd::Off)));
    let newer = filter_on(&record(7, 21, 4, 16), 4).unwrap_err();
    assert!(newer.contains("version 7"), "{newer}");
    let short = filter_on(&record(5, 17, 4, 16), 4).unwrap_err();
    assert!(short.contains("cut short"), "{short}");
}

#[test]
fn a_usb_card_under_an_old_filter_is_named() {
    // songs-snv, 1.1.2027: 46 gaps in six minutes, "as it should be".
    let l = lines(&with_nic(), &card("rtucx22x64", true, Filter::Old));
    assert_eq!(l.len(), 1, "{l:?}");
    assert!(l[0].contains("rtucx22x64"), "{}", l[0]);
    assert!(l[0].contains("too old"), "{}", l[0]);
    assert!(l[0].contains("-NicThreadPriority 16"), "{}", l[0]);
}

#[test]
fn a_usb_card_whose_threads_are_left_alone_is_named() {
    for low in [0, 15] {
        let l = lines(&with_nic(), &card("rtux64w10", true, Filter::Wants(low)));
        assert_eq!(l.len(), 1, "{l:?}");
        assert!(l[0].contains(&format!("priority {low}")), "{}", l[0]);
        assert!(l[0].contains("-NicThreadPriority 16"), "{}", l[0]);
    }
}

#[test]
fn a_raised_usb_card_and_a_pcie_card_left_alone_are_fine() {
    for fine in [
        card("rtucx22x64", true, Filter::Wants(16)),
        card("rtucx22x64", true, Filter::Wants(23)),
        card("rt640x64", false, Filter::Wants(0)),
        card("rt640x64", false, Filter::Old),
        // No filter and no card to read: other checks name those.
        Pc::default(),
    ] {
        assert_eq!(lines(&with_nic(), &fine), Vec::<String>::new());
    }
}

#[test]
fn a_pcie_card_with_a_wanted_priority_is_named() {
    let l = lines(&with_nic(), &card("rt640x64", false, Filter::Wants(16)));
    assert_eq!(l.len(), 1, "{l:?}");
    assert!(l[0].contains("rt640x64"), "{}", l[0]);
    assert!(l[0].contains("-NicThreadPriority 0"), "{}", l[0]);
    assert!(!l[0].contains("USB"), "its own reason: {}", l[0]);
}

#[test]
fn a_filter_that_is_not_on_the_dante_card_is_named() {
    // After a card was exchanged the filter may still sit on the old one.
    for cx in [true, false] {
        let l = lines(&with_nic(), &card("nic64", cx, Filter::NotOnIt));
        assert_eq!(l.len(), 1, "{l:?}");
        assert!(l[0].contains("not on the Dante card (nic64)"), "{}", l[0]);
    }
}

#[test]
fn a_card_that_cannot_be_read_is_named_and_none_is_read_without_a_nic() {
    let bad = Pc {
        card_err: Some("access denied".into()),
        ..Pc::default()
    };
    let l = lines(&with_nic(), &bad);
    assert_eq!(l.len(), 1, "{l:?}");
    assert!(l[0].contains("access denied"), "{}", l[0]);
    let bare = parse("name = \"pc\"\n").unwrap();
    assert_eq!(lines(&bare, &bad), Vec::<String>::new());
}

#[test]
fn a_drivers_file_is_found_however_its_service_writes_it() {
    for written in [
        r"\SystemRoot\System32\drivers\rtucx22x64.sys",
        r"\systemroot\System32\drivers\rtucx22x64.sys",
        r"%SystemRoot%\System32\drivers\rtucx22x64.sys",
        r"System32\drivers\rtucx22x64.sys",
        r"\??\C:\Windows\System32\drivers\rtucx22x64.sys",
        r"C:\Windows\System32\drivers\rtucx22x64.sys",
    ] {
        assert_eq!(
            image_path(written, r"C:\Windows"),
            r"C:\Windows\System32\drivers\rtucx22x64.sys",
            "{written}"
        );
    }
}

#[test]
fn a_netadaptercx_driver_names_the_library_in_its_file() {
    let wide = |s: &str| {
        s.encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect::<Vec<_>>()
    };
    // At an odd place too: a string in a file is not aligned for us.
    let file = [b"MZ\0".to_vec(), wide("NetAdapterCx"), vec![0; 9]].concat();
    assert!(names_netadaptercx(&file));
    assert!(!names_netadaptercx(&wide("NetAdapterC")));
    assert!(!names_netadaptercx(&wide(
        "NDIS.SYS, no NetAdapterC library"
    )));
    assert!(!names_netadaptercx(b"NetAdapterCx"));
    assert!(!names_netadaptercx(&[]));
}

#[test]
fn the_filters_receive_cpu_counts_only_while_it_is_on() {
    let word = |at: usize, v: u64| {
        let mut r = record(5, 18, 4, 16);
        r[at * 8..at * 8 + 8].copy_from_slice(&v.to_le_bytes());
        filter_on(&r, 4).unwrap().1
    };
    assert_eq!(word(3, 11), Rxd::On(11));
    assert_eq!(word(3, u64::MAX), Rxd::Anywhere, "-1: where it was queued");
    assert_eq!(word(2, 0), Rxd::Off);
}

#[test]
fn only_modes_5_and_6_on_mains_and_battery_fix_the_interrupts_cpu() {
    assert_eq!(steered_cpu(Some(5), Some(5)), Some(0));
    assert_eq!(steered_cpu(Some(6), Some(6)), Some(1));
    for (ac, dc) in [
        (None, None),
        (Some(0), Some(0)),
        (Some(4), Some(4)),
        (Some(5), None),
        (Some(5), Some(0)),
        (Some(5), Some(6)),
        (Some(6), Some(5)),
    ] {
        assert_eq!(steered_cpu(ac, dc), None, "{ac:?} {dc:?}");
    }
}

/// The lines on the card's interrupts.
fn shared(cx: bool, rxd: Rxd, irq_cpu: Option<u32>) -> Vec<String> {
    let mut pc = card("rtucx22x64", cx, Filter::Wants(if cx { 16 } else { 0 }));
    let c = pc.card.as_mut().unwrap();
    c.rxd = rxd;
    c.irq_cpu = irq_cpu;
    check(&with_nic(), &pc)
        .iter()
        .filter(|x| x.what == "the USB Dante card's interrupts")
        .map(|x| {
            assert!(!x.must, "a warning only: {x}");
            x.to_string()
        })
        .collect()
}

#[test]
fn a_usb_card_that_may_share_the_filters_cpu_is_named() {
    // songs-snv, 1.1.2027: Windows moved them to CPU 1, the filter's.
    let l = shared(true, Rxd::On(1), None);
    assert_eq!(l.len(), 1, "{l:?}");
    assert!(l[0].contains("moves them, also to CPU 1"), "{}", l[0]);
    assert!(l[0].contains("SUB_INTSTEER MODE 5"), "{}", l[0]);
    let l = shared(true, Rxd::On(1), Some(1));
    assert_eq!(l.len(), 1, "{l:?}");
    assert!(l[0].contains("on CPU 1, where the filter"), "{}", l[0]);
    // No CPU of its own: where the packets come in, whatever the card has.
    for irq in [None, Some(0), Some(1)] {
        let l = shared(true, Rxd::Anywhere, irq);
        assert_eq!(l.len(), 1, "{l:?}");
        assert!(l[0].contains("on any CPU"), "{}", l[0]);
    }
    // Apart, no receive of the filter's own, or a PCIe card: nothing.
    assert!(shared(true, Rxd::On(1), Some(0)).is_empty());
    assert!(shared(true, Rxd::On(0), Some(1)).is_empty());
    assert!(shared(true, Rxd::Off, None).is_empty());
    assert!(shared(false, Rxd::On(1), None).is_empty());
    assert!(shared(false, Rxd::Anywhere, None).is_empty());
}

#[test]
fn one_system_cpu_has_both_and_other_layouts_keep_their_own_cpu() {
    // Up to 8 CPUs the layout puts both on CPU 0: a line that no setting
    // clears would stay for ever. The interrupts still have to be fixed.
    assert!(shared(true, Rxd::On(0), Some(0)).is_empty());
    assert_eq!(shared(true, Rxd::On(0), None).len(), 1);
    // The advice names no CPU for the filter: the layout gives 0, 1 or 3.
    let l = shared(true, Rxd::On(3), None);
    assert!(l[0].contains("RxdCpu of the profile"), "{}", l[0]);
    assert!(!l[0].contains("RxdCpu 1"), "{}", l[0]);
}
