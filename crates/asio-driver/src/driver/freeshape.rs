//! The free-run's shape (dasio#269): what the driver shows a DAW while no
//! device runs. Read once, in `init`, from the instance's shape record
//! (`shm::record`): never on the worker thread, never in a DAW callback.

use std::sync::atomic::Ordering;

use windows_sys::Win32::System::Diagnostics::Debug::OutputDebugStringA;

use super::{Driver, State};
use crate::freerun::FreeRun;

impl Driver {
    /// The shape, the rate and the block a DAW sees while no device runs:
    /// the service's record, else the old 8 x 8 ([`FreeRun::from_read`]).
    /// File IO: the caller holds no lock.
    pub(super) fn read_free_shape(&self) -> FreeRun {
        FreeRun::from_read(shm::record::read(&shm::record::default_dir(self.instance)))
    }

    /// Makes `free` the driver's shape, unless the DAW opened buffers
    /// meanwhile (the shape a DAW has open never changes under it). `why` is
    /// the reason there is no device; it goes after the shape's note in
    /// `getErrorMessage`, which shows only ~124 bytes and where the OS error
    /// in `why` is long. Returns the full line for the debugger's output
    /// (none when buffers are out): the caller prints it with no lock held,
    /// since the debugger side may block.
    pub(super) fn set_free_shape(
        &self,
        st: &mut State,
        free: FreeRun,
        why: String,
    ) -> Option<String> {
        if st.created.is_some() {
            st.error = why;
            return None;
        }
        self.rt.free_rate.store(free.rate, Ordering::Release);
        self.rt
            .free_block
            .store(free.shape.block, Ordering::Release);
        st.shape = Some(free.shape);
        st.error = format!("{}; {why}", free.brief());
        Some(free.line(self.instance))
    }
}

/// One line to the debugger's output (`OutputDebugString`).
pub(super) fn debug_line(text: &str) {
    let mut line: Vec<u8> = text.bytes().filter(|&b| b != 0).collect();
    line.push(0);
    // SAFETY: a NUL-terminated string.
    unsafe { OutputDebugStringA(line.as_ptr()) };
}
