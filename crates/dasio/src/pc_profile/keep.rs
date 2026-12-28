//! The process keeper (dasio#185, owner 18.11.2026: "ak vies vsetko co
//! robilo lasso riesit interne tak to rob interne"): what Process Lasso did
//! on a dasio PC, done by dasio. `dasio pc-profile keep` (a SYSTEM task,
//! `dasio-pc-keep`) walks the process list every [`EVERY_MS`] and gives
//! every running process of each `[[process]]` entry the entry's affinity,
//! priority class, I/O, memory and GPU priority and thread priority boost.
//! Lasso's catch-all (`*,0,0-1` on mbc: every other user process on the
//! system CPUs) is the profile's `others_affinity`: the keeper sets it on
//! every process no entry names ([`catch_all_takes`]) that still runs on
//! every CPU ([`others_wanted`]). Never `ReservedCpuSets` for that on a PC
//! with 2 system CPUs: it confines the kernel's threads too (mbc 19.11.2026,
//! its USB NIC's work on CPUs 0-1 only).
//!
//! An app that plays through an instance and has no entry goes on the DAW's
//! CPUs by itself ([`app_wanted`], dasio#296), and its sound thread before
//! its other threads ([`sound_held`]). It is taken out of the realtime
//! class ([`app_class`], dasio#351).
//!
//! The decision is here; listing, reading and setting processes is
//! [`windows`](super::windows).

use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};

use super::{Problem, ProcEntry, ProcState, Profile, Reader, parse_mask};

/// How often the keeper looks at the process list, in ms: a process
/// started since gets its entry within this, one an entry gives CPUs to at
/// its start ([`next_pass`]).
pub const EVERY_MS: u64 = 2000;

/// How long after a failed or ended watch of process starts the keeper
/// tries it again, in ms (dasio#24).
pub const WATCH_AGAIN_MS: u64 = 600_000;

/// The keeper's log: one line per change, size-bounded ([`LOG_MAX_BYTES`]).
pub const LOG_PATH: &str = r"C:\ProgramData\dasio\pc-keep.log";

/// While this file exists the keeper ends at its next pass (within
/// [`EVERY_MS`]): install.ps1 and uninstall.ps1 stop it this way before
/// they replace or remove its exe (a scheduled task's stop left it running
/// in CI), and remove the file before they start it again.
pub const STOP_PATH: &str = r"C:\ProgramData\dasio\pc-keep.stop";

/// Past this size the log moves to `.1` (the older `.1` goes).
pub const LOG_MAX_BYTES: u64 = 1_048_576;

/// What the keeper sets on one process.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Set {
    pub affinity: Option<u64>,
    /// One of [`super::PRIORITIES`].
    pub priority: Option<String>,
    /// One of [`super::IO_PRIORITIES`].
    pub io: Option<String>,
    /// One of [`super::MEMORY_PRIORITIES`].
    pub memory: Option<String>,
    /// One of [`super::GPU_PRIORITIES`].
    pub gpu: Option<String>,
    /// The thread priority boost on or off.
    pub boost: Option<bool>,
}

impl Set {
    /// Whether it sets nothing.
    pub fn is_empty(&self) -> bool {
        *self == Set::default()
    }
}

/// The entries the keeper holds: those naming anything it sets
/// (`integrity` is only checked: a running process is never de-elevated).
pub fn held(p: &Profile) -> Vec<&ProcEntry> {
    p.process.iter().filter(|e| e.holds()).collect()
}

/// Whether the start of a process named `exe` ends the keeper's wait
/// (dasio#24): one an entry gives CPUs to.
///
/// Live makes its calculation threads once, about a second after its start,
/// by the CPUs its process may use then: 2 for each after the first. A child
/// inherits its parent's CPUs, so on mbc, whose desktop runs on the 2 system
/// CPUs, a Live moved a moment too late kept 2 threads instead of 14 until
/// it ended, and twice as many of its blocks were slow.
pub fn start_wakes(p: &Profile, exe: &str) -> bool {
    p.process
        .iter()
        .any(|e| e.affinity.is_some() && e.exe.eq_ignore_ascii_case(exe))
}

/// The keeper's wait between two passes, `every` long. `starts` gives the
/// ids of processes as they start; one that `wakes` ends the wait at once
/// and is returned, with those told by then taken too: the pass after it
/// reads the whole list. Without `starts`, or once it ended, the wait is the
/// whole period.
pub fn next_pass(
    starts: Option<&Receiver<u32>>,
    every: Duration,
    wakes: impl Fn(u32) -> bool,
) -> Option<u32> {
    let until = Instant::now() + every;
    loop {
        let left = until.saturating_duration_since(Instant::now());
        match starts.map(|s| s.recv_timeout(left)) {
            Some(Ok(pid)) if wakes(pid) => {
                starts
                    .into_iter()
                    .flat_map(Receiver::try_iter)
                    .for_each(drop);
                return Some(pid);
            }
            // Starts that never stop must not hold the pass back.
            Some(Ok(_)) if left.is_zero() => return None,
            Some(Ok(_)) => {}
            Some(Err(RecvTimeoutError::Timeout)) => return None,
            Some(Err(RecvTimeoutError::Disconnected)) | None => {
                std::thread::sleep(left);
                return None;
            }
        }
    }
}

/// The log lines of a pass that changed `kept`, after `start`, the line of
/// the start that brought it on. A pass that changed nothing says nothing:
/// a Live with bridged plug-ins starts 30 programs while it loads
/// (dasio#24). A process changed without a start's line was met by the timed
/// pass in the 0.1 s before Windows told of its start.
pub fn pass_lines(start: Option<String>, kept: Vec<String>) -> Vec<String> {
    let start = start.filter(|_| !kept.is_empty());
    start.into_iter().chain(kept).collect()
}

/// The log line of a start that ended the wait: `age_ms` is how long the
/// process ran by then.
pub fn start_line(exe: &str, pid: u32, age_ms: u64) -> String {
    format!("{exe} (pid {pid}) started {age_ms} ms ago: a pass at once")
}

/// What `e` wants changed on a process in state `s`: each field only when
/// the process differs; one read as unreadable (`None` in [`super::Extras`])
/// is left alone (the profile check names it). `None` when nothing differs.
pub fn wanted(e: &ProcEntry, s: &ProcState) -> Option<Set> {
    fn differs<T: PartialEq + Clone>(want: &Option<T>, found: &Option<T>) -> Option<T> {
        match (want, found) {
            (Some(w), Some(f)) if w != f => Some(w.clone()),
            _ => None,
        }
    }
    let set = Set {
        affinity: e
            .affinity
            .as_deref()
            .and_then(parse_mask)
            .filter(|m| *m != s.affinity),
        priority: e.priority.clone().filter(|p| *p != s.priority),
        io: differs(&e.io_priority, &s.extra.io),
        memory: differs(&e.memory_priority, &s.extra.memory),
        gpu: differs(&e.gpu_priority, &s.extra.gpu),
        boost: differs(&e.priority_boost, &s.extra.boost),
    };
    (!set.is_empty()).then_some(set)
}

/// The log line of one change made: what moved, from what.
pub fn line(exe: &str, pid: u32, s: &ProcState, set: &Set) -> String {
    let was = |v: &Option<String>| v.clone().unwrap_or_else(|| "?".into());
    let mut parts = Vec::new();
    if let Some(p) = &set.priority {
        parts.push(format!("priority {} -> {p}", s.priority));
    }
    if let Some(m) = set.affinity {
        parts.push(format!("affinity 0x{:X} -> 0x{m:X}", s.affinity));
    }
    if let Some(v) = &set.io {
        parts.push(format!("io priority {} -> {v}", was(&s.extra.io)));
    }
    if let Some(v) = &set.memory {
        parts.push(format!("memory priority {} -> {v}", was(&s.extra.memory)));
    }
    if let Some(v) = &set.gpu {
        parts.push(format!("gpu priority {} -> {v}", was(&s.extra.gpu)));
    }
    if let Some(v) = set.boost {
        parts.push(format!(
            "priority boost {} -> {}",
            was(&s.extra.boost.map(super::boost_name)),
            super::boost_name(v)
        ));
    }
    format!("kept {exe} (pid {pid}): {}", parts.join(", "))
}

/// A process set back this many times within [`FIGHT_WINDOW_MS`] rests until
/// that window ends: something else sets it (ProBalance, a second rule), and
/// an answer every pass helps nobody. The hold never ends for good: an app
/// that sets itself back at an event of its own (Resolume at each new NDI
/// receiver, dasio#356) does it a few times and then not for hours. The
/// 10-min profile check shows what is left.
pub const FIGHT_LIMIT: u32 = 5;

/// The window [`FIGHT_LIMIT`] counts in, in ms.
pub const FIGHT_WINDOW_MS: u64 = 600_000;

/// What a change to a process means.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Note {
    /// Logged and kept on holding it.
    Changed,
    /// The [`FIGHT_LIMIT`]-th change in its window: logged, then a rest.
    Rests,
}

/// The changes made per process id (or sound thread id), to rest in a fight.
#[derive(Debug, Default)]
pub struct Fights {
    /// Per pid: when its window began, and the changes in it.
    seen: std::collections::HashMap<u32, (u64, u32)>,
}

impl Fights {
    /// Whether `pid` is left alone at `now_ms`: it had its changes and its
    /// window still runs.
    pub fn rests(&self, pid: u32, now_ms: u64) -> bool {
        self.seen.get(&pid).is_some_and(|(start, n)| {
            *n >= FIGHT_LIMIT && now_ms.saturating_sub(*start) < FIGHT_WINDOW_MS
        })
    }

    /// A change was made to `pid` at `now_ms`.
    pub fn note(&mut self, pid: u32, now_ms: u64) -> Note {
        let (start, n) = self.seen.entry(pid).or_insert((now_ms, 0));
        if now_ms.saturating_sub(*start) >= FIGHT_WINDOW_MS {
            *start = now_ms;
            *n = 0;
        }
        *n += 1;
        if *n >= FIGHT_LIMIT {
            Note::Rests
        } else {
            Note::Changed
        }
    }

    /// Forgets processes that are gone (their ids come back for others).
    pub fn keep_only(&mut self, alive: &[u32]) {
        self.seen.retain(|pid, _| alive.contains(pid));
    }
}

/// The log line of a process that rests.
pub fn rests_line(exe: &str, pid: u32) -> String {
    format!(
        "{exe} (pid {pid}) rests: something else set it back {FIGHT_LIMIT} times within {} min, the next try is after that time (what differs from an entry shows in the PC profile check)",
        FIGHT_WINDOW_MS / 60_000
    )
}

/// Why `mask` cannot be set on this PC, whose CPUs are `system`: a CPU it
/// does not have.
pub fn mask_outside(mask: u64, system: u64) -> Option<String> {
    (mask & !system != 0).then(|| {
        format!("affinity 0x{mask:X} names CPUs this PC does not have (it has 0x{system:X})")
    })
}

/// `unix_s` as `YYYY-MM-DDTHH:MM:SSZ` (UTC), the keeper log's stamp.
pub fn utc_stamp(unix_s: u64) -> String {
    let s = unix_s % 86_400;
    format!(
        "{}T{:02}:{:02}:{:02}Z",
        crate::minutes::date(unix_s),
        s / 3_600,
        s % 3_600 / 60,
        s % 60
    )
}

/// The session-0 core the catch-all never takes, by image name (dasio#185):
/// the session manager, the Win32 subsystem, the boot-time init, the
/// service control manager, the local security authority and the logon
/// process. Four are protected processes the keeper cannot open anyway;
/// lsass and winlogon serve every logon, authentication and desktop switch,
/// and confining them gains the DAW nothing. Their children are taken like
/// any other process (a service started by services.exe begins on every
/// CPU). Widened only by a reviewed code change, never from a profile.
pub const NEVER: [&str; 6] = [
    "smss.exe",
    "csrss.exe",
    "wininit.exe",
    "services.exe",
    "lsass.exe",
    "winlogon.exe",
];

/// Whether `exe` is one of dasio's own: `dasio.exe` (the check's child,
/// install.ps1's runs) or `dasio-*` (each instance, `dasio-keep.exe`).
pub fn dasio_exe(exe: &str) -> bool {
    let exe = exe.to_ascii_lowercase();
    exe == "dasio.exe" || exe.starts_with("dasio-")
}

/// Whether the catch-all (`others_affinity`) takes the process `pid`
/// named `exe` (its file name, as the process list gives it); `own` is the
/// caller's process id. Never one any `[[process]]` entry names (a
/// check-only one too: the catch-all never moves a Live itself), the caller
/// itself, a dasio exe, the [`NEVER`] list, or a name without `.exe`: the
/// kernel's pseudo-processes (`[System Process]` (idle), `System`,
/// `Registry`, `Memory Compression`, `Secure System`, `vmmem`) have no
/// image file. A child inherits its parent's mask, though: a DAW started
/// from a pinned explorer begins on the catch-all's CPUs, and only an
/// entry's `affinity` or playing through an instance ([`app_wanted`]) moves
/// it (within one pass; what it started before stays there, a mask of its
/// own).
pub fn catch_all_takes(p: &Profile, exe: &str, pid: u32, own: u32) -> bool {
    pid != own
        && exe.to_ascii_lowercase().ends_with(".exe")
        && !dasio_exe(exe)
        && !NEVER.iter().any(|n| n.eq_ignore_ascii_case(exe))
        && !p.process.iter().any(|e| e.exe.eq_ignore_ascii_case(exe))
}

/// The DAW's CPUs for an app that plays through an instance (dasio#296),
/// when the keeper moves it there by itself: `exe` at `found` on a PC whose
/// CPUs are `system`.
///
/// The songs PC's Resolume had no `[[process]]` entry, so its audio thread
/// ran on the system CPUs under the NIC's interrupts and on dasio's own:
/// its longest callback was 2.9 to 4.1 ms a minute against 1.6 ms on the
/// DAW's CPUs.
///
/// Only from EVERY CPU or from `others_affinity`'s CPUs: the catch-all pins
/// an app before it attaches, and one started from a pinned desktop is born
/// there. Any other mask was put there on purpose (by the app itself or an
/// entry). Never one whose entry names an affinity, a dasio exe or the
/// [`NEVER`] list.
///
/// A crashed app's id stays in the directory until the next app attaches:
/// a process that got the same id meanwhile runs on the DAW's CPUs until it
/// ends. On a PC whose DAW part is under half of its CPUs (4 CPUs: one) the
/// app is not moved here; the catch-all still takes it.
pub fn app_wanted(p: &Profile, exe: &str, found: u64, system: u64) -> Option<u64> {
    let named = p
        .process
        .iter()
        .any(|e| e.affinity.is_some() && e.exe.eq_ignore_ascii_case(exe));
    let never = NEVER.iter().any(|n| n.eq_ignore_ascii_case(exe));
    let free = found == system || others(p, system).ok().flatten() == Some(found);
    if !free || named || never || dasio_exe(exe) {
        return None;
    }
    let daw = p.layout.as_ref()?.daw_mask().ok()?;
    let fits = daw & !system == 0 && daw.count_ones() * 2 >= system.count_ones();
    (fits && found != daw).then_some(daw)
}

/// The name the ASIO driver gives its sound thread in the app's process.
pub const SOUND_THREAD: &str = "dasio";

/// The base priority the keeper gives an app's sound thread: in MMCSS's own
/// range for a "Pro Audio" thread, above every thread of an app outside the
/// realtime class (1-15).
pub const SOUND_PRIORITY: i32 = 24;

/// What `THREAD_PRIORITY_TIME_CRITICAL` gives a thread in every class but
/// the realtime one.
const TIME_CRITICAL_BASE: i32 = 15;

/// Whether the keeper raises the sound thread of `exe`, an app that plays
/// through an instance (dasio#296).
///
/// The driver asks for a time-critical thread, as the ASIO SDK wants. That
/// is 15 outside the realtime class, and a HIGH app's own busy threads are
/// boosted to 15 too: at a song change the songs PC's Resolume kept every
/// CPU of the DAW busy with clip decoding, and its sound thread waited up to
/// 4.5 ms for one. With the priority changed every minute it missed 118 and
/// 131 blocks a minute at 15 and none at [`SOUND_PRIORITY`]. MMCSS would
/// lift it, but it is off on dasio's PCs (dasio#1), and an app cannot lift
/// it itself: above 15 needs a privilege a medium process lacks.
///
/// Never one whose entry names a `priority` (it says how the app runs, its
/// threads included), a dasio exe or the [`NEVER`] list.
pub fn sound_held(p: &Profile, exe: &str) -> bool {
    let named = p
        .process
        .iter()
        .any(|e| e.priority.is_some() && e.exe.eq_ignore_ascii_case(exe));
    let never = NEVER.iter().any(|n| n.eq_ignore_ascii_case(exe));
    !named && !never && !dasio_exe(exe)
}

/// Whether a thread at `base`, its base priority, may be the app's sound
/// thread not raised yet: time critical outside the realtime class.
pub fn sound_low(base: i32) -> bool {
    base == TIME_CRITICAL_BASE
}

/// The log line of an app's sound thread `tid` raised from `from`.
pub fn sound_line(exe: &str, pid: u32, instance: u32, tid: u32, from: i32) -> String {
    format!(
        "kept {exe} (pid {pid}): sound thread {tid} priority {from} -> {SOUND_PRIORITY} (it plays through instance {instance})"
    )
}

/// The log line of an app's sound thread that rests.
pub fn sound_rests_line(exe: &str, pid: u32, tid: u32) -> String {
    format!(
        "the sound thread {tid} of {exe} (pid {pid}) rests: something else set its priority back {FIGHT_LIMIT} times within {} min, the next try is after that time",
        FIGHT_WINDOW_MS / 60_000
    )
}

/// The class an app that plays through an instance is put back to, by its
/// `exe` and the class `found` (dasio#351): high from realtime.
///
/// Windows' MIDI library asks for the realtime class for the whole program
/// where MMCSS is off (all of dasio's PCs), and an elevated program gets it.
/// Its busy threads then go before every thread of Windows on the DAW's
/// CPUs: a Resolume on the songs PC ran so when Windows could start and end
/// no program any more.
///
/// Never one whose entry names a `priority`, a dasio exe or the [`NEVER`]
/// list, as [`sound_held`], nor one that runs as SYSTEM (`integrity`): a
/// user starts no app so, it is a service of Windows that got the id of an
/// app that crashed.
pub fn app_class(
    p: &Profile,
    exe: &str,
    found: &str,
    integrity: &Result<String, String>,
) -> Option<&'static str> {
    let service = matches!(integrity.as_deref(), Ok("system" | "protected"));
    (found == "realtime" && !service && sound_held(p, exe)).then_some("high")
}

/// The key a process's class changes are counted under ([`Fights`]), apart
/// from the changes of its CPUs: an app that rests for those (Resolume at
/// its NDI receivers) is still taken out of the realtime class. Windows'
/// process and thread ids are multiples of 4, so it is never another's id.
pub fn class_key(pid: u32) -> u32 {
    pid | 1
}

/// The log line of an app's class changed ([`app_class`]).
pub fn class_line(exe: &str, pid: u32, instance: u32, from: &str, to: &str) -> String {
    format!(
        "kept {exe} (pid {pid}): priority {from} -> {to} (it plays through instance {instance})"
    )
}

/// The last log line for a while of an app that asks for the realtime class
/// again and again: the lines rest, never the change (an app left there
/// goes before all of Windows).
pub fn class_rests_line(exe: &str, pid: u32) -> String {
    format!(
        "the priority class of {exe} (pid {pid}): something else set it back {FIGHT_LIMIT} times within {} min; it is still taken out each time, the next line is after that time",
        FIGHT_WINDOW_MS / 60_000
    )
}

/// An app that plays through an instance, as the check reads it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct App {
    pub instance: u32,
    pub exe: String,
    pub state: ProcState,
}

/// The `why` of an app's problems.
const APP_WHY: &str = "started from an elevated shell or as an administrator it can get the realtime class and go before all of Windows (dasio#351): start it from the desktop or through explorer.exe";

/// The check's problems of the apps that play through an instance
/// (dasio#351): one that runs elevated, and one in the realtime class (the
/// keeper takes it out within [`EVERY_MS`], so one the check still finds
/// there was not taken). A field its `[[process]]` entry names is checked
/// there. Never a dasio exe or the [`NEVER`] list, and never one running as
/// SYSTEM: an app that crashed leaves its process id in the directory, and
/// a service may get it.
pub fn app_problems(p: &Profile, r: &dyn Reader) -> Vec<Problem> {
    let problem = |what: String, found: String, want: &str| Problem {
        what,
        found,
        want: want.into(),
        why: APP_WHY.into(),
        must: false,
    };
    let apps = match r.apps(p) {
        Ok(apps) => apps,
        Err(e) => {
            return vec![problem(
                "the apps that play through an instance".into(),
                format!("unreadable ({e})"),
                "their priority class and integrity",
            )];
        }
    };
    let mut out = Vec::new();
    for a in &apps {
        let what = |field: &str| format!("app {} on instance {}, {field}", a.exe, a.instance);
        let named = dasio_exe(&a.exe)
            || NEVER.iter().any(|n| n.eq_ignore_ascii_case(&a.exe))
            || p.process
                .iter()
                .any(|e| e.integrity.is_some() && e.exe.eq_ignore_ascii_case(&a.exe));
        let elevated = match &a.state.integrity {
            Ok(level) => (level == "high").then(|| level.clone()),
            Err(e) => Some(format!("unreadable ({e})")),
        };
        if let Some(found) = elevated.filter(|_| !named) {
            out.push(problem(what("integrity"), found, "medium"));
        }
        if let Some(want) = app_class(p, &a.exe, &a.state.priority, &a.state.integrity) {
            out.push(problem(what("priority"), a.state.priority.clone(), want));
        }
    }
    out
}

/// What to do with an app's sound thread found low.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Raise {
    /// The change counts toward the thread's rest ([`Fights`]).
    pub count: bool,
    /// The change is logged.
    pub say: bool,
}

/// Whether a low sound thread is raised now, `None` while it rests. In a
/// pass that took its app out of the realtime class (`lowered`) Windows put
/// the thread back itself: raised every time, never counted, and logged as
/// long as the class change is.
pub fn raise(lowered: bool, thread_rests: bool, class_rests: bool) -> Option<Raise> {
    if lowered {
        return Some(Raise {
            count: false,
            say: !class_rests,
        });
    }
    (!thread_rests).then_some(Raise {
        count: true,
        say: true,
    })
}

/// The app each of the PC's instances serves now, as instance and process
/// id, by `host_pid` (`shm::host_pid`). An instance without one, or whose
/// directory cannot be read, has none.
pub fn apps(p: &Profile, host_pid: impl Fn(u32) -> std::io::Result<u32>) -> Vec<(u32, u32)> {
    let instances = p.layout.as_ref().map_or(0, |l| l.instances as u32);
    (1..=instances)
        .filter_map(|n| Some((n, host_pid(n).ok().filter(|pid| *pid != 0)?)))
        .collect()
}

/// The log line of an app moved to the DAW's CPUs ([`app_wanted`]).
pub fn app_line(exe: &str, pid: u32, instance: u32, from: u64, to: u64) -> String {
    format!(
        "kept {exe} (pid {pid}): affinity 0x{from:X} -> 0x{to:X} (it plays through instance {instance})"
    )
}

/// The mask `others_affinity` asks for on this PC, whose CPUs are
/// `system`: `None` without the key; why not, when it names a CPU the PC
/// lacks or was not resolved ([`super::resolve`] puts a placeholder's mask
/// in).
pub fn others(p: &Profile, system: u64) -> Result<Option<u64>, String> {
    let Some(text) = &p.others_affinity else {
        return Ok(None);
    };
    let mask = parse_mask(text)
        .ok_or_else(|| format!("others_affinity {text} is not a mask (not resolved)"))?;
    match mask_outside(mask, system) {
        Some(why) => Err(format!("others_{why}")),
        None => Ok(Some(mask)),
    }
}

/// The mask the keeper itself runs on, on a PC whose CPUs are `system` and
/// whose layout has the system CPUs `layout_system`: where it puts every
/// other program, so a CPU the profile keeps free (mbc's CPU 0, the USB
/// Dante card's alone, dasio#24) is free of it too; else the system CPUs.
pub fn own_mask(p: &Profile, layout_system: u64, system: u64) -> u64 {
    others(p, system).ok().flatten().unwrap_or(layout_system)
}

/// What the catch-all sets on a process at `found` on a PC whose CPUs are
/// `system`: `want`, only while the process runs on every CPU and that
/// differs. A process on any other mask set its own (Lasso's
/// DoNotAdjustAffinityIfCustomized), or the keeper set it already: left
/// alone. So a changed `others_affinity` reaches a process at its next
/// start.
pub fn others_wanted(want: u64, found: u64, system: u64) -> Option<u64> {
    (found == system && found != want).then_some(want)
}

/// The log line of a process the catch-all set.
pub fn others_line(exe: &str, pid: u32, from: u64, to: u64) -> String {
    format!("kept {exe} (pid {pid}): affinity 0x{from:X} -> 0x{to:X} (others_affinity)")
}

/// The keeper's line at a profile load about its catch-all, on a PC whose
/// CPUs are `system` (`None`: unreadable, so it holds nothing); `None`
/// without `others_affinity`.
pub fn others_loaded(p: &Profile, system: Option<u64>) -> Option<String> {
    // Without the key, nothing to say.
    p.others_affinity.as_ref()?;
    let Some(system) = system else {
        return Some(
            "the catch-all holds nothing: the PC's CPUs are unreadable or in more than one processor group (a 64-bit mask cannot name them)".into(),
        );
    };
    Some(match others(p, system).transpose()? {
        Ok(mask) => format!(
            "every process no [[process]] entry names goes on 0x{mask:X} (others_affinity), unless it set its own affinity"
        ),
        Err(why) => format!("the catch-all holds nothing: {why}"),
    })
}

/// The `why` of the catch-all's problem.
const OTHERS_WHY: &str = "every process no [[process]] entry names, held by dasio's keeper as Process Lasso's * rule did (dasio#185)";

/// Why a profile's `others_affinity` is refused at parse: a value that is
/// not a hex mask or a layout placeholder, or a mask naming no CPU.
pub fn others_invalid(p: &Profile) -> Option<String> {
    let a = p.others_affinity.as_ref()?;
    if !super::layout::affinity_ok(a) {
        return Some(format!(
            "others_affinity {a} is not a hex mask, {{system}}, {{dasio:N}} or {{daw}}"
        ));
    }
    (parse_mask(a) == Some(0)).then(|| format!("others_affinity {a} names no CPU"))
}

/// A running process as the catch-all's check reads it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Seen {
    pub pid: u32,
    /// Its exe file name, as the process list gives it.
    pub exe: String,
    pub affinity: u64,
    /// Since it started, in ms.
    pub age_ms: u64,
}

/// Every process the keeper could open to set, with the PC's CPUs
/// ([`Reader::processes`]).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Processes {
    /// Every CPU of the PC (the system affinity mask).
    pub system: u64,
    pub list: Vec<Seen>,
}

/// A process younger than this is not counted as not held: the keeper has
/// not had its passes on it yet (5 passes).
pub const GRACE_MS: u64 = 5 * EVERY_MS;

/// How many exe names the catch-all's problem shows.
pub const SHOWN: usize = 5;

/// Milliseconds between two FILETIMEs (100 ns units): a process's age.
pub fn age_ms(created: u64, now: u64) -> u64 {
    now.saturating_sub(created) / 10_000
}

/// The check's one problem for `others_affinity` (dasio#185), never one
/// per process: the processes the catch-all takes that still run on every
/// CPU, older than [`GRACE_MS`], by distinct exe name in name order (at most
/// [`SHOWN`] named), so its text stays the same while the same exes stay
/// unheld (the service logs a problem again only when its text changes).
/// Read with the checking process's rights: the service's check runs as
/// SYSTEM like the keeper; from an admin shell fewer processes open, so
/// fewer are counted. `own`: the checking process. `None` without the key
/// (nothing is read) or when every such process is held.
pub fn others_problem(p: &Profile, r: &dyn Reader, own: u32) -> Option<Problem> {
    let text = p.others_affinity.as_ref()?;
    let problem = |found: String, want: String| Problem {
        what: "others_affinity".into(),
        found,
        want,
        why: OTHERS_WHY.into(),
        must: false,
    };
    let procs = match r.processes() {
        Ok(procs) => procs,
        Err(e) => return Some(problem(format!("unreadable ({e})"), text.clone())),
    };
    let want = match others(p, procs.system) {
        Ok(want) => want?,
        Err(why) => return Some(problem(why, "CPUs this PC has".into())),
    };
    let mut names: Vec<&str> = procs
        .list
        .iter()
        .filter(|s| {
            s.age_ms >= GRACE_MS
                && catch_all_takes(p, &s.exe, s.pid, own)
                && others_wanted(want, s.affinity, procs.system).is_some()
        })
        .map(|s| s.exe.as_str())
        .collect();
    names.sort_by_key(|n| n.to_ascii_lowercase());
    names.dedup_by(|a, b| a.eq_ignore_ascii_case(b));
    if names.is_empty() {
        return None;
    }
    let shown = names[..names.len().min(SHOWN)].join(", ");
    let more = match names.len().saturating_sub(SHOWN) {
        0 => String::new(),
        n => format!(" and {n} more"),
    };
    Some(problem(
        format!(
            "not held: {shown}{more} on every CPU (0x{:X})",
            procs.system
        ),
        format!("0x{want:X}"),
    ))
}
