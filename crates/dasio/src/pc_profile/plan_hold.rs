//! The keeper's hold on the pinned power plan (dasio#348). A program may
//! switch the plan: on songs-snv, 23.12.2026, Process Lasso put Balanced
//! back when Resolume closed, the sound card's audio then came 6 ms after
//! sending instead of 0.6 ms, and four hours later the PC went into Modern
//! Standby. The profile check only reported it. The keeper
//! (`dasio pc-profile keep`) activates the pinned plan
//! ([`power::pinned`](super::power::pinned)) at its next pass.
//!
//! The decision is here and tested everywhere; Windows' calls are
//! [`windows::plan`](super::windows).

use super::Profile;
use super::keep::{FIGHT_LIMIT, FIGHT_WINDOW_MS};
use super::power::pinned;

/// The PC's power plans, by GUID.
pub trait Plans {
    /// The active plan.
    fn active(&self) -> Result<String, String>;
    /// Makes `guid` the active plan.
    fn activate(&self, guid: &str) -> Result<(), String>;
}

/// What the hold remembers between two passes.
#[derive(Debug, Default)]
pub struct PlanHold {
    /// When its window began, and how often the plan was put back in it.
    window: Option<(u64, u32)>,
    /// The error said last, not repeated until a pass works.
    said: Option<String>,
}

impl PlanHold {
    /// One pass at `now_ms`: the pinned plan is made active when another
    /// one is. The log line, when there is something to say. Another
    /// program that keeps switching gets [`FIGHT_LIMIT`] answers in
    /// [`FIGHT_WINDOW_MS`], then a rest until the window ends: every switch
    /// makes Windows load a plan, but the hold never ends for good.
    pub fn pass(&mut self, p: &Profile, pc: &dyn Plans, now_ms: u64) -> Option<String> {
        let want = pinned(p)?;
        let found = match pc.active() {
            Ok(f) => f,
            Err(e) => return self.once(format!("the active power plan is unreadable: {e}")),
        };
        if found.eq_ignore_ascii_case(want) {
            self.said = None;
            return None;
        }
        let (since, done) = match self.window {
            Some((since, n)) if now_ms.saturating_sub(since) < FIGHT_WINDOW_MS => (since, n),
            _ => (now_ms, 0),
        };
        if done >= FIGHT_LIMIT {
            return None;
        }
        if let Err(e) = pc.activate(want) {
            return self.once(format!(
                "the pinned power plan {want} is not active ({found} is): {e}"
            ));
        }
        self.said = None;
        self.window = Some((since, done + 1));
        let mut line = format!("kept the power plan: {found} -> {want}");
        if done + 1 == FIGHT_LIMIT {
            line.push_str(&format!(
                "; something else switched it {FIGHT_LIMIT} times within {} min, the next try is after that time",
                FIGHT_WINDOW_MS / 60_000
            ));
        }
        Some(line)
    }

    /// `line`, unless it was the last one said.
    fn once(&mut self, line: String) -> Option<String> {
        if self.said.as_ref() == Some(&line) {
            return None;
        }
        self.said = Some(line.clone());
        Some(line)
    }
}
