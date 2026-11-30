// SPDX-License-Identifier: GPL-3.0-or-later

//! The shape record (dasio#269): the one small file per instance that tells
//! the ASIO driver, in a DAW's process, the shape its device will have
//! while no device runs yet (the boot wait, the address wait, a stopped
//! service). Without it the driver shows a DAW a made-up 8 x 8, and a DAW
//! that opens it then (Live on mbc, 30.11.2026) loses every channel it had
//! enabled above 8 for good.
//!
//! - The service writes it ([`write`], atomically) before any wait, from
//!   the configuration the device will really use. The driver reads it
//!   ([`read`]) once, when the DAW inits it: never on its worker thread,
//!   never in a DAW callback.
//! - It lives in the instance's data folder (`<ProgramData>\dasio\
//!   instance-<n>`, [`default_dir`]), which `install.ps1` leaves to SYSTEM
//!   and the administrators to change and to every user to read: a DAW as
//!   another, non-elevated user reads it, nobody but an administrator
//!   changes it. It carries no site data: counts, a block and a rate.
//! - A record lost to a power cut right after the rename (the folder is not
//!   flushed) is a missing record: the driver falls back to its old 8 x 8.
//! - 28 bytes, little-endian `u32`s: [`MAGIC`], [`VERSION`], rx, tx,
//!   block, rate, then an FNV-1a checksum of the first 24 bytes. Anything
//!   else (a missing, short, long, damaged, out-of-range or other-version
//!   file) is an error the driver answers with its old fallback.
//!
//! Portable, so it is tested on every OS.

use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

use crate::{APP_RATES, Shape};

/// `"DSHP"`.
pub const MAGIC: u32 = u32::from_le_bytes(*b"DSHP");
/// The record's layout version. A driver reads only its own.
pub const VERSION: u32 = 1;
/// The record's size, bytes: seven `u32`s.
pub const LEN: usize = 28;
/// The record's file name in the instance's data folder.
pub const FILE: &str = "shape.rec";
/// The file [`write`] makes first and renames over [`FILE`].
const TEMP: &str = "shape.rec.tmp";

/// The shape and the rate an instance's device has once it runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ShapeRecord {
    shape: Shape,
    rate: u32,
}

/// Why a record is not used.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RecordError {
    /// No file: the instance never had a record (or it was removed).
    Missing,
    /// The file could not be opened or read.
    Io(String),
    /// Not [`LEN`] bytes (the length found; a file longer than [`LEN`] is
    /// reported as `LEN + 1`).
    Size(usize),
    /// Not [`MAGIC`].
    Magic(u32),
    /// Another layout version than [`VERSION`].
    Version(u32),
    /// The checksum does not match the bytes before it.
    Checksum,
    /// Channels past `MAX_CHANNELS`, none at all, or a block the device
    /// cannot run.
    Shape { rx: u32, tx: u32, block: u32 },
    /// A rate no app may open the instance at.
    Rate(u32),
}

impl std::fmt::Display for RecordError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            RecordError::Missing => write!(f, "no record"),
            RecordError::Io(e) => write!(f, "the record could not be read: {e}"),
            RecordError::Size(n) => write!(f, "the record is {n} bytes, not {LEN}"),
            RecordError::Magic(m) => write!(f, "not a shape record (magic {m:#010x})"),
            RecordError::Version(v) => write!(f, "record version {v}, this driver reads {VERSION}"),
            RecordError::Checksum => write!(f, "the record is damaged (checksum)"),
            RecordError::Shape { rx, tx, block } => {
                write!(
                    f,
                    "the record's shape {rx}x{tx} at block {block} is not valid"
                )
            }
            RecordError::Rate(r) => write!(f, "the record's rate {r} Hz is not an app rate"),
        }
    }
}

/// What [`write`] did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Written {
    /// There was no record: this one is new.
    Created,
    /// Another record was there: replaced.
    Replaced,
    /// The same bytes were already there: nothing written.
    Unchanged,
}

/// FNV-1a, 32 bits.
fn checksum(bytes: &[u8]) -> u32 {
    bytes.iter().fold(0x811c_9dc5u32, |h, &b| {
        (h ^ u32::from(b)).wrapping_mul(0x0100_0193)
    })
}

/// Whether `shape` is one a record may carry: the device's own rules
/// ([`Shape::new`], re-checked because a [`Shape`]'s fields are public) and
/// at least one channel.
fn valid(shape: Shape) -> bool {
    Shape::new(shape.rx, shape.tx, shape.block) == Some(shape) && shape.rx + shape.tx > 0
}

impl ShapeRecord {
    /// `None` for a shape the device cannot have (see [`valid`]) or a rate
    /// that is not one of [`APP_RATES`].
    pub fn new(shape: Shape, rate: u32) -> Option<ShapeRecord> {
        (valid(shape) && APP_RATES.contains(&rate)).then_some(ShapeRecord { shape, rate })
    }

    /// The shape the device will have.
    pub fn shape(&self) -> Shape {
        self.shape
    }

    /// The device's sample rate, Hz.
    pub fn rate(&self) -> u32 {
        self.rate
    }

    /// The record's [`LEN`] bytes.
    pub fn encode(&self) -> [u8; LEN] {
        let words = [
            MAGIC,
            VERSION,
            self.shape.rx,
            self.shape.tx,
            self.shape.block,
            self.rate,
        ];
        let mut out = [0u8; LEN];
        for (i, w) in words.iter().enumerate() {
            out[4 * i..4 * i + 4].copy_from_slice(&w.to_le_bytes());
        }
        let sum = checksum(&out[..LEN - 4]);
        out[LEN - 4..].copy_from_slice(&sum.to_le_bytes());
        out
    }

    /// The record in `bytes`, checked end to end: its length, magic,
    /// version and checksum, then its shape and rate against the device's
    /// own limits. Never panics on any input.
    pub fn decode(bytes: &[u8]) -> Result<ShapeRecord, RecordError> {
        let Ok(raw) = <[u8; LEN]>::try_from(bytes) else {
            return Err(RecordError::Size(bytes.len()));
        };
        let word = |i: usize| {
            u32::from_le_bytes([raw[4 * i], raw[4 * i + 1], raw[4 * i + 2], raw[4 * i + 3]])
        };
        if word(0) != MAGIC {
            return Err(RecordError::Magic(word(0)));
        }
        if word(1) != VERSION {
            return Err(RecordError::Version(word(1)));
        }
        if word(6) != checksum(&raw[..LEN - 4]) {
            return Err(RecordError::Checksum);
        }
        let (rx, tx, block, rate) = (word(2), word(3), word(4), word(5));
        let shape = Shape::new(rx, tx, block)
            .filter(|s| valid(*s))
            .ok_or(RecordError::Shape { rx, tx, block })?;
        ShapeRecord::new(shape, rate).ok_or(RecordError::Rate(rate))
    }
}

/// Instance `instance`'s data folder under `program_data`.
pub fn instance_dir(program_data: &Path, instance: u32) -> PathBuf {
    program_data
        .join("dasio")
        .join(format!("instance-{instance}"))
}

/// The PC's ProgramData folder (the `ProgramData` variable, else
/// `C:\ProgramData`).
pub fn program_data() -> PathBuf {
    program_data_from(std::env::var_os("ProgramData"))
}

/// [`program_data`] for the value the variable has (`None`: unset).
fn program_data_from(var: Option<std::ffi::OsString>) -> PathBuf {
    var.filter(|v| !v.is_empty())
        .map_or_else(|| PathBuf::from(r"C:\ProgramData"), PathBuf::from)
}

/// Instance `instance`'s data folder on this PC: where the service writes
/// its record and the driver reads it.
pub fn default_dir(instance: u32) -> PathBuf {
    instance_dir(&program_data(), instance)
}

/// The file in `path`, at most [`LEN`] + 1 bytes of it (a longer file is
/// never read whole).
fn read_bounded(path: &Path) -> io::Result<Vec<u8>> {
    let file = std::fs::File::open(path)?;
    let mut bytes = Vec::new();
    file.take(LEN as u64 + 1).read_to_end(&mut bytes)?;
    Ok(bytes)
}

/// The record in `dir`.
pub fn read(dir: &Path) -> Result<ShapeRecord, RecordError> {
    match read_bounded(&dir.join(FILE)) {
        Ok(bytes) => ShapeRecord::decode(&bytes),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Err(RecordError::Missing),
        Err(e) => Err(RecordError::Io(e.to_string())),
    }
}

/// Makes `rec` the record in `dir` (the folder is made when missing):
/// written to a temporary file next to it, flushed to disk, then renamed
/// over the old one, so a reader sees the whole old record or the whole new
/// one, never half. The same bytes already there are not written again.
pub fn write(dir: &Path, rec: &ShapeRecord) -> io::Result<Written> {
    let bytes = rec.encode();
    let path = dir.join(FILE);
    let before = read_bounded(&path);
    if before.as_ref().is_ok_and(|old| *old == bytes) {
        return Ok(Written::Unchanged);
    }
    std::fs::create_dir_all(dir)?;
    let temp = dir.join(TEMP);
    let made = std::fs::File::create(&temp).and_then(|mut f| {
        f.write_all(&bytes)?;
        f.sync_all()
    });
    let moved = made.and_then(|()| std::fs::rename(&temp, &path));
    if let Err(e) = moved {
        // A failed attempt leaves nothing behind (the old record stays).
        let _ = std::fs::remove_file(&temp);
        return Err(e);
    }
    Ok(if before.is_ok() {
        Written::Replaced
    } else {
        Written::Created
    })
}

/// Removes the record in `dir` (an uninstalled or reused instance number
/// never keeps the last one's); whether there was one.
pub fn remove(dir: &Path) -> io::Result<bool> {
    let _ = std::fs::remove_file(dir.join(TEMP));
    match std::fs::remove_file(dir.join(FILE)) {
        Ok(()) => Ok(true),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e),
    }
}

#[cfg(test)]
mod tests;
