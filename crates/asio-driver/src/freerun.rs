//! The shape a DAW sees while no device runs (dasio#269): the instance's
//! shape record when there is a valid one, else the old 8 x 8 fallback.
//!
//! A DAW that opens the driver in the device's boot wait must see the
//! device's real channel count, or it permanently drops the channels it had
//! enabled above 8 (Live on mbc, 30.11.2026). The service writes the record
//! before any wait (`shm::record`); the driver reads it once, in `init`,
//! and keeps the answer in its state: the shape a DAW has open never
//! changes under it. Portable, so it is tested on every OS.

use shm::Shape;
use shm::record::{RecordError, ShapeRecord};

use crate::rate::DEFAULT_RATE;

/// The shape for an instance with no valid record (dasio's first choice:
/// it only exists so a DAW can open the driver at all).
pub const NO_DEVICE_SHAPE: Shape = Shape {
    rx: 8,
    tx: 8,
    block: 32,
};

/// Where a free-run's shape came from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Source {
    /// The service's record.
    Record,
    /// The old fallback, and why the record was not used.
    Fallback(RecordError),
}

/// What the driver reports and runs at while no device is there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FreeRun {
    /// Channels and block, for `getChannels`, `getChannelInfo`,
    /// `getBufferSize`, `createBuffers` and the free-run's period.
    pub shape: Shape,
    /// The free-run's rate, Hz (until the DAW sets another).
    pub rate: u32,
    pub source: Source,
}

impl FreeRun {
    /// The free-run for what reading the record gave.
    pub fn from_read(read: Result<ShapeRecord, RecordError>) -> FreeRun {
        match read {
            Ok(rec) => FreeRun {
                shape: rec.shape(),
                rate: rec.rate(),
                source: Source::Record,
            },
            Err(e) => FreeRun {
                shape: NO_DEVICE_SHAPE,
                rate: DEFAULT_RATE,
                source: Source::Fallback(e),
            },
        }
    }

    /// Whether the shape is the service's record's.
    pub fn from_record(&self) -> bool {
        self.source == Source::Record
    }

    /// A short note for `getErrorMessage` (the DAW shows only ~124 bytes
    /// of it, after the reason there is no device).
    pub fn brief(&self) -> String {
        let s = self.shape;
        let how = match &self.source {
            Source::Record => "record",
            Source::Fallback(RecordError::Missing) => "no record",
            Source::Fallback(_) => "record refused",
        };
        format!("free-run {}x{} block {} ({how})", s.rx, s.tx, s.block)
    }

    /// The full line for the debug output: the shape, its source and, for
    /// a fallback, the exact reason.
    pub fn line(&self, instance: u32) -> String {
        let s = self.shape;
        match &self.source {
            Source::Record => format!(
                "dasio {instance}: no device yet, free-run at the service's record: {} in, {} out, block {}, {} Hz",
                s.rx, s.tx, s.block, self.rate
            ),
            Source::Fallback(e) => format!(
                "dasio {instance}: no device yet, free-run at the {} x {} fallback, block {} ({e})",
                s.rx, s.tx, s.block
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(rx: u32, tx: u32, block: u32, rate: u32) -> ShapeRecord {
        ShapeRecord::new(Shape::new(rx, tx, block).unwrap(), rate).unwrap()
    }

    #[test]
    fn a_record_is_the_shape_while_no_device_runs() {
        // mbc's shape: the DAW must see it from the first call.
        let f = FreeRun::from_read(Ok(record(54, 32, 256, 96_000)));
        assert_eq!(f.shape, Shape::new(54, 32, 256).unwrap());
        assert_eq!(f.rate, 96_000);
        assert!(f.from_record());
        assert_eq!(f.source, Source::Record);
    }

    #[test]
    fn the_record_s_rate_is_the_free_run_s() {
        let f = FreeRun::from_read(Ok(record(2, 2, 64, 48_000)));
        assert_eq!(f.rate, 48_000);
    }

    #[test]
    fn no_valid_record_is_the_old_fallback() {
        for e in [
            RecordError::Missing,
            RecordError::Io("denied".into()),
            RecordError::Size(3),
            RecordError::Magic(1),
            RecordError::Version(2),
            RecordError::Checksum,
            RecordError::Shape {
                rx: 65,
                tx: 0,
                block: 32,
            },
            RecordError::Rate(7),
        ] {
            let f = FreeRun::from_read(Err(e.clone()));
            assert_eq!(f.shape, NO_DEVICE_SHAPE, "{e}");
            assert_eq!(f.rate, DEFAULT_RATE, "{e}");
            assert!(!f.from_record(), "{e}");
            assert_eq!(f.source, Source::Fallback(e));
        }
        assert_eq!(
            (
                NO_DEVICE_SHAPE.rx,
                NO_DEVICE_SHAPE.tx,
                NO_DEVICE_SHAPE.block
            ),
            (8, 8, 32)
        );
    }

    #[test]
    fn the_diagnostics_say_which_one_was_used() {
        let used = FreeRun::from_read(Ok(record(54, 32, 256, 96_000)));
        assert_eq!(used.brief(), "free-run 54x32 block 256 (record)");
        assert_eq!(
            used.line(3),
            "dasio 3: no device yet, free-run at the service's record: 54 in, 32 out, block 256, 96000 Hz"
        );

        let missing = FreeRun::from_read(Err(RecordError::Missing));
        assert_eq!(missing.brief(), "free-run 8x8 block 32 (no record)");
        assert_eq!(
            missing.line(3),
            "dasio 3: no device yet, free-run at the 8 x 8 fallback, block 32 (no record)"
        );

        let bad = FreeRun::from_read(Err(RecordError::Checksum));
        assert_eq!(bad.brief(), "free-run 8x8 block 32 (record refused)");
        assert_eq!(
            bad.line(3),
            "dasio 3: no device yet, free-run at the 8 x 8 fallback, block 32 (the record is damaged (checksum))"
        );
    }
}
