//! When dstack's script runs, and its last reports kept between checks
//! (dasio#298).
//!
//! The script's `Get-NetFirewallRule` and `Get-NetQosPolicy` work in
//! WmiPrvSE, which neither the affinity nor the priority of dasio's
//! PowerShell reaches. Beside live audio it therefore runs rarely
//! ([`CLEAN_S`], [`PROBLEM_S`]) and the 10-min check repeats the stored
//! report in between, so a finding does not come and go. What must be named
//! within 10 min dasio reads from the registry itself.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::Path;
use std::sync::mpsc;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use super::{LegReport, Legs};

/// The stored reports: in dasio's admin-only folder.
pub const STORE_PATH: &str = r"C:\ProgramData\dasio\dante-leg-reports.json";
/// How long a clean report is repeated.
pub const CLEAN_S: u64 = 24 * 3600;
/// How long any other one is.
pub const PROBLEM_S: u64 = 3600;
/// The longest wait for another instance's check to finish its run: past
/// one run's own limits.
pub const STORE_WAIT: Duration = Duration::from_secs(90);

/// What a report is for; another script is another report.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Key {
    /// The script's `-Mode`.
    pub mode: String,
    /// The Dante adapter's name.
    pub adapter: String,
    /// [`fingerprint`] of the script.
    pub script: String,
}

/// One run's report.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stored {
    pub key: Key,
    /// When it ran, Unix seconds.
    pub at: u64,
    pub report: Result<LegReport, String>,
}

/// Tells one script from another (FNV-1a, 64 bits): no protection against
/// a forged one, which the admin-only folders give.
pub fn fingerprint(script: &[u8]) -> String {
    let hash = script.iter().fold(0xcbf2_9ce4_8422_2325u64, |h, b| {
        (h ^ u64::from(*b)).wrapping_mul(0x0100_0000_01b3)
    });
    format!("{hash:016x}")
}

/// Whether nothing in the report is a finding.
fn clean(s: &Stored) -> bool {
    let task_runs = |r: &LegReport| matches!(&r.task, Some(Ok(state)) if state == "Running");
    match &s.report {
        Ok(r) => {
            r.exit == Ok(0)
                && r.errors.is_empty()
                && (s.key.mode != Legs::Two.mode() || task_runs(r))
        }
        Err(_) => false,
    }
}

/// The stored report that stands for a run now; `None` = run the script:
/// nothing stored for `key`, stored too long ago, or in the future.
pub fn reusable<'a>(stored: &'a [Stored], key: &Key, now: u64) -> Option<&'a Stored> {
    stored.iter().find(|s| {
        let lasts = if clean(s) { CLEAN_S } else { PROBLEM_S };
        s.key == *key && now.checked_sub(s.at).is_some_and(|age| age < lasts)
    })
}

/// `stored` with `new` in place of its mode's and adapter's earlier one,
/// without what no check at `new`'s time would use again.
fn put(mut stored: Vec<Stored>, new: Stored) -> Vec<Stored> {
    stored.retain(|s| {
        (&s.key.mode, &s.key.adapter) != (&new.key.mode, &new.key.adapter)
            && reusable(std::slice::from_ref(s), &s.key, new.at).is_some()
    });
    stored.push(new);
    stored
}

/// Opens the store (made when it is not there) and locks it: two instances'
/// checks at the same time are one run, the second waits for the first's
/// report. Waits at most `wait`.
pub fn open(path: &Path, wait: Duration) -> Result<File, String> {
    let named = |e: &dyn std::fmt::Display| format!("{}: {e}", path.display());
    let file = File::options()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)
        .map_err(|e| named(&e))?;
    // A lock has no time limit of its own: it waits on its own thread.
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(file.lock().map(|()| file));
    });
    match rx.recv_timeout(wait) {
        Ok(locked) => locked.map_err(|e| named(&e)),
        Err(_) => Err(named(&format!("in use for {} s", wait.as_secs()))),
    }
}

/// The reports in `file`; none when it is not readable as such.
fn read(file: &mut File) -> Vec<Stored> {
    let mut text = String::new();
    file.read_to_string(&mut text)
        .ok()
        .and_then(|_| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

fn write(file: &mut File, stored: &[Stored]) -> std::io::Result<()> {
    let text = serde_json::to_string(stored)?;
    file.set_len(0)?;
    file.seek(SeekFrom::Start(0))?;
    file.write_all(text.as_bytes())
}

/// The report for `key` at `now`: with `reuse` the stored one while it
/// stands, otherwise `run`'s, which is stored.
///
/// With `reuse` the script never runs unless the run was noted in the store
/// first: a store that cannot be written must not mean a run every 10 min
/// beside live audio. A check ended in the middle of a run leaves that
/// note, which counts as a report with a problem. Without `reuse` (typed by
/// hand) it runs whatever the store is like; the service's own check names
/// a store that fails.
pub fn report(
    store: Result<File, String>,
    key: Key,
    reuse: bool,
    now: u64,
    run: impl FnOnce() -> Result<LegReport, String>,
) -> Result<LegReport, String> {
    let mut file = match store {
        Ok(f) => f,
        Err(e) if reuse => return Err(format!("not run, its report cannot be stored: {e}")),
        Err(_) => return run(),
    };
    let stored = read(&mut file);
    if reuse {
        if let Some(s) = reusable(&stored, &key, now) {
            return s.report.clone();
        }
        let note = Stored {
            key: key.clone(),
            at: now,
            report: Err("its last run did not come to an end".into()),
        };
        write(&mut file, &put(stored.clone(), note))
            .map_err(|e| format!("not run, its report cannot be stored: {e}"))?;
    }
    let report = run();
    let new = Stored {
        key,
        at: now,
        report: report.clone(),
    };
    // Not stored: the note stands, or the next check finds no report and
    // has to note its run first.
    let _ = write(&mut file, &put(stored, new));
    report
}
