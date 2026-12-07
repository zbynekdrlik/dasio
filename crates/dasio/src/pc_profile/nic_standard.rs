//! The Dante NIC's values from dstack's one NIC standard (dasio#278, dstack
//! issue 465; owner 20.11.2026: one setting for every project, not one per
//! project). The file is dstack's `docs/nic-standard.json`, embedded in the
//! `dstack` crate (`dstack::lso::standard::FILE`): dstack owns the values,
//! dasio keeps the setup and the check (`apply`, `check`) and its own
//! must-have choice.
//!
//! What the baseline gets from it ([`rows`]), each a `{nic_class}` string
//! entry:
//! - **per chip:** every Windows entry's value with one expected string,
//!   compared as equal, not `report`, and not a `link:` reading, scoped to
//!   each driver the entry allows (`nic_service` = the driver file's stem:
//!   `rt640x64.sys` gives `rt640x64`); `absent: pass` gives `absent_ok`.
//!   dstack's `Entry` does not parse the values, so they are read here from
//!   the same embedded text.
//! - **every wired NIC:** each Windows keyword of the `eee` and `every_nic`
//!   rules ([`dstack::lso::standard::Standard::wired_windows_keywords`]) at
//!   the rule's off value, on the Dante NIC whatever its driver, an absent
//!   keyword fine (the rules pass a keyword the driver does not offer), and
//!   left to a driver whose own entry holds that keyword ([`RegEntry::not_on`]),
//!   as the standard's checkers leave it, so no value is read twice.
//!
//! dasio's own rows in `config/baseline-pc-profile.toml` win: a standard row
//! whose keyword the baseline already holds on an overlapping driver (the
//! same `nic_service`, or a driver-free row) is not added. Where the two
//! values differ, [`differences`] names them (a test pins the list, so a
//! standard change that disagrees with dasio fails CI, never passes
//! silently).

use dstack::lso::standard::Standard;
use serde::Deserialize;

use super::RegEntry;

/// The key every row here sits on: the Dante NIC's class key.
const NIC_CLASS: &str = "{nic_class}";

/// dasio's must-have on every Dante NIC (dasio#237: a PAUSE stops the whole
/// send queue), besides every keyword of the standard's `eee` rule (owner
/// 20.11.2026: EEE on any rig device is a serious fail). An absent keyword
/// never stops the device.
const MUST_EVERY_NIC: [&str; 1] = ["*FlowControl"];

/// dasio's must-have Realtek PCIe timing settings (FOH's tuning, dasio#1,
/// dasio#128): an absent value is a problem too, as before the standard.
const MUST_PRESENT: [(&str, &str); 8] = [
    ("rt640x64", "*InterruptModeration"),
    ("rt640x64", "*JumboPacket"),
    ("rt640x64", "*ReceiveBuffers"),
    ("rt640x64", "*TransmitBuffers"),
    ("rt640x64", "*RSS"),
    ("rt640x64", "*SpeedDuplex"),
    ("rt640x64", "GigaLite"),
    ("rt640x64", "PowerSavingMode"),
];

/// The standard's file as far as the per-chip values go (unknown keys
/// ignored; the file's own validation is dstack's checkers').
#[derive(Debug, Deserialize)]
struct File {
    adapters: Vec<Adapter>,
}

/// One chip on one OS.
#[derive(Debug, Deserialize)]
struct Adapter {
    id: String,
    os: String,
    #[serde(default)]
    driver: Driver,
    #[serde(default)]
    values: Vec<Val>,
}

/// An entry's driver rule: its allowed Windows driver files.
#[derive(Debug, Default, Deserialize)]
struct Driver {
    #[serde(default)]
    allowed: Vec<Allowed>,
}

/// One allowed Windows driver file.
#[derive(Debug, Deserialize)]
struct Allowed {
    file: String,
}

/// One value of an entry.
#[derive(Debug, Deserialize)]
struct Val {
    key: String,
    #[serde(default)]
    name: String,
    /// A string, a list of strings, or null.
    #[serde(default)]
    expected: serde_json::Value,
    #[serde(default)]
    compare: Option<String>,
    #[serde(default)]
    absent: Option<String>,
    #[serde(default)]
    status: Option<String>,
    #[serde(default)]
    evidence: String,
}

/// One value the standard holds for the Dante NIC on Windows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    /// The driver service it is scoped to; `None` for an every-wired-NIC
    /// rule's keyword.
    pub service: Option<String>,
    pub name: String,
    pub value: String,
    /// An absent keyword passes (`absent: pass`, or a wired rule).
    pub absent_pass: bool,
    pub why: String,
}

/// The driver service a driver file stands for: its name without the
/// extension (`rt640x64.sys` gives `rt640x64`).
pub fn service_of(file: &str) -> &str {
    file.rsplit_once('.').map_or(file, |(stem, _)| stem)
}

/// Whether the standard's value `v` is one dasio sets: one expected string,
/// compared as equal, a value the standard holds (not `report`; an `open`
/// one is taken on purpose: it is the standard's value until its
/// measurement decides) and a registry keyword (not a `link:` reading of
/// the running adapter). `Err` names why not ([`skipped`]).
fn taken(v: &Val) -> Result<&str, &'static str> {
    let Some(expected) = v.expected.as_str() else {
        return Err("expected is not one string");
    };
    if !v.compare.as_deref().is_none_or(|c| c == "equals") {
        return Err("compare is not equals");
    }
    if v.status.as_deref() == Some("report") {
        return Err("report");
    }
    if v.key.starts_with("link:") {
        return Err("a reading of the running adapter");
    }
    Ok(expected)
}

/// The standard's Windows values dasio does not set, one line each,
/// `<entry id> <keyword>: <why>`, in the file's order: a test pins them, so
/// a value the standard turns into one dasio leaves (a list, `report`)
/// fails CI instead of leaving the PCs unseen.
pub fn skipped(text: &str) -> Result<Vec<String>, String> {
    let file: File =
        serde_json::from_str(text).map_err(|e| format!("dstack's NIC standard: {e}"))?;
    let mut out = Vec::new();
    for a in file.adapters.iter().filter(|a| a.os == "windows") {
        for v in &a.values {
            if let Err(why) = taken(v) {
                out.push(format!("{} {}: {why}", a.id, v.key));
            }
        }
    }
    Ok(out)
}

/// Every value the standard holds for the Dante NIC on Windows, per chip
/// (one row per allowed driver) and per wired rule, in the file's order.
/// `text` is the standard's file, `standard` the same file as dstack parses it.
pub fn standard_rows(standard: &Standard, text: &str) -> Result<Vec<Row>, String> {
    let file: File =
        serde_json::from_str(text).map_err(|e| format!("dstack's NIC standard: {e}"))?;
    let mut out = Vec::new();
    for a in file.adapters.iter().filter(|a| a.os == "windows") {
        if a.driver.allowed.is_empty() && !a.values.is_empty() {
            return Err(format!(
                "dstack's NIC standard: {} has values but no allowed driver to scope them to",
                a.id
            ));
        }
        for v in &a.values {
            let Ok(value) = taken(v) else { continue };
            for d in &a.driver.allowed {
                let service = service_of(&d.file);
                if let Some(other) = out.iter().find(|o: &&Row| {
                    o.service
                        .as_deref()
                        .is_some_and(|s| s.eq_ignore_ascii_case(service))
                        && o.name.eq_ignore_ascii_case(&v.key)
                        && o.value != value
                }) {
                    return Err(format!(
                        "dstack's NIC standard: {service} {} is held as {} and as {value}",
                        v.key, other.value
                    ));
                }
                out.push(Row {
                    service: Some(service.to_string()),
                    name: v.key.clone(),
                    value: value.to_string(),
                    absent_pass: v.absent.as_deref() == Some("pass"),
                    why: format!(
                        "dstack's NIC standard v{} ({}, {}): {}",
                        standard.version, a.id, v.name, v.evidence
                    ),
                });
            }
        }
    }
    for rule in [&standard.eee, &standard.every_nic] {
        // dasio writes and compares one value: with several, a value the
        // standard passes would read as a must-have mismatch.
        let [off] = rule.windows.off.as_slice() else {
            return Err(format!(
                "dstack's NIC standard: the rule {:?} has {} off values, dasio sets one",
                rule.name,
                rule.windows.off.len()
            ));
        };
        for k in &rule.windows.keywords {
            out.push(Row {
                service: None,
                name: k.clone(),
                value: off.clone(),
                absent_pass: true,
                why: format!(
                    "dstack's NIC standard v{} ({}): {}",
                    standard.version, rule.name, rule.evidence
                ),
            });
        }
    }
    Ok(out)
}

/// The baseline's own row for keyword `name` on a driver overlapping
/// `service` (the same driver, or a driver-free row), if any.
fn own_row<'a>(own: &'a [RegEntry], service: Option<&str>, name: &str) -> Option<&'a RegEntry> {
    own.iter().find(|e| {
        e.key == NIC_CLASS
            && e.name.eq_ignore_ascii_case(name)
            && match (&e.nic_service, service) {
                (None, _) => true,
                (Some(mine), Some(theirs)) => mine.eq_ignore_ascii_case(theirs),
                (Some(_), None) => false,
            }
    })
}

/// Whether dasio holds keyword `name` must-have on a NIC of `service`
/// (`None`: every NIC), and whether an absent value is then a problem.
pub fn must(standard: &Standard, service: Option<&str>, name: &str) -> (bool, bool) {
    let present = service.is_some_and(|s| {
        MUST_PRESENT
            .iter()
            .any(|(d, k)| d.eq_ignore_ascii_case(s) && k.eq_ignore_ascii_case(name))
    });
    let every = MUST_EVERY_NIC.iter().any(|k| k.eq_ignore_ascii_case(name))
        || standard
            .eee
            .windows
            .keywords
            .iter()
            .any(|k| k.eq_ignore_ascii_case(name));
    (present || every, present)
}

/// The entries the standard adds to the baseline whose own registry rows
/// are `own`: every [`standard_rows`] row dasio does not hold itself.
pub fn rows_from(
    standard: &Standard,
    text: &str,
    own: &[RegEntry],
) -> Result<Vec<RegEntry>, String> {
    let all = standard_rows(standard, text)?;
    let wired: Vec<&str> = standard.wired_windows_keywords().collect();
    let mut out = Vec::new();
    for r in &all {
        if own_row(own, r.service.as_deref(), &r.name).is_some() {
            continue;
        }
        let (must, present) = must(standard, r.service.as_deref(), &r.name);
        let is_wired = wired.iter().any(|k| k.eq_ignore_ascii_case(&r.name));
        // A must-have never stops the device on an absent keyword, and a
        // wired rule's keyword is fine where the driver does not offer it
        // (mbc's 1156.22 driver has no `EEE`, no `*SelectiveSuspend`): only
        // dasio's present-must items need the value there.
        let absent_ok = !present && (must || is_wired || r.absent_pass);
        let not_on = if r.service.is_none() {
            let mut services: Vec<String> = Vec::new();
            let scoped = all
                .iter()
                .filter_map(|c| {
                    c.service
                        .as_deref()
                        .filter(|_| c.name.eq_ignore_ascii_case(&r.name))
                })
                .chain(own.iter().filter_map(|e| {
                    e.nic_service
                        .as_deref()
                        .filter(|_| e.key == NIC_CLASS && e.name.eq_ignore_ascii_case(&r.name))
                }));
            for s in scoped {
                if !services.iter().any(|x| x.eq_ignore_ascii_case(s)) {
                    services.push(s.to_string());
                }
            }
            services
        } else {
            Vec::new()
        };
        out.push(RegEntry {
            key: NIC_CLASS.into(),
            name: r.name.clone(),
            dword: None,
            string: Some(r.value.clone()),
            multi_sz: None,
            binary: None,
            qword: None,
            absent_ok,
            nic_service: r.service.clone(),
            check_only: false,
            computed: None,
            must,
            why: r.why.clone(),
            not_on,
        });
    }
    Ok(out)
}

/// The standard's entries for the baseline whose own registry rows are
/// `own` ([`rows_from`] of dstack's embedded file).
pub fn rows(own: &[RegEntry]) -> Result<Vec<RegEntry>, String> {
    let standard =
        dstack::lso::standard::embedded().ok_or("dstack's embedded NIC standard does not parse")?;
    rows_from(standard, dstack::lso::standard::FILE, own)
}

/// Where the baseline's own row holds another value than the standard on
/// the same keyword and an overlapping driver: one line each,
/// `<service or every NIC> <keyword>: dasio <own>, standard <standard>`;
/// and where it judges an absent value otherwise than the chip's entry
/// (`... : dasio absent fine, standard absent a problem`; a wired rule
/// always passes an absent keyword).
pub fn differences(
    standard: &Standard,
    text: &str,
    own: &[RegEntry],
) -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    for r in standard_rows(standard, text)? {
        let Some(e) = own_row(own, r.service.as_deref(), &r.name) else {
            continue;
        };
        let on = r.service.as_deref().unwrap_or("every NIC");
        let mut lines = Vec::new();
        if e.string.as_deref() != Some(r.value.as_str()) {
            let mine = match (&e.string, &e.computed) {
                (Some(s), _) => s.clone(),
                (None, Some(c)) => format!("computed {c}"),
                (None, None) => super::want_reg(e).map_or_else(String::new, |v| super::show(&v)),
            };
            lines.push(format!(
                "{on} {}: dasio {mine}, standard {}",
                r.name, r.value
            ));
        }
        if r.service.is_some() && e.absent_ok != r.absent_pass {
            let absent = |fine: bool| if fine { "fine" } else { "a problem" };
            lines.push(format!(
                "{on} {}: dasio absent {}, standard absent {}",
                r.name,
                absent(e.absent_ok),
                absent(r.absent_pass)
            ));
        }
        for line in lines {
            if !out.contains(&line) {
                out.push(line);
            }
        }
    }
    Ok(out)
}
