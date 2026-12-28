use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

use super::*;

/// A stand-in DAW: `answers` says whether it returns a block; what it
/// returns is its inputs negated.
struct Fake {
    attached: std::sync::atomic::AtomicBool,
    answers: std::sync::atomic::AtomicBool,
    inputs: [Vec<i32>; 2],
    outputs: Mutex<[Vec<i32>; 2]>,
    ack: AtomicU64,
    late: AtomicU64,
    /// Each block published: its seq and media start.
    published: Mutex<Vec<(u64, Option<u64>)>>,
}

impl Fake {
    fn new(attached: bool, answers: bool, frames: usize) -> Self {
        Fake {
            attached: std::sync::atomic::AtomicBool::new(attached),
            answers: std::sync::atomic::AtomicBool::new(answers),
            inputs: [vec![0; frames], vec![0; frames]],
            outputs: Mutex::new([vec![0; frames], vec![0; frames]]),
            ack: AtomicU64::new(0),
            late: AtomicU64::new(0),
            published: Mutex::new(Vec::new()),
        }
    }
}

impl Fake {
    fn answers_off(&self) {
        self.answers.store(false, Ordering::Relaxed);
    }
    fn answers_on(&self) {
        self.answers.store(true, Ordering::Relaxed);
    }
    fn set_attached(&self, on: bool) {
        self.attached.store(on, Ordering::Relaxed);
    }
}

impl Link for Fake {
    fn attached(&self) -> bool {
        self.attached.load(Ordering::Relaxed)
    }
    fn input(&mut self, half: u32, _ch: usize) -> &mut [i32] {
        &mut self.inputs[half as usize]
    }
    /// Output channel `ch` is the answer times `ch + 1` (channel 0 is
    /// the answer itself), so channels differ.
    fn read_output(&self, half: u32, ch: usize, dst: &mut [f64]) {
        for (y, &s) in dst
            .iter_mut()
            .zip(&self.outputs.lock().unwrap()[half as usize])
        {
            *y = to_f64(s) * (ch + 1) as f64;
        }
    }
    fn publish(&self, seq: u64, start: Option<u64>) {
        self.published.lock().unwrap().push((seq, start));
        if self.answers.load(Ordering::Relaxed) {
            let half = (seq % 2) as usize;
            self.outputs.lock().unwrap()[half] = self.inputs[half].iter().map(|s| -s).collect();
            self.ack.store(seq, Ordering::Release);
        }
    }
    fn ack(&self) -> u64 {
        self.ack.load(Ordering::Acquire)
    }
    fn count_late(&self) {
        self.late.fetch_add(1, Ordering::Relaxed);
    }
}

fn run(bridge: &mut Bridge<Fake>, input: &[f64]) -> Vec<f64> {
    let mut output = vec![0.0; input.len()];
    let mut block = Block::new(input.len(), input, &mut output);
    bridge.process(&mut block);
    output
}

#[test]
fn a_block_s_answer_comes_back_with_the_next_block() {
    let mut b = Bridge::new(Fake::new(true, true, 4));
    let out = run(&mut b, &[0.5, -0.25, 0.0, 1.0 / 256.0]);
    assert_eq!(out, vec![0.0; 4], "nothing answered before the first block");
    assert_eq!(b.seq, 1);
    let out = run(&mut b, &[0.125; 4]);
    assert_eq!(out, vec![-0.5, 0.25, 0.0, -1.0 / 256.0], "block 1's answer");
    let out = run(&mut b, &[0.0; 4]);
    assert_eq!(
        out,
        vec![-0.125; 4],
        "block 2's answer, from the other half"
    );
    assert_eq!(b.link.late.load(Ordering::Relaxed), 0);
    assert_eq!(b.seq, 3);
}

#[test]
fn a_daw_that_does_not_answer_is_silence_and_late() {
    let mut b = Bridge::new(Fake::new(true, false, 4));
    assert_eq!(run(&mut b, &[0.5; 4]), vec![0.0; 4]);
    assert_eq!(run(&mut b, &[0.5; 4]), vec![0.0; 4]);
    assert_eq!(b.link.late.load(Ordering::Relaxed), 1, "block 1 unanswered");
    assert_eq!(b.seq, 2, "the pump never waits");
}

#[test]
fn no_daw_attached_is_silence_and_publishes_nothing() {
    let mut b = Bridge::new(Fake::new(false, true, 4));
    assert_eq!(run(&mut b, &[0.5; 4]), vec![0.0; 4]);
    assert_eq!(b.seq, 0);
}

#[test]
fn samples_convert_exactly_both_ways() {
    for s in [i32::MIN, -256, 0, 256, i32::MAX & !0xff] {
        assert_eq!(to_i32(to_f64(s)), s);
    }
    assert_eq!(to_i32(2.0), i32::MAX);
}

#[test]
fn the_first_block_reads_no_output_whatever_the_buffers_hold() {
    let mut b = Bridge::new(Fake::new(true, false, 4));
    // A previous session's block still in both halves.
    *b.link.outputs.lock().unwrap() = [vec![1 << 20; 4], vec![1 << 20; 4]];
    assert_eq!(run(&mut b, &[0.5; 4]), vec![0.0; 4]);
    assert_eq!(
        b.link.late.load(Ordering::Relaxed),
        0,
        "nothing was asked yet"
    );
}

/// The block at media time `start`.
fn run_at(bridge: &mut Bridge<Fake>, input: &[f64], start: u64) {
    let mut output = vec![0.0; input.len()];
    let mut block = Block::new(input.len(), input, &mut output).at(start);
    bridge.process(&mut block);
}

#[test]
fn each_block_is_published_with_its_media_time() {
    let mut b = Bridge::new(Fake::new(true, true, 4));
    run_at(&mut b, &[0.0; 4], 1_000);
    run_at(&mut b, &[0.0; 4], 1_004);
    // The pump skipped 8 blocks (a re-bootstrap): the seq stays one apart,
    // so the halves alternate, and the media time shows the skip.
    run_at(&mut b, &[0.0; 4], 1_040);
    run(&mut b, &[0.0; 4]);
    assert_eq!(
        *b.link.published.lock().unwrap(),
        vec![
            (1, Some(1_000)),
            (2, Some(1_004)),
            (3, Some(1_040)),
            (4, None)
        ]
    );
}

/// The stand-in DAW answers block `seq` now: its inputs negated.
fn answer(b: &Bridge<Fake>, seq: u64) {
    let half = (seq % 2) as usize;
    b.link.outputs.lock().unwrap()[half] = b.link.inputs[half].iter().map(|s| -s).collect();
    b.link.ack.store(seq, Ordering::Release);
}

#[test]
fn a_spare_block_gives_the_daw_a_second_period() {
    // FOH PC, band Ableton at block 256: most blocks back within 1 ms, some
    // after 2.7 to 4.7 ms (dasio#1). With one spare block an answer one
    // period late still plays, one block later.
    let mut b = Bridge::with_spare(Fake::new(true, false, 2), 1);
    run(&mut b, &[0.25; 2]);
    let out = run(&mut b, &[0.5; 2]);
    assert_eq!(out, vec![0.0; 2], "nothing due yet");
    assert_eq!(
        b.link.late.load(Ordering::Relaxed),
        0,
        "block 1 still has time"
    );
    answer(&b, 1);
    let out = run(&mut b, &[0.0; 2]);
    assert_eq!(out, vec![-0.25; 2], "block 1's answer, one block later");
    assert_eq!(b.link.late.load(Ordering::Relaxed), 0);
    // Block 2 not back two periods on: late, silence.
    let out = run(&mut b, &[0.0; 2]);
    assert_eq!(out, vec![0.0; 2]);
    assert_eq!(
        b.link.late.load(Ordering::Relaxed),
        1,
        "block 2 missed both periods"
    );
}

#[test]
fn without_a_spare_block_an_answer_one_period_late_is_lost() {
    let mut b = Bridge::with_spare(Fake::new(true, false, 2), 0);
    run(&mut b, &[0.25; 2]);
    let out = run(&mut b, &[0.5; 2]);
    assert_eq!(out, vec![0.0; 2]);
    assert_eq!(b.link.late.load(Ordering::Relaxed), 1);
}

fn played_at(bridge: &mut Bridge<Fake>, input: &[f64], start: u64) -> Vec<f64> {
    let mut output = vec![0.0; input.len()];
    let mut block = Block::new(input.len(), input, &mut output).at(start);
    bridge.process(&mut block);
    output
}

#[test]
fn an_answer_whose_slot_has_passed_is_dropped() {
    // The pump re-bootstrapped and skipped 8 blocks between block 1 and the
    // next one it ran: block 1's answer belongs at media time 2, not 18
    // (CI 41567658657: one impulse came back 7 blocks late, outside the
    // latency the driver reports). Dropped, as a sound card drops it.
    let mut b = Bridge::new(Fake::new(true, true, 2));
    let stale = b.stale_counter();
    played_at(&mut b, &[0.25; 2], 0);
    let out = played_at(&mut b, &[0.5; 2], 2 + 8 * 2);
    assert_eq!(
        out,
        vec![0.0; 2],
        "block 1's answer is not played 8 blocks late"
    );
    assert_eq!(
        b.link.late.load(Ordering::Relaxed),
        0,
        "not the DAW's lateness"
    );
    assert_eq!(stale.load(Ordering::Relaxed), 1);
    let out = played_at(&mut b, &[0.0; 2], 2 + 9 * 2);
    assert_eq!(out, vec![-0.5; 2], "the next answer plays in its own slot");
    assert_eq!(stale.load(Ordering::Relaxed), 1);
}

#[test]
fn with_a_spare_block_the_slot_is_two_blocks_on() {
    let mut b = Bridge::with_spare(Fake::new(true, true, 2), 1);
    let stale = b.stale_counter();
    played_at(&mut b, &[0.25; 2], 0);
    played_at(&mut b, &[0.5; 2], 2);
    // Block 1 (start 0) plays at 4.
    let out = played_at(&mut b, &[0.0; 2], 4);
    assert_eq!(out, vec![-0.25; 2]);
    // Block 2 (start 2) belongs at 6; the pump jumped to 10.
    let out = played_at(&mut b, &[0.0; 2], 10);
    assert_eq!(out, vec![0.0; 2]);
    assert_eq!(stale.load(Ordering::Relaxed), 1);
}

/// A DAW that answers on its own time: the bridge's media clock is the test
/// clock `t` (one sample per read), and the DAW returns block `answers.0`
/// once `t` reaches `answers.1`. Its outputs are always 0.5.
struct Slow {
    attached: std::sync::atomic::AtomicBool,
    t: Arc<AtomicU64>,
    ack: Arc<AtomicU64>,
    /// Each block published: its seq and the clock then.
    published: Mutex<Vec<(u64, u64)>>,
    late: AtomicU64,
}

impl Link for Slow {
    fn attached(&self) -> bool {
        self.attached.load(Ordering::Relaxed)
    }
    fn input(&mut self, _half: u32, _ch: usize) -> &mut [i32] {
        &mut []
    }
    fn read_output(&self, _half: u32, _ch: usize, dst: &mut [f64]) {
        dst.fill(0.5);
    }
    fn publish(&self, seq: u64, _start: Option<u64>) {
        let t = self.t.load(Ordering::Acquire);
        self.published.lock().unwrap().push((seq, t));
    }
    fn ack(&self) -> u64 {
        self.ack.load(Ordering::Acquire)
    }
    fn count_late(&self) {
        self.late.fetch_add(1, Ordering::Relaxed);
    }
}

/// A bridge on a `Slow` DAW whose answer to block `seq` comes at clock
/// `at`; the bridge may wait until `offset` samples after a block's start.
/// Returns the bridge, the clock and the count of clock reads.
fn slow(
    spare: u64,
    offset: u64,
    seq: u64,
    at: u64,
) -> (Bridge<Slow>, Arc<AtomicU64>, Arc<AtomicU64>) {
    let t = Arc::new(AtomicU64::new(0));
    let ack = Arc::new(AtomicU64::new(0));
    let reads = Arc::new(AtomicU64::new(0));
    let link = Slow {
        attached: std::sync::atomic::AtomicBool::new(true),
        t: Arc::clone(&t),
        ack: Arc::clone(&ack),
        published: Mutex::new(Vec::new()),
        late: AtomicU64::new(0),
    };
    let (clock, count) = (Arc::clone(&t), Arc::clone(&reads));
    let now = move || {
        let n = count.fetch_add(1, Ordering::Relaxed);
        assert!(n < 100_000, "a wait without an end");
        let now = clock.fetch_add(1, Ordering::AcqRel);
        if now >= at {
            ack.fetch_max(seq, Ordering::AcqRel);
        }
        Some(now)
    };
    let b = Bridge::with_spare(link, spare).with_deadline(offset, now);
    (b, t, reads)
}

fn slow_block(bridge: &mut Bridge<Slow>, start: u64) -> Vec<f64> {
    let input = [0.0; 4];
    let mut output = vec![0.0; 4];
    let mut block = Block::new(4, &input, &mut output).at(start);
    bridge.process(&mut block);
    output
}

#[test]
fn an_answer_that_comes_within_the_work_margin_is_played() {
    // Block 1 starts at 0; block 2 at 4 is due at once but the DAW answers
    // block 1 only at clock 9: inside the margin (block 2's start + 10).
    let (mut b, t, reads) = slow(0, 10, 1, 9);
    let waited = b.waited_counter();
    slow_block(&mut b, 0);
    t.store(5, Ordering::Release);
    let out = slow_block(&mut b, 4);
    assert_eq!(out, vec![0.5; 4], "the answer that came in time is played");
    assert_eq!(b.link.late.load(Ordering::Relaxed), 0);
    assert_eq!(waited.load(Ordering::Relaxed), 1, "saved by the wait");
    // The wait ends with the answer (clock reads 5..=9), not at the deadline.
    assert_eq!(reads.load(Ordering::Relaxed), 5);
    // Without a spare block the DAW has block 2 while the bridge waits.
    let published = b.link.published.lock().unwrap().clone();
    assert_eq!(published.len(), 2);
    assert_eq!(published[1].0, 2);
    assert!(
        published[1].1 < 9,
        "block 2 went out before the wait: {published:?}"
    );
}

#[test]
fn the_wait_ends_at_the_deadline() {
    // The DAW never answers in time: the bridge stops at block 2's start +
    // 10 (clock 14) and the block is late.
    let (mut b, t, reads) = slow(0, 10, 1, 1_000);
    let waited = b.waited_counter();
    slow_block(&mut b, 0);
    t.store(5, Ordering::Release);
    let out = slow_block(&mut b, 4);
    assert_eq!(out, vec![0.0; 4], "no answer: silence");
    assert_eq!(b.link.late.load(Ordering::Relaxed), 1);
    assert_eq!(waited.load(Ordering::Relaxed), 0, "late, not saved");
    // Clock reads 5..=14: the read at the deadline (14) ends the wait.
    assert_eq!(
        t.load(Ordering::Acquire),
        15,
        "waited until the deadline, no longer"
    );
    assert_eq!(reads.load(Ordering::Relaxed), 10, "a bounded wait");
}

#[test]
fn with_a_spare_block_the_outputs_are_read_before_the_next_block_goes_out() {
    // Spare 1: block 3's outputs half is block 1's; the bridge reads block
    // 1's answer (at clock 9) before it hands block 3 to the DAW.
    let (mut b, t, _) = slow(1, 10, 1, 9);
    slow_block(&mut b, 0);
    slow_block(&mut b, 4);
    t.store(5, Ordering::Release);
    let out = slow_block(&mut b, 8);
    assert_eq!(out, vec![0.5; 4], "block 1's answer, two blocks on");
    assert_eq!(b.link.late.load(Ordering::Relaxed), 0);
    let published = b.link.published.lock().unwrap().clone();
    assert_eq!(published[2].0, 3);
    assert!(
        published[2].1 >= 9,
        "block 3 went out after the read: {published:?}"
    );
}

#[test]
fn an_answer_already_in_needs_no_wait() {
    // The DAW answered block 1 at once: no clock read, nothing counted.
    let (mut b, t, reads) = slow(0, 10, 1, 0);
    let waited = b.waited_counter();
    slow_block(&mut b, 0);
    b.link.ack.store(1, Ordering::Release);
    t.store(5, Ordering::Release);
    let out = slow_block(&mut b, 4);
    assert_eq!(out, vec![0.5; 4]);
    assert_eq!(reads.load(Ordering::Relaxed), 0);
    assert_eq!(waited.load(Ordering::Relaxed), 0);
}

thread_local! {
    /// The turns of a wait that gave the processor away, on this test's thread.
    static GIVEN: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

fn give() {
    GIVEN.set(GIVEN.get() + 1);
}

/// Runs blocks `from..to` on a bridge of `slow`, each due when the clock is
/// one sample past its start (the pump on time). `behind(n)`: how many
/// blocks the app's newest answer is behind the one due in block `n` (0: it
/// is there). Returns for each block whether it was waited for with every
/// turn (`Some(true)`) or none (`Some(false)`) giving the processor away;
/// `None`: no wait.
fn waits(
    b: &mut Bridge<Slow>,
    t: &AtomicU64,
    reads: &AtomicU64,
    blocks: std::ops::Range<u64>,
    behind: impl Fn(u64) -> u64,
) -> Vec<Option<bool>> {
    b.give = give;
    blocks
        .map(|n| {
            let (looks, given) = (reads.load(Ordering::Relaxed), GIVEN.get());
            b.link
                .ack
                .store(n.saturating_sub(behind(n)), Ordering::Release);
            t.store(4 * n + 1, Ordering::Release);
            slow_block(b, 4 * n);
            let looks = reads.load(Ordering::Relaxed) - looks;
            let given = GIVEN.get() - given;
            // The look that finds the deadline gone has no turn after it.
            assert!(
                given == 0 || looks - given <= 1,
                "all turns or none: {given} of {looks}"
            );
            (looks > 0).then_some(given > 0)
        })
        .collect()
}

#[test]
fn an_app_that_stopped_answering_does_not_keep_the_processor() {
    // The app hangs, or was ended and cannot finish: attached, no answer
    // ever. A wait that gives nothing away for every block kept one
    // processor of the PC for good, and a program that ends has to run on
    // each (songs-snv, dasio#351: Windows stood for 14 minutes).
    let (mut b, t, reads) = slow(0, 10, 0, u64::MAX);
    let w = waits(&mut b, &t, &reads, 0..100, |n| n);
    assert_eq!(w[0], None, "nothing is due with the first block");
    assert_eq!(w[1..9], [Some(false); 8], "the first late ones: as ever");
    assert_eq!(w[9..], [Some(true); 91], "then every wait gives");
    assert_eq!(b.link.late.load(Ordering::Relaxed), 99, "all count late");
}

#[test]
fn a_slow_app_that_answers_now_and_then_does_not_keep_it_either() {
    // Two late, one in time, for ever (a callback of 1.5 block periods).
    let (mut b, t, reads) = slow(0, 10, 0, u64::MAX);
    let w = waits(&mut b, &t, &reads, 0..300, |n| u64::from(n % 3 != 0));
    let kept = w
        .split(|x| *x == Some(true))
        .map(|run| run.len())
        .max()
        .unwrap();
    assert_eq!(kept, 16, "blocks in a row gave nothing: {w:?}");
    let given = w.iter().filter(|x| **x == Some(true)).count();
    assert_eq!(given, 190, "every late one after them");
}

#[test]
fn an_app_late_and_in_time_by_turns_does_not_keep_it() {
    let (mut b, t, reads) = slow(0, 10, 0, u64::MAX);
    let w = waits(&mut b, &t, &reads, 0..200, |n| n % 2);
    assert_eq!(w[..25].iter().filter(|x| **x == Some(true)).count(), 0);
    let late: Vec<_> = w[25..].iter().step_by(2).collect();
    assert!(late.iter().all(|x| **x == Some(true)), "{late:?}");
}

#[test]
fn a_run_of_answers_that_all_had_to_be_waited_for_gives_too() {
    // Each answer comes four clock steps into its block's wait: none late,
    // but the pump is behind all the time.
    let (mut b, t, reads) = slow(0, 10, 0, u64::MAX);
    let ack = Arc::clone(&b.link.ack);
    let clock = Arc::clone(&t);
    b.deadline = Some((
        10,
        Box::new(move || {
            let now = clock.fetch_add(1, Ordering::AcqRel);
            if now % 4 == 0 {
                ack.store(now / 4 - 1, Ordering::Release);
            }
            reads.fetch_add(1, Ordering::Relaxed);
            Some(now)
        }),
    ));
    b.give = give;
    let given: Vec<bool> = (0..30)
        .map(|n| {
            let before = GIVEN.get();
            t.store(4 * n + 1, Ordering::Release);
            slow_block(&mut b, 4 * n);
            GIVEN.get() > before
        })
        .collect();
    assert_eq!(b.link.late.load(Ordering::Relaxed), 0, "none is late");
    assert_eq!(given.iter().position(|g| *g), Some(25), "{given:?}");
    assert!(given[25..].iter().all(|g| *g), "{given:?}");
}

#[test]
fn what_gives_the_processor_away_is_the_system_s_yield() {
    let (b, ..) = slow(0, 10, 0, 0);
    let yields: fn() = std::thread::yield_now;
    assert!(std::ptr::fn_addr_eq(b.give, yields));
}

#[test]
fn an_answer_that_comes_while_the_wait_gives_is_played() {
    // Eight in vain (the last wait ends at clock 42), then the answer comes
    // at 44, inside the wait of the block that starts at 36.
    let (mut b, t, reads) = slow(0, 10, 9, 44);
    let (gives, waited) = (b.gives_counter(), b.waited_counter());
    let w = waits(&mut b, &t, &reads, 0..10, |_| 100);
    assert_eq!(w[9], Some(true));
    assert_eq!(waited.load(Ordering::Relaxed), 1);
    assert_eq!(b.link.late.load(Ordering::Relaxed), 8);
    assert_eq!(gives.load(Ordering::Relaxed), 1);
    // The score is over the limit still: the next one gives too.
    assert_eq!(waits(&mut b, &t, &reads, 10..11, |_| 100), [Some(true)]);
}

#[test]
fn an_app_that_is_back_in_time_is_waited_for_as_ever() {
    let (mut b, t, reads) = slow(0, 10, 0, u64::MAX);
    waits(&mut b, &t, &reads, 0..50, |n| n);
    assert_eq!(waits(&mut b, &t, &reads, 50..53, |_| 0), [None; 3]);
    assert_eq!(waits(&mut b, &t, &reads, 53..54, |_| 1), [Some(false)]);
}

#[test]
fn an_app_that_attaches_anew_starts_without_a_score() {
    let (mut b, t, reads) = slow(0, 10, 0, u64::MAX);
    waits(&mut b, &t, &reads, 0..20, |n| n);
    b.link.attached.store(false, Ordering::Relaxed);
    assert_eq!(waits(&mut b, &t, &reads, 20..21, |n| n), [None]);
    b.link.attached.store(true, Ordering::Relaxed);
    assert_eq!(
        waits(&mut b, &t, &reads, 21..29, |n| n),
        [Some(false); 8],
        "all of the first eight"
    );
}

/// A bridge on `Fake` with concealment for 1 output of `frames`.
fn concealing(frames: usize) -> Bridge<Fake> {
    Bridge::new(Fake::new(true, true, frames)).with_concealment(1, frames)
}

/// Plays blocks 1 and 2 (2 holds `last`), then stops the DAW's answers:
/// returns what block 2's answer played as; the next block is late.
fn play_then_stop(b: &mut Bridge<Fake>, last: &[f64]) -> Vec<f64> {
    run(b, &vec![0.5; last.len()]);
    run(b, last);
    b.link.answers_off();
    run(b, &vec![0.0; last.len()])
}

#[test]
fn a_late_block_after_a_played_one_fades_out_from_its_last_sample() {
    let mut b = concealing(4);
    // Values 24 bits hold exactly.
    let played = play_then_stop(&mut b, &[0.0, 0.125, 0.25, 0.5]);
    assert_eq!(played, vec![0.0, -0.125, -0.25, -0.5], "block 2's answer");
    let out = run(&mut b, &[0.0; 4]);
    assert_eq!(b.link.late.load(Ordering::Relaxed), 1, "block 3 is late");
    assert_eq!(
        out[0], played[3],
        "the gap starts at the last sample played (no step): {out:?}"
    );
    assert!(
        out[3].abs() < 0.1 * played[3].abs(),
        "and fades out towards 0: {out:?}"
    );
    assert!(
        out.windows(2).all(|w| w[1].abs() <= w[0].abs()),
        "monotonic fade: {out:?}"
    );
}

#[test]
fn further_late_blocks_are_silence() {
    let mut b = concealing(4);
    play_then_stop(&mut b, &[0.5; 4]);
    let faded = run(&mut b, &[0.5; 4]);
    assert_ne!(faded, vec![0.0; 4], "the first late block fades out");
    assert_eq!(
        run(&mut b, &[0.5; 4]),
        vec![0.0; 4],
        "the second is silence"
    );
    assert_eq!(b.link.late.load(Ordering::Relaxed), 2);
}

#[test]
fn the_first_answer_after_a_gap_fades_in() {
    let mut b = concealing(4);
    play_then_stop(&mut b, &[0.5; 4]);
    run(&mut b, &[0.5; 4]);
    run(&mut b, &[0.5; 4]);
    b.link.answers_on();
    // Without a spare block the next block goes to the DAW before the due
    // one is taken; the DAW answers it at once, and its ack covers the due
    // block too: the gap ends here.
    let out = run(&mut b, &[0.5; 4]);
    assert!(
        out[0].abs() < 0.2,
        "it starts near 0, where the gap left off: {out:?}"
    );
    assert_eq!(out[3], -0.5, "and reaches the DAW's level: {out:?}");
    assert!(
        out.windows(2).all(|w| w[1].abs() >= w[0].abs()),
        "monotonic fade-in: {out:?}"
    );
    assert_eq!(
        run(&mut b, &[0.25; 4]),
        vec![-0.5; 4],
        "the answer after it plays untouched"
    );
}

#[test]
fn played_answers_are_untouched_by_concealment() {
    let mut b = concealing(4);
    run(&mut b, &[0.5, -0.25, 0.0, 1.0 / 256.0]);
    let out = run(&mut b, &[0.125; 4]);
    assert_eq!(out, vec![-0.5, 0.25, 0.0, -1.0 / 256.0]);
    assert_eq!(run(&mut b, &[0.0; 4]), vec![-0.125; 4]);
}

#[test]
fn a_block_of_another_shape_is_not_concealed() {
    // Concealment set for 4 frames; blocks of 2 play as before (nothing
    // is allocated on the pump's thread to fit them).
    let mut b = Bridge::new(Fake::new(true, true, 2)).with_concealment(1, 4);
    play_then_stop(&mut b, &[0.5; 2]);
    assert_eq!(run(&mut b, &[0.5; 2]), vec![0.0; 2]);
}

#[test]
fn a_discontinuity_forgets_the_last_block() {
    // After the engine's discontinuity (a reopen, which fades in by
    // itself) the bridge neither fades the old block out nor fades in.
    let mut b = concealing(4);
    play_then_stop(&mut b, &[0.5; 4]);
    b.discontinuity();
    assert_eq!(run(&mut b, &[0.5; 4]), vec![0.0; 4]);
}

/// The fade-out's gain at sample `i` of `n` (raised cosine, 1 at 0).
fn fade_out_gain(i: usize, n: usize) -> f64 {
    0.5 * (1.0 + (std::f64::consts::PI * i as f64 / n as f64).cos())
}

#[test]
fn the_fade_out_is_the_last_block_reversed_times_a_raised_cosine() {
    let mut b = concealing(4);
    let played = play_then_stop(&mut b, &[0.0, 0.125, 0.25, 0.5]);
    let out = run(&mut b, &[0.0; 4]);
    for (i, &y) in out.iter().enumerate() {
        let want = played[3 - i] * fade_out_gain(i, 4);
        assert!((y - want).abs() < 1e-12, "sample {i}: {y} vs {want}");
    }
}

/// `run` for `outputs` channels of `input.len()` frames.
fn run_n(bridge: &mut Bridge<Fake>, input: &[f64], outputs: usize) -> Vec<f64> {
    let mut output = vec![0.0; input.len() * outputs];
    let mut block = Block::new(input.len(), input, &mut output);
    bridge.process(&mut block);
    output
}

#[test]
fn each_channel_fades_from_its_own_last_sample() {
    let mut b = Bridge::new(Fake::new(true, true, 4)).with_concealment(2, 4);
    run_n(&mut b, &[0.5; 4], 2);
    run_n(&mut b, &[0.0, 0.125, 0.25, 0.25], 2);
    b.link.answers_off();
    let played = run_n(&mut b, &[0.0; 4], 2);
    assert_eq!(played[3], -0.25, "channel 0's last sample");
    assert_eq!(played[7], -0.5, "channel 1's last sample (twice channel 0)");
    let out = run_n(&mut b, &[0.0; 4], 2);
    assert_eq!(out[0], played[3], "channel 0 fades from its own sample");
    assert_eq!(out[4], played[7], "channel 1 fades from its own sample");
}

#[test]
fn with_a_spare_block_a_late_block_fades_out_too() {
    let mut b = Bridge::with_spare(Fake::new(true, false, 2), 1).with_concealment(1, 2);
    run(&mut b, &[0.25; 2]);
    run(&mut b, &[0.5; 2]);
    answer(&b, 1);
    assert_eq!(run(&mut b, &[0.0; 2]), vec![-0.25; 2], "block 1, one later");
    // Block 2 never comes back: late, faded from block 1's last sample.
    let out = run(&mut b, &[0.0; 2]);
    assert_eq!(b.link.late.load(Ordering::Relaxed), 1);
    assert_eq!(out, vec![-0.25, -0.25 * fade_out_gain(1, 2)]);
}

#[test]
fn a_stale_answer_is_concealed_like_a_late_one() {
    let mut b = Bridge::new(Fake::new(true, true, 2)).with_concealment(1, 2);
    let stale = b.stale_counter();
    played_at(&mut b, &[0.25; 2], 0);
    assert_eq!(played_at(&mut b, &[0.5; 2], 2), vec![-0.25; 2]);
    // The pump skipped 8 blocks: block 2's answer belongs at 4, not 18.
    let out = played_at(&mut b, &[0.75; 2], 2 + 8 * 2);
    assert_eq!(stale.load(Ordering::Relaxed), 1);
    assert_eq!(
        out,
        vec![-0.25, -0.25 * fade_out_gain(1, 2)],
        "faded from the last block played"
    );
    // The next answer is in its slot and fades in.
    let out = played_at(&mut b, &[0.0; 2], 2 + 9 * 2);
    assert_eq!(out[1], -0.75);
    assert!(out[0].abs() < 0.75, "{out:?}");
}

#[test]
fn the_first_answer_after_the_daw_comes_back_fades_in() {
    let mut b = concealing(4);
    run(&mut b, &[0.5; 4]);
    assert_eq!(run(&mut b, &[0.5; 4]), vec![-0.5; 4]);
    b.link.set_attached(false);
    assert_eq!(run(&mut b, &[0.5; 4]), vec![0.0; 4], "no DAW: silence");
    b.link.set_attached(true);
    let out = run(&mut b, &[0.5; 4]);
    assert!(out[0].abs() < 0.2, "no step up from silence: {out:?}");
    assert_eq!(out[3], -0.5, "{out:?}");
}

#[test]
fn after_a_discontinuity_in_a_gap_the_engine_fades_in_not_the_bridge() {
    let mut b = concealing(4);
    play_then_stop(&mut b, &[0.5; 4]);
    run(&mut b, &[0.5; 4]);
    b.discontinuity();
    b.link.answers_on();
    assert_eq!(
        run(&mut b, &[0.5; 4]),
        vec![-0.5; 4],
        "untouched: the engine's own fade-in covers a reopen"
    );
}
