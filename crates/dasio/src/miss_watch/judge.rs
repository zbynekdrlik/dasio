//! The RX-stall verdict on the output watch's held events (dasio#207): the
//! portable decision behind `run/watch_log.rs`'s lines (the Windows glue
//! only logs what it says). A zero/repeat break or a program jump drained
//! at tick T is held two ticks ([`Hold`]) and judged at T + 2 against the
//! RX trouble (packets lost or too late) of ticks T - 1 to T + 2 ([`Stall`]): a stall's cut is labelled
//! [`Label::Stall`], any other one [`Label::Normal`]. A held line comes out
//! [`TICK_MS`] x ticks late: `held_ms` says how much.
//!
//! A watched tone's breaks are held alike ([`Judge::tones`], dasio#386), but
//! judged by the one flow their channel comes over: its trouble is enough,
//! another flow's says nothing about them.

use super::stall::{HOLD, Hold, Stall};
use super::tone::{ToneBreak, ToneKind};
use super::{Break, ProgramJump};

/// Milliseconds of one tick of the run loop.
pub const TICK_MS: u64 = 100;

/// `ticks` ticks in ms.
fn ticks_ms(ticks: usize) -> u64 {
    ticks as u64 * TICK_MS
}

/// The items of a flush and how long the oldest was held at this last look
/// (its ticks in the hold plus the look), ms; 0 for none.
fn split<T>(held: Vec<(T, usize)>) -> (Vec<T>, u64) {
    let oldest = held.iter().map(|(_, age)| age + 1).max().unwrap_or(0);
    (held.into_iter().map(|(t, _)| t).collect(), ticks_ms(oldest))
}

/// What a due event is logged as.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Label {
    /// A host's miss (a `broke` / `jumped` line).
    Normal,
    /// Cut by an RX stall: several sources (a tone's break: its own) lost
    /// packets or had them come too late around it.
    Stall,
}

/// The label for a judged event given whether the stall window held several
/// sources.
pub fn verdict(stalled: bool) -> Label {
    if stalled { Label::Stall } else { Label::Normal }
}

/// The label for a tone's break given whether its own flow lost packets or
/// took them in too late around it. Such a hole is a click longer than one
/// sample: a break of one is two clean pieces of the tone set together, and
/// a level step leaves the sine whole, so both are the host's.
pub fn tone_verdict(b: &ToneBreak, troubled: bool) -> Label {
    verdict(troubled && b.kind == ToneKind::Click && b.len > 1)
}

/// The events due at one tick, all with one label.
#[derive(Debug, Clone, PartialEq)]
pub struct Due {
    pub label: Label,
    /// Sources that lost packets in the window.
    pub sources: u32,
    pub breaks: Vec<Break>,
    /// How long the oldest of the breaks was held, ms.
    pub break_held_ms: u64,
    pub jumps: Vec<ProgramJump>,
    /// How long the oldest of the jumps was held, ms.
    pub jump_held_ms: u64,
}

impl Due {
    /// Nothing due.
    pub fn is_empty(&self) -> bool {
        self.breaks.is_empty() && self.jumps.is_empty()
    }
}

/// The stall window and the three holds.
#[derive(Debug, Default)]
pub struct Judge {
    stall: Stall,
    breaks: Hold<Break>,
    jumps: Hold<ProgramJump>,
    tones: Hold<ToneBreak>,
}

impl Judge {
    /// One tick: each RX slot's trouble count and flow id ([`Stall::note`]),
    /// the breaks and jumps drained now; returns what is due.
    pub fn tick(
        &mut self,
        gaps: &[u64],
        flows: &[u64],
        breaks: Vec<Break>,
        jumps: Vec<ProgramJump>,
    ) -> Due {
        self.stall.note(gaps, flows);
        let breaks = self.breaks.tick(breaks);
        let jumps = self.jumps.tick(jumps);
        let held = |n: usize| if n == 0 { 0 } else { ticks_ms(HOLD) };
        let (bh, jh) = (held(breaks.len()), held(jumps.len()));
        self.due(breaks, jumps, bh, jh)
    }

    /// The device loop ends: one more look at the gaps and flows, then
    /// everything still held is due.
    pub fn flush(&mut self, gaps: &[u64], flows: &[u64]) -> Due {
        self.stall.note(gaps, flows);
        let (breaks, bh) = split(self.breaks.flush());
        let (jumps, jh) = split(self.jumps.flush());
        self.due(breaks, jumps, bh, jh)
    }

    /// The tone breaks drained in this tick, after its [`Judge::tick`];
    /// returns those due, each with its label. `slot_of` gives the flow slot
    /// a tone channel (its place in the config's list) comes over now.
    pub fn tones(
        &mut self,
        new: Vec<ToneBreak>,
        slot_of: impl Fn(usize) -> Option<usize>,
    ) -> Vec<(ToneBreak, Label)> {
        let due = self.tones.tick(new);
        Self::judged(&self.stall, due, slot_of)
    }

    /// The tone breaks still held, after the [`Judge::flush`] at the
    /// device loop's end.
    pub fn flush_tones(
        &mut self,
        slot_of: impl Fn(usize) -> Option<usize>,
    ) -> Vec<(ToneBreak, Label)> {
        let (due, _) = split(self.tones.flush());
        Self::judged(&self.stall, due, slot_of)
    }

    fn judged(
        stall: &Stall,
        due: Vec<ToneBreak>,
        slot_of: impl Fn(usize) -> Option<usize>,
    ) -> Vec<(ToneBreak, Label)> {
        due.into_iter()
            .map(|b| {
                let troubled = slot_of(b.channel).is_some_and(|slot| stall.troubled(slot));
                (b, tone_verdict(&b, troubled))
            })
            .collect()
    }

    fn due(
        &self,
        breaks: Vec<Break>,
        jumps: Vec<ProgramJump>,
        break_held_ms: u64,
        jump_held_ms: u64,
    ) -> Due {
        Due {
            label: verdict(self.stall.stalled()),
            sources: self.stall.sources(),
            breaks,
            break_held_ms,
            jumps,
            jump_held_ms,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::miss_watch::Kind;

    fn brk(at: u64) -> Break {
        Break {
            channel: 0,
            kind: Kind::Zero,
            at,
            len: 128,
        }
    }

    fn jump(at: u64) -> ProgramJump {
        ProgramJump {
            channel: 0,
            at,
            ratio: 30.0,
            steps: 5000,
        }
    }

    /// Cumulative gap counts of two slots after `a` and `b` gaps.
    fn g(a: u64, b: u64) -> [u64; 2] {
        [a, b]
    }

    #[test]
    fn the_verdict_follows_the_stall() {
        assert_eq!(verdict(false), Label::Normal);
        assert_eq!(verdict(true), Label::Stall);
    }

    #[test]
    fn a_break_with_no_loss_comes_out_two_ticks_later_as_normal() {
        let mut j = Judge::default();
        assert!(j.tick(&g(0, 0), &[], vec![brk(10)], vec![]).is_empty());
        assert!(j.tick(&g(0, 0), &[], vec![], vec![]).is_empty());
        let d = j.tick(&g(0, 0), &[], vec![], vec![]);
        assert_eq!(d.breaks, vec![brk(10)]);
        assert_eq!(d.label, Label::Normal);
        assert_eq!(d.sources, 0);
        assert_eq!(d.break_held_ms, 200);
        assert_eq!(d.jump_held_ms, 0);
        assert!(j.tick(&g(0, 0), &[], vec![], vec![]).is_empty());
    }

    #[test]
    fn a_jump_with_no_loss_is_normal_too_and_held_alike() {
        let mut j = Judge::default();
        j.tick(&g(0, 0), &[], vec![], vec![jump(10)]);
        j.tick(&g(0, 0), &[], vec![], vec![]);
        let d = j.tick(&g(0, 0), &[], vec![], vec![]);
        assert_eq!(d.jumps, vec![jump(10)]);
        assert_eq!(d.label, Label::Normal);
        assert_eq!(d.jump_held_ms, 200);
        assert_eq!(d.break_held_ms, 0);
        assert!(d.breaks.is_empty());
    }

    #[test]
    fn gaps_confirmed_two_ticks_late_still_make_it_a_stall() {
        let mut j = Judge::default();
        j.tick(&g(0, 0), &[], vec![brk(10)], vec![jump(11)]);
        j.tick(&g(0, 0), &[], vec![], vec![]);
        let d = j.tick(&g(1, 1), &[], vec![], vec![]);
        assert_eq!(d.label, Label::Stall);
        assert_eq!(d.sources, 2);
        assert_eq!(d.breaks, vec![brk(10)]);
        assert_eq!(d.jumps, vec![jump(11)]);
    }

    #[test]
    fn gaps_from_the_tick_before_the_event_count_too() {
        let mut j = Judge::default();
        j.tick(&g(0, 0), &[], vec![], vec![]);
        j.tick(&g(1, 1), &[], vec![brk(10)], vec![]);
        j.tick(&g(1, 1), &[], vec![], vec![]);
        let d = j.tick(&g(1, 1), &[], vec![], vec![]);
        assert_eq!(d.label, Label::Stall);
        assert_eq!(d.breaks, vec![brk(10)]);
    }

    #[test]
    fn gaps_three_ticks_after_the_event_are_too_late() {
        let mut j = Judge::default();
        j.tick(&g(0, 0), &[], vec![brk(10)], vec![]);
        j.tick(&g(0, 0), &[], vec![], vec![]);
        let d = j.tick(&g(0, 0), &[], vec![], vec![]);
        assert_eq!(d.label, Label::Normal);
        let d = j.tick(&g(1, 1), &[], vec![], vec![]);
        assert!(d.is_empty());
    }

    #[test]
    fn one_source_losing_packets_is_no_stall() {
        let mut j = Judge::default();
        j.tick(&g(0, 0), &[], vec![brk(10)], vec![]);
        j.tick(&g(3, 0), &[], vec![], vec![]);
        let d = j.tick(&g(4, 0), &[], vec![], vec![]);
        assert_eq!(d.label, Label::Normal);
        assert_eq!(d.sources, 1);
    }

    #[test]
    fn a_flush_judges_after_one_more_look_and_says_how_long_each_was_held() {
        let mut j = Judge::default();
        j.tick(&g(0, 0), &[], vec![brk(10)], vec![]);
        j.tick(&g(0, 0), &[], vec![], vec![jump(20)]);
        let d = j.flush(&g(2, 2), &[]);
        assert_eq!(d.label, Label::Stall);
        assert_eq!(d.sources, 2);
        assert_eq!(d.breaks, vec![brk(10)]);
        assert_eq!(d.break_held_ms, 200);
        assert_eq!(d.jumps, vec![jump(20)]);
        assert_eq!(d.jump_held_ms, 100);
        assert!(j.flush(&g(2, 2), &[]).is_empty());
    }

    #[test]
    fn a_flush_with_no_loss_is_normal_and_with_nothing_held_is_empty() {
        let mut j = Judge::default();
        assert!(j.flush(&g(0, 0), &[]).is_empty());
        j.tick(&g(0, 0), &[], vec![brk(10)], vec![]);
        let d = j.flush(&g(0, 0), &[]);
        assert_eq!(d.label, Label::Normal);
        assert_eq!(d.breaks, vec![brk(10)]);
        assert_eq!(d.break_held_ms, 100);
    }

    #[test]
    fn breaks_and_jumps_are_held_apart() {
        let mut j = Judge::default();
        j.tick(&g(0, 0), &[], vec![brk(1)], vec![]);
        j.tick(&g(0, 0), &[], vec![], vec![jump(2)]);
        let d = j.tick(&g(0, 0), &[], vec![], vec![]);
        assert_eq!(d.breaks, vec![brk(1)]);
        assert!(d.jumps.is_empty());
        let d = j.tick(&g(0, 0), &[], vec![], vec![]);
        assert_eq!(d.jumps, vec![jump(2)]);
        assert!(d.breaks.is_empty());
    }

    #[test]
    fn due_is_empty_only_without_breaks_and_without_jumps() {
        let mut j = Judge::default();
        j.tick(&g(0, 0), &[], vec![brk(1)], vec![]);
        j.tick(&g(0, 0), &[], vec![], vec![jump(2)]);
        let d = j.tick(&g(0, 0), &[], vec![], vec![]);
        assert!(!d.breaks.is_empty() && d.jumps.is_empty());
        assert!(!d.is_empty());
        let d = j.tick(&g(0, 0), &[], vec![], vec![]);
        assert!(d.breaks.is_empty() && !d.jumps.is_empty());
        assert!(!d.is_empty());
        assert!(j.tick(&g(0, 0), &[], vec![], vec![]).is_empty());
    }

    fn tone(at: u64, len: u32) -> ToneBreak {
        ToneBreak {
            channel: 0,
            kind: ToneKind::Click,
            at,
            len,
            rel: 1.0,
        }
    }

    /// One tick with the counts `now` and the tone breaks `new`; the tone's
    /// channel comes over flow slot 0.
    fn look(j: &mut Judge, now: [u64; 2], new: Vec<ToneBreak>) -> Vec<(ToneBreak, Label)> {
        j.tick(&now, &[], vec![], vec![]);
        j.tones(new, |_| Some(0))
    }

    // songs-snv, 30.12.2026 04:16:02.9 CET (dasio#386): 14 packets of the
    // card and 15 of the band came 6.8 ms old at a latency of 4 ms, and the
    // hole of 230 samples went out as a break of the master.
    #[test]
    fn a_tone_break_beside_late_packets_is_the_receptions_own() {
        let mut j = Judge::default();
        assert!(look(&mut j, g(0, 0), vec![]).is_empty());
        assert!(look(&mut j, g(14, 15), vec![tone(26, 230)]).is_empty());
        assert!(look(&mut j, g(14, 15), vec![]).is_empty());
        let due = look(&mut j, g(14, 15), vec![]);
        assert_eq!(due, vec![(tone(26, 230), Label::Stall)]);
        assert!(look(&mut j, g(14, 15), vec![]).is_empty());
    }

    #[test]
    fn the_tones_own_flow_in_trouble_is_enough() {
        let mut j = Judge::default();
        look(&mut j, g(0, 0), vec![tone(5, 2)]);
        look(&mut j, g(0, 0), vec![]);
        let due = look(&mut j, g(1, 0), vec![]);
        assert_eq!(due, vec![(tone(5, 2), Label::Stall)]);
    }

    #[test]
    fn another_flow_in_trouble_does_not_excuse_the_host() {
        let mut j = Judge::default();
        look(&mut j, g(0, 0), vec![tone(5, 128)]);
        look(&mut j, g(0, 9), vec![]);
        let due = look(&mut j, g(0, 18), vec![]);
        assert_eq!(due, vec![(tone(5, 128), Label::Normal)]);
    }

    #[test]
    fn each_tone_is_judged_by_the_flow_of_its_own_channel() {
        let mut j = Judge::default();
        let second = ToneBreak {
            channel: 1,
            ..tone(5, 128)
        };
        j.tick(&g(0, 0), &[], vec![], vec![]);
        j.tones(vec![tone(5, 128), second], Some);
        j.tick(&g(0, 3), &[], vec![], vec![]);
        j.tones(vec![], Some);
        j.tick(&g(0, 3), &[], vec![], vec![]);
        assert_eq!(
            j.tones(vec![], Some),
            vec![(tone(5, 128), Label::Normal), (second, Label::Stall)]
        );
    }

    #[test]
    fn a_tone_on_no_flow_is_the_hosts() {
        let mut j = Judge::default();
        j.tick(&g(0, 0), &[], vec![], vec![]);
        j.tones(vec![tone(5, 128)], |_| None);
        j.tick(&g(3, 3), &[], vec![], vec![]);
        let due = j.flush_tones(|_| None);
        assert_eq!(due, vec![(tone(5, 128), Label::Normal)]);
    }

    #[test]
    fn a_tone_break_with_a_clean_reception_is_the_hosts() {
        let mut j = Judge::default();
        look(&mut j, g(3, 4), vec![tone(5, 230)]);
        look(&mut j, g(3, 4), vec![]);
        let due = look(&mut j, g(3, 4), vec![]);
        assert_eq!(due, vec![(tone(5, 230), Label::Normal)]);
    }

    #[test]
    fn a_tone_break_of_one_sample_stays_the_hosts_beside_late_packets() {
        let mut j = Judge::default();
        look(&mut j, g(0, 0), vec![tone(5, 1), tone(9, 2)]);
        look(&mut j, g(7, 7), vec![]);
        let due = look(&mut j, g(7, 7), vec![]);
        assert_eq!(
            due,
            vec![(tone(5, 1), Label::Normal), (tone(9, 2), Label::Stall)]
        );
    }

    #[test]
    fn a_step_in_the_tones_level_stays_the_hosts_beside_late_packets() {
        let mut j = Judge::default();
        let level = ToneBreak {
            kind: ToneKind::Level,
            ..tone(5, 4800)
        };
        look(&mut j, g(0, 0), vec![level]);
        look(&mut j, g(7, 7), vec![]);
        assert_eq!(look(&mut j, g(7, 7), vec![]), vec![(level, Label::Normal)]);
    }

    #[test]
    fn the_last_look_judges_the_tone_breaks_still_held() {
        let mut j = Judge::default();
        look(&mut j, g(0, 0), vec![tone(5, 230)]);
        j.flush(&g(2, 0), &[]);
        let due = j.flush_tones(|_| Some(0));
        assert_eq!(due, vec![(tone(5, 230), Label::Stall)]);
        assert!(j.flush_tones(|_| Some(0)).is_empty());
    }

    /// The loop (Windows only, no test runs it) must ask the reception for
    /// the tone's flow at every tick and at the end: a slot it does not give
    /// makes every break the host's (dasio#386, found in the review).
    #[test]
    fn the_loop_gives_the_judge_the_tones_flow_both_times() {
        let src: String = include_str!("../run/watch_log.rs")
            .split_whitespace()
            .collect();
        let gives = |call: &str| src.contains(&format!("{call}|i|tone_slot(w,rx,i))"));
        assert!(
            gives(".tones(std::mem::take(&mutself.tone_breaks),"),
            "tick"
        );
        assert!(gives(".flush_tones("), "flush");
        assert_eq!(src.matches(".tones(").count(), 1);
        assert_eq!(src.matches(".flush_tones(").count(), 1);
    }
}
