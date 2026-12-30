//! The bridge's gains (dasio#294, the owner's decision of 16.12.2026 on
//! songplayer#403): the level matching between Dante and the local ASIO
//! system (Waves SoundGrid), done once, at the bridge.
//!
//! The instance folder's `gains.toml` ([`FILE`]), beside `device.toml` and
//! not in it: dtray refuses a `[bridge]` key it does not know, and this
//! file is read live.
//!
//! ```toml
//! [to_asio.devices]      # Dante -> ASIO, by the source Dante device
//! songplayer-pp = -20.0
//! [to_asio.channels]     # by the device's RX channel number (1-based)
//! 3 = -2.5
//! [from_asio.channels]   # ASIO -> Dante, by the TX channel number
//! 1 = -6.0
//! [level_difference]     # both directions by one number (dasio#392)
//! db = 11.0              # Dante -> ASIO every channel -11 dB
//! tx = [5, 6]            # ASIO -> Dante these TX channels +11 dB
//! ```
//!
//! The level difference and a device's or channel's own gain add up. A TX
//! channel follows it only when it is named: the way back never becomes
//! louder by itself. dcontroller sets all of it through [`crate::rig`],
//! which writes this file ([`Gains::to_toml`]).
//!
//! A device's gain follows the subscriptions: every RX channel patched
//! from it has the gain, also after a re-patch. A device's and a channel's
//! gain add up. No file, or 0 dB: the samples are untouched.
//!
//! **Never louder by accident.** The file's change is taken only after two
//! equal reads ([`Keeper`]), so never half written; a broken or a missing
//! file keeps the gains that run (an emptied file ends them); at the start a
//! broken one is an error.
//! A change of gain is a ramp ([`RAMP_MS`]), and a driver opened again
//! starts at its gain, not at unity.
//!
//! [`Gained`] scales the outputs of the two processors the bridge already
//! has: the driver's side (its outputs are the RX channels) and the TX
//! thread's fill (its outputs are the TX channels). Its targets are atomics
//! ([`Table`]): no lock, no allocation in the audio callbacks. Pure, tested
//! on every OS; `run_bridge.rs` (Windows glue) calls it.

use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use dstack_audio_io::{Block, Process};

use crate::levels::{self, Levels, Meter, View};

/// The file in the instance's folder.
pub const FILE: &str = "gains.toml";

/// What [`Gains::to_toml`] writes above the gains.
const HEADER: &str = "\
# The bridge's gains in dB (dasio#294, dasio#392), read live, no restart.
# Written by dasio for a change over its API (rig.toml); a change by hand
# counts too. To end the gains leave only comments here; do not delete the
# file while dasio runs.

";

/// How often the run loop reads the file.
pub const READ_EVERY: Duration = Duration::from_secs(1);

/// A gain's range, dB (songplayer's output gain has the same).
pub const MIN_DB: f64 = -60.0;
pub const MAX_DB: f64 = 12.0;

/// The level difference's range, dB.
pub const MIN_DIFFERENCE_DB: f64 = -24.0;
pub const MAX_DIFFERENCE_DB: f64 = 24.0;

/// The level difference's table.
const DIFFERENCE: &str = "level_difference";

/// How long a change of gain takes, ms: no step in the audio.
pub const RAMP_MS: u32 = 20;

/// How long a channel patched to another source keeps the lower of both
/// gains: dstack's manager ends the old route at its next tick (250 ms),
/// after the subscription already names the new source, so the old audio
/// must not play at the new source's higher gain.
pub const HOLD: Duration = Duration::from_secs(1);

/// The level difference between the ASIO system and Dante (dasio#392).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Difference {
    /// dB: taken from every channel into ASIO, added on the way back.
    pub db: f64,
    /// The TX channels (0-based) that follow it on the way back.
    pub tx: BTreeSet<usize>,
}

/// The gains as the file names them, dB.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Gains {
    pub difference: Difference,
    /// By the source Dante device's name as written.
    pub to_asio_devices: BTreeMap<String, f64>,
    /// By the RX channel (0-based).
    pub to_asio_channels: BTreeMap<usize, f64>,
    /// By the TX channel (0-based).
    pub from_asio_channels: BTreeMap<usize, f64>,
}

/// The gains of `text` for a device with `rx` RX and `tx` TX channels.
pub fn parse(text: &str, rx: usize, tx: usize) -> Result<Gains, String> {
    // Windows editors may write a byte order mark.
    let text = text.trim_start_matches('\u{feff}');
    let table: toml::Table = text.parse().map_err(|e| format!("{FILE}: {e}"))?;
    let mut gains = Gains::default();
    for (side, v) in &table {
        let toml::Value::Table(parts) = v else {
            return Err(format!("{FILE}: `{side}` must be a table"));
        };
        if side == DIFFERENCE {
            gains.difference = difference(parts, tx)?;
            continue;
        }
        for (part, v) in parts {
            let toml::Value::Table(entries) = v else {
                return Err(format!("{FILE}: `{side}.{part}` must be a table"));
            };
            match (side.as_str(), part.as_str()) {
                ("to_asio", "devices") => gains.to_asio_devices = devices(entries)?,
                ("to_asio", "channels") => {
                    gains.to_asio_channels = channels(entries, "to_asio", "RX", rx)?;
                }
                ("from_asio", "channels") => {
                    gains.from_asio_channels = channels(entries, "from_asio", "TX", tx)?;
                }
                _ => {
                    return Err(format!(
                        "{FILE}: unknown table `{side}.{part}` (known: to_asio.devices, \
                         to_asio.channels, from_asio.channels, {DIFFERENCE})"
                    ));
                }
            }
        }
    }
    Ok(gains)
}

/// The level difference's table: `db`, and the TX channels `tx` (1-based)
/// that follow it (none without the key).
fn difference(entries: &toml::Table, tx: usize) -> Result<Difference, String> {
    if let Some(k) = entries.keys().find(|k| *k != "db" && *k != "tx") {
        return Err(format!(
            "{FILE}: unknown key `{DIFFERENCE}.{k}` (known: db, tx)"
        ));
    }
    let db = match entries.get("db") {
        Some(toml::Value::Float(f)) => *f,
        Some(toml::Value::Integer(i)) => *i as f64,
        _ => return Err(format!("{FILE}: `{DIFFERENCE}.db` must be a number of dB")),
    };
    if !(MIN_DIFFERENCE_DB..=MAX_DIFFERENCE_DB).contains(&db) {
        return Err(format!(
            "{FILE}: `{DIFFERENCE}.db` is {db} dB: {MIN_DIFFERENCE_DB} to {MAX_DIFFERENCE_DB}"
        ));
    }
    let mut out = Difference {
        db,
        tx: BTreeSet::new(),
    };
    let list = match entries.get("tx") {
        None => return Ok(out),
        Some(toml::Value::Array(list)) => list,
        Some(_) => return Err(format!("{FILE}: `{DIFFERENCE}.tx` must be a list")),
    };
    for v in list {
        let n = v
            .as_integer()
            .and_then(|n| usize::try_from(n).ok())
            .filter(|n| (1..=tx).contains(n))
            .ok_or_else(|| {
                format!(
                    "{FILE}: `{DIFFERENCE}.tx`: {v} is not one of the device's {tx} TX channels \
                     (1-based)"
                )
            })?;
        if !out.tx.insert(n - 1) {
            return Err(format!("{FILE}: `{DIFFERENCE}.tx`: {n} is given twice"));
        }
    }
    Ok(out)
}

fn devices(entries: &toml::Table) -> Result<BTreeMap<String, f64>, String> {
    let mut out: BTreeMap<String, f64> = BTreeMap::new();
    for (name, v) in entries {
        // Dante's names do not tell case apart.
        if out.keys().any(|k| k.eq_ignore_ascii_case(name)) {
            return Err(format!("{FILE}: the device {name} is given twice"));
        }
        out.insert(name.clone(), db(v, name)?);
    }
    Ok(out)
}

fn channels(
    entries: &toml::Table,
    side: &str,
    what: &str,
    count: usize,
) -> Result<BTreeMap<usize, f64>, String> {
    let mut out = BTreeMap::new();
    for (key, v) in entries {
        let Some(n) = key
            .parse::<usize>()
            .ok()
            .filter(|n| (1..=count).contains(n))
        else {
            return Err(format!(
                "{FILE}: `{side}.channels`: {key} is not one of the device's {count} {what} \
                 channels (1-based)"
            ));
        };
        if out.insert(n - 1, db(v, key)?).is_some() {
            return Err(format!("{FILE}: `{side}.channels`: {n} is given twice"));
        }
    }
    Ok(out)
}

/// A gain in dB: a number (whole or not) within the range.
fn db(v: &toml::Value, of: &str) -> Result<f64, String> {
    let n = match v {
        toml::Value::Float(f) => *f,
        toml::Value::Integer(i) => *i as f64,
        _ => return Err(format!("{FILE}: the gain of {of} must be a number of dB")),
    };
    if (MIN_DB..=MAX_DB).contains(&n) {
        Ok(n)
    } else {
        Err(format!(
            "{FILE}: the gain of {of} is {n} dB: {MIN_DB} to {MAX_DB}"
        ))
    }
}

impl Gains {
    /// The gain of each RX channel, dB ([`Gains::to_asio_sums`]), within
    /// [`MAX_DB`].
    pub fn to_asio(&self, sources: &[Option<String>]) -> Vec<f64> {
        let sums = self.to_asio_sums(sources);
        sums.into_iter().map(|db| db.min(MAX_DB)).collect()
    }

    /// What each RX channel's gains add up to, dB: `sources` is its
    /// subscription's Dante device (`None`: not subscribed); the level
    /// difference is taken from every one.
    pub fn to_asio_sums(&self, sources: &[Option<String>]) -> Vec<f64> {
        sources
            .iter()
            .enumerate()
            .map(|(rx, source)| {
                let device = source.as_deref().and_then(|s| {
                    self.to_asio_devices
                        .iter()
                        .find(|(name, _)| name.eq_ignore_ascii_case(s))
                        .map(|(_, db)| *db)
                });
                let channel = self.to_asio_channels.get(&rx).copied();
                device.unwrap_or(0.0) + channel.unwrap_or(0.0) - self.difference.db
            })
            .collect()
    }

    /// The gain of each of the `tx` TX channels, dB
    /// ([`Gains::from_asio_sums`]), within [`MAX_DB`].
    pub fn from_asio(&self, tx: usize) -> Vec<f64> {
        let sums = self.from_asio_sums(tx);
        sums.into_iter().map(|db| db.min(MAX_DB)).collect()
    }

    /// What each TX channel's gains add up to, dB: its own, and the level
    /// difference when it follows it.
    pub fn from_asio_sums(&self, tx: usize) -> Vec<f64> {
        (0..tx)
            .map(|c| {
                let own = self.from_asio_channels.get(&c).copied().unwrap_or(0.0);
                let follows = self.difference.tx.contains(&c);
                own + if follows { self.difference.db } else { 0.0 }
            })
            .collect()
    }

    /// The file's text for these gains, which [`parse`] reads back as they
    /// are; a gain of 0 dB is left out.
    pub fn to_toml(&self) -> String {
        use toml::{Table, Value};
        let numbers = |of: &BTreeMap<usize, f64>| -> Table {
            of.iter()
                .filter(|(_, db)| **db != 0.0)
                .map(|(c, db)| ((c + 1).to_string(), Value::Float(*db)))
                .collect()
        };
        let devices: Table = self
            .to_asio_devices
            .iter()
            .filter(|(_, db)| **db != 0.0)
            .map(|(name, db)| (name.clone(), Value::Float(*db)))
            .collect();
        let mut out = Table::new();
        if self.difference != Difference::default() {
            let tx = self.difference.tx.iter();
            let tx = tx.map(|&c| Value::Integer(c as i64 + 1)).collect();
            out.insert(
                DIFFERENCE.into(),
                Value::Table(Table::from_iter([
                    ("db".to_string(), Value::Float(self.difference.db)),
                    ("tx".to_string(), Value::Array(tx)),
                ])),
            );
        }
        let mut put = |side: &str, part: &str, gains: Table| {
            if gains.is_empty() {
                return;
            }
            let side = out.entry(side).or_insert_with(|| Table::new().into());
            if let Value::Table(parts) = side {
                parts.insert(part.into(), gains.into());
            }
        };
        put("to_asio", "devices", devices);
        put("to_asio", "channels", numbers(&self.to_asio_channels));
        put("from_asio", "channels", numbers(&self.from_asio_channels));
        format!("{HEADER}{out}")
    }

    /// The devices with a gain that no RX channel is patched from.
    pub fn unused<'a>(&'a self, sources: &[Option<String>]) -> Vec<&'a str> {
        self.to_asio_devices
            .keys()
            .filter(|name| {
                !sources
                    .iter()
                    .flatten()
                    .any(|s| name.eq_ignore_ascii_case(s))
            })
            .map(String::as_str)
            .collect()
    }

    /// The gains for the log and the tray's line; empty without any. A
    /// device no RX channel is patched from says so.
    pub fn describe(&self, sources: &[Option<String>]) -> String {
        let unused = self.unused(sources);
        let difference = (self.difference.db != 0.0).then(|| {
            let tx = self.difference.tx.iter();
            let tx: Vec<String> = tx.map(|c| (c + 1).to_string()).collect();
            let back = match tx.as_slice() {
                [] => "on no TX channel".to_string(),
                tx => format!("on TX {}", tx.join(" ")),
            };
            format!(
                "level difference {:+.1} dB (back {back})",
                self.difference.db
            )
        });
        let devices = self.to_asio_devices.iter().map(|(name, db)| {
            let note = if unused.contains(&name.as_str()) {
                " (patched to no channel)"
            } else {
                ""
            };
            format!("{name} {db:+.1} dB{note}")
        });
        let rx = self
            .to_asio_channels
            .iter()
            .map(|(c, db)| format!("RX {} {db:+.1} dB", c + 1));
        let tx = self
            .from_asio_channels
            .iter()
            .map(|(c, db)| format!("TX {} {db:+.1} dB", c + 1));
        let all = difference.into_iter().chain(devices).chain(rx).chain(tx);
        all.collect::<Vec<_>>().join(", ")
    }
}

/// The file's text, followed from the run loop.
#[derive(Debug)]
pub struct Keeper {
    rx: usize,
    tx: usize,
    gains: Gains,
    /// The last look's read, decided when the next one equals it.
    last: Result<String, String>,
    /// `last` was decided.
    decided: bool,
    /// Why the file is not used now: the gains stay as they were.
    problem: Option<String>,
}

impl Keeper {
    /// The start's read: a missing file is no gain, an unreadable or a
    /// broken one an error.
    pub fn new(read: io::Result<String>, rx: usize, tx: usize) -> Result<Self, String> {
        let text = match read {
            Ok(text) => text,
            Err(e) if e.kind() == io::ErrorKind::NotFound => String::new(),
            Err(e) => return Err(format!("{FILE}: {e}")),
        };
        Ok(Self {
            rx,
            tx,
            gains: parse(&text, rx, tx)?,
            last: Ok(text),
            decided: true,
            problem: None,
        })
    }

    /// The gains that run.
    pub fn gains(&self) -> &Gains {
        &self.gains
    }

    /// The run loop's read ([`READ_EVERY`]): a new text counts once two
    /// reads in a row gave it. Why it cannot be used, said once.
    pub fn look(&mut self, read: io::Result<String>) -> Option<String> {
        let read = self.as_kept(read);
        if read != self.last {
            self.last = read;
            self.decided = false;
            return None;
        }
        if self.decided {
            return None;
        }
        self.decided = true;
        let parsed = match &self.last {
            Ok(text) => parse(text, self.rx, self.tx),
            Err(e) => Err(format!("{FILE}: {e}")),
        };
        self.problem = match parsed {
            Ok(g) => {
                self.gains = g;
                None
            }
            Err(e) => Some(e),
        };
        self.problem.clone()
    }

    /// `read` as [`Keeper::look`] compares it.
    fn as_kept(&self, read: io::Result<String>) -> Result<String, String> {
        match read {
            // No file and no gain: an instance that never had one.
            Err(e) if e.kind() == io::ErrorKind::NotFound && self.gains == Gains::default() => {
                Ok(String::new())
            }
            r => r.map_err(|e| e.to_string()),
        }
    }

    /// Whether `read` is what the last decision was made on: nobody changed
    /// the file since.
    pub fn decided_on(&self, read: io::Result<String>) -> bool {
        self.decided && self.as_kept(read) == self.last
    }
}

/// `db` as a factor; 0 dB is exactly 1.
pub fn factor(db: f64) -> f64 {
    10f64.powf(db / 20.0)
}

/// What one direction's audio callback shares with the run loop, one entry
/// per channel: the target factors, written by the loop, and the peaks the
/// callback leaves for it.
#[derive(Debug)]
pub struct Table {
    factors: Vec<AtomicU64>,
    meter: Meter,
}

impl Table {
    /// The factors of the gains `db`.
    pub fn new(db: &[f64]) -> Self {
        Table {
            factors: db
                .iter()
                .map(|&d| AtomicU64::new(factor(d).to_bits()))
                .collect(),
            meter: Meter::new(db.len()),
        }
    }

    /// The gains `db` from now on.
    pub fn set(&self, db: &[f64]) {
        for (slot, &d) in self.factors.iter().zip(db) {
            slot.store(factor(d).to_bits(), Ordering::Relaxed);
        }
    }

    /// Channel `ch`'s factor; 1 for a channel it does not hold.
    fn get(&self, ch: usize) -> f64 {
        self.factors
            .get(ch)
            .map_or(1.0, |s| f64::from_bits(s.load(Ordering::Relaxed)))
    }
}

/// One channel's way to its target.
#[derive(Debug, Clone, Copy)]
struct Ramp {
    now: f64,
    target: f64,
    step: f64,
    left: u32,
}

impl Ramp {
    fn at(factor: f64) -> Self {
        Ramp {
            now: factor,
            target: factor,
            step: 0.0,
            left: 0,
        }
    }

    /// Scales `samples` on the way to `target`, `frames` long.
    fn run(&mut self, samples: &mut [f64], target: f64, frames: u32) {
        if target != self.target {
            self.target = target;
            self.left = frames;
            self.step = (target - self.now) / f64::from(frames);
        }
        for s in samples {
            if self.left > 0 {
                self.left -= 1;
                // The last step lands on the target itself.
                self.now = if self.left == 0 {
                    self.target
                } else {
                    self.now + self.step
                };
            }
            *s *= self.now;
        }
    }
}

/// `inner` with each output channel scaled by its gain of `table`.
pub struct Gained<P> {
    inner: P,
    table: Arc<Table>,
    ramps: Vec<Ramp>,
    frames: u32,
}

impl<P: Process> Gained<P> {
    /// `inner`, whose blocks run at `rate` Hz, at the gains `table` has
    /// now (no ramp from unity: a driver opened again is never louder).
    pub fn new(inner: P, table: Arc<Table>, rate: u32) -> Self {
        let ramps = (0..table.factors.len())
            .map(|c| Ramp::at(table.get(c)))
            .collect();
        Gained {
            inner,
            table,
            ramps,
            frames: (rate / 1000 * RAMP_MS).max(1),
        }
    }
}

impl<P: Process> Process for Gained<P> {
    #[cfg_attr(dasio_rtsan, sanitize(realtime = "nonblocking"))]
    fn process(&mut self, block: &mut Block<'_>) {
        self.inner.process(block);
        for (c, ramp) in self.ramps.iter_mut().enumerate() {
            let samples = block.output(c);
            let (before, was) = (levels::peak(samples), ramp.now);
            ramp.run(samples, self.table.get(c), self.frames);
            // Exact at a gain that stands; within a ramp's 20 ms the louder
            // of its two ends.
            self.table.meter.note(c, before, before * was.max(ramp.now));
        }
    }

    fn discontinuity(&mut self) {
        self.inner.discontinuity();
    }
}

/// The gains as the status shows them.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Shown {
    /// [`Gains::describe`].
    pub text: String,
    /// Every RX and every TX channel's gain, dB.
    pub to_asio: Vec<f64>,
    pub from_asio: Vec<f64>,
    /// Why the file is not used now (the gains stay as they were).
    pub problem: Option<String>,
    /// A device with a gain is patched to no channel: a renamed device
    /// would play without its gain.
    pub unpatched: bool,
}

/// The running gains: the file's keeper, both tables and what is shown.
#[derive(Debug)]
pub struct Live {
    keeper: Keeper,
    /// Each RX channel's source device, the last one while it has none: the
    /// audio still in the buffers after an unpatch keeps its gain.
    sources: Vec<Option<String>>,
    /// Each RX channel's highest gain (dB) and until when, after it was
    /// patched to another source ([`HOLD`]).
    holds: Vec<Option<(f64, Instant)>>,
    to_asio: Arc<Table>,
    from_asio: Arc<Table>,
    /// Both directions' levels, taken from the tables' meters.
    to_asio_levels: Levels,
    from_asio_levels: Levels,
    /// Each RX channel's source device now.
    patched: Vec<Option<String>>,
    shown: Shown,
    /// The run loop ended: nobody reads the file any more.
    closed: bool,
}

/// What a refresh changed, for the log.
#[derive(Debug, Clone, PartialEq)]
pub struct Changed {
    /// The gains now.
    pub text: String,
    /// [`Shown::unpatched`].
    pub warn: bool,
}

impl Live {
    /// The gains of `keeper` on the RX channels patched from `sources`.
    pub fn new(keeper: Keeper, sources: Vec<Option<String>>) -> Self {
        let shown = shown(&keeper, &sources, &sources);
        let start = Instant::now();
        Live {
            to_asio: Arc::new(Table::new(&shown.to_asio)),
            from_asio: Arc::new(Table::new(&shown.from_asio)),
            to_asio_levels: Levels::new(shown.to_asio.len(), start),
            from_asio_levels: Levels::new(shown.from_asio.len(), start),
            patched: sources.clone(),
            shown,
            holds: vec![None; sources.len()],
            sources,
            keeper,
            closed: false,
        }
    }

    /// The run loop ended: a change of the file is taken by nobody.
    pub fn close(&mut self) {
        self.closed = true;
    }

    /// Whether the run loop ended.
    pub fn closed(&self) -> bool {
        self.closed
    }

    /// The Dante -> ASIO table (one factor per RX channel).
    pub fn to_asio(&self) -> Arc<Table> {
        Arc::clone(&self.to_asio)
    }

    /// The ASIO -> Dante table (one factor per TX channel).
    pub fn from_asio(&self) -> Arc<Table> {
        Arc::clone(&self.from_asio)
    }

    /// What the status shows.
    pub fn shown(&self) -> &Shown {
        &self.shown
    }

    /// The gains that run, as the file names them.
    pub fn gains(&self) -> &Gains {
        self.keeper.gains()
    }

    /// The file's keeper.
    pub fn keeper(&self) -> &Keeper {
        &self.keeper
    }

    /// Each RX channel's source device, the last one while it has none:
    /// whose gain the channel has.
    pub fn sources(&self) -> &[Option<String>] {
        &self.sources
    }

    /// Each RX channel's source device now (`None`: not subscribed).
    pub fn patched(&self) -> &[Option<String>] {
        &self.patched
    }

    /// The run loop's take of both meters at `now`.
    pub fn look_at_levels(&mut self, now: Instant) {
        self.to_asio_levels.look(&self.to_asio.meter, now);
        self.from_asio_levels.look(&self.from_asio.meter, now);
    }

    /// RX channel `ch`'s levels on the way into ASIO, at `now`.
    pub fn to_asio_level(&self, ch: usize, now: Instant) -> View {
        self.to_asio_levels.view(ch, now)
    }

    /// TX channel `ch`'s levels on the way back to Dante, at `now`.
    pub fn from_asio_level(&self, ch: usize, now: Instant) -> View {
        self.from_asio_levels.view(ch, now)
    }

    /// The run loop's read of the file ([`Keeper::look`]); a
    /// [`Live::refresh`] follows it.
    pub fn file_read(&mut self, read: io::Result<String>) -> Option<String> {
        self.keeper.look(read)
    }

    /// Follows the file and the subscriptions `sources` into the tables at
    /// `now`; what changed, if anything.
    pub fn refresh(&mut self, sources: &[Option<String>], now: Instant) -> Option<Changed> {
        for (c, (known, source)) in self.sources.iter_mut().zip(sources).enumerate() {
            if source.is_some() && source != known {
                known.clone_from(source);
                self.holds[c] = Some((self.shown.to_asio[c], now + HOLD));
            }
        }
        if self.patched != sources {
            self.patched = sources.to_vec();
        }
        let mut shown = shown(&self.keeper, &self.sources, sources);
        for (db, hold) in shown.to_asio.iter_mut().zip(&self.holds) {
            if let Some((top, until)) = *hold
                && now < until
            {
                *db = db.min(top);
            }
        }
        if shown == self.shown {
            return None;
        }
        self.to_asio.set(&shown.to_asio);
        self.from_asio.set(&shown.from_asio);
        self.shown = shown;
        Some(self.state())
    }

    /// The gains now, for the log.
    pub fn state(&self) -> Changed {
        Changed {
            text: if self.shown.text.is_empty() {
                "none: every channel at 0 dB".to_string()
            } else {
                self.shown.text.clone()
            },
            warn: self.shown.unpatched,
        }
    }
}

/// What `keeper`'s gains show: each RX channel's from `sources`, the
/// devices with no channel from the subscriptions `now`.
fn shown(keeper: &Keeper, sources: &[Option<String>], now: &[Option<String>]) -> Shown {
    let g = keeper.gains();
    Shown {
        text: g.describe(now),
        to_asio: g.to_asio(sources),
        from_asio: g.from_asio(keeper.tx),
        problem: keeper.problem.clone(),
        unpatched: !g.unused(now).is_empty(),
    }
}

#[cfg(test)]
mod tests;
