//! The service's half of the shape record (dasio#269): before it waits for
//! anything (a calm Windows, the device's address) it writes the shape the
//! device will have into the instance's data folder, so a DAW that opens
//! the ASIO driver during the wait sees the real channel count instead of
//! a made-up 8 x 8 (Live on mbc, 30.11.2026, lost every channel above 8).
//!
//! The record is taken from the same device config text the device will
//! read ([`crate::kind::kind`], [`crate::place::device_config`]), never from
//! another source. The decisions are here, portable and tested on every
//! OS; only the service calls [`at_start`] (`dasio run` never writes a
//! record: a test or a probe must not leave a shape another device's DAW
//! would then see).
//!
//! - DAW kind with a shape the driver can carry: the record is written.
//! - DAW kind with one it cannot (a rate no app may open): any old record
//!   is removed, so the driver never shows a stale shape.
//! - A kind with no DAW driver (the bridge): any old record is removed (the
//!   instance number may have been a DAW's before) and the boot wait stays.
//! - A config that does not read: the last record stays as it is (it is
//!   the last real shape); the device refuses to start with the config's
//!   own error right after.
//!
//! A write that fails never stops the device or its audio: it is a WARN
//! that names the consequence (a DAW opening the driver before the device
//! is up gets the fallback 8 x 8).

use std::path::Path;

use shm::Shape;
use shm::record::{self, ShapeRecord, Written};
use tracing::{info, warn};

use crate::kind::Kind;

/// What the device config says about the instance's record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Plan {
    /// A DAW instance: this record.
    Record(ShapeRecord),
    /// A DAW instance whose device the driver cannot carry (why).
    NoRecord(String),
    /// An instance with no DAW driver (the bridge kind).
    NoDriver,
    /// An instance with no device either (`pc_only`).
    NoDevice,
    /// The config does not read (why).
    Unreadable(String),
}

impl Plan {
    /// Whether the service waits for a calm Windows before it starts the
    /// device. The DAW kind never does: a DAW holds the device's shape
    /// from the record, and its start must not be late (dasio#269). The
    /// bridge kind keeps the wait (no DAW opens its driver; owner
    /// 23.11.2026). A config that does not read starts at once: the
    /// device refuses it with the config's own error.
    pub fn waits_for_calm(&self) -> bool {
        match self {
            Plan::NoDriver => true,
            Plan::Record(_) | Plan::NoRecord(_) | Plan::NoDevice | Plan::Unreadable(_) => false,
        }
    }
}

/// The plan for the device config in `text`.
pub fn plan(text: &str) -> Plan {
    let kind = match crate::kind::kind(text) {
        Ok(k) => k,
        Err(e) => return Plan::Unreadable(e),
    };
    match kind {
        Kind::Bridge(_) => Plan::NoDriver,
        Kind::PcOnly => Plan::NoDevice,
        Kind::Daw => match crate::place::device_config(text, |_| None) {
            Err(e) => Plan::Unreadable(e),
            Ok((cfg, _)) => {
                // A count too large for u32 is refused with the rest by
                // `Shape::new`.
                fn count<T: TryInto<u32>>(n: T) -> u32 {
                    n.try_into().unwrap_or(u32::MAX)
                }
                let (rx, tx, block) = (count(cfg.rx.len()), count(cfg.tx.len()), count(cfg.block));
                let rate = cfg.sample_rate;
                match Shape::new(rx, tx, block).and_then(|s| ShapeRecord::new(s, rate)) {
                    Some(rec) => Plan::Record(rec),
                    None => Plan::NoRecord(format!(
                        "{rx} in, {tx} out at block {block} and {rate} Hz is not a shape and rate the driver can carry"
                    )),
                }
            }
        },
    }
}

/// What publishing did to the instance's folder.
#[derive(Debug, PartialEq, Eq)]
pub enum Done {
    Wrote(Written),
    WriteFailed(String),
    Removed,
    RemoveFailed(String),
    /// Nothing to write and nothing to remove.
    Left,
}

/// Carries out `plan` in `dir`.
pub fn publish(dir: &Path, plan: &Plan) -> Done {
    match plan {
        Plan::Record(rec) => match record::write(dir, rec) {
            Ok(w) => Done::Wrote(w),
            Err(e) => Done::WriteFailed(e.to_string()),
        },
        Plan::NoRecord(_) | Plan::NoDriver | Plan::NoDevice => match record::remove(dir) {
            Ok(true) => Done::Removed,
            Ok(false) => Done::Left,
            Err(e) => Done::RemoveFailed(e.to_string()),
        },
        Plan::Unreadable(_) => Done::Left,
    }
}

/// What a start's publishing means for the rest of the start.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Published {
    plan: Plan,
}

impl Published {
    /// See [`Plan::waits_for_calm`].
    pub fn waits_for_calm(&self) -> bool {
        self.plan.waits_for_calm()
    }
}

/// Publishes the record for the config text `config` (or the error that
/// reading it gave) into `dir`, and logs it: the service's log says what
/// was written, or why not.
pub fn at(instance: u32, dir: &Path, config: Result<String, String>) -> Published {
    let plan = match config {
        Ok(text) => plan(&text),
        Err(e) => Plan::Unreadable(e),
    };
    let done = publish(dir, &plan);
    match line(instance, dir, &plan, &done) {
        Some(Line { warn: true, text }) => warn!("{text}"),
        Some(Line { warn: false, text }) => info!("{text}"),
        None => {}
    }
    Published { plan }
}

/// The service's call, before any wait: the record for
/// instance `instance` from the device config at `config`, into the
/// instance's data folder.
pub fn at_start(instance: u32, config: &Path) -> Published {
    let text = std::fs::read_to_string(config).map_err(|e| format!("{}: {e}", config.display()));
    at(instance, &record::default_dir(instance), text)
}

/// One log line about what was done, and whether it warns.
#[derive(Debug, PartialEq, Eq)]
pub struct Line {
    pub warn: bool,
    pub text: String,
}

fn warns(text: String) -> Option<Line> {
    Some(Line { warn: true, text })
}

fn says(text: String) -> Option<Line> {
    Some(Line { warn: false, text })
}

/// The log line for `done` of `plan` in `dir` (none when there is nothing
/// to say).
pub fn line(instance: u32, dir: &Path, plan: &Plan, done: &Done) -> Option<Line> {
    let folder = dir.display();
    let without_a_driver = match plan {
        Plan::NoDevice => "an instance that keeps the PC only",
        _ => "a bridge instance",
    };
    match (plan, done) {
        (Plan::Record(rec), Done::Wrote(w)) => {
            let s = rec.shape();
            says(format!(
                "instance {instance}: the shape record for the ASIO driver is in place ({w:?}, {} in, {} out, block {}, {} Hz, in {folder}): a DAW that opens the driver before the device is up sees this shape",
                s.rx,
                s.tx,
                s.block,
                rec.rate()
            ))
        }
        (Plan::Record(rec), Done::WriteFailed(e)) => {
            let s = rec.shape();
            warns(format!(
                "instance {instance}: the shape record ({} in, {} out, block {}) could not be written in {folder}: {e}; a DAW that opens the driver before the device is up gets the fallback 8 x 8 and may lose its channels above 8 (the device starts as usual)",
                s.rx, s.tx, s.block
            ))
        }
        (Plan::NoRecord(why), Done::RemoveFailed(e)) => warns(format!(
            "instance {instance}: no shape record for the ASIO driver ({why}), and the old one could not be removed from {folder}: {e}; a DAW that opens the driver before the device is up still sees the old shape"
        )),
        (Plan::NoRecord(why), _) => warns(format!(
            "instance {instance}: no shape record for the ASIO driver ({why}): its fallback 8 x 8 shows before the device is up"
        )),
        (Plan::NoDriver | Plan::NoDevice, Done::Removed) => says(format!(
            "instance {instance}: {without_a_driver}: an old shape record of this instance number was removed from {folder}"
        )),
        (Plan::NoDriver | Plan::NoDevice, Done::RemoveFailed(e)) => warns(format!(
            "instance {instance}: {without_a_driver}: an old shape record of this instance number could not be removed from {folder}: {e}"
        )),
        (Plan::Unreadable(why), _) => warns(format!(
            "instance {instance}: the device config does not read ({why}): the shape record stays as it was; the device refuses to start with this config"
        )),
        (Plan::NoDriver | Plan::NoDevice | Plan::Record(_), _) => None,
    }
}

#[cfg(test)]
mod tests;
