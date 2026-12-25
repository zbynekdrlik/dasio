//! The samples around a splice of a watched test tone (dasio#207): the log
//! line says where the tone broke and by how much, not what came instead. A
//! host that misses a buffer leaves a one-sample break (two clean pieces of
//! the tone set together), and the pieces tell whether its driver played an
//! old buffer, repeated one or skipped one, and whether the shift stayed.
//! One damaged sample or an abrupt gain step is one sample long too and has a
//! clip; lost packets leave longer breaks and none.
//!
//! The pump writes every sample into the channel's [`Clip`], a ring of
//! [`LEN`]; [`AFTER`] samples after a splice it closes it, and the ring
//! stands still until the run loop has taken it ([`Clip::take`]). A thread of
//! its own then writes the taken clip to a file ([`save`]).

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU64, Ordering};
use std::sync::{Mutex, PoisonError};

/// A clip's samples, 85 ms at 96 kHz.
pub const LEN: usize = 8192;
/// The samples a clip takes after its splice was seen, 64 ms at 96 kHz: past
/// the tone's next fit.
pub const AFTER: usize = 6144;
/// The folder of the clips in the instance folder.
pub const DIR: &str = "clicks";
/// The files kept: a later clip takes the place of the oldest.
pub const MAX_FILES: usize = 64;
/// How long a file is kept at least, in ms: an hour. A tone that breaks all
/// the time fills the folder once an hour; in between no clip is written.
pub const KEEP_MS: u128 = 3_600_000;
/// 24-bit steps of full scale.
const STEPS: f64 = 8_388_608.0;

/// One tone channel's ring: written by the pump, taken by the run loop.
pub struct Clip {
    samples: Box<[AtomicI32]>,
    /// Closed: the pump writes nothing until it is taken.
    closed: AtomicBool,
    /// The splice's media position, the position after the last sample and
    /// the samples that count.
    splice: AtomicU64,
    end: AtomicU64,
    have: AtomicU64,
}

impl Default for Clip {
    fn default() -> Self {
        Self {
            samples: (0..LEN).map(|_| AtomicI32::new(0)).collect(),
            closed: AtomicBool::new(false),
            splice: AtomicU64::new(0),
            end: AtomicU64::new(0),
            have: AtomicU64::new(0),
        }
    }
}

/// A clip as the run loop took it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Taken {
    /// The media position of the splice's first damaged sample.
    pub splice: u64,
    /// The media position of `samples[0]`.
    pub first: u64,
    /// The samples in 24-bit steps.
    pub samples: Vec<i32>,
}

/// The slot of media position `at`.
fn slot(at: u64) -> usize {
    (at % LEN as u64) as usize
}

impl Clip {
    /// The closed clip, if there is one; the pump records again after it.
    pub fn take(&self) -> Option<Taken> {
        if !self.closed.load(Ordering::Acquire) {
            return None;
        }
        let end = self.end.load(Ordering::Relaxed);
        let first = end - self.have.load(Ordering::Relaxed);
        let taken = Taken {
            splice: self.splice.load(Ordering::Relaxed),
            first,
            samples: (first..end)
                .map(|at| self.samples[slot(at)].load(Ordering::Relaxed))
                .collect(),
        };
        self.closed.store(false, Ordering::Release);
        Some(taken)
    }
}

/// The pump's side of one [`Clip`]; allocation-free.
#[derive(Default)]
pub(super) struct Recorder {
    /// The samples in the ring that follow each other up to now.
    have: usize,
    /// The samples still to take after a splice; 0 with none seen.
    left: usize,
    splice: u64,
}

impl Recorder {
    /// Back to the start (a discontinuity): the ring's samples do not count.
    pub(super) fn reset(&mut self) {
        self.have = 0;
        self.left = 0;
    }

    /// Sample `x` at media position `at`; `splice` is the splice the tone
    /// check found with it. A second splice within the clip is part of it.
    pub(super) fn feed(&mut self, x: f64, at: u64, splice: Option<u64>, out: &Clip) {
        if out.closed.load(Ordering::Acquire) {
            self.reset();
            return;
        }
        out.samples[slot(at)].store((x * STEPS).round() as i32, Ordering::Relaxed);
        self.have = (self.have + 1).min(LEN);
        if self.left > 0 {
            self.left -= 1;
            if self.left == 0 {
                out.splice.store(self.splice, Ordering::Relaxed);
                out.end.store(at + 1, Ordering::Relaxed);
                out.have.store(self.have as u64, Ordering::Relaxed);
                out.closed.store(true, Ordering::Release);
            }
        } else if let Some(s) = splice {
            self.splice = s;
            self.left = AFTER;
        }
    }
}

/// The file's text: a line of what it is, then one sample a line.
pub fn text(clip: &Taken, watch: &str, channel: &str, rate: u32) -> String {
    let mut s = format!(
        "# watch={watch} channel={channel} rate={rate} splice={} first={} (24-bit steps, one \
         sample a line)\n",
        clip.splice, clip.first
    );
    for x in &clip.samples {
        s.push_str(&x.to_string());
        s.push('\n');
    }
    s
}

/// When a file of the clips' folder was written, by its name
/// (`<unix_ms>-<channel>.txt`); `None` for one that is not the watch's.
fn written(name: &str) -> Option<u128> {
    let (ms, channel) = name.strip_suffix(".txt")?.split_once('-')?;
    let (ms, channel): (u128, usize) = (ms.parse().ok()?, channel.parse().ok()?);
    // Only the very name `save` gives, of 13 digits (the years 2001 to
    // 2286): a date such as `2026-12.txt` is somebody's own.
    (ms >= 1_000_000_000_000 && name == file_name(ms, channel)).then_some(ms)
}

fn file_name(unix_ms: u128, channel: usize) -> String {
    format!("{unix_ms}-{channel}.txt")
}

/// A clip written to its file.
#[derive(Debug, PartialEq, Eq)]
pub struct Saved {
    pub file: PathBuf,
    /// The names of the older files that went for it.
    pub gone: Vec<String>,
}

/// Writes `text` into the clips' folder of the instance folder `dir`. With
/// [`MAX_FILES`] there the oldest goes first, or the next one when it cannot
/// (somebody has it open); `None`, and nothing written, when none that is
/// [`KEEP_MS`] old goes.
pub fn save(
    dir: &Path,
    unix_ms: u128,
    channel: usize,
    text: &str,
) -> std::io::Result<Option<Saved>> {
    // A host's miss breaks both channels of the tone at once, each clip on
    // a thread of its own: one after the other.
    static ONE: Mutex<()> = Mutex::new(());
    let _one = ONE.lock().unwrap_or_else(PoisonError::into_inner);
    let dir = dir.join(DIR);
    std::fs::create_dir_all(&dir)?;
    let mut files = Vec::new();
    for entry in std::fs::read_dir(&dir)? {
        if let Ok(name) = entry?.file_name().into_string()
            && let Some(ms) = written(&name)
        {
            files.push((ms, name));
        }
    }
    files.sort();
    let mut left = files.len();
    let mut gone = Vec::new();
    for (ms, name) in files {
        if left < MAX_FILES || unix_ms.saturating_sub(ms) < KEEP_MS {
            break;
        }
        if std::fs::remove_file(dir.join(&name)).is_ok() {
            left -= 1;
            gone.push(name);
        }
    }
    if left >= MAX_FILES {
        return Ok(None);
    }
    let file = dir.join(file_name(unix_ms, channel));
    std::fs::write(&file, text)?;
    Ok(Some(Saved { file, gone }))
}

#[cfg(test)]
mod tests;
