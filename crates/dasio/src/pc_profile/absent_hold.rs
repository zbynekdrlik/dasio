//! The keeper's hold on what must not exist (dasio#389). Windows' repair
//! service puts Edge's updater back every week or two, at no fixed time
//! (its installer's log on soundgrid-pp, 29.12.2026: `/silent /install
//! "...&brand=WAAS&runtime=persist"`; four times on mbc in five weeks), and
//! sets its own start type back when dasio turned it off. The check only
//! warned in the tray, which nobody sees on a PC without a person, and the
//! next install removed it, days later. The keeper (`dasio pc-profile
//! keep`) removes it at its next look.
//!
//! It takes only what is light: services, tasks, and a folder on
//! [`REMOVABLE_DIRS`](super::absent::REMOVABLE_DIRS). An entry that needs a
//! program's own uninstaller (the browser) stays a problem until `apply`
//! runs: Edge's setup writes much and must not start beside a show.
//!
//! The decision is here and tested everywhere; reading and removing are
//! [`windows`](super::windows).

use std::collections::HashMap;

use super::absent::{Removal, plan};
use super::{Profile, Reader};

/// How often the keeper looks: the reads are a few files and registry keys.
pub const EVERY_MS: u64 = 5 * 60_000;

/// When a removal that failed is tried again: each try starts a program.
pub const AGAIN_MS: u64 = 60 * 60_000;

/// What the hold remembers between two looks.
#[derive(Debug, Default)]
pub struct AbsentHold {
    /// When it looks next; `None` before the first pass.
    next: Option<u64>,
    /// The removals that failed: when, and the error said.
    failed: HashMap<String, (u64, String)>,
}

/// `r` as the keeper does it; `None` for one it leaves to `apply`.
pub fn light(r: Removal) -> Option<Removal> {
    match r {
        Removal::Exe { exe, fallback, .. } => {
            fallback.map(|fallback| Removal::Folder { exe, fallback })
        }
        light => Some(light),
    }
}

impl AbsentHold {
    /// Whether a look is due at `now_ms`. The first one comes [`EVERY_MS`]
    /// after the keeper's start: at a boot and after an install `apply`
    /// removes the same things.
    pub fn due(&mut self, now_ms: u64) -> bool {
        let due = self.next.is_some_and(|at| now_ms >= at);
        if due || self.next.is_none() {
            self.next = Some(now_ms + EVERY_MS);
        }
        due
    }

    /// One look at `now_ms`: everything light that came back is removed.
    /// The log lines, one per removal or per new error.
    pub fn pass(
        &mut self,
        p: &Profile,
        r: &dyn Reader,
        mut remove: impl FnMut(&Removal) -> Result<(), String>,
        now_ms: u64,
    ) -> Vec<String> {
        let found: Vec<(String, Removal)> = plan(&p.absent, r)
            .into_iter()
            .filter_map(light)
            .map(|r| (r.describe(), r))
            .collect();
        // One that is gone starts over when it comes back.
        self.failed
            .retain(|what, _| found.iter().any(|(f, _)| f == what));
        let mut lines = Vec::new();
        for (what, removal) in found {
            let before = self.failed.get(&what);
            if before.is_some_and(|(at, _)| now_ms.saturating_sub(*at) < AGAIN_MS) {
                continue;
            }
            match remove(&removal) {
                Ok(()) => {
                    lines.push(format!("it came back and is removed: {what}"));
                    self.failed.remove(&what);
                }
                Err(e) => {
                    if before.is_none_or(|(_, said)| *said != e) {
                        lines.push(format!(
                            "it came back and is not removed: {what}: {e}; the next try in {} min",
                            AGAIN_MS / 60_000
                        ));
                    }
                    self.failed.insert(what, (now_ms, e));
                }
            }
        }
        lines
    }
}
