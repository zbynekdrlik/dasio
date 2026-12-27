//! The PC's networks (dasio#298): one or two, what dstack's script says,
//! what dasio reads itself, and install.ps1's refusal.

use std::net::Ipv4Addr;

use dstack::daemon::Place;

use super::super::networks::*;
use super::super::{baseline, baseline_only, load};
use super::*;

fn lan(if_index: u32) -> DefaultRoute {
    DefaultRoute {
        if_index,
        lan: true,
    }
}

fn tunnel(if_index: u32) -> DefaultRoute {
    DefaultRoute {
        if_index,
        lan: false,
    }
}

#[test]
fn two_networks_are_a_vlan_adapter_or_the_lan_on_another_adapter() {
    // Dante tagged on a VLAN adapter, whatever the routes say.
    assert_eq!(legs(11, Ok(89), &[lan(14)]), Ok(Legs::Two));
    assert_eq!(legs(11, Ok(89), &[]), Ok(Legs::Two));
    // Dante untagged, the LAN elsewhere; a wrong second gateway on Dante
    // does not hide it, nor does an unreadable VLAN ID.
    assert_eq!(legs(11, Ok(0), &[lan(14)]), Ok(Legs::Two));
    assert_eq!(legs(11, Ok(0), &[lan(11), lan(14)]), Ok(Legs::Two));
    assert_eq!(legs(11, Err("x".into()), &[lan(14)]), Ok(Legs::Two));
}

#[test]
fn one_network_is_the_default_route_on_the_dante_adapter() {
    assert_eq!(legs(11, Ok(0), &[lan(11)]), Ok(Legs::One));
    // A VPN's default route is no LAN.
    assert_eq!(legs(11, Ok(0), &[tunnel(40), lan(11)]), Ok(Legs::One));
}

#[test]
fn what_cannot_be_told_is_an_error() {
    let none = Err("no Ethernet or Wi-Fi adapter holds a default route".to_string());
    assert_eq!(legs(11, Ok(0), &[]), none);
    assert_eq!(legs(11, Ok(0), &[tunnel(40)]), none);
    assert_eq!(
        legs(11, Err("no VLAN".into()), &[lan(11)]),
        Err("no VLAN".into())
    );
}

#[test]
fn the_script_s_output_is_read_by_its_lines() {
    let r = parse_leg(
        "\u{feff}ERROR the group holds 11 rules, not 12\r\nERROR 'x': 0 rules with that name\r\nDASIO exit 1\r\nDASIO task Running\r\n",
        "exit code: 0",
    );
    assert_eq!(
        r,
        Ok(LegReport {
            exit: Ok(1),
            errors: vec![
                "the group holds 11 rules, not 12".into(),
                "'x': 0 rules with that name".into()
            ],
            task: Some(Ok("Running".into())),
        })
    );
    let r = parse_leg("DASIO failed no adapter\nDASIO task-failed denied\n", "").unwrap();
    assert_eq!(r.exit, Err("no adapter".into()));
    assert_eq!(r.task, Some(Err("denied".into())));
    let r = parse_leg("group: as installed\nDASIO exit x\n", "").unwrap();
    assert_eq!(r.exit, Err("its exit code reads \"x\"".into()));
    assert_eq!(r.task, None);
    assert_eq!(
        parse_leg("half a line", "exit code: 1 boom"),
        Err("no result (exit code: 1 boom)".into())
    );
}

/// A two-network PC with everything there.
fn good() -> Networks {
    Networks {
        adapter: "Dante89".into(),
        legs: Ok(Legs::Two),
        route: Ok(()),
        profiles_off: Ok(Vec::new()),
        group_rules: Ok(12),
        shut_out: Ok(Vec::new()),
        self_heal: Ok(true),
        leg: Some(Ok(LegReport {
            exit: Ok(0),
            errors: Vec::new(),
            task: Some(Ok("Running".into())),
        })),
    }
}

fn report(exit: Result<i32, String>, errors: &[&str]) -> Option<Result<LegReport, String>> {
    Some(Ok(LegReport {
        exit,
        errors: errors.iter().map(|s| s.to_string()).collect(),
        task: Some(Ok("Running".into())),
    }))
}

/// `what: found` of each problem; none may be must-have.
fn said(n: &Networks) -> Vec<String> {
    problems(n)
        .iter()
        .map(|p| {
            assert!(!p.must, "{p}");
            assert!(p.why.contains("dasio#298"), "{p}");
            format!("{}: {}", p.what, p.found)
        })
        .collect()
}

const CHECK: &str = "dante-leg.ps1 -Mode check on 'Dante89'";

#[test]
fn a_pc_as_dstack_set_it_up_has_no_finding() {
    assert_eq!(said(&good()), Vec::<String>::new());
}

#[test]
fn each_line_of_the_script_is_a_finding() {
    let mut n = good();
    n.group_rules = Ok(11);
    n.leg = report(Ok(1), &["the group holds 11 rules, not 12", "'x': gone"]);
    assert_eq!(
        said(&n),
        [
            format!("{CHECK}: the group holds 11 rules, not 12"),
            format!("{CHECK}: 'x': gone"),
        ]
    );
}

#[test]
fn a_kept_report_leaves_out_what_dasio_reads_itself() {
    let full = || LegReport {
        exit: Ok(1),
        errors: [
            "the group holds 0 rules, not 12",
            "'x': 0 rules with that name",
            "the firewall profile 'Public' is off: the group does nothing there",
            "the firewall profile 'Private' is off: the group does nothing there",
            "the mDNS cap 'y': 0 QoS policies with that name",
        ]
        .map(String::from)
        .to_vec(),
        task: None,
    };
    let kept = |off: Result<Vec<String>, String>, rules| settle(full(), &off, &rules).errors;
    let all = full().errors;
    // The registry says neither: every line stays.
    assert_eq!(kept(Ok(Vec::new()), Ok(12)), all);
    assert_eq!(kept(Err("a".into()), Err("b".into())), all);
    // Each is left out only for its own reading.
    assert_eq!(
        kept(Ok(vec!["Public".into()]), Ok(12)),
        [&all[..2], &all[3..]].concat()
    );
    assert_eq!(kept(Ok(Vec::new()), Ok(0)), all[2..]);
    // All of it read by dasio: no line, and no "no reason" either; the
    // exit code still says it was not clean.
    let mut r = full();
    r.errors.truncate(3);
    let r = settle(r, &Ok(vec!["Public".into()]), &Ok(0));
    assert_eq!((r.exit, r.errors), (Ok(1), Vec::new()));
    // A failure without a line gets one, a success none.
    let bare = |exit| {
        let r = LegReport {
            exit,
            errors: Vec::new(),
            task: None,
        };
        settle(r, &Ok(Vec::new()), &Ok(12)).errors
    };
    assert_eq!(bare(Ok(3)), ["exit 3 with no reason given"]);
    assert!(bare(Ok(0)).is_empty());
    assert!(bare(Err("threw".into())).is_empty());
}

#[test]
fn dasio_reads_the_firewall_itself_beside_any_report() {
    let mut n = good();
    n.profiles_off = Ok(vec!["Domain".into(), "Public".into()]);
    n.group_rules = Ok(0);
    n.self_heal = Ok(false);
    let own = [
        "the Windows firewall profiles: off: Domain, Public".to_string(),
        "the firewall group 'dstack Dante leg': no active Block rule".into(),
        "the task 'dstack LAN self-heal': absent".into(),
    ];
    // A clean report of hours ago does not hide it.
    assert_eq!(said(&n), own);
    n.leg = Some(Err("the script is not there".into()));
    let mut want = vec![format!("{CHECK}: not checked: the script is not there")];
    want.extend(own.clone());
    assert_eq!(said(&n), want);
    // It threw.
    n.leg = report(Err("no network adapter named 'Dante89'".into()), &[]);
    want[0] = format!("{CHECK}: not checked: no network adapter named 'Dante89'");
    assert_eq!(said(&n), want);
    // The bridge's scan starts no script.
    n.leg = None;
    assert_eq!(said(&n), own);
    n.profiles_off = Err("a".into());
    n.group_rules = Err("b".into());
    n.self_heal = Err("c".into());
    assert_eq!(
        said(&n),
        [
            "the Windows firewall profiles: unreadable (a)",
            "the firewall group 'dstack Dante leg': unreadable (b)",
            "the task 'dstack LAN self-heal': unreadable (c)",
        ]
    );
    // There as far as it can tell.
    n = good();
    n.leg = None;
    assert_eq!(said(&n), Vec::<String>::new());
}

#[test]
fn the_self_heal_task_must_run() {
    let with = |task| {
        let mut n = good();
        n.leg = Some(Ok(LegReport {
            exit: Ok(0),
            errors: Vec::new(),
            task,
        }));
        said(&n)
    };
    let task = "the task 'dstack LAN self-heal': state";
    assert_eq!(
        with(Some(Ok("Disabled".into()))),
        [format!("{task} Disabled")]
    );
    assert_eq!(
        with(Some(Err("denied".into()))),
        [format!("{task} unreadable (denied)")]
    );
    assert_eq!(with(None), [format!("{task} unreadable (no answer)")]);
}

#[test]
fn the_vlan_is_the_start_s_own_route_rule() {
    let mut n = good();
    n.route = Err("*PriorityVLANTag is None, not 2 or 3".into());
    assert_eq!(
        said(&n),
        ["the VLAN of 'Dante89': *PriorityVLANTag is None, not 2 or 3"]
    );
}

#[test]
fn a_one_network_pc_is_held_to_the_mdns_cap_only() {
    let mut n = good();
    n.legs = Ok(Legs::One);
    n.route = Err("not read".into());
    n.profiles_off = Ok(vec!["Public".into()]);
    n.group_rules = Ok(0);
    n.self_heal = Ok(false);
    n.leg = report(Ok(1), &["the mDNS cap: 0 QoS policies"]);
    assert_eq!(
        said(&n),
        ["dante-leg.ps1 -Mode mdns-cap-check on 'Dante89': the mDNS cap: 0 QoS policies"]
    );
    n.leg = Some(Err("gone".into()));
    assert_eq!(
        said(&n),
        ["dante-leg.ps1 -Mode mdns-cap-check on 'Dante89': not checked: gone"]
    );
}

/// What a whole check says of these adapters' networks.
fn checked(networks: Vec<Result<Networks, String>>) -> Vec<Problem> {
    let mut p = baseline_only(&baseline().unwrap());
    p.networks = Scan::Whole;
    let pc = Pc {
        networks,
        ..Pc::default()
    };
    let mut found = super::check(&p, &pc);
    found.retain(|x| x.why.contains("dasio#298"));
    assert!(found.iter().all(|x| !x.must), "{found:?}");
    found
}

const EXE: &str = r"C:\Program Files\dasio\dasio-x-pp.exe";

/// A rule as New-NetFirewallRule writes it, with `more` fields.
fn rule(more: &str) -> String {
    format!(r"v2.33|Action=Allow|Active=TRUE|Dir=In|Protocol=17|App={EXE}|Name=x (UDP in)|{more}")
}

#[test]
fn a_rule_lets_a_program_in_when_it_is_active_and_not_narrowed() {
    for (from, to) in [
        ("", ""),
        ("Name=", "Desc=y|EmbedCtxt=z|Name="),
        (EXE, &EXE.to_uppercase()),
        // Every protocol: the rule names none.
        ("Protocol=17|", ""),
        // As Windows' firewall console writes the folder.
        (r"C:\Program Files", "%ProgramFiles%"),
        (r"C:\Program Files", "%programfiles%"),
    ] {
        let r = rule("").replacen(from, to, 1);
        assert_eq!(verdict(&r, EXE), Verdict::Opens, "{r}");
    }
    for (from, to) in [
        ("Active=TRUE", "Active=FALSE"),
        ("Dir=In", "Dir=Out"),
        ("Protocol=17", "Protocol=6"),
        ("Action=Allow", "Action=ByPass"),
        // The program's name of before (dasio#290).
        ("dasio-x-pp.exe", "dasio-x.exe"),
        (r"C:\Program Files\dasio", r"%ProgramFiles%\other"),
        (r"C:\Program Files\dasio", "%ProgramFiles%"),
    ] {
        let r = rule("").replacen(from, to, 1);
        assert_eq!(verdict(&r, EXE), Verdict::Nothing, "{r}");
    }
    for narrow in [
        "LPort=4440|",
        "RPort=9|",
        "LA4=192.0.2.1|",
        "RA4=LocalSubnet|",
        "LA6=::1|",
        "RA6=::1|",
        "IF={0}|",
        "IFType=Lan|",
        "Profile=Private|",
    ] {
        assert_eq!(verdict(&rule(narrow), EXE), Verdict::Nothing, "{narrow}");
    }
}

#[test]
fn a_block_rule_shuts_a_program_out_also_in_part() {
    // Windows writes such rules when somebody cancels its prompt.
    let block = |more: &str| rule(more).replace("Action=Allow", "Action=Block");
    for r in [block(""), block("Profile=Public|"), block("LPort=4455|")] {
        assert_eq!(verdict(&r, EXE), Verdict::Shuts, "{r}");
    }
    let off = block("").replace("Active=TRUE", "Active=FALSE");
    assert_eq!(verdict(&off, EXE), Verdict::Nothing);
}

#[test]
fn a_block_beats_an_allow_and_the_default_decides_without_either() {
    use Verdict::{Nothing, Opens, Shuts};
    for default_blocks in [true, false] {
        assert!(shut_by(&[Opens, Shuts], default_blocks));
        assert!(!shut_by(&[Nothing, Opens], default_blocks));
        assert_eq!(shut_by(&[Nothing], default_blocks), default_blocks);
        assert_eq!(shut_by(&[], default_blocks), default_blocks);
    }
}

#[test]
fn a_profile_lets_in_only_by_its_own_word() {
    assert!(lets_in(&[None, Some(Value::Dword(0))]));
    // The policy decides before the PC's own value.
    assert!(!lets_in(&[Some(Value::Dword(1)), Some(Value::Dword(0))]));
    assert!(!lets_in(&[Some(Value::Dword(1))]));
    // Windows blocks when nothing is set.
    assert!(!lets_in(&[None, None]));
}

#[test]
fn a_program_the_firewall_shuts_out_is_a_finding() {
    // soundgrid-pp, 27.12.2026: listed in Dante, and no receiver got a flow
    // (dasio#290).
    let said = |n: &[&Networks]| -> Vec<String> {
        checked(n.iter().map(|n| Ok((*n).clone())).collect())
            .iter()
            .map(|p| {
                assert!(!p.must, "{p}");
                assert!(p.want.contains("install.ps1"), "{p}");
                format!("{}: {}", p.what, p.found)
            })
            .collect()
    };
    let mut n = good();
    n.legs = Ok(Legs::One);
    n.group_rules = Ok(0);
    n.self_heal = Ok(false);
    assert!(said(&[&n]).is_empty());
    n.shut_out = Ok(vec![EXE.into()]);
    let line = [format!("the Windows firewall: lets nothing in for {EXE}")];
    // Once for the PC, however many instances it runs.
    assert_eq!(said(&[&n, &n]), line);
    // Whatever the networks, and beside an address that cannot be read.
    let mut two = good();
    two.shut_out = Ok(vec![EXE.into()]);
    assert_eq!(said(&[&two]), line);
    let found = checked(vec![Err("x".into()), Ok(two)]);
    assert_eq!(found.len(), 2, "{found:?}");
    n.shut_out = Err("x".into());
    assert_eq!(said(&[&n]), ["the Windows firewall: unreadable (x)"]);
}

#[test]
fn the_name_service_is_asked_about_beside_the_instances() {
    // soundgrid-pp, 27.12.2026: the firewall dropped 43 of the 92 datagrams
    // others sent dmdns, and the device was missing for whoever looked
    // (dasio#372).
    const HUB: &str = r"C:\Program Files\dstack\dmdns.exe";
    let two = || vec![EXE.to_string(), "other.exe".to_string()];
    let all = asked_about(two(), Some(HUB.into()));
    assert_eq!(all, [EXE, "other.exe", HUB]);
    // Not installed: the name service's own check says so.
    assert_eq!(asked_about(two(), None), two());
    // A PC without an instance is another app's.
    assert!(asked_about(Vec::new(), Some(HUB.into())).is_empty());
}

#[test]
fn what_a_second_network_left_behind_is_a_finding_on_one() {
    // dsg kept the group for 24 days after its LAN VLAN went: no internet,
    // no DNS, and no check named it (dasio#325).
    let said = |n: &[&Networks]| -> Vec<String> {
        checked(n.iter().map(|n| Ok((*n).clone())).collect())
            .iter()
            .map(|p| format!("{}: {}", p.what, p.found))
            .collect()
    };
    let mut n = good();
    n.legs = Ok(Legs::One);
    let group =
        "the firewall group 'dstack Dante leg': 12 active Block rules on a PC with one network";
    let task = "the task 'dstack LAN self-heal': there on a PC with one network";
    // Once for the PC, however many instances it runs.
    assert_eq!(said(&[&n, &n]), [group, task]);
    let wants: Vec<String> = checked(vec![Ok(n.clone())])
        .into_iter()
        .map(|p| p.want)
        .collect();
    // The script's uninstall takes the mDNS cap along, which stays here.
    assert!(
        wants[0].contains(
            "dante-leg.ps1 -Mode uninstall, then -Mode mdns-cap -InterfaceAlias 'Dante89'"
        ),
        "{wants:?}"
    );
    assert!(
        wants[1].contains("lan-selfheal.ps1 -Mode uninstall"),
        "{wants:?}"
    );
    // A cable that is out looks the same, and then they must stay.
    assert!(wants.iter().all(|w| w.contains("cable")), "{wants:?}");
    // The group and the task are the PC's: another instance on a network of
    // its own needs them, and one not read or not known may.
    assert!(said(&[&n, &good()]).is_empty());
    assert!(said(&[&good(), &n]).is_empty());
    let mut unknown = good();
    unknown.legs = Err("no default route".into());
    assert_eq!(said(&[&n, &unknown]).len(), 1);
    assert_eq!(checked(vec![Ok(n.clone()), Err("x".into())]).len(), 1);
    // install.ps1 asks for one address: not its question.
    assert_eq!(
        install_verdict(&Ok(n.clone())),
        (vec!["NETWORKS 'Dante89': one network".into()], 0)
    );
    // Each for itself; one that cannot be read is no left-over.
    n.self_heal = Ok(false);
    assert_eq!(said(&[&n]), [group]);
    n.group_rules = Err("x".into());
    n.self_heal = Err("y".into());
    assert!(said(&[&n]).is_empty());
    n.group_rules = Ok(0);
    n.self_heal = Ok(true);
    assert_eq!(said(&[&n]), [task]);
}

#[test]
fn one_or_two_not_known_is_a_finding_beside_the_cap_s() {
    let mut n = good();
    n.legs = Err("no default route".into());
    n.leg = report(Ok(1), &["cap"]);
    assert_eq!(
        said(&n),
        [
            "the networks of 'Dante89': cannot tell one network from two (no default route): the Dante leg's firewall is not checked",
            "dante-leg.ps1 -Mode mdns-cap-check on 'Dante89': cap",
        ]
    );
}

#[test]
fn a_long_finding_is_cut_at_a_character() {
    let mut n = good();
    let full = "č".repeat(300);
    n.route = Err(full.clone());
    assert_eq!(problems(&n)[0].found, full);
    n.route = Err(format!("{full}x"));
    assert_eq!(problems(&n)[0].found, format!("{full}..."));
}

#[test]
fn install_refuses_two_networks_without_the_group() {
    let mut n = good();
    n.leg = None;
    let run = |n: &Networks| install_verdict(&Ok(n.clone()));
    assert_eq!(
        run(&n),
        (
            vec!["NETWORKS 'Dante89': two networks, the firewall group is there".into()],
            0
        )
    );
    // Something else missing is listed, not refused.
    n.self_heal = Ok(false);
    let (lines, code) = run(&n);
    assert_eq!(code, 1, "{lines:?}");
    assert_eq!(lines.len(), 2);
    assert!(lines[0].starts_with("PROBLEM the task 'dstack LAN self-heal': absent"));
    for group in [Ok(0), Err("x".to_string())] {
        n.group_rules = group;
        let (lines, code) = run(&n);
        assert_eq!(code, 2, "{lines:?}");
        assert_eq!(
            lines.last().unwrap(),
            "REFUSED Dante on 'Dante89' is a network of its own and the firewall group 'dstack Dante leg' is not there: run dstack's dante-leg.ps1 -InterfaceAlias 'Dante89' first"
        );
    }
    // One network needs no group.
    n.legs = Ok(Legs::One);
    assert_eq!(run(&n), (vec!["NETWORKS 'Dante89': one network".into()], 0));
    n.legs = Err("no default route".into());
    let (lines, code) = run(&n);
    assert_eq!(code, 1);
    assert_eq!(lines[1], "NETWORKS 'Dante89': its networks are not known");
    // An adapter that cannot be read is refused.
    let (lines, code) = install_verdict(&Err("no adapter holds it".into()));
    assert_eq!(code, 2);
    assert!(
        lines[0].starts_with("REFUSED the Dante adapter: not found (no adapter holds it)"),
        "{lines:?}"
    );
}

#[test]
fn only_an_active_block_rule_of_the_group_counts() {
    let rule = |action: &str, active: &str, group: &str| {
        format!("v2.31|Action={action}|Active={active}|Dir=In|Protocol=6|Name=x|EmbedCtxt={group}|")
    };
    assert!(is_leg_rule(&rule("Block", "TRUE", LEG_GROUP)));
    assert!(!is_leg_rule(&rule("Allow", "TRUE", LEG_GROUP)));
    assert!(!is_leg_rule(&rule("Block", "FALSE", LEG_GROUP)));
    assert!(!is_leg_rule(&rule("Block", "TRUE", "dstack155")));
    // The name alone is not the group.
    assert!(!is_leg_rule(
        "v2.31|Action=Block|Active=TRUE|Name=dstack Dante leg|"
    ));
}

#[test]
fn a_policy_decides_a_firewall_profile_before_the_pc() {
    let (on, off) = (Some(Value::Dword(1)), Some(Value::Dword(0)));
    assert!(profile_on(&[None, on.clone()]));
    assert!(!profile_on(&[None, off.clone()]));
    assert!(!profile_on(&[off.clone(), on.clone()]));
    assert!(profile_on(&[on, off]));
    assert!(!profile_on(&[None, None]));
}

#[test]
fn an_instance_s_place_is_read_from_its_service_and_config() {
    let of = |line: &str, config: &str| {
        place_of(line, |path| {
            assert_eq!(path, r"C:\Program Data\device.toml");
            Ok(config.to_string())
        })
    };
    let base = r#""C:\Program Files\dasio\dasio-x.exe" service --instance 1 --config "C:\Program Data\device.toml""#;
    let by_name = format!(r#"{base} --iface "Dante 89" --log "C:\x y\dasio.log""#);
    assert_eq!(
        of(&by_name, "name = \"x\"\n"),
        Ok(Some(Place::Iface("Dante 89".into())))
    );
    // The config's interface wins, as at the device's start.
    assert_eq!(
        of(&by_name, "iface = \"Other\"\n"),
        Ok(Some(Place::Iface("Other".into())))
    );
    assert_eq!(
        of(&format!("{base} --ip 192.0.2.7 --clock dsync"), ""),
        Ok(Some(Place::Ip(Ipv4Addr::new(192, 0, 2, 7))))
    );
    // CI's test clock is on no Dante network.
    assert_eq!(
        of(&format!("{base} --ip 192.0.2.7 --clock system"), ""),
        Ok(None)
    );
    assert!(of(base, "").is_err());
    assert_eq!(
        place_of("x.exe service --ip 192.0.2.7", |_| unreachable!()),
        Err("its service names no --config".into())
    );
    assert_eq!(
        place_of(base, |_| Err("no file".into())),
        Err("no file".into())
    );
}

#[test]
fn each_address_is_read_once_and_no_instance_is_an_error() {
    let a = Ok(Ipv4Addr::new(192, 0, 2, 7));
    let b = Ok(Ipv4Addr::new(192, 0, 2, 8));
    let e = Err("dasio-3: no such interface".to_string());
    assert_eq!(
        addresses(vec![a.clone(), e.clone(), a.clone(), b.clone()]),
        [a, e, b]
    );
    assert_eq!(
        addresses(Vec::new()),
        [Err("no enabled dasio service on a Dante clock".into())]
    );
}

#[test]
fn a_check_reads_the_networks_as_its_scan_says() {
    let mut p = baseline_only(&baseline().unwrap());
    let mut missing = good();
    missing.self_heal = Ok(false);
    let pc = Pc {
        networks: vec![Err("dasio-2: gone".into()), Ok(missing)],
        ..Pc::default()
    };
    let found = |p: &Profile| {
        super::check(p, &pc)
            .iter()
            .filter(|x| x.why.contains("dasio#298"))
            .map(|x| format!("{}: {}", x.what, x.found))
            .collect::<Vec<_>>()
    };
    // Not loaded for a check: not read.
    assert_eq!(p.networks, Scan::Off);
    assert!(found(&p).is_empty());
    assert!(found(&in_process(&p)).is_empty());
    assert!(pc.networks_reads.borrow().is_empty());
    // Each adapter speaks; whole with the script, in process without.
    p.networks = Scan::Whole;
    let want = [
        "the Dante adapter: not found (dasio-2: gone): its networks are not checked",
        "the task 'dstack LAN self-heal': absent",
    ];
    assert_eq!(found(&p), want);
    assert_eq!(found(&in_process(&p)), want);
    p.networks = Scan::Reuse;
    assert_eq!(found(&p), want);
    assert_eq!(found(&in_process(&p)), want);
    assert_eq!(
        *pc.networks_reads.borrow(),
        [Scan::Whole, Scan::InProcess, Scan::Reuse, Scan::InProcess]
    );
    // Every loaded profile is checked, a site file or not.
    let none = std::path::Path::new("/no/such/pc-profile.toml");
    assert_eq!(load(none, 12).unwrap().networks, Scan::Whole);
}

/// The start's must-have check (Windows glue, not compiled here) leaves the
/// networks out: the script would hold the device's start.
#[test]
fn the_start_does_not_wait_for_the_script() {
    let s = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/run/profile.rs"),
    )
    .unwrap();
    let whole = s.find("Ok(mut p) if whole =>").expect("the start's scan");
    assert!(s[whole..whole + 120].contains("networks::Scan::Off"));
}

/// The service's 10-min check (Windows glue, not compiled here) asks for
/// the stored report: the script's WMI work is not for every 10 min beside
/// live audio.
#[test]
fn the_service_s_check_asks_for_the_stored_report() {
    let s = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/run/profile.rs"),
    )
    .unwrap();
    let child = &s[s.find("fn child_check(").expect("the child's check")..];
    let args = &child[..child.find(".spawn()").unwrap()];
    assert!(args.contains("networks::REUSE_ARG"), "{args}");
}
