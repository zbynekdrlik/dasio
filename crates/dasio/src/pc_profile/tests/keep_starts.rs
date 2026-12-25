//! The keeper's wait ends at the start of a process an entry gives CPUs to
//! (dasio#24): Live counts its CPUs once, about a second after its start.

use std::sync::mpsc::{TryRecvError, channel};
use std::time::{Duration, Instant};

use super::*;
use crate::pc_profile::keep::{next_pass, pass_lines, start_line, start_wakes};

/// Longer than any wait that ends at a start may take, even on a busy PC.
const LONG: Duration = Duration::from_secs(20);

fn mbc() -> Profile {
    parse(
        "name = \"mbc\"\n\
         [[process]]\nexe = \"Ableton Live 12 Suite.exe\"\naffinity = \"0xFF0\"\npriority = \"high\"\n\
         [[process]]\nexe = \"named.exe\"\npriority = \"high\"\n",
    )
    .unwrap()
}

#[test]
fn a_start_wakes_the_keeper_only_when_an_entry_gives_it_cpus() {
    let p = mbc();
    assert!(start_wakes(&p, "Ableton Live 12 Suite.exe"));
    assert!(start_wakes(&p, "ABLETON LIVE 12 SUITE.EXE"));
    // A priority can wait for the next pass, and no entry names the third.
    assert!(!start_wakes(&p, "named.exe"));
    assert!(!start_wakes(&p, "notepad.exe"));
}

#[test]
fn the_start_of_a_held_app_ends_the_wait_at_once() {
    let (tx, rx) = channel();
    // A process nobody holds starts first.
    tx.send(5).unwrap();
    tx.send(7).unwrap();
    let began = Instant::now();
    // Its helpers, told by then: the one pass sees them too.
    tx.send(8).unwrap();
    tx.send(9).unwrap();
    assert_eq!(next_pass(Some(&rx), LONG, |pid| pid >= 7), Some(7));
    assert!(began.elapsed() < LONG / 2, "{:?}", began.elapsed());
    assert_eq!(rx.try_recv(), Err(TryRecvError::Empty));
}

#[test]
fn starts_nobody_waits_for_never_end_nor_stretch_the_wait() {
    let (tx, rx) = channel();
    let every = Duration::from_millis(200);
    for pid in 1..50 {
        tx.send(pid).unwrap();
    }
    let began = Instant::now();
    assert_eq!(next_pass(Some(&rx), every, |_| false), None);
    assert!(began.elapsed() >= every, "{:?}", began.elapsed());
}

#[test]
fn starts_that_never_stop_do_not_hold_the_pass_back() {
    let (tx, rx) = channel();
    tx.send(1).unwrap();
    let began = Instant::now();
    // Each look at one start brings the next; a wait that never ended would
    // return the start of 5 s later.
    let woke = next_pass(Some(&rx), Duration::from_millis(50), |_| {
        tx.send(1).unwrap();
        began.elapsed() > Duration::from_secs(5)
    });
    assert_eq!(woke, None);
}

#[test]
fn the_log_names_the_start_and_how_young_the_process_was() {
    assert_eq!(
        start_line("Ableton Live 12 Suite.exe", 2000, 130),
        "Ableton Live 12 Suite.exe (pid 2000) started 130 ms ago: a pass at once"
    );
}

#[test]
fn a_start_is_told_only_with_what_its_pass_changed() {
    let start = || Some("Live started".to_string());
    let kept = || vec!["CPUs".to_string(), "priority".to_string()];
    assert_eq!(
        pass_lines(start(), kept()),
        ["Live started", "CPUs", "priority"]
    );
    assert_eq!(pass_lines(None, kept()), ["CPUs", "priority"]);
    assert!(pass_lines(start(), vec![]).is_empty());
}

#[test]
fn without_the_watch_of_starts_the_wait_is_the_whole_period() {
    let every = Duration::from_millis(100);
    // Never started, and ended meanwhile.
    let (tx, ended) = channel();
    drop(tx);
    for starts in [None, Some(&ended)] {
        let began = Instant::now();
        assert_eq!(next_pass(starts, every, |_| true), None);
        assert!(began.elapsed() >= every, "{:?}", began.elapsed());
    }
}
