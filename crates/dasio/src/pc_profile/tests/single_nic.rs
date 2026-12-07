//! A one-leg PC: the Dante NIC the only physical adapter up (dstack
//! two-networks standard §6 item 1, dasio#26).

use super::super::single_nic::same_guid;
use super::*;

const NIC: &str = "{65CC9138-1111-2222-3333-444455556666}";

fn link(guid: &str, name: &str, physical: bool, up: bool) -> Link {
    Link {
        guid: guid.into(),
        name: name.into(),
        description: format!("{name} adapter"),
        physical,
        up,
    }
}

fn site(single: bool) -> Profile {
    parse(&format!(
        "name = \"pc\"\nnic_guid = \"{NIC}\"\nsingle_nic = {single}\n"
    ))
    .unwrap()
}

/// The PC with the Dante NIC up and `others` besides.
fn pc(others: Vec<Link>) -> Pc {
    let mut links = vec![link(NIC, "Ethernet", true, true)];
    links.extend(others);
    Pc {
        links,
        ..Pc::default()
    }
}

fn lines(p: &Profile, pc: &Pc) -> Vec<String> {
    check(p, pc)
        .iter()
        .filter(|x| x.what.starts_with("single NIC"))
        .map(ToString::to_string)
        .collect()
}

#[test]
fn guids_compare_without_braces_or_case() {
    assert!(same_guid("{65cc9138-aa}", "65CC9138-AA"));
    assert!(same_guid(" {A} ", "{a}"));
    assert!(!same_guid("{A}", "{B}"));
    assert!(!same_guid("{AB}", "{A}"));
}

#[test]
fn the_dante_nic_alone_up_is_fine() {
    // Virtual interfaces (a vSwitch, a tunnel, loopback) up do not count,
    // nor a physical adapter that is down.
    let p = site(true);
    let pc = pc(vec![
        link("{V}", "vEthernet (Default Switch)", false, true),
        link("{L}", "Loopback Pseudo-Interface 1", false, true),
        link("{W}", "Wi-Fi", true, false),
    ]);
    assert!(lines(&p, &pc).is_empty(), "{:?}", lines(&p, &pc));
    assert!(check(&p, &pc).is_empty());
}

#[test]
fn every_other_physical_adapter_up_is_named_in_one_line() {
    let p = site(true);
    let pc = pc(vec![
        link("{W}", "Wi-Fi", true, true),
        link("{V}", "vEthernet (Default Switch)", false, true),
        link("{E}", "Ethernet 2", true, true),
    ]);
    let l = lines(&p, &pc);
    assert_eq!(l.len(), 1, "{l:?}");
    assert!(
        l[0].contains("also up: Wi-Fi (Wi-Fi adapter), Ethernet 2 (Ethernet 2 adapter)"),
        "{}",
        l[0]
    );
    assert!(!l[0].contains("vEthernet"), "{}", l[0]);
    assert!(!l[0].starts_with(MUST_HAVE), "{}", l[0]);
    assert!(l[0].contains("dstack#155"), "{}", l[0]);
}

#[test]
fn the_dante_nic_down_or_gone_is_a_problem() {
    let p = site(true);
    let mut down = pc(Vec::new());
    down.links[0].up = false;
    let l = lines(&p, &down);
    assert_eq!(l.len(), 1, "{l:?}");
    assert!(
        l[0].contains("the Dante NIC Ethernet (Ethernet adapter) is not up"),
        "{}",
        l[0]
    );
    let gone = Pc {
        links: vec![link("{W}", "Wi-Fi", true, false)],
        ..Pc::default()
    };
    let l = lines(&p, &gone);
    assert_eq!(l.len(), 1, "{l:?}");
    assert!(
        l[0].contains(&format!("the Dante NIC {NIC} is not there")),
        "{}",
        l[0]
    );
}

#[test]
fn the_dante_nic_is_matched_by_guid_whatever_its_case_or_braces() {
    let p = site(true);
    let pc = Pc {
        links: vec![link(
            &NIC.trim_matches(['{', '}']).to_ascii_lowercase(),
            "Ethernet",
            true,
            true,
        )],
        ..Pc::default()
    };
    assert!(lines(&p, &pc).is_empty(), "{:?}", lines(&p, &pc));
}

#[test]
fn another_up_and_the_dante_nic_down_give_both_lines() {
    let p = site(true);
    let mut both = pc(vec![link("{W}", "Wi-Fi", true, true)]);
    both.links[0].up = false;
    let l = lines(&p, &both);
    assert_eq!(l.len(), 2, "{l:?}");
    assert!(l[0].contains("also up: Wi-Fi"), "{}", l[0]);
    assert!(l[1].contains("is not up"), "{}", l[1]);
}

#[test]
fn without_single_nic_nothing_is_read_or_reported() {
    let p = site(false);
    let pc = pc(vec![link("{W}", "Wi-Fi", true, true)]);
    assert!(lines(&p, &pc).is_empty());
    assert_eq!(pc.links_reads.get(), 0);
    // Not set at all reads as off.
    let bare = parse(&format!("name = \"pc\"\nnic_guid = \"{NIC}\"\n")).unwrap();
    assert!(!bare.single_nic);
    assert!(check(&bare, &pc).is_empty());
    assert_eq!(pc.links_reads.get(), 0);
}

#[test]
fn an_unreadable_adapter_list_is_one_problem() {
    let p = site(true);
    let pc = Pc {
        links_err: Some("GetIfTable2: access denied".into()),
        ..Pc::default()
    };
    let l = lines(&p, &pc);
    assert_eq!(l.len(), 1, "{l:?}");
    assert!(
        l[0].contains("unreadable (GetIfTable2: access denied)"),
        "{}",
        l[0]
    );
}

#[test]
fn single_nic_without_a_nic_guid_says_so() {
    let p = parse("name = \"pc\"\nsingle_nic = true\n").unwrap();
    let l = lines(&p, &pc(Vec::new()));
    assert_eq!(l.len(), 1, "{l:?}");
    assert!(l[0].contains("no nic_guid"), "{}", l[0]);
}

#[test]
fn apply_never_plans_an_adapter_change() {
    // Check only (owner rule: no remote network-break changes): a second
    // adapter up and the Dante NIC down still plan nothing.
    let p = site(true);
    let mut pc = pc(vec![link("{W}", "Wi-Fi", true, true)]);
    pc.links[0].up = false;
    assert_eq!(check(&p, &pc).len(), 2);
    assert!(plan(&p, &pc).is_empty(), "{:?}", plan(&p, &pc));
}

#[test]
fn it_is_site_data_never_the_baseline() {
    // dsg runs two NICs: the baseline never sets it, and a site's value
    // survives the merge.
    let base = baseline().unwrap();
    assert!(!base.single_nic);
    assert!(!BASELINE.contains("single_nic"));
    assert!(merge(&base, &site(true)).single_nic);
    assert!(!merge(&base, &site(false)).single_nic);
    assert_eq!(site(true).entries(), site(false).entries() + 1);
}
