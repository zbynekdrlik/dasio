//! Where an instance's Dante device serves: its address, given as
//! `--ip <address>` or `--iface <name>` (dasio#29: the interface's one
//! IPv4 address, the rule dstack's devices use) or as `iface = "<name>"` in
//! the device config, which wins (dtray's settings page writes it,
//! dstack#246), and its control ports and
//! process id, which a config that names none takes from the first free
//! slot, as dsend and dlisten do (dasio#89: beside Audinate's ConMon, which
//! holds 0.0.0.0:8700 and 8800 on a PC with Dante Controller, dstack#200).
//! The decisions are here, portable and tested on every OS; run.rs and the
//! service call them.

use std::net::Ipv4Addr;
use std::path::Path;

use dstack::daemon::{IfAddr, Place, pick_interface};
use dstack::device::DeviceConfig;
use dstack::host::test_run::TestRun;

/// The refusal when the command line gives neither or both of the flags.
pub const ONE_PLACE: &str = "give exactly one of --ip <address> and --iface <interface name>";

/// The refusal when neither the config nor the command line names a place.
pub const NO_PLACE: &str = "give `iface = \"<interface name>\"` in the device config, \
     or exactly one of --ip <address> and --iface <interface name>";

/// The device config's key for the interface the device serves on: dasio's
/// own, not dstack's (dstack's `DeviceConfig` refuses unknown keys, so
/// [`device_config`] takes it out before dstack reads the config).
pub const CONFIG_IFACE: &str = "iface";

/// Where the device's place came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlaceFrom {
    /// `iface` in the device config; the command line names none.
    Config,
    /// `iface` in the device config, which wins over the command line's
    /// `--ip` / `--iface` (a service installed with a flag, its interface
    /// later set in the config).
    ConfigOverFlag,
    /// The command line's `--ip` or `--iface`.
    Flag,
}

/// The `iface` the device config in `text` names, if any: a non-empty
/// string.
pub fn config_iface(text: &str) -> Result<Option<String>, String> {
    let table: toml::Table = text
        .parse()
        .map_err(|e| format!("the config as a TOML table: {e}"))?;
    match table.get(CONFIG_IFACE) {
        None => Ok(None),
        Some(toml::Value::String(name)) if !name.is_empty() => Ok(Some(name.clone())),
        Some(_) => Err(format!(
            "`{CONFIG_IFACE}` in the device config must be a non-empty interface name"
        )),
    }
}

/// The device's place: the config's `iface` (in `config_text`) when it
/// names one, else the command line's (`--ip` or `--iface`, [`parse`]).
pub fn resolve(args: &[String], config_text: &str) -> Result<(Place, PlaceFrom), String> {
    let flagged = args.iter().any(|a| a == "--ip" || a == "--iface");
    match config_iface(config_text)? {
        Some(name) if flagged => Ok((Place::Iface(name), PlaceFrom::ConfigOverFlag)),
        Some(name) => Ok((Place::Iface(name), PlaceFrom::Config)),
        None if flagged => parse(args).map(|p| (p, PlaceFrom::Flag)),
        None => Err(NO_PLACE.into()),
    }
}

/// The device's place from `--ip <address>` or `--iface <name>` in `args`:
/// exactly one of the two, once.
pub fn parse(args: &[String]) -> Result<Place, String> {
    let mut found = None;
    for (i, flag) in args.iter().enumerate() {
        if flag != "--ip" && flag != "--iface" {
            continue;
        }
        let value = args
            .get(i + 1)
            .filter(|v| !v.is_empty() && !v.starts_with("--"))
            .ok_or_else(|| format!("{flag} needs a value"))?;
        let place = if flag == "--ip" {
            Place::Ip(
                value
                    .parse()
                    .map_err(|_| format!("--ip {value}: not an IPv4 address"))?,
            )
        } else {
            Place::Iface(value.clone())
        };
        if found.replace(place).is_some() {
            return Err(ONE_PLACE.into());
        }
    }
    found.ok_or_else(|| ONE_PLACE.into())
}

/// The device's address on `place` among `addrs`, dstack's rule
/// ([`pick_interface`], as its own start applies it): the named
/// interface's one IPv4 address, or the given address when an interface
/// holds it; none, several, or one the Dante network cannot reach
/// (loopback, unspecified) is refused.
///
/// A named interface whose address is link-local (169.254.0.0/16) has none
/// yet unless `link_local_ok`: Windows puts one on a DHCP NIC until the
/// lease comes, and a device started on it stays unreachable (dsg,
/// 15.11.2026, dasio#121). The service passes `link_local_ok` once it has
/// waited [`LINK_LOCAL_AFTER`]: a Dante network without DHCP runs on
/// link-local addresses. An address the operator named (`--ip`) is kept,
/// link-local or not.
pub fn address_in(
    place: &Place,
    addrs: &[IfAddr],
    link_local_ok: bool,
) -> Result<Ipv4Addr, String> {
    let ip = pick_interface(place, addrs)
        .map(|a| a.ip)
        .map_err(|e| match place {
            Place::Iface(name) => format!("the interface {name:?}: {e}"),
            Place::Ip(ip) => format!("{ip}: {e}"),
        })?;
    match place {
        Place::Iface(name) if ip.is_link_local() && !link_local_ok => Err(format!(
            "the interface {name:?}: only its link-local address {ip} \
             (DHCP has not answered yet; taken after {} s without a lease)",
            LINK_LOCAL_AFTER.as_secs()
        )),
        _ => Ok(ip),
    }
}

/// While the device runs: the address its place gives now, when that is
/// another address than the one it runs on (dasio#287). alex-nb,
/// 11.12.2026: the USB NIC came up after the 60 s wait with only its
/// link-local address, the device took it, and the DHCP lease that came
/// later never reached it: the keys were silent until a manual restart. A
/// link-local address is never an address to move to (a network without
/// DHCP keeps the one it runs on), and an interface with no address now
/// gives none (a replug: the device keeps waiting on its own).
pub fn moved_to(place: &Place, running: Ipv4Addr, addrs: &[IfAddr]) -> Option<Ipv4Addr> {
    let Place::Iface(name) = place else {
        return None;
    };
    // The interface's routable addresses: one is the move target; none
    // (a replug, link-local only) or several (a fresh start refuses an
    // interface with several addresses too, so a restart would only wait)
    // give no move.
    let mut routable = addrs
        .iter()
        .filter(|a| &a.name == name && !a.ip.is_link_local());
    match (routable.next(), routable.next()) {
        (Some(a), None) if a.ip != running => Some(a.ip),
        _ => None,
    }
}

/// How long the service waits for a DHCP lease before it takes a named
/// interface's link-local address (a Dante network without DHCP).
pub const LINK_LOCAL_AFTER: std::time::Duration = std::time::Duration::from_secs(60);

/// [`address_in`] as a TEST RUN takes it (dstack's `host::test_run`,
/// dasio#167): with `DSTACK_TEST_LOOPBACK=1` (this workspace's
/// `.cargo/config.toml` sets it for every process cargo runs) a loopback
/// `--ip` is the device's address, as dstack's own start serves it, and
/// any other address an interface holds is refused unless
/// `DSTACK_LIVE_TEST=1`, so no test device's mDNS, info or heartbeat
/// multicast reaches a real network. Outside a test run (production: the
/// service and `dasio run` on a PC) it is [`address_in`] unchanged.
pub fn address_for(
    run: TestRun,
    place: &Place,
    addrs: &[IfAddr],
    link_local_ok: bool,
) -> Result<Ipv4Addr, String> {
    if let Some(lo) = run.loopback(place) {
        return Ok(lo.ip);
    }
    let ip = address_in(place, addrs, link_local_ok)?;
    // `admit` judges the found address only: the interface's name and
    // netmask play no part.
    run.admit(IfAddr {
        name: String::new(),
        ip,
        netmask: Ipv4Addr::UNSPECIFIED,
    })
    .map(|_| ip)
    .map_err(|e| format!("{ip}: {e}"))
}

/// [`address_for`] on this box's interfaces now, for this process's test
/// run (an interface at boot may have no address yet: the service asks
/// again).
pub fn address(place: &Place, link_local_ok: bool) -> Result<Ipv4Addr, String> {
    let addrs = dstack::host::interfaces()
        .map_err(|e| format!("the box's interfaces could not be read: {e}"))?;
    address_for(TestRun::from_env(), place, &addrs, link_local_ok)
}

/// The device config's keys that set its control ports and process id.
pub const SLOT_KEYS: [&str; 4] = ["arc_port", "cmc_port", "flows_port", "process_id"];

/// A device's control ports (ARC, CMC, flow control) and process id.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Slot {
    pub arc: u16,
    pub cmc: u16,
    pub flows: u16,
    pub process_id: u16,
}

/// Where a device's control ports and process id came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SlotFrom {
    /// The config names at least one of [`SLOT_KEYS`]: it is kept as
    /// written (the stack's default for any key it leaves out).
    Config,
    /// The config names none: the slot of last time or the first free one,
    /// written into it.
    Picked,
    /// The config names none and no slot was free: the stack's defaults
    /// (the start then names the port it cannot bind).
    Defaults,
}

/// The device config in `text`, with dstack's checks: as written when it
/// names any of [`SLOT_KEYS`] (explicit ports win); else with the slot
/// `pick` gives for the device's state file (`slots::pick` on its address:
/// the slot it had last time, else the first free one), or dstack's
/// defaults when it gives none. `pick` runs only for a config that names
/// none and passes the checks as written; a picked slot the checks refuse
/// is named in the error.
pub fn device_config(
    text: &str,
    pick: impl FnOnce(&Path) -> Option<Slot>,
) -> Result<(DeviceConfig, SlotFrom), String> {
    let mut table: toml::Table = match text.parse() {
        Ok(table) => table,
        // Not TOML: dstack's own error names the file's line.
        Err(e) => {
            DeviceConfig::from_toml(text).map_err(|e| e.to_string())?;
            return Err(format!("the config as a TOML table: {e}"));
        }
    };
    // dasio's own `iface`, `[bridge]` and `pc_only` (crate::kind) out:
    // dstack refuses keys it does not know.
    let iface = table.remove(CONFIG_IFACE).is_some();
    let bridge = table.remove(crate::kind::CONFIG_BRIDGE).is_some();
    let pc_only = table.remove(crate::kind::CONFIG_PC_ONLY).is_some();
    let own = iface || bridge || pc_only;
    let without_own;
    let text = if own {
        without_own = toml::to_string(&table).map_err(|e| format!("the config: {e}"))?;
        without_own.as_str()
    } else {
        text
    };
    // As written first: its errors name the file's own lines.
    let written = DeviceConfig::from_toml(text).map_err(|e| e.to_string())?;
    if SLOT_KEYS.iter().any(|k| table.contains_key(*k)) {
        return Ok((written, SlotFrom::Config));
    }
    let Some(slot) = pick(&written.state_file) else {
        return Ok((written, SlotFrom::Defaults));
    };
    for (key, value) in SLOT_KEYS
        .into_iter()
        .zip([slot.arc, slot.cmc, slot.flows, slot.process_id])
    {
        table.insert(key.into(), toml::Value::Integer(i64::from(value)));
    }
    let named = format!(
        "the free slot picked for it (arc_port {}, cmc_port {}, flows_port {}, process_id {})",
        slot.arc, slot.cmc, slot.flows, slot.process_id
    );
    let picked = toml::to_string(&table).map_err(|e| format!("{named}: {e}"))?;
    DeviceConfig::from_toml(&picked)
        .map(|c| (c, SlotFrom::Picked))
        .map_err(|e| format!("{named}: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    const DEVICE: &str = include_str!("../../../config/test-dante-device.toml");

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn the_address_comes_from_ip_or_iface() {
        assert_eq!(
            parse(&args(&["run", "--instance", "1", "--ip", "10.77.7.232"])),
            Ok(Place::Ip(Ipv4Addr::new(10, 77, 7, 232)))
        );
        assert_eq!(
            parse(&args(&["service", "--iface", "Ethernet 2", "--log", "x"])),
            Ok(Place::Iface("Ethernet 2".into()))
        );
    }

    #[test]
    fn neither_both_or_twice_is_refused() {
        assert_eq!(
            parse(&args(&["run", "--instance", "1"])),
            Err(ONE_PLACE.into())
        );
        assert_eq!(
            parse(&args(&["run", "--ip", "10.0.0.1", "--iface", "eth0"])),
            Err(ONE_PLACE.into())
        );
        assert_eq!(
            parse(&args(&["run", "--iface", "eth0", "--iface", "eth1"])),
            Err(ONE_PLACE.into())
        );
        assert_eq!(
            parse(&args(&["run", "--ip", "10.0.0.1", "--ip", "10.0.0.1"])),
            Err(ONE_PLACE.into())
        );
    }

    #[test]
    fn a_missing_or_bad_value_is_refused() {
        assert_eq!(
            parse(&args(&["run", "--ip", "10.0.0"])),
            Err("--ip 10.0.0: not an IPv4 address".into())
        );
        assert_eq!(
            parse(&args(&["run", "--iface"])),
            Err("--iface needs a value".into())
        );
        assert_eq!(
            parse(&args(&["run", "--iface", "--log", "x"])),
            Err("--iface needs a value".into())
        );
        assert_eq!(
            parse(&args(&["run", "--ip", ""])),
            Err("--ip needs a value".into())
        );
    }

    fn addrs() -> Vec<IfAddr> {
        vec![
            IfAddr {
                name: "Ethernet 2".into(),
                ip: Ipv4Addr::new(10, 77, 7, 232),
                netmask: Ipv4Addr::new(255, 255, 255, 0),
            },
            IfAddr {
                name: "Wi-Fi".into(),
                ip: Ipv4Addr::new(192, 168, 1, 5),
                netmask: Ipv4Addr::new(255, 255, 255, 0),
            },
        ]
    }

    #[test]
    fn an_interface_name_gives_its_address() {
        assert_eq!(
            address_in(&Place::Iface("Ethernet 2".into()), &addrs(), false),
            Ok(Ipv4Addr::new(10, 77, 7, 232))
        );
        assert_eq!(
            address_in(&Place::Iface("Wi-Fi".into()), &addrs(), false),
            Ok(Ipv4Addr::new(192, 168, 1, 5))
        );
    }

    #[test]
    fn an_unknown_interface_is_refused_and_named() {
        let e = address_in(&Place::Iface("Ethernet 9".into()), &addrs(), false).unwrap_err();
        assert!(e.starts_with("the interface \"Ethernet 9\": "), "{e}");
    }

    #[test]
    fn an_address_must_be_one_an_interface_holds() {
        let ip = Ipv4Addr::new(10, 77, 7, 232);
        assert_eq!(address_in(&Place::Ip(ip), &addrs(), false), Ok(ip));
        let e = address_in(&Place::Ip(Ipv4Addr::new(10, 77, 7, 9)), &addrs(), false).unwrap_err();
        assert!(e.starts_with("10.77.7.9: "), "{e}");
        // No interface of this box holds a documentation address.
        assert!(address(&Place::Ip(Ipv4Addr::new(192, 0, 2, 1)), false).is_err());
    }

    #[test]
    fn an_interface_with_only_its_link_local_address_has_none_yet() {
        // dsg, 15.11.2026 (dasio#121): at boot, before DHCP answered,
        // Windows put APIPA on the NIC and the device ran on it.
        let apipa = Ipv4Addr::new(169, 254, 39, 11);
        let boot = vec![IfAddr {
            name: "Ethernet".into(),
            ip: apipa,
            netmask: Ipv4Addr::new(255, 255, 0, 0),
        }];
        let e = address_in(&Place::Iface("Ethernet".into()), &boot, false).unwrap_err();
        assert!(e.starts_with("the interface \"Ethernet\": "), "{e}");
        assert!(e.contains("link-local"), "{e}");
        // An address the operator named is theirs to choose.
        assert_eq!(address_in(&Place::Ip(apipa), &boot, false), Ok(apipa));
        // A network without DHCP: after the wait, the link-local address
        // is the device's (the service's call once LINK_LOCAL_AFTER passed).
        assert_eq!(
            address_in(&Place::Iface("Ethernet".into()), &boot, true),
            Ok(apipa)
        );
        // Once DHCP answers, the interface's address is the device's.
        let leased = vec![IfAddr {
            name: "Ethernet".into(),
            ip: Ipv4Addr::new(10, 77, 7, 108),
            netmask: Ipv4Addr::new(255, 255, 255, 0),
        }];
        assert_eq!(
            address_in(&Place::Iface("Ethernet".into()), &leased, false),
            Ok(Ipv4Addr::new(10, 77, 7, 108))
        );
    }

    #[test]
    fn a_device_on_link_local_moves_to_the_lease_that_came_later() {
        // alex-nb, 11.12.2026 (dasio#287): the device ran on 169.254.252.68
        // and DHCP gave 10.77.7.109 afterwards.
        let iface = Place::Iface("Ethernet 4".into());
        let apipa = Ipv4Addr::new(169, 254, 252, 68);
        let lease = Ipv4Addr::new(10, 77, 7, 109);
        let one = |ip| {
            vec![IfAddr {
                name: "Ethernet 4".into(),
                ip,
                netmask: Ipv4Addr::new(255, 255, 0, 0),
            }]
        };
        assert_eq!(moved_to(&iface, apipa, &one(lease)), Some(lease));
        // Still only the link-local address: nothing to move to.
        assert_eq!(moved_to(&iface, apipa, &one(apipa)), None);
        // The address it runs on: no move.
        assert_eq!(moved_to(&iface, lease, &one(lease)), None);
        // A new lease after a replug: the new address.
        let other = Ipv4Addr::new(10, 77, 7, 120);
        assert_eq!(moved_to(&iface, lease, &one(other)), Some(other));
        // A routable device whose NIC fell back to link-local keeps its own.
        assert_eq!(moved_to(&iface, lease, &one(apipa)), None);
        // The interface gone: no move.
        assert_eq!(moved_to(&iface, lease, &[]), None);
        // An address the operator named never moves.
        assert_eq!(moved_to(&Place::Ip(apipa), apipa, &one(apipa)), None);
        // The lease beside the link-local address on one interface: the
        // lease (Windows can hold both for a moment).
        let both = [one(apipa), one(lease)].concat();
        assert_eq!(moved_to(&iface, apipa, &both), Some(lease));
        // Two routable addresses: not this watch's call.
        let two = [one(lease), one(other)].concat();
        assert_eq!(moved_to(&iface, apipa, &two), None);
        let third = Ipv4Addr::new(10, 77, 7, 130);
        assert_eq!(moved_to(&iface, third, &two), None);
        // Another interface's lease is not the device's.
        let wifi = vec![IfAddr {
            name: "Wi-Fi".into(),
            ip: Ipv4Addr::new(10, 77, 9, 177),
            netmask: Ipv4Addr::new(255, 255, 255, 0),
        }];
        assert_eq!(moved_to(&iface, apipa, &[one(apipa), wifi].concat()), None);
    }

    /// A test run (`DSTACK_TEST_LOOPBACK=1`), live (`DSTACK_LIVE_TEST=1`)
    /// or not.
    fn test_run(live: bool) -> TestRun {
        TestRun {
            loopback: true,
            live,
        }
    }

    #[test]
    fn a_test_run_serves_on_loopback_and_refuses_a_site_address() {
        // dasio#167: the e2e devices on 127.0.0.1, as dstack's start
        // serves them in a test run; no interface lookup holds loopback.
        assert_eq!(
            address_for(test_run(false), &Place::Ip(Ipv4Addr::LOCALHOST), &[], false),
            Ok(Ipv4Addr::LOCALHOST)
        );
        assert_eq!(
            address_for(test_run(true), &Place::Ip(Ipv4Addr::LOCALHOST), &[], false),
            Ok(Ipv4Addr::LOCALHOST)
        );
        // An address the box holds: refused in a test run, before any bind.
        let site = Ipv4Addr::new(10, 77, 7, 232);
        assert_eq!(
            address_for(test_run(false), &Place::Ip(site), &addrs(), false),
            Err(format!(
                "10.77.7.232: {}",
                dstack::host::test_run::SITE_REFUSED
            ))
        );
        assert_eq!(
            address_for(
                test_run(false),
                &Place::Iface("Wi-Fi".into()),
                &addrs(),
                false
            ),
            Err(format!(
                "192.168.1.5: {}",
                dstack::host::test_run::SITE_REFUSED
            ))
        );
        // An explicitly live test may take it.
        assert_eq!(
            address_for(test_run(true), &Place::Ip(site), &addrs(), false),
            Ok(site)
        );
        // A place the box does not hold is judged as in production.
        let e = address_for(
            test_run(false),
            &Place::Ip(Ipv4Addr::new(10, 77, 7, 9)),
            &addrs(),
            false,
        )
        .unwrap_err();
        assert!(e.starts_with("10.77.7.9: "), "{e}");
        assert!(!e.contains("DSTACK_TEST_LOOPBACK"), "{e}");
    }

    #[test]
    fn outside_a_test_run_the_address_is_the_production_lookup_s() {
        let prod = TestRun::default();
        let site = Ipv4Addr::new(10, 77, 7, 232);
        assert_eq!(
            address_for(prod, &Place::Ip(site), &addrs(), false),
            Ok(site)
        );
        let lo = vec![IfAddr {
            name: "lo".into(),
            ip: Ipv4Addr::LOCALHOST,
            netmask: Ipv4Addr::new(255, 0, 0, 0),
        }];
        assert_eq!(
            address_for(prod, &Place::Ip(Ipv4Addr::LOCALHOST), &lo, false),
            address_in(&Place::Ip(Ipv4Addr::LOCALHOST), &lo, false)
        );
        assert!(address_for(prod, &Place::Ip(Ipv4Addr::LOCALHOST), &lo, false).is_err());
        // A live flag alone is no test run.
        let live_only = TestRun {
            loopback: false,
            live: true,
        };
        assert!(address_for(live_only, &Place::Ip(Ipv4Addr::LOCALHOST), &lo, false).is_err());
    }

    #[test]
    fn a_loopback_or_unspecified_address_is_refused() {
        let lo = vec![IfAddr {
            name: "lo".into(),
            ip: Ipv4Addr::LOCALHOST,
            netmask: Ipv4Addr::new(255, 0, 0, 0),
        }];
        assert!(address_in(&Place::Ip(Ipv4Addr::LOCALHOST), &lo, false).is_err());
        assert!(address_in(&Place::Iface("lo".into()), &lo, false).is_err());
        assert!(address_in(&Place::Ip(Ipv4Addr::UNSPECIFIED), &addrs(), false).is_err());
    }

    const SLOT_1: Slot = Slot {
        arc: 4441,
        cmc: 8801,
        flows: 4456,
        process_id: 1,
    };

    fn slot_of(c: &DeviceConfig) -> Slot {
        Slot {
            arc: c.arc_port,
            cmc: c.cmc_port,
            flows: c.flows_port,
            process_id: c.process_id,
        }
    }

    #[test]
    fn a_config_without_ports_takes_the_picked_slot() {
        let written = DeviceConfig::from_toml(DEVICE).unwrap();
        let (cfg, from) = device_config(DEVICE, |state| {
            // The device's slot is kept beside its state (dstack 1.5.0).
            assert_eq!(state, written.state_file);
            Some(SLOT_1)
        })
        .unwrap();
        assert_eq!(from, SlotFrom::Picked);
        assert_eq!(slot_of(&cfg), SLOT_1);
        // The rest of the config is as written.
        assert_eq!(cfg.name, written.name);
        assert_eq!(cfg.rx, written.rx);
        assert_eq!(cfg.tx, written.tx);
        assert_eq!(cfg.latency_ns, written.latency_ns);
    }

    #[test]
    fn explicit_ports_are_kept_and_nothing_is_picked() {
        for key in SLOT_KEYS {
            let text = format!("{key} = 7\n{DEVICE}");
            let (cfg, from) = device_config(&text, |_| panic!("picked for {key}")).unwrap();
            assert_eq!(from, SlotFrom::Config);
            let written = DeviceConfig::from_toml(&text).unwrap();
            assert_eq!(slot_of(&cfg), slot_of(&written), "{key}");
        }
    }

    #[test]
    fn no_free_slot_keeps_the_stack_s_defaults() {
        let (cfg, from) = device_config(DEVICE, |_| None).unwrap();
        assert_eq!(from, SlotFrom::Defaults);
        assert_eq!(
            slot_of(&cfg),
            Slot {
                arc: 4440,
                cmc: 8800,
                flows: 4455,
                process_id: 0
            }
        );
    }

    #[test]
    fn the_picked_config_passes_dstack_s_checks() {
        // RX ports from 4456: clear of the defaults (4455 the last), not of
        // slot 1's flow control (4456). The picked slot is refused, as it
        // would be written by hand.
        let text = format!("rx_port_base = 4456\n{DEVICE}");
        assert!(DeviceConfig::from_toml(&text).is_ok());
        let e = device_config(&text, |_| Some(SLOT_1)).unwrap_err();
        assert!(e.contains("rx_port_base"), "{e}");
        let named = "the free slot picked for it \
                     (arc_port 4441, cmc_port 8801, flows_port 4456, process_id 1): ";
        assert!(e.starts_with(named), "{e}");
    }

    #[test]
    fn a_broken_config_is_refused_without_a_pick() {
        let e = device_config("name = ", |_| panic!("picked")).unwrap_err();
        assert!(e.starts_with("device config: "), "{e}");
        // TOML, but not a device config as written: refused before a pick.
        let text = format!("timing = \"fast\"\n{DEVICE}");
        let e = device_config(&text, |_| panic!("picked")).unwrap_err();
        assert!(e.starts_with("device config: "), "{e}");
    }

    #[test]
    fn the_config_s_iface_wins_over_the_command_line() {
        let text = format!("iface = \"Ethernet 3\"\n{DEVICE}");
        assert_eq!(
            resolve(&args(&["service", "--instance", "1"]), &text),
            Ok((Place::Iface("Ethernet 3".into()), PlaceFrom::Config))
        );
        assert_eq!(
            resolve(&args(&["service", "--ip", "10.77.7.232"]), &text),
            Ok((Place::Iface("Ethernet 3".into()), PlaceFrom::ConfigOverFlag))
        );
        assert_eq!(
            resolve(&args(&["service", "--iface", "Ethernet 2"]), &text),
            Ok((Place::Iface("Ethernet 3".into()), PlaceFrom::ConfigOverFlag))
        );
    }

    #[test]
    fn without_the_config_s_iface_the_flags_decide() {
        assert_eq!(
            resolve(&args(&["run", "--iface", "Ethernet 2"]), DEVICE),
            Ok((Place::Iface("Ethernet 2".into()), PlaceFrom::Flag))
        );
        assert_eq!(
            resolve(&args(&["run", "--instance", "1"]), DEVICE),
            Err(NO_PLACE.into())
        );
        assert_eq!(
            resolve(
                &args(&["run", "--ip", "10.0.0.1", "--iface", "eth0"]),
                DEVICE
            ),
            Err(ONE_PLACE.into())
        );
    }

    #[test]
    fn a_bad_config_iface_is_refused() {
        for bad in ["iface = \"\"", "iface = 3", "iface = [\"a\"]"] {
            let text = format!("{bad}\n{DEVICE}");
            let e = resolve(&args(&["run", "--iface", "eth0"]), &text).unwrap_err();
            assert!(e.contains("non-empty interface name"), "{bad}: {e}");
        }
        assert!(config_iface("name = ").is_err());
    }

    #[test]
    fn dstack_reads_the_config_without_dasio_s_iface() {
        let text = format!("iface = \"Ethernet 3\"\n{DEVICE}");
        // dstack alone refuses the key it does not know ...
        assert!(DeviceConfig::from_toml(&text).is_err());
        // ... device_config takes it out and keeps everything else.
        let (cfg, from) = device_config(&text, |_| Some(SLOT_1)).unwrap();
        assert_eq!(from, SlotFrom::Picked);
        let written = DeviceConfig::from_toml(DEVICE).unwrap();
        assert_eq!(cfg.name, written.name);
        assert_eq!(cfg.rx, written.rx);
        assert_eq!(cfg.tx, written.tx);
        assert_eq!(slot_of(&cfg), SLOT_1);
        // With explicit ports too.
        let text = format!("iface = \"Ethernet 3\"\narc_port = 7\n{DEVICE}");
        let (cfg, from) = device_config(&text, |_| panic!("picked")).unwrap();
        assert_eq!(from, SlotFrom::Config);
        assert_eq!(cfg.arc_port, 7);
    }

    #[test]
    fn dstack_reads_the_config_without_the_key_of_an_instance_for_the_pc_only() {
        let text = format!("pc_only = true\n{DEVICE}");
        assert!(DeviceConfig::from_toml(&text).is_err());
        assert_eq!(
            crate::kind::kind(&text),
            Ok(crate::kind::Kind::PcOnly),
            "dasio reads it from the same text"
        );
        let (cfg, _) = device_config(&text, |_| None).unwrap();
        assert_eq!(cfg.name, DeviceConfig::from_toml(DEVICE).unwrap().name);
    }

    #[test]
    fn dstack_reads_the_config_without_dasio_s_bridge_table() {
        // The per-direction targets and the converter length (dasio#120)
        // are dasio's keys too.
        let bridge = "[bridge]\ndriver = \"Test ASIO\"\nto_asio = [1, 2]\n\
                      to_asio_app_buffer_ns = 1333333\nfrom_asio_app_buffer_ns = 1666666\n\
                      converter_taps = 48\n";
        let written = DeviceConfig::from_toml(DEVICE).unwrap();
        // The table alone, then beside `iface` (dasio#106).
        for text in [
            format!("{DEVICE}\n{bridge}"),
            format!("iface = \"Ethernet 3\"\n{DEVICE}\n{bridge}"),
        ] {
            assert!(DeviceConfig::from_toml(&text).is_err());
            // dasio's kind reads them from the same text.
            match crate::kind::kind(&text) {
                Ok(crate::kind::Kind::Bridge(b)) => assert_eq!(b.converter_taps, Some(48)),
                other => panic!("{other:?}"),
            }
            let (cfg, from) = device_config(&text, |_| Some(SLOT_1)).unwrap();
            assert_eq!(from, SlotFrom::Picked);
            assert_eq!(cfg.name, written.name);
            assert_eq!(cfg.rx, written.rx);
            assert_eq!(cfg.tx, written.tx);
            assert_eq!(slot_of(&cfg), SLOT_1);
        }
    }
}
