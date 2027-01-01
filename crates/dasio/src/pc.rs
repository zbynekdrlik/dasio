//! What a bridge instance asks of its computer: the device started with
//! this system's rights and CPUs, a stop asked from outside, where its
//! helper threads run, and whether what it cannot run without is still
//! there. One bridge loop ([`crate::run_bridge`]) runs on both systems.
//!
//! - **Windows:** [`crate::run`]'s functions, the DAW kind's own: the
//!   process's CPUs and priority class, dasio's NDIS filter, the service's
//!   stop event, the PC profile.
//! - **Linux:** systemd does that part. The unit gives the process the CPUs
//!   that are not the sound's (`CPUAffinity=`; dstack pins its own threads
//!   beside them) and the right to run them in real time (`LimitRTPRIO=`),
//!   and stops it with SIGTERM, which the device's host hears. There is no
//!   filter (dstack sends the audio) and no PC profile.

#[cfg(windows)]
pub(crate) use crate::run::{
    StopEvent, place_helpers, profile::ProfileWatch, start_device, tx_path,
};

/// Whether dasio's NDIS filter came unbound from the device's adapter.
#[cfg(windows)]
pub(crate) fn filter_gone() -> bool {
    crate::kernel_tx::windows::unbound()
}

#[cfg(not(windows))]
mod linux;
#[cfg(not(windows))]
pub(crate) use linux::{
    ProfileWatch, StopEvent, filter_gone, place_helpers, start_device, tx_path,
};
