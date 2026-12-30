//! The bridge's own level meter (dasio#392): each channel's highest
//! magnitude before and after its gain, in both directions.
//!
//! The audio callback leaves the peaks in a [`Meter`] ([`Meter::note`]:
//! atomics only, no lock, no allocation); the run loop empties it every
//! pass into the [`Levels`] it keeps: the level now, the highest one since
//! the start and the last hour's before the gain, which says how much a
//! channel can still take ([`crate::rig::refusal`]). Dante's meter (dstack's
//! heartbeat) shows a channel into ASIO before its gain only.
//!
//! Over [`FULL`] a sample is cut at full scale by the ASIO format's or the
//! TX ring's conversion: [`View::cut`] says so for [`CUT_SHOWN`].

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

/// Full scale, with room for the most negative integer sample (its value
/// over the positive full scale is a hair above 1): not a cut.
pub const FULL: f64 = 1.000_001;

/// Whether a peak is cut where the sound leaves the bridge.
pub fn is_cut(peak: f64) -> bool {
    peak > FULL
}

/// How long a cut channel stays shown.
pub const CUT_SHOWN: Duration = Duration::from_secs(10);

/// Under this a channel is silent (−120 dBFS): no level.
const SILENT: f64 = 1e-6;

/// The minutes the level before the gain is kept for.
const MINUTES: usize = 60;

/// The highest magnitude of `samples`.
pub fn peak(samples: &[f64]) -> f64 {
    samples.iter().fold(0.0, |top, s| s.abs().max(top))
}

/// `peak` in dBFS, `None` for silence.
pub fn dbfs(peak: f64) -> Option<f64> {
    (peak > SILENT).then(|| 20.0 * peak.log10())
}

/// One channel's highest magnitudes since the run loop took them.
#[derive(Debug, Default)]
struct Slot {
    before: AtomicU64,
    after: AtomicU64,
}

/// One direction's peaks, written by its audio callback.
#[derive(Debug)]
pub struct Meter(Vec<Slot>);

impl Meter {
    pub fn new(channels: usize) -> Self {
        Meter((0..channels).map(|_| Slot::default()).collect())
    }

    /// Channel `ch`'s block peaked at `before` its gain and `after` it. The
    /// bits of two positive numbers compare as the numbers do.
    pub fn note(&self, ch: usize, before: f64, after: f64) {
        if let Some(s) = self.0.get(ch) {
            s.before.fetch_max(before.to_bits(), Ordering::Relaxed);
            s.after.fetch_max(after.to_bits(), Ordering::Relaxed);
        }
    }

    /// Channel `ch`'s peaks since the last take: before and after its gain.
    fn take(&self, ch: usize) -> (f64, f64) {
        self.0.get(ch).map_or((0.0, 0.0), |s| {
            let of = |a: &AtomicU64| f64::from_bits(a.swap(0, Ordering::Relaxed));
            (of(&s.before), of(&s.after))
        })
    }
}

/// One channel's levels as kept.
#[derive(Debug, Clone)]
struct Kept {
    /// The second `second` and the one before it, after the gain.
    second: u64,
    now: [f64; 2],
    /// The last [`MINUTES`] minutes before the gain, by minute.
    minute: u64,
    minutes: [f64; MINUTES],
    /// Since the start, after the gain.
    top: f64,
    cut: Option<Instant>,
}

/// One channel's levels, dBFS; `None` is silence.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct View {
    /// After the gain, this second and the last one.
    pub now: Option<f64>,
    /// After the gain, the highest since the start.
    pub top: Option<f64>,
    /// Before the gain, the highest of the last hour.
    pub hour_before: Option<f64>,
    /// It was cut at full scale within the last [`CUT_SHOWN`].
    pub cut: bool,
}

/// One direction's levels, kept by the run loop.
#[derive(Debug)]
pub struct Levels {
    start: Instant,
    channels: Vec<Kept>,
}

impl Levels {
    pub fn new(channels: usize, start: Instant) -> Self {
        let none = Kept {
            second: 0,
            now: [0.0; 2],
            minute: 0,
            minutes: [0.0; MINUTES],
            top: 0.0,
            cut: None,
        };
        Levels {
            start,
            channels: vec![none; channels],
        }
    }

    /// Empties `meter` into the levels at `now`.
    pub fn look(&mut self, meter: &Meter, now: Instant) {
        let second = now.saturating_duration_since(self.start).as_secs();
        for (ch, k) in self.channels.iter_mut().enumerate() {
            let (before, after) = meter.take(ch);
            k.now = match second.saturating_sub(k.second) {
                0 => k.now,
                1 => [0.0, k.now[0]],
                _ => [0.0; 2],
            };
            k.second = second;
            k.now[0] = k.now[0].max(after);
            let minute = second / 60;
            for m in (k.minute + 1..=minute).rev().take(MINUTES) {
                k.minutes[m as usize % MINUTES] = 0.0;
            }
            k.minute = minute;
            let slot = &mut k.minutes[minute as usize % MINUTES];
            *slot = slot.max(before);
            k.top = k.top.max(after);
            if is_cut(after) {
                k.cut = Some(now);
            }
        }
    }

    /// Channel `ch`'s levels at `now` (none for a channel it does not hold).
    pub fn view(&self, ch: usize, now: Instant) -> View {
        self.channels.get(ch).map_or_else(View::default, |k| View {
            now: dbfs(k.now[0].max(k.now[1])),
            top: dbfs(k.top),
            hour_before: dbfs(peak(&k.minutes)),
            cut: k
                .cut
                .is_some_and(|at| now.saturating_duration_since(at) < CUT_SHOWN),
        })
    }
}

#[cfg(test)]
mod tests;
