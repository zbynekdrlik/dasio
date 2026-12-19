//! `[[gpu_driver]]` entries (dasio#296): the oldest driver a maker's
//! graphics card may run on a PC with two or more graphics cards.
//!
//! AMD's kernel driver picks the graphics card for every process that
//! starts on such a PC (`PXGPUAffinity`). 32.0.21028.21 copies the
//! process's command line into a 0x480-byte pool block with the text's own
//! length and no bound: 318 characters fit, a longer one writes over the
//! kernel's pool, and the PC stops with a blue screen later, in any driver.
//! Every call of the remote shell is longer than that (six blue screens,
//! 16.-18.12.2026). 32.0.32031.5009 checks the length first.
//!
//! The check counts the present PCI devices of class Display (a virtual
//! display is no PCI device, a removed card is not present). With one the
//! faulty code does not run, so nothing is checked. With more, each one of
//! the entry's maker must run `min_version` or newer; a card that is
//! disabled or runs on Microsoft Basic Display is not judged. A WARN, never
//! must-have: the sound does not depend on it, and refusing to start would
//! not stop the crash. `apply` installs no driver.

use serde::Deserialize;

use super::device::PROBLEM_DISABLED;
use super::{PciDevice, Problem, Reader, Value};

/// The setup class of a graphics card.
const DISPLAY: &str = "Display";

/// Windows' own driver service for a card without its maker's driver.
const BASIC_DISPLAY: &str = "BasicDisplay";

/// A device's Enum key, whose `Driver` value names its class key.
const ENUM: &str = r"HKLM\SYSTEM\CurrentControlSet\Enum\";

/// Where the class keys are.
const CLASS: &str = r"HKLM\SYSTEM\CurrentControlSet\Control\Class\";

/// A maker's oldest graphics driver for a PC with two graphics cards.
#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct GpuDriverEntry {
    /// The maker's PCI vendor ID, four hex digits, e.g. `1002` (AMD).
    pub vendor: String,
    /// The oldest version that will do, as Windows shows it (four numbers).
    pub min_version: String,
    /// Why, shown with an older one.
    pub why: String,
}

/// What an entry must hold; the error names the entry and the field.
pub fn validate(e: &GpuDriverEntry) -> Result<(), String> {
    let fail = |what: &str| Err(format!("gpu_driver {:?}: {what}", e.vendor));
    if e.vendor.len() != 4 || !e.vendor.bytes().all(|b| b.is_ascii_hexdigit()) {
        return fail("vendor is a PCI vendor ID, four hex digits, e.g. 1002");
    }
    if version(&e.min_version).is_none() {
        return fail("min_version is four numbers, e.g. 32.0.32031.5009");
    }
    if e.why.trim().is_empty() {
        return fail("why must not be empty");
    }
    Ok(())
}

/// A driver version's four numbers; `None` for anything else.
fn version(text: &str) -> Option<[u32; 4]> {
    let parts: Vec<u32> = text
        .split('.')
        .map(|p| p.parse().ok())
        .collect::<Option<_>>()?;
    parts.try_into().ok()
}

/// Whether the device at `instance` is `vendor`'s.
fn is_from(instance: &str, vendor: &str) -> bool {
    let start = format!(r"PCI\VEN_{vendor}&");
    instance
        .get(..start.len())
        .is_some_and(|s| s.eq_ignore_ascii_case(&start))
}

/// Whether `card`'s own driver may run: not Windows' basic one, and the
/// card not disabled. Any other problem code can leave the driver loaded
/// (14: a driver change waits for a restart), and so can a state not read:
/// the card is judged then.
fn runs(card: &PciDevice, r: &dyn Reader) -> bool {
    let basic = card
        .service
        .as_deref()
        .is_some_and(|s| s.eq_ignore_ascii_case(BASIC_DISPLAY));
    let stopped = matches!(
        r.devices().device(&card.instance),
        Ok(Some(state)) if state.problem == Some(PROBLEM_DISABLED)
    );
    !basic && !stopped
}

/// The version of the driver the device at `instance` runs; an error says
/// what was not read.
fn running(instance: &str, r: &dyn Reader) -> Result<String, String> {
    let text = |key: String, name: &str| match r.reg(&key, name) {
        Ok(Some(Value::String(s))) => Ok(s),
        Ok(_) => Err(format!("no {name} in {key}")),
        Err(e) => Err(e),
    };
    let class_key = text(format!("{ENUM}{instance}"), "Driver")?;
    text(format!("{CLASS}{class_key}"), "DriverVersion")
}

/// The graphics cards whose driver is older than their maker's entry
/// allows (or not read), on a PC with two or more.
pub fn check(entries: &[GpuDriverEntry], r: &dyn Reader) -> Vec<Problem> {
    if entries.is_empty() {
        return Vec::new();
    }
    let mut cards = match r.pci_devices() {
        Ok(d) => d,
        Err(err) => {
            return vec![Problem {
                what: "the PC's graphics cards".into(),
                found: format!("unreadable ({err})"),
                want: "the list (each card's driver is then checked)".into(),
                why: "dasio#296".into(),
                must: false,
            }];
        }
    };
    cards.retain(|d| {
        d.class
            .as_deref()
            .is_some_and(|c| c.eq_ignore_ascii_case(DISPLAY))
    });
    if cards.len() < 2 {
        return Vec::new();
    }
    let mut out = Vec::new();
    for e in entries {
        for card in cards
            .iter()
            .filter(|c| is_from(&c.instance, &e.vendor) && runs(c, r))
        {
            let found = match running(&card.instance, r) {
                Ok(v) if version(&v).is_some_and(|v| Some(v) >= version(&e.min_version)) => {
                    continue;
                }
                Ok(v) => v,
                Err(err) => format!("unreadable ({err})"),
            };
            out.push(Problem {
                what: format!("the graphics driver of {}", card.instance),
                found,
                want: format!(
                    "{} or newer on a PC with {} graphics cards",
                    e.min_version,
                    cards.len()
                ),
                why: e.why.clone(),
                must: false,
            });
        }
    }
    out
}
