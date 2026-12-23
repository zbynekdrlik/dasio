//! Device selectors in `[[registry]]` keys (dasio#26): `{device:service=X}`
//! or `{device:class=X}` stands for the `Device Parameters` key of EVERY
//! present PCI device whose driver service (`CM_DRP_SERVICE`) or setup
//! class (`CM_DRP_CLASS`) is `X`, case ignored, as `{nic_device}` stands
//! for the Dante NIC's. The baseline pins the interrupts of the GPU, the HD
//! Audio controllers and NVMe to the system CPUs with it, PCI audio cards'
//! to the Dante NIC's
//! (FOH B49, 7.12.2026: set by hand before, so a reinstall lost them).
//!
//! Before the check and the plan, each entry with a selector becomes one
//! literal entry per matching device ([`expand`]); a PC with no such device
//! (no NVMe, no audio card) has no entry for it and no problem. Only PCI
//! functions: they have interrupts of their own (an HD Audio codec, a USB
//! function or Basic Display does not).

use super::{Problem, Reader, RegEntry};

/// How a selector key starts.
pub const PREFIX: &str = "{device:";

/// The key a matched device's entry gets: its Enum `Device Parameters` key.
const ENUM: &str = r"HKLM\SYSTEM\CurrentControlSet\Enum\";

/// A present PCI device, as [`Reader::pci_devices`] reads it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PciDevice {
    /// Its device instance path, e.g. `PCI\VEN_1002&DEV_164E&...\4&...`.
    pub instance: String,
    /// Its driver service (`CM_DRP_SERVICE`), when it has one.
    pub service: Option<String>,
    /// Its setup class name (`CM_DRP_CLASS`), when it has one.
    pub class: Option<String>,
}

/// What a selector matches on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum By {
    Service,
    Class,
}

/// A parsed selector: what it matches on and the name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Selector<'a> {
    pub by: By,
    pub name: &'a str,
}

impl Selector<'_> {
    /// Whether `d` is one of the devices it stands for.
    pub fn matches(&self, d: &PciDevice) -> bool {
        let have = match self.by {
            By::Service => &d.service,
            By::Class => &d.class,
        };
        have.as_deref()
            .is_some_and(|h| h.eq_ignore_ascii_case(self.name))
    }
}

/// Whether `key` names a device selector (anywhere in it).
pub fn has_selector(key: &str) -> bool {
    key.contains(PREFIX)
}

/// `key`'s selector and the rest of the key after it (`\...` or empty);
/// an error says what is wrong with a key naming one.
pub fn split(key: &str) -> Result<(Selector<'_>, &str), String> {
    let bad = |why: &str| {
        Err(format!(
            "{key}: {why}; write {{device:service=<driver service>}} or {{device:class=<setup class>}} at the start, then \\<subkey>"
        ))
    };
    let Some(body) = key.strip_prefix(PREFIX) else {
        return bad("the device selector must start the key");
    };
    let Some(end) = body.find('}') else {
        return bad("the selector has no closing brace");
    };
    let (sel, rest) = (&body[..end], &body[end + 1..]);
    let (by, name) = match sel.split_once('=') {
        Some(("service", n)) => (By::Service, n),
        Some(("class", n)) => (By::Class, n),
        _ => return bad("a selector is service=... or class=..."),
    };
    if name.is_empty()
        || !name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-' || b == b'.')
    {
        return bad("the name holds letters, digits, '_', '-' or '.' only");
    }
    if !(rest.is_empty() || rest.starts_with('\\')) || has_selector(rest) {
        return bad("after the selector comes \\<subkey> or nothing");
    }
    Ok((Selector { by, name }, rest))
}

/// The registry key of `device`'s `Device Parameters` key plus `rest`.
pub fn device_key(device: &str, rest: &str) -> String {
    format!(r"{ENUM}{device}\Device Parameters{rest}")
}

/// `entries` with every selector entry replaced by one literal entry per
/// matching device (in the list's order, devices by instance path; a device
/// value two selectors give comes once, from the first; a literal entry for
/// the same key and name wins over the selectors' value), and the
/// problem when the device list was unreadable (then the selector entries
/// are left out: nothing is read or planned for them). The list is read
/// once, and only when an entry has a selector.
pub fn expand(entries: &[RegEntry], r: &dyn Reader) -> (Vec<RegEntry>, Option<Problem>) {
    if !entries.iter().any(|e| has_selector(&e.key)) {
        return (entries.to_vec(), None);
    }
    let (mut devices, problem) = match r.pci_devices() {
        Ok(d) => (d, None),
        Err(err) => (
            Vec::new(),
            Some(Problem {
                what: "the present PCI devices, for the profile's {device:...} entries".into(),
                found: format!("unreadable ({err})"),
                want: "the list (each matching device's interrupt pin is then checked)".into(),
                why: "dasio#26".into(),
                must: false,
            }),
        ),
    };
    devices.sort_by(|a, b| a.instance.cmp(&b.instance));
    let mut out = Vec::with_capacity(entries.len());
    let mut must: Vec<(String, String)> = Vec::new();
    for e in entries {
        if !has_selector(&e.key) {
            out.push(e.clone());
            continue;
        }
        // A malformed selector never gets here: parse refuses the profile.
        let Ok((sel, rest)) = split(&e.key) else {
            continue;
        };
        for d in devices.iter().filter(|d| sel.matches(d)) {
            let key = device_key(&d.instance, rest);
            // A device two selectors match (a controller of service X and
            // class Y) gets the value once: the first entry's. A literal
            // entry for the same key and name, anywhere in the list (a site's
            // own pin after the baseline's selector), wins over every selector.
            let same = |o: &RegEntry| {
                o.key.eq_ignore_ascii_case(&key) && o.name.eq_ignore_ascii_case(&e.name)
            };
            let literal = entries.iter().any(|o| !has_selector(&o.key) && same(o));
            if literal {
                // The literal keeps what dasio needs: a must-have selector
                // stays must-have on the device it would have pinned.
                if e.must {
                    must.push((key, e.name.clone()));
                }
                continue;
            }
            if !out.iter().any(same) {
                out.push(RegEntry { key, ..e.clone() });
            }
        }
    }
    for o in &mut out {
        if must
            .iter()
            .any(|(k, n)| o.key.eq_ignore_ascii_case(k) && o.name.eq_ignore_ascii_case(n))
        {
            o.must = true;
        }
    }
    (out, problem)
}
