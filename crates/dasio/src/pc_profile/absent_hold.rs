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

/// The first look after the keeper's start: nothing runs `apply` at a boot.
pub const FIRST_MS: u64 = 60_000;

/// How often the keeper looks: the reads are a few files and registry keys.
pub const EVERY_MS: u64 = 300_000;

/// How long a removal that failed is left alone, and the time [`LOOKS`]
/// counts in: each removal starts a program, also beside a show.
pub const AGAIN_MS: u64 = 3_600_000;

/// How many looks may remove something within [`AGAIN_MS`]. More than one:
/// a look may fall into the seconds of Windows' own install.
const LOOKS: u32 = 3;

/// What the hold remembers between two looks.
#[derive(Debug, Default)]
pub struct AbsentHold {
    /// When it looks next; `None` before the first pass.
    next: Option<u64>,
    /// The removals that failed and are still there: when, and the error said.
    failed: HashMap<String, (u64, String)>,
    /// When its hour began, and how many looks removed something in it.
    window: Option<(u64, u32)>,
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
    /// Whether a look is due at `now_ms`: the first [`FIRST_MS`] after the
    /// keeper's start, then one every [`EVERY_MS`].
    pub fn due(&mut self, now_ms: u64) -> bool {
        let at = *self.next.get_or_insert(now_ms + FIRST_MS);
        if now_ms < at {
            return false;
        }
        self.next = Some(now_ms + EVERY_MS);
        true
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
        let (since, looks) = match self.window {
            Some((since, n)) if now_ms.saturating_sub(since) < AGAIN_MS => (since, n),
            _ => (now_ms, 0),
        };
        if looks >= LOOKS {
            return Vec::new();
        }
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
            self.window = Some((since, looks + 1));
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
        if self.window == Some((since, LOOKS)) {
            lines.push(format!(
                "it was put back {LOOKS} times within {} min; the next removal is after that time",
                AGAIN_MS / 60_000
            ));
        }
        lines
    }
}
