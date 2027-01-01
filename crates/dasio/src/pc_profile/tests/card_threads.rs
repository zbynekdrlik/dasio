//! The Dante card's own threads under the running filter (dasio#396).

use super::super::card_threads::{Card, image_path, names_netadaptercx, parse_wanted};
use super::*;

const NIC: &str = "{65CC9138-1111-2222-3333-444455556666}";

fn with_nic() -> Profile {
    parse(&format!("name = \"pc\"\nnic_guid = \"{NIC}\"\n")).unwrap()
}

fn card(driver: &str, cx: bool, wanted: Option<u64>) -> Pc {
    Pc {
        card: Some(Card {
            driver: driver.into(),
            cx,
            wanted,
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

/// `DASIO_RXD_STATUS` records: Version, IfIndex, then the fields counted up
/// from 100, `wanted` at its place where the version has it.
fn record(version: u64, fields: usize, wanted: u64) -> Vec<u8> {
    let mut words: Vec<u64> = (0..fields as u64).map(|i| 100 + i).collect();
    words[0] = version;
    words[1] = 4;
    if fields > 12 {
        words[12] = wanted;
    }
    words.iter().flat_map(|w| w.to_le_bytes()).collect()
}

#[test]
fn the_wanted_priority_is_read_from_every_version_that_has_it() {
    assert_eq!(parse_wanted(&record(4, 17, 16)), Some(16));
    assert_eq!(parse_wanted(&record(5, 18, 0)), Some(0));
    // Fields are only ever added at the end: a newer record reads too.
    assert_eq!(parse_wanted(&record(6, 21, 18)), Some(18));
}

#[test]
fn an_older_filter_or_none_has_no_wanted_priority() {
    assert_eq!(parse_wanted(&record(3, 12, 0)), None);
    // Several adapters: the next record's words are not this one's.
    let two = [record(3, 12, 0), record(3, 12, 0)].concat();
    assert_eq!(parse_wanted(&two), None);
    assert_eq!(parse_wanted(&[]), None);
    assert_eq!(parse_wanted(&record(4, 12, 0)), None, "cut short");
}

#[test]
fn a_usb_card_under_an_old_filter_is_named() {
    // songs-snv, 1.1.2027: 46 gaps in six minutes, "as it should be".
    let l = lines(&with_nic(), &card("rtucx22x64", true, None));
    assert_eq!(l.len(), 1, "{l:?}");
    assert!(l[0].contains("rtucx22x64"), "{}", l[0]);
    assert!(l[0].contains("older"), "{}", l[0]);
    assert!(l[0].contains("-NicThreadPriority 16"), "{}", l[0]);
}

#[test]
fn a_usb_card_whose_threads_are_left_alone_is_named() {
    for low in [0, 15] {
        let l = lines(&with_nic(), &card("rtux64w10", true, Some(low)));
        assert_eq!(l.len(), 1, "{l:?}");
        assert!(l[0].contains(&format!("priority {low}")), "{}", l[0]);
        assert!(l[0].contains("-NicThreadPriority 16"), "{}", l[0]);
    }
}

#[test]
fn a_raised_usb_card_and_a_pcie_card_left_alone_are_fine() {
    for fine in [
        card("rtucx22x64", true, Some(16)),
        card("rtucx22x64", true, Some(23)),
        card("rt640x64", false, Some(0)),
        card("rt640x64", false, None),
        // No filter and no card to read: other checks name those.
        Pc::default(),
    ] {
        assert_eq!(lines(&with_nic(), &fine), Vec::<String>::new());
    }
}

#[test]
fn a_pcie_card_with_a_wanted_priority_is_named() {
    let l = lines(&with_nic(), &card("rt640x64", false, Some(16)));
    assert_eq!(l.len(), 1, "{l:?}");
    assert!(l[0].contains("rt640x64"), "{}", l[0]);
    assert!(l[0].contains("-NicThreadPriority 0"), "{}", l[0]);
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
