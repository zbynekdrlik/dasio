//! When the bridge's wait gives the processor away (dasio#351).
//!
//! The wait for a missing answer (`Bridge::wait_for`) keeps the processor:
//! a yield may cost the very block it is to save. That is right for a late
//! answer now and then. An app that hangs, or was ended and cannot finish,
//! stays attached and never answers: every block is waited for up to its
//! deadline, the next one is due by then, and the pump never comes to
//! dstack's own wait, which yields. One processor of the PC is then gone
//! for everything else, and a program that ends has to run on each: Windows
//! stood for 14 minutes on the songs PC (28.12.2026). An app that is too
//! slow for its block does the same while it lasts.
//!
//! So the wait keeps a score of the app's answers. Once the app is behind
//! for some blocks, the wait goes on as before but yields between its looks,
//! as dstack's does. A thread of lower priority that is ready on the pump's
//! processor may then hold it for its slice (1.4 to 1.7 ms measured) and
//! cost a block. An app that keeps up never gets there; one at 95 % of its
//! block period or more, at 64 samples, can before it misses a block.

/// The score from which the wait gives: 8 blocks in a row in vain (5.9 ms at
/// 64 samples and 96 kHz with a margin of 128, 23.9 ms at 256 with 512).
pub const LIMIT: u32 = 24;

/// What a wait in vain adds; an answer waited for adds 1, one that was there
/// takes 1 off. An app that is in time every second or third block still
/// reaches the limit; one that is late now and then never does.
const VAIN: u32 = 3;

/// The score ends here: a wait in vain and an answer in time by turns stay
/// at the limit or over it.
const TOP: u32 = LIMIT + VAIN - 1;

/// The score, one per bridge, on the pump's thread.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Patience(u32);

impl Patience {
    /// Whether the next wait gives the processor away between its looks.
    pub fn gives(self) -> bool {
        self.0 >= LIMIT
    }

    /// A block's answer was there, no wait.
    pub fn at_once(&mut self) {
        self.0 = self.0.saturating_sub(1);
    }

    /// A block's answer came while it was waited for.
    pub fn waited(&mut self) {
        self.add(1);
    }

    /// A block's answer did not come in time.
    pub fn in_vain(&mut self) {
        self.add(VAIN);
    }

    fn add(&mut self, n: u32) {
        self.0 = (self.0 + n).min(TOP);
    }
}

#[cfg(test)]
mod tests;
