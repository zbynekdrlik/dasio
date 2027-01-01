//! [`super`] on Linux: what systemd does not do for the instance already.

use std::sync::Arc;
use std::sync::atomic::AtomicU32;

use dstack::host;

use crate::app_status::TxPath;
use crate::start::Ready;

/// The device prepared on `ip`. The process's CPUs and its right to run in
/// real time are the unit's.
pub(crate) fn start_device(
    cfg: dstack::device::DeviceConfig,
    ip: std::net::Ipv4Addr,
    clock: host::ClockSource,
    _tuning: crate::Tuning,
) -> Result<Ready, String> {
    crate::start::prepare(cfg, ip, clock)
}

/// Windows' named stop event has no brother here: systemd stops the
/// process with SIGTERM, and the device's host reports it.
pub(crate) struct StopEvent;

impl StopEvent {
    pub(crate) fn create(_instance: u32) -> std::io::Result<Self> {
        Ok(Self)
    }

    pub(crate) fn is_set(&self) -> bool {
        false
    }
}

/// The helper threads start on the unit's CPUs and stay there: a thread
/// takes the CPUs of the one that began it.
pub(crate) fn place_helpers(_own: usize) {}

/// The audio goes out on the device's own sockets.
pub(crate) fn tx_path(_kernel_tx: bool) -> TxPath {
    TxPath::Udp
}

/// There is no filter to lose.
pub(crate) fn filter_gone() -> bool {
    false
}

/// The PC profile is Windows' settings: here nothing is checked, and the
/// status says so (`u32::MAX` problems: none counted).
pub(crate) struct ProfileWatch;

impl ProfileWatch {
    pub(crate) fn new(_own: usize) -> Self {
        Self
    }

    pub(crate) fn start_in_process(&self, _problems: &Arc<AtomicU32>) {}

    pub(crate) fn must_have(&self) -> Option<String> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// None of Windows' reasons to end a device exists here, whatever the
    /// flags say: only the device itself, or systemd, ends it.
    #[test]
    fn nothing_of_windows_ends_an_instance_here() {
        assert!(!StopEvent::create(1).unwrap().is_set());
        assert!(!filter_gone());
        assert_eq!(ProfileWatch::new(0).must_have(), None);
        assert_eq!(tx_path(true), TxPath::Udp);
    }
}
