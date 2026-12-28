//! `dasio run` for an instance that only keeps the PC (`pc_only`, dasio#24):
//! no Dante device, no shared memory, no ASIO driver. The service goes on
//! holding off what Windows turns back on and checking the PC profile at the
//! other kinds' times, for a PC whose sound another dstack app makes.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::{Duration, Instant};

use tracing::info;

use crate::run::StopEvent;
use crate::run::profile::ProfileWatch;

/// Runs instance `instance` until its stop event or `stop_asked`. A
/// must-have item that is missing is a WARN here as every other finding:
/// there is no device to stop for it. The config's CPUs are no longer this
/// instance's, so the checks go where Windows puts them.
pub(crate) fn run(instance: u32, stop_asked: &AtomicBool) -> Result<(), String> {
    info!("this instance keeps the PC only (pc_only in its config): no Dante device, no driver");
    let stop_event = StopEvent::create(instance).map_err(|e| format!("the stop event: {e}"))?;
    let problems = Arc::new(AtomicU32::new(u32::MAX));
    let profile = ProfileWatch::new(0);
    let (mut last, mut checks) = (None::<Instant>, 0u32);
    loop {
        let now = Instant::now();
        if crate::pc_profile::check_due(last.map(|t| now.duration_since(t).as_secs()), checks) {
            last = Some(now);
            checks = crate::pc_profile::checks_after(checks, profile.start(&problems));
        }
        if stop_event.is_set() || stop_asked.load(Ordering::Acquire) {
            info!("a stop was asked");
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(250));
    }
}
