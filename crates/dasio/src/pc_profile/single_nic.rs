//! A one-leg PC: the Dante NIC is the only physical network adapter up
//! (dstack two-networks standard §6 item 1, dasio#26).
//!
//! Owner decision 7.12.2026 (dstack#155): FOH and mbc stay on a pure Dante
//! switch port with no LAN leg. A second physical adapter that comes up
//! (a Wi-Fi, a spare USB NIC, a board port plugged in) gives the PC a
//! second network it must not have; the Dante NIC down cuts the device off.
//! A site profile says `single_nic = true` (never the baseline: dsg runs two
//! NICs); the check names every offending adapter. Check only: `apply`
//! never enables or disables an adapter (it could cut the PC off).
//!
//! This part is portable and tested everywhere; reading the adapters is
//! [`windows`](super::windows).

use super::{Problem, Profile, Reader};

/// One network interface as read (not a filter driver's interface).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Link {
    /// Its GUID (the adapter's NetCfgInstanceId, the profile's `nic_guid`).
    pub guid: String,
    /// Its name (`Ethernet 3`).
    pub name: String,
    /// Its description (the driver's adapter name).
    pub description: String,
    /// A physical adapter (a connector present, as `Get-NetAdapter
    /// -Physical -IncludeHidden` lists it, a hidden one too): not a virtual
    /// switch, tunnel or loopback.
    pub physical: bool,
    /// Operationally up.
    pub up: bool,
}

/// Whether two GUIDs are the same, braces and case aside.
pub fn same_guid(a: &str, b: &str) -> bool {
    let bare = |s: &str| {
        s.trim()
            .trim_start_matches('{')
            .trim_end_matches('}')
            .to_string()
    };
    bare(a).eq_ignore_ascii_case(&bare(b))
}

const WHAT: &str = "single NIC (dstack two-networks §6 item 1)";
const WHY: &str = "a one-leg PC: no network beside Dante, owner 7.12.2026 (dstack#155, dasio#26)";

fn problem(found: String, want: &str) -> Problem {
    Problem {
        what: WHAT.into(),
        found,
        want: want.into(),
        why: WHY.into(),
        must: false,
    }
}

fn named(l: &Link) -> String {
    format!("{} ({})", l.name, l.description)
}

/// The problems of a `single_nic` profile: every physical adapter other
/// than the Dante NIC that is up (one line naming them all), and the Dante
/// NIC not up (or not there). Nothing without `single_nic`; the adapters
/// are read only with it.
pub fn check(p: &Profile, r: &dyn Reader) -> Vec<Problem> {
    if !p.single_nic {
        return Vec::new();
    }
    let Some(guid) = p.nic_guid.as_deref() else {
        return vec![problem(
            "no nic_guid in the profile: the Dante NIC is not known".into(),
            "nic_guid naming the Dante NIC",
        )];
    };
    let links = match r.links() {
        Ok(l) => l,
        Err(e) => {
            return vec![problem(
                format!("unreadable ({e}): cannot tell which adapters are up"),
                "the Dante NIC the only physical adapter up",
            )];
        }
    };
    let mut out = Vec::new();
    let others: Vec<String> = links
        .iter()
        .filter(|l| l.physical && l.up && !same_guid(&l.guid, guid))
        .map(named)
        .collect();
    if !others.is_empty() {
        out.push(problem(
            format!("also up: {}", others.join(", ")),
            "no physical adapter up but the Dante NIC",
        ));
    }
    match links.iter().find(|l| same_guid(&l.guid, guid)) {
        Some(l) if l.up => {}
        Some(l) => out.push(problem(
            format!("the Dante NIC {} is not up", named(l)),
            "the Dante NIC up",
        )),
        None => out.push(problem(
            format!("the Dante NIC {guid} is not there"),
            "the Dante NIC up",
        )),
    }
    out
}
