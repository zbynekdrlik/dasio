//! The PC's networks (dasio#298, owner 16.12.2026): whether the Dante leg's
//! firewall, its VLAN and the LAN self-heal are there.
//!
//! The truth is dstack's: its own `dante-leg.ps1` (shipped beside dasio.exe
//! from the pinned dstack version, never a copy of its rules here) says
//! what differs, `-Mode check` on a two-network PC, `-Mode mdns-cap-check`
//! on a one-network one, and dasio reports its lines. Two networks or one
//! is read from the PC ([`legs`]), never configured.
//!
//! Every finding is a warning, never a must-have: a missing firewall rule
//! must not silence the hall. Check only: dstack sets the network up, and a
//! repair on a live PC can cut it off. `install.ps1` refuses a two-network
//! PC without the firewall group ([`install_verdict`]).
//!
//! The script is one PowerShell process, run in the check's child process:
//! always by [`Scan::Whole`], rarely by the service's [`Scan::Reuse`], which
//! repeats the last report in between ([`stored`]). The firewall profiles and
//! the group's presence are read from the registry by every check, so either
//! gone is named within 10 min.
//! A bridge checks in its media process
//! ([`Scan::InProcess`]), which starts none (dasio#106): there the firewall
//! profiles, the group's presence, the VLAN and the task's presence are
//! read from the registry and the disk.
//!
//! This part is portable and tested everywhere; reading the PC is
//! `windows/networks.rs`.

use std::net::Ipv4Addr;

use dstack::daemon::Place;
use serde::{Deserialize, Serialize};

use super::{Problem, Profile, Reader, Value};

pub mod stored;

/// dstack's script, beside dasio.exe (`tools/windows/dante-leg.ps1` of the
/// pinned dstack; CI puts it into the bundle).
pub const LEG_SCRIPT: &str = "dante-leg.ps1";
/// The script's firewall rule group (`$script:Group`).
pub const LEG_GROUP: &str = "dstack Dante leg";
/// The scheduled task of dstack's `lan-selfheal.ps1` (`$script:TaskName`).
pub const SELF_HEAL_TASK: &str = "dstack LAN self-heal";
/// `dasio pc-profile check`'s argument for [`Scan::Reuse`], given by the
/// service's 10-min check.
pub const REUSE_ARG: &str = "--reuse-leg-report";
/// The longest the script may run; past it the process is ended.
pub const LEG_LIMIT_S: u32 = 60;

/// What PowerShell runs: the script, then the self-heal task's state. The
/// script's path, its mode, the adapter and the task come in environment
/// variables, so no name is ever parsed as PowerShell. [`parse_leg`] reads
/// the `DASIO ` lines.
pub const LEG_COMMAND: &str = "\
[Console]::OutputEncoding = New-Object System.Text.UTF8Encoding $false; \
try { & $env:DASIO_LEG_SCRIPT -Mode $env:DASIO_LEG_MODE -InterfaceAlias $env:DASIO_LEG_ADAPTER; \
'DASIO exit ' + $LASTEXITCODE } catch { 'DASIO failed ' + $_.Exception.Message }; \
if ($env:DASIO_LEG_TASK) { \
try { 'DASIO task ' + (Get-ScheduledTask -TaskName $env:DASIO_LEG_TASK -TaskPath '\\' -ErrorAction Stop).State } \
catch { 'DASIO task-failed ' + $_.Exception.Message } }";

/// How much of the networks a check reads.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Scan {
    /// Nothing: a profile not loaded for a check, and the start's
    /// must-have check (no finding here is must-have, and the script would
    /// hold the device's start for seconds).
    #[default]
    Off,
    /// Without a process: the bridge's check.
    InProcess,
    /// With dstack's script, its last report repeated while it stands
    /// ([`stored`]): the service's check.
    Reuse,
    /// With dstack's script run now.
    Whole,
}

/// Whether the PC's LAN is on another adapter than Dante.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Legs {
    /// Dante and the LAN share one adapter: the mDNS cap only (the
    /// group's Block rules would cut the LAN; [`left_over`] names them).
    One,
    /// Dante on a leg of its own: the whole firewall group.
    Two,
}

impl Legs {
    /// The script's check for such a PC.
    pub fn mode(self) -> &'static str {
        match self {
            Legs::One => "mdns-cap-check",
            Legs::Two => "check",
        }
    }
}

/// An adapter holding an IPv4 default route.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DefaultRoute {
    pub if_index: u32,
    /// Ethernet or Wi-Fi by its interface type: a VPN's tunnel may hold a
    /// default route on a one-network PC too, and is no LAN.
    pub lan: bool,
}

/// Two networks when the Dante adapter `dante` is a VLAN adapter (`vlan`
/// not 0), or another LAN adapter holds a default route; one when `dante`
/// itself holds it. An error when neither can be told.
pub fn legs(
    dante: u32,
    vlan: Result<u16, String>,
    routes: &[DefaultRoute],
) -> Result<Legs, String> {
    if matches!(vlan, Ok(id) if id != 0) || routes.iter().any(|r| r.lan && r.if_index != dante) {
        return Ok(Legs::Two);
    }
    vlan?;
    if routes.iter().any(|r| r.if_index == dante) {
        return Ok(Legs::One);
    }
    Err("no Ethernet or Wi-Fi adapter holds a default route".into())
}

/// What the script's process said.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LegReport {
    /// Its exit code, or why it ended without one (it threw).
    pub exit: Result<i32, String>,
    /// Its `ERROR ` lines, without the word.
    pub errors: Vec<String>,
    /// The self-heal task's state (`Running`, `Ready`, `Disabled`), or why
    /// it is unreadable; `None` when not asked or not answered.
    pub task: Option<Result<String, String>>,
}

/// The report in `stdout` of [`LEG_COMMAND`]; an error when the script's
/// result is not in it (`ended` then says how the process ended).
pub fn parse_leg(stdout: &str, ended: &str) -> Result<LegReport, String> {
    let mut exit = None;
    let mut errors = Vec::new();
    let mut task = None;
    for line in stdout
        .lines()
        .map(|l| l.trim_start_matches('\u{feff}').trim())
    {
        if let Some(e) = line.strip_prefix("ERROR ") {
            errors.push(e.to_string());
        } else if let Some(n) = line.strip_prefix("DASIO exit ") {
            exit = Some(n.parse().map_err(|_| format!("its exit code reads {n:?}")));
        } else if let Some(e) = line.strip_prefix("DASIO failed ") {
            exit = Some(Err(e.to_string()));
        } else if let Some(s) = line.strip_prefix("DASIO task ") {
            task = Some(Ok(s.to_string()));
        } else if let Some(e) = line.strip_prefix("DASIO task-failed ") {
            task = Some(Err(e.to_string()));
        }
    }
    let exit = exit.ok_or_else(|| format!("no result ({ended})"))?;
    Ok(LegReport { exit, errors, task })
}

/// One Dante adapter's networks as read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Networks {
    /// The Dante adapter's name.
    pub adapter: String,
    pub legs: Result<Legs, String>,
    /// Whether audio has a route through the filter, the start's own rule
    /// (`kernel_tx`): the VLAN ID, the NIC below the VLAN adapter and its
    /// `*PriorityVLANTag`. Read on a two-network PC only.
    pub route: Result<(), String>,
    /// The Windows firewall profiles that are off.
    pub profiles_off: Result<Vec<String>, String>,
    /// The active Block rules of [`LEG_GROUP`].
    pub group_rules: Result<usize, String>,
    /// The programs of [`asked_about`] the Windows firewall does not let
    /// in ([`shut_by`]); empty where only an address is asked for
    /// (install.ps1, before it writes the rules).
    pub shut_out: Result<Vec<String>, String>,
    /// Whether the [`SELF_HEAL_TASK`] exists.
    pub self_heal: Result<bool, String>,
    /// The script's report, or why there is none; `None` when the scan
    /// starts no process.
    pub leg: Option<Result<LegReport, String>>,
}

const WHY: &str = "dstack's two-networks standard (docs/two-networks.md), dasio#298";

fn problem(what: String, found: String, want: &str) -> Problem {
    Problem {
        what,
        found: clip(&found),
        want: want.into(),
        why: WHY.into(),
        must: false,
    }
}

/// The most characters of one finding: a rule that differs prints its
/// whole port list twice.
const CLIP: usize = 300;

fn clip(s: &str) -> String {
    match s.char_indices().nth(CLIP) {
        Some((at, _)) => format!("{}...", &s[..at]),
        None => s.to_string(),
    }
}

/// What differs on a PC with these networks.
pub fn problems(n: &Networks) -> Vec<Problem> {
    let mut out = Vec::new();
    let two = matches!(n.legs, Ok(Legs::Two));
    let adapter = &n.adapter;
    if let Err(e) = &n.legs {
        out.push(problem(
            format!("the networks of '{adapter}'"),
            format!(
                "cannot tell one network from two ({e}): the Dante leg's firewall is not checked"
            ),
            "a default route on the PC's LAN",
        ));
    }
    if two && let Err(e) = &n.route {
        out.push(problem(
            format!("the VLAN of '{adapter}'"),
            e.clone(),
            "a route for Dante's frames through dasio's filter",
        ));
    }
    if let Some(leg) = &n.leg {
        let mode = n.legs.as_ref().map_or(Legs::One, |l| *l).mode();
        let mut say = |found: String| {
            out.push(problem(
                format!("{LEG_SCRIPT} -Mode {mode} on '{adapter}'"),
                found,
                "what dstack's script installs",
            ));
        };
        match leg {
            Err(e) => say(format!("not checked: {e}")),
            Ok(LegReport { exit: Err(e), .. }) => say(format!("not checked: {e}")),
            Ok(LegReport { errors, .. }) => errors.iter().cloned().for_each(say),
        }
    }
    if two {
        out.extend(firewall(n));
        out.extend(self_heal(n));
    }
    out
}

/// A script's report as it is kept and reported, with the profiles and the
/// group as read at its run: without the lines [`firewall`] says itself
/// (said twice otherwise, and a kept line would outlive the repair), and
/// with one for a failure that gave none.
pub fn settle(
    mut report: LegReport,
    profiles_off: &Result<Vec<String>, String>,
    group_rules: &Result<usize, String>,
) -> LegReport {
    if let Ok(code) = report.exit
        && code != 0
        && report.errors.is_empty()
    {
        report
            .errors
            .push(format!("exit {code} with no reason given"));
    }
    let off = profiles_off.as_deref().unwrap_or_default();
    // Without the group every rule is missing too, one line each.
    let gone = *group_rules == Ok(0);
    report.errors.retain(|e| {
        let profile = off
            .iter()
            .any(|p| e.starts_with(&format!("the firewall profile '{p}' is off")));
        let group = gone && (e.starts_with("the group holds ") || e.starts_with('\''));
        !profile && !group
    });
    report
}

/// The firewall of a two-network PC as dasio reads it itself, at every
/// check.
fn firewall(n: &Networks) -> Vec<Problem> {
    let mut out = Vec::new();
    let off = match &n.profiles_off {
        Ok(off) if off.is_empty() => None,
        Ok(off) => Some(format!("off: {}", off.join(", "))),
        Err(e) => Some(format!("unreadable ({e})")),
    };
    if let Some(found) = off {
        out.push(problem(
            "the Windows firewall profiles".into(),
            found,
            "every profile on: a rule does nothing in one that is off",
        ));
    }
    let group = match &n.group_rules {
        Ok(0) => Some("no active Block rule".to_string()),
        Ok(_) => None,
        Err(e) => Some(format!("unreadable ({e})")),
    };
    if let Some(found) = group {
        out.push(problem(
            format!("the firewall group '{LEG_GROUP}'"),
            found,
            "the group of dstack's dante-leg.ps1",
        ));
    }
    out
}

/// What a second network left behind on a PC with one: the group's Block
/// rules cut such a PC off from everything but Dante and a few ports (dsg
/// had no internet and no DNS for 24 days, dasio#325). The group and the
/// task are the PC's, so every instance's adapter must say one network.
/// Named only: with the LAN's cable out a two-network PC looks the same,
/// and needs them.
fn left_over(networks: &[Result<Networks, String>]) -> Vec<Problem> {
    const GONE: &str = "when the second network is gone for good, not only its cable out";
    let mut out = Vec::new();
    let one = |n: &Result<Networks, String>| matches!(n, Ok(n) if n.legs == Ok(Legs::One));
    let Some(Ok(n)) = networks.first() else {
        return out;
    };
    if !networks.iter().all(one) {
        return out;
    }
    if let Ok(rules @ 1..) = n.group_rules {
        out.push(problem(
            format!("the firewall group '{LEG_GROUP}'"),
            format!("{rules} active Block rules on a PC with one network"),
            // The uninstall takes the mDNS cap along, which one network keeps.
            &format!(
                "none ({LEG_SCRIPT} -Mode uninstall, then -Mode mdns-cap -InterfaceAlias '{}'), {GONE}",
                n.adapter
            ),
        ));
    }
    if n.self_heal == Ok(true) {
        out.push(problem(
            format!("the task '{SELF_HEAL_TASK}'"),
            "there on a PC with one network".into(),
            &format!("none (lan-selfheal.ps1 -Mode uninstall), {GONE}"),
        ));
    }
    out
}

fn self_heal(n: &Networks) -> Option<Problem> {
    let found = match &n.self_heal {
        Err(e) => format!("unreadable ({e})"),
        Ok(false) => "absent".into(),
        Ok(true) => match &n.leg {
            // Not asked, or the script's own line says why there is no
            // answer.
            None | Some(Err(_)) => return None,
            Some(Ok(r)) => match &r.task {
                Some(Ok(state)) if state == "Running" => return None,
                Some(Ok(state)) => format!("state {state}"),
                Some(Err(e)) => format!("state unreadable ({e})"),
                None => "state unreadable (no answer)".into(),
            },
        },
    };
    Some(problem(
        format!("the task '{SELF_HEAL_TASK}'"),
        found,
        "the task of dstack's lan-selfheal.ps1, running",
    ))
}

/// The problems of every Dante adapter of the PC's instances; none when
/// the profile's scan is off.
pub fn check(p: &Profile, r: &dyn Reader) -> Vec<Problem> {
    if p.networks == Scan::Off {
        return Vec::new();
    }
    let networks = r.networks(p.networks);
    let mut out: Vec<Problem> = networks
        .iter()
        .flat_map(|n| match n {
            Ok(n) => problems(n),
            Err(e) => vec![unread(e)],
        })
        .collect();
    out.extend(left_over(&networks));
    out.extend(shut_out(&networks));
    out
}

/// The programs the firewall drops everything for. An instance's: the
/// device is listed in Dante (dmdns announces it) and answers no receiver
/// (dasio#290). dmdns: the device is missing for whoever looks for it, but
/// for a while after dmdns's own questions (dasio#372). The programs are the
/// PC's, so the first network that was read says them.
fn shut_out(networks: &[Result<Networks, String>]) -> Vec<Problem> {
    let Some(n) = networks.iter().flatten().next() else {
        return Vec::new();
    };
    let said = |found: String| {
        problem(
            "the Windows firewall".into(),
            found,
            "an active rule that lets inbound UDP in for every instance's program and for dmdns (install.ps1 writes them)",
        )
    };
    match &n.shut_out {
        Err(e) => vec![said(format!("unreadable ({e})"))],
        Ok(programs) => programs
            .iter()
            .map(|p| said(format!("lets nothing in for {p}")))
            .collect(),
    }
}

/// The programs the firewall is asked about: each instance's, and that of
/// the installed name service `hub`, which answers for them (dasio#372).
pub fn asked_about(instances: Vec<String>, hub: Option<String>) -> Vec<String> {
    let hub = hub.filter(|_| !instances.is_empty());
    instances.into_iter().chain(hub).collect()
}

fn unread(e: &str) -> Problem {
    problem(
        "the Dante adapter".into(),
        format!("not found ({e}): its networks are not checked"),
        "the adapter dasio's instance runs on",
    )
}

/// install.ps1's question, asked before it changes anything: its output
/// lines and exit code. 2 refuses: a two-network PC without the firewall
/// group (or with the group unreadable), or an address whose adapter
/// cannot be read; 1 lists what else differs, 0 is all there.
pub fn install_verdict(n: &Result<Networks, String>) -> (Vec<String>, u8) {
    let n = match n {
        Ok(n) => n,
        Err(e) => return (vec![format!("REFUSED {}", unread(e))], 2),
    };
    let mut lines: Vec<String> = problems(n).iter().map(|p| format!("PROBLEM {p}")).collect();
    if matches!(n.legs, Ok(Legs::Two)) && matches!(n.group_rules, Ok(0) | Err(_)) {
        lines.push(format!(
            "REFUSED Dante on '{}' is a network of its own and the firewall group '{LEG_GROUP}' is not there: run dstack's {LEG_SCRIPT} -InterfaceAlias '{}' first",
            n.adapter, n.adapter
        ));
        return (lines, 2);
    }
    let code = u8::from(!lines.is_empty());
    let which = match n.legs {
        Ok(Legs::One) => "one network",
        Ok(Legs::Two) => "two networks, the firewall group is there",
        Err(_) => "its networks are not known",
    };
    lines.push(format!("NETWORKS '{}': {which}", n.adapter));
    (lines, code)
}

/// Whether `rule`, a value of the registry's `FirewallRules`
/// (`v2.31|Action=Block|Active=TRUE|...|EmbedCtxt=<group>|`), is an active
/// Block rule of [`LEG_GROUP`].
pub fn is_leg_rule(rule: &str) -> bool {
    let has = |key: &str, value: &str| {
        rule.split('|')
            .filter_map(|f| f.split_once('='))
            .any(|(k, v)| k == key && v.eq_ignore_ascii_case(value))
    };
    has("EmbedCtxt", LEG_GROUP) && has("Action", "Block") && has("Active", "TRUE")
}

/// What a value of the registry's `FirewallRules` does to inbound UDP for
/// one program.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    /// Nothing, or lets it in only in part (a port, an address, an
    /// interface, a profile).
    Nothing,
    /// Lets it in from everywhere.
    Opens,
    /// Blocks it, wholly or in part: a Block rule beats every Allow rule.
    Shuts,
}

/// What `rule` does to inbound UDP for the program `exe`.
pub fn verdict(rule: &str, exe: &str) -> Verdict {
    const NARROWS: [&str; 9] = [
        "LPort", "RPort", "LA4", "RA4", "LA6", "RA6", "IF", "IFType", "Profile",
    ];
    let fields: Vec<(&str, &str)> = rule.split('|').filter_map(|f| f.split_once('=')).collect();
    let value = |key: &str| fields.iter().find(|(k, _)| *k == key).map(|(_, v)| *v);
    let is = |key: &str, want: &str| value(key).is_some_and(|v| v.eq_ignore_ascii_case(want));
    let udp = value("Protocol").is_none_or(|p| p == "17");
    let about = value("App").is_some_and(|app| same_program(app, exe));
    if !(about && udp && is("Active", "TRUE") && is("Dir", "In")) {
        Verdict::Nothing
    } else if is("Action", "Block") {
        Verdict::Shuts
    } else if is("Action", "Allow") && NARROWS.iter().all(|k| value(k).is_none()) {
        Verdict::Opens
    } else {
        Verdict::Nothing
    }
}

/// Whether a rule's program is `exe`: Windows' firewall console writes
/// `%ProgramFiles%` for the folder.
fn same_program(app: &str, exe: &str) -> bool {
    let (app, exe) = (app.to_ascii_lowercase(), exe.to_ascii_lowercase());
    match app.strip_prefix("%programfiles%") {
        Some(rest) => exe
            .strip_suffix(rest)
            .is_some_and(|folder| folder.ends_with(r"\program files")),
        None => app == exe,
    }
}

/// Whether a firewall with these rules' verdicts on a program shuts it
/// out: a Block rule does, and without an Allow rule so does a default that
/// blocks.
pub fn shut_by(verdicts: &[Verdict], default_blocks: bool) -> bool {
    verdicts.contains(&Verdict::Shuts) || (default_blocks && !verdicts.contains(&Verdict::Opens))
}

/// Whether a firewall profile lets in what no rule names: the first of its
/// `DefaultInboundAction` values that is there decides (0 = allow);
/// Windows blocks when none is.
pub fn lets_in(values: &[Option<Value>]) -> bool {
    values.iter().flatten().next() == Some(&Value::Dword(0))
}

/// Whether a firewall profile is on: the first of its `EnableFirewall`
/// values that is there decides (a Group Policy one before the PC's own).
pub fn profile_on(values: &[Option<Value>]) -> bool {
    values.iter().flatten().next() == Some(&Value::Dword(1))
}

/// The place of the instance whose service runs `image_path` (its config
/// read with `read`), by the rule it starts by; `None` for one on the test
/// clock (CI), which is on no Dante network.
pub fn place_of(
    image_path: &str,
    read: impl Fn(&str) -> Result<String, String>,
) -> Result<Option<Place>, String> {
    let args = split_args(image_path);
    let flag = |name: &str| {
        args.windows(2)
            .find(|w| w[0] == name)
            .map(|w| w[1].as_str())
    };
    if flag("--clock") == Some("system") {
        return Ok(None);
    }
    let config = flag("--config").ok_or("its service names no --config")?;
    crate::place::resolve(&args, &read(config)?).map(|(place, _)| Some(place))
}

/// A service's command line as install.ps1 writes it, split at spaces
/// outside double quotes.
pub(super) fn split_args(line: &str) -> Vec<String> {
    let mut args = vec![String::new()];
    let mut quoted = false;
    for c in line.chars() {
        match c {
            '"' => quoted = !quoted,
            ' ' if !quoted => args.push(String::new()),
            c => args.last_mut().expect("never empty").push(c),
        }
    }
    args.retain(|a| !a.is_empty());
    args
}

/// Each address once, with every instance whose address is not known; no
/// instance at all is an error too, never silence.
pub fn addresses(found: Vec<Result<Ipv4Addr, String>>) -> Vec<Result<Ipv4Addr, String>> {
    let mut out: Vec<Result<Ipv4Addr, String>> = Vec::new();
    for f in found {
        if !out.contains(&f) {
            out.push(f);
        }
    }
    if out.is_empty() {
        out.push(Err("no enabled dasio service on a Dante clock".into()));
    }
    out
}
