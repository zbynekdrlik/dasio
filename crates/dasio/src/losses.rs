//! dasio's part of the device's loss figures (dstack issue 673, asked by
//! dasio#24 for the rig test): the blocks the DAW lost, which dstack answers
//! on the info port beside its own counts. Pure, so tested everywhere; the
//! run loop hands it over at every counts tick.

use dstack::info::AppLosses;

use crate::startup::Split;

/// The DAW kind's losses from its header counts as last taken
/// ([`crate::app_status::DAW_STARTUP`] order): blocks the DAW never got, and
/// blocks whose answer came after its slot (late or stale; nothing uses such
/// an answer, its block plays as silence). An answer that came during the
/// pump's wait (`waited`) is no loss. A block can be in both, so
/// `startup_missed`, the three counts' sum in the start-up windows, is not a
/// number of blocks: 0 means none lost there.
///
/// Taken counts only: a live read shows a rise in the running counts which
/// the next tick may still move to the start-up's (a DAW that attached
/// meanwhile), and a total here must never fall. What a DAW loses between
/// the last tick and its own rate change (a new section, counts from 0) is
/// in no count, the counts line's neither; the change interrupts it anyway.
pub fn daw(counts: &Split<4>) -> AppLosses {
    let [late, missed, stale, _waited] = counts.running();
    let [startup_late, startup_missed, startup_stale, _waited] = counts.part().startup;
    AppLosses {
        missed,
        late: late.saturating_add(stale),
        startup_missed: startup_missed
            .saturating_add(startup_late)
            .saturating_add(startup_stale),
    }
}

#[cfg(test)]
mod tests;
