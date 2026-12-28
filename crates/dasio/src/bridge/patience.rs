//! How long the bridge goes on waiting for an app that does not answer
//! (dasio#351).
//!
//! The wait for a missing answer (`Bridge::wait_for`) does not give the
//! processor away: a yield there may cost the block it is to save. That is
//! right for one late answer. An app that hangs, or was ended and cannot
//! finish, stays attached and never answers: every block is waited for up to
//! its deadline, the next one is due by then, and the pump never comes to
//! dstack's own wait, which yields. One processor of the PC is then gone
//! for everything else, and a program that ends has to run on each: Windows
//! stood for 14 minutes on the songs PC (28.12.2026).
//!
//! So the patience is limited: after [`VAIN_MAX`] blocks waited for in vain
//! in a row the bridge rests, for [`REST`] blocks at least and until the app
//! has returned a block. A slow app that answers every block too late gets
//! the wait back after each rest, and the PC its processor in each.

/// Blocks in a row waited for in vain before the bridge rests: 5 ms at 64
/// samples and 96 kHz, 21 ms at 256.
pub const VAIN_MAX: u32 = 8;

/// The blocks a rest lasts at least. The first few only bring the pump back
/// on time (it is behind by up to the work margin), in the others it waits
/// yielding.
pub const REST: u32 = 8;

/// The state of the wait, one per bridge, on the pump's thread.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Patience {
    /// Blocks in a row waited for in vain.
    vain: u32,
    /// A rest: the blocks it still lasts, and the app's newest block when
    /// it began.
    rest: Option<(u32, u64)>,
}

impl Patience {
    /// Whether to wait for a missing answer; `ack` is the newest block the
    /// app returned.
    pub fn waits(&mut self, ack: u64) -> bool {
        match &mut self.rest {
            None => true,
            Some((0, stood_at)) if *stood_at != ack => {
                *self = Patience::default();
                true
            }
            Some((left, _)) => {
                *left = left.saturating_sub(1);
                false
            }
        }
    }

    /// An answer was in time, with the wait or without it.
    pub fn answered(&mut self) {
        *self = Patience::default();
    }

    /// A wait ended without the answer; `ack` as in [`Patience::waits`].
    /// Whether a rest begins with it.
    pub fn in_vain(&mut self, ack: u64) -> bool {
        self.vain += 1;
        let rests = self.vain >= VAIN_MAX;
        if rests {
            self.rest = Some((REST, ack));
        }
        rests
    }
}

#[cfg(test)]
mod tests;
