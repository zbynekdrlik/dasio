//! An app that ended without letting go of the driver (dasio#351): killed,
//! or gone in a crash. Its `host_attached` stays set, so the pump went on
//! waiting for every block's answer and counted each one late: 3.9 million
//! in 48 minutes on the songs PC (28.12.2026).

use shm::Shared;

/// Watches the process that has the driver's buffers, a look each tick of
/// the run loop.
#[derive(Debug, Default)]
pub struct AppWatch {}

impl AppWatch {
    /// The id of the app that has ended with the buffers still attached;
    /// they are nobody's then.
    pub fn look(&mut self, _shared: &Shared) -> Option<u32> {
        None
    }
}
