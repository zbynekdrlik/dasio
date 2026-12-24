use std::time::Duration;

use super::*;
use crate::app_status::DAW_STARTUP;

fn s(secs: u64) -> Duration {
    Duration::from_secs(secs)
}

/// `(missed, late, startup_missed)` of the counts taken so far.
fn read(counts: &Split<4>) -> (u64, u64, u64) {
    let l = daw(counts);
    (l.missed, l.late, l.startup_missed)
}

#[test]
fn the_header_s_order_is_the_one_read_here() {
    assert_eq!(
        DAW_STARTUP.map(|(key, _)| key),
        ["late_blocks", "driver_missed", "stale", "waited"]
    );
    // The totals the split takes (Windows glue) come in the same order.
    let serve = include_str!("../run/serve.rs").replace("\r\n", "\n");
    let at = serve
        .find("fn header_totals(")
        .expect("the header's totals");
    let body = &serve[at..at + serve[at..].find("\n}\n").expect("its end")];
    let places = [
        "h.late.load",
        "h.missed.load",
        "c.stale.load",
        "c.waited.load",
    ]
    .map(|read| body.find(read).expect(read));
    assert!(places.is_sorted(), "{places:?}");
}

#[test]
fn a_block_never_got_and_a_late_answer_are_losses_a_waited_one_is_not() {
    let mut counts = Split::<4>::default();
    assert_eq!(read(&counts), (0, 0, 0));
    // The start-up window: its counts' sum, apart from the running.
    counts.take(s(10), [20, 7, 1, 300]);
    assert_eq!(read(&counts), (0, 0, 28));
    counts.take(s(300), [22, 7, 1, 400]);
    assert_eq!(read(&counts), (0, 0, 30));
    // Running: 3 blocks never got; 31 late answers and 2 stale ones.
    counts.take(s(310), [22 + 31, 7 + 3, 1 + 2, 9000]);
    assert_eq!(read(&counts), (3, 33, 30));
}

#[test]
fn a_total_never_falls_when_a_daw_attaches_between_two_ticks() {
    let mut counts = Split::<4>::default();
    counts.take(s(300), [0; 4]);
    counts.take(s(310), [5, 4, 0, 0]);
    assert_eq!(read(&counts), (4, 5, 0));
    // The DAW starts again and loses blocks: a live read would show them as
    // running ones until the tick finds the attach.
    assert_eq!(counts.shown([45, 34, 0, 0]), [45, 34, 0, 0]);
    assert_eq!(read(&counts), (4, 5, 0), "nothing until they are taken");
    counts.restart_window();
    counts.take(s(320), [45, 34, 0, 0]);
    assert_eq!(read(&counts), (4, 5, 70), "the new start's own");
}

#[test]
fn the_run_loop_hands_them_over_at_every_counts_tick() {
    // Windows glue: without the call the device answers `app` 0 and the rig
    // test does not see the blocks the DAW lost.
    let src = include_str!("../run.rs").replace("\r\n", "\n");
    let tick = src.find("if counts.due(now) {").expect("the counts tick");
    let end = src[tick..].find("turnaround.lock()").expect("what follows") + tick;
    let call = "media.loss_figures().set_app(phase_counts.losses());";
    assert_eq!(src.matches(call).count(), 1);
    let line = src[tick..end].find("phase_counts.tick(").expect("the line");
    let at = src[tick..end].find(call).expect("inside the counts tick");
    assert!(line < at, "after the tick took the counts");
    // What it hands over is the header's split.
    let counts = include_str!("../run/counts.rs").replace("\r\n", "\n");
    assert!(counts.contains("crate::losses::daw(&self.header.lock()"));
}
