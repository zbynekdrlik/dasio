// SPDX-License-Identifier: GPL-3.0-or-later

//! The shared memory between the ASIO driver (in the DAW's process) and its
//! instance's device process (plan Task 5).
//!
//! One mapping per instance: a [`Header`], then two halves of buffers, each
//! half holding the RX buffers (the DAW's inputs) then the TX buffers (its
//! outputs), one per channel, `block` samples of `i32` (24 bits left-justified,
//! ASIO's `Int32LSB`), each 64-byte aligned. The device is the clock: per
//! block it fills the inputs of half `seq % 2`, bumps [`Header::seq`] and
//! signals the block event; the driver's thread hands that half to the DAW
//! and, once the DAW has written its outputs, stores the same number in
//! [`Header::ack`] and signals the ready event.

use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};

/// `"DASI"`.
pub const MAGIC: u32 = u32::from_le_bytes(*b"DASI");
/// The layout's version. 4: one section per device session, found through
/// the instance's directory; 5: the directory carries the DAW's asked
/// sample rate (dasio#107); 6: the header carries the pump's lost time by
/// cause (dasio#114). `scripts/install.ps1`'s `$ShmProtocol` is the same
/// number: a held driver of another protocol makes it refuse.
pub const VERSION: u32 = 6;
/// [`Header::start`] of a block with no media time (no clock).
pub const NO_START: u64 = u64::MAX;
/// Every buffer starts on this boundary.
pub const ALIGN: usize = 64;
/// The most channels each way.
pub const MAX_CHANNELS: u32 = 64;
/// The blocks the device can run (its pump's).
pub const BLOCKS: [u32; 5] = [16, 32, 64, 128, 256];
/// The longest block a section may carry: an app's block at its own rate
/// ([`Shape::app`]; the device's block at most 256 at 96 kHz, an app's
/// at most that, dasio#107).
pub const MAX_APP_BLOCK: u32 = 512;
/// The sample rates an app may open an instance at (dasio#107): the
/// device stays at the network's 96 kHz and converts for the others.
pub const APP_RATES: [u32; 3] = [44_100, 48_000, 96_000];

/// `rate` as one of [`APP_RATES`] (a whole number of Hz); `None` for any
/// other.
pub fn app_rate(rate: f64) -> Option<u32> {
    APP_RATES.into_iter().find(|&r| f64::from(r) == rate)
}

/// The start of the mapping.
#[repr(C, align(64))]
#[derive(Debug, Default)]
pub struct Header {
    pub magic: AtomicU32,
    pub version: AtomicU32,
    /// The DAW's inputs (the device's RX channels).
    pub rx: AtomicU32,
    /// The DAW's outputs (the device's TX channels).
    pub tx: AtomicU32,
    /// Samples per buffer (the device's block, the ASIO buffer size).
    pub block: AtomicU32,
    /// Samples a second.
    pub rate: AtomicU32,
    /// The DAW's input latency the driver reports, samples: the age of a
    /// block's first input sample when the block reaches the DAW (B + P).
    pub latency_in: AtomicU32,
    /// The DAW's output latency, samples: from the block's hand-over until
    /// its first sample plays at a receiver (W + the TX latency we advertise).
    pub latency_out: AtomicU32,
    /// The device process's id (the driver checks it is alive).
    pub device_pid: AtomicU32,
    /// How the DAW drives the driver ([`HostUse`] bits, set once each,
    /// dasio#28 E4). In what was padding: drivers before 0.1.36 leave it 0.
    pub host_uses: AtomicU32,
    /// Blocks the device published (half `seq % 2` is the newest).
    pub seq: AtomicU64,
    /// The newest block whose outputs the DAW returned.
    pub ack: AtomicU64,
    /// The device's last sign of life, ms (the device's clock).
    pub heartbeat_ms: AtomicU64,
    /// 1 while a driver has the buffers.
    pub host_attached: AtomicU32,
    /// The DAW's `getLatencies` calls (dasio#28 E4): one more after a reset
    /// or a latency change shows it read the new latencies. In what was
    /// padding: drivers before 0.1.36 leave it 0.
    pub latency_reads: AtomicU32,
    /// Blocks whose outputs came too late (sent as silence).
    pub late: AtomicU64,
    /// Blocks the driver never handed to the DAW (the device's seq moved on
    /// by more than one between two hand-overs).
    pub missed: AtomicU64,
    /// The media time of each half's block, its first input sample
    /// (written before its seq; [`NO_START`] without a clock): the DAW's
    /// sample position runs on it.
    pub start: [AtomicU64; 2],
    /// The block whose outputs the driver last returned (its seq with
    /// [`ACKED_MARK`]) and when the DAW's callback for it started (ns on the
    /// system-wide performance counter, `qpc_ns` on Windows). Written by
    /// [`Header::ack_block`] together with [`Header::ack`], read by
    /// [`Header::entered`]: the record stays until the driver returns its
    /// next block, whatever block it enters meanwhile, so even a stall the
    /// driver skips blocks after keeps its split (dasio#22). In what was the
    /// header's padding: the size, the offsets and [`VERSION`] stay. Older
    /// drivers wrote other values here (0.1.18: the entered seq, no mark;
    /// 0.1.21: the entered seq with bit 63); theirs are never read.
    pub acked_seq: AtomicU64,
    pub acked_entered_ns: AtomicU64,
    /// The messages the driver sent its DAW (dasio#28 E16): reset
    /// requests in the low 32 bits, latency changes in the high 32
    /// ([`Header::note_message`], [`Header::messages`]). In what was
    /// padding: drivers before 0.1.34 leave it 0.
    pub driver_messages: AtomicU64,
    /// The device pump's lost time since the device started, µs (the
    /// blocks its re-bootstraps skipped, at the pump's block time), by
    /// cause (dasio#114): `pump_lost_late_us` while the pump only woke
    /// late, past its margin, as measured at that wake (the environment:
    /// a CPU taken from the pump); `pump_lost_device_us` for everything
    /// else (another cause, a wake not measured, an overrun unless the
    /// pump's sleep alone was past its margin). The device writes both
    /// before its heartbeat each tick.
    pub pump_lost_late_us: AtomicU64,
    pub pump_lost_device_us: AtomicU64,
}

/// A message the driver sends its DAW, counted in
/// [`Header::driver_messages`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DriverMessage {
    /// `kAsioResetRequest`.
    Reset,
    /// `kAsioLatenciesChanged`.
    Latencies,
}

/// How a DAW drives the driver, a bit each in [`Header::host_uses`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HostUse {
    /// The DAW calls `outputReady` once its outputs are written.
    OutputReady = 1,
    /// The DAW's callbacks take `bufferSwitchTimeInfo`.
    TimeInfo = 2,
}

/// Set in [`Header::acked_seq`] by a driver that writes the ack record.
pub const ACKED_MARK: u64 = 1 << 62;

impl Header {
    /// The driver returns block `seq`'s outputs; the DAW's callback for it
    /// started at `entered_ns` (0: unknown). The record first, then the
    /// ack: a reader that sees the ack sees the record.
    pub fn ack_block(&self, seq: u64, entered_ns: u64) {
        // 0 while the start changes: a reader never pairs a seq with
        // another block's start.
        self.acked_seq.store(0, Ordering::Release);
        self.acked_entered_ns.store(entered_ns, Ordering::Release);
        self.acked_seq.store(seq | ACKED_MARK, Ordering::Release);
        self.ack.store(seq, Ordering::Release);
    }

    /// When the DAW's callback for block `seq` started, while `seq` is the
    /// block the driver last returned; `None` once it has returned another,
    /// for an unknown start, or from an older driver. A reader late by a
    /// whole block (the next ack came first) gets `None`: that block counts
    /// in the turnaround's total but not in its split.
    pub fn entered(&self, seq: u64) -> Option<u64> {
        let first = self.acked_seq.load(Ordering::Acquire);
        let ns = self.acked_entered_ns.load(Ordering::Acquire);
        let second = self.acked_seq.load(Ordering::Acquire);
        paired(seq, first, ns, second)
    }

    /// The driver sends its DAW `m`.
    pub fn note_message(&self, m: DriverMessage) {
        let one = match m {
            DriverMessage::Reset => 1,
            DriverMessage::Latencies => 1 << 32,
        };
        self.driver_messages.fetch_add(one, Ordering::Relaxed);
    }

    /// The reset requests and latency changes the driver sent its DAW.
    pub fn messages(&self) -> (u32, u32) {
        split_messages(self.driver_messages.load(Ordering::Relaxed))
    }

    /// The DAW drives the driver with `u`. A bit already set is not
    /// written again: called per block, it costs a read only.
    pub fn note_use(&self, u: HostUse) {
        let bit = u as u32;
        if self.host_uses.load(Ordering::Relaxed) & bit == 0 {
            self.host_uses.fetch_or(bit, Ordering::Relaxed);
        }
    }

    /// Whether the DAW drives the driver with `u`.
    pub fn uses(&self, u: HostUse) -> bool {
        self.host_uses.load(Ordering::Relaxed) & u as u32 != 0
    }

    /// The DAW read the latencies once more.
    pub fn note_latency_read(&self) {
        self.latency_reads.fetch_add(1, Ordering::Relaxed);
    }
}

/// [`Header::driver_messages`] as (reset requests, latency changes).
pub fn split_messages(v: u64) -> (u32, u32) {
    (v as u32, (v >> 32) as u32)
}

/// The start a reader of block `seq` may take from one read of the ack
/// record: the mark before (`first`) and after (`second`) its start (`ns`).
/// Both must be `seq`'s mark (a change between them is a torn read), and
/// the start known.
pub fn paired(seq: u64, first: u64, ns: u64, second: u64) -> Option<u64> {
    let want = seq | ACKED_MARK;
    (seq != 0 && first == want && second == want && ns != 0).then_some(ns)
}

/// `ticks` of a counter running at `freq` per second, in ns (no overflow
/// for any `u64` tick count).
pub fn ticks_to_ns(ticks: u64, freq: u64) -> u64 {
    let freq = u128::from(freq.max(1));
    let ns =
        u128::from(ticks) / freq * 1_000_000_000 + u128::from(ticks) % freq * 1_000_000_000 / freq;
    u64::try_from(ns).unwrap_or(u64::MAX)
}

/// The layout's shape: channels each way and the block.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Shape {
    pub rx: u32,
    pub tx: u32,
    pub block: u32,
}

impl Shape {
    /// `None` past [`MAX_CHANNELS`] or with a block outside [`BLOCKS`].
    pub fn new(rx: u32, tx: u32, block: u32) -> Option<Shape> {
        (rx <= MAX_CHANNELS && tx <= MAX_CHANNELS && BLOCKS.contains(&block)).then_some(Shape {
            rx,
            tx,
            block,
        })
    }

    /// A section's shape for an app's block (at the app's rate, dasio#107):
    /// any block from 1 to [`MAX_APP_BLOCK`]. `None` past
    /// [`MAX_CHANNELS`] or outside that.
    pub fn app(rx: u32, tx: u32, block: u32) -> Option<Shape> {
        (rx <= MAX_CHANNELS && tx <= MAX_CHANNELS && (1..=MAX_APP_BLOCK).contains(&block))
            .then_some(Shape { rx, tx, block })
    }

    /// One buffer's bytes, rounded up to [`ALIGN`].
    fn buffer_bytes(self) -> usize {
        (self.block as usize * 4).next_multiple_of(ALIGN)
    }

    /// One half's bytes.
    fn half_bytes(self) -> usize {
        (self.rx + self.tx) as usize * self.buffer_bytes()
    }

    /// The whole mapping's bytes.
    pub fn size(self) -> usize {
        std::mem::size_of::<Header>().next_multiple_of(ALIGN) + 2 * self.half_bytes()
    }

    /// The byte offset of a buffer: `half` 0 or 1, the DAW's `input` or
    /// output, channel `ch` (from 0). `None` past the shape.
    pub fn buffer_offset(self, half: u32, input: bool, ch: u32) -> Option<usize> {
        let count = if input { self.rx } else { self.tx };
        if half > 1 || ch >= count {
            return None;
        }
        let index = if input { ch } else { self.rx + ch } as usize;
        Some(
            std::mem::size_of::<Header>().next_multiple_of(ALIGN)
                + half as usize * self.half_bytes()
                + index * self.buffer_bytes(),
        )
    }
}

mod lock;
pub mod record;
pub use lock::{LOCK_MARGIN, page_span, working_set};

#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use windows::{
    LockFailed, Locked, Shared, host_pid, locked_bytes, qpc_ns, request_rate, requested_rate,
};

#[cfg(test)]
mod tests;
