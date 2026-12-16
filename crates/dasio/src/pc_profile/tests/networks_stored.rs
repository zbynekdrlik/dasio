//! When dstack's script runs and when its stored report stands
//! (dasio#298).

use std::cell::Cell;
use std::fs::File;
use std::path::PathBuf;
use std::time::Duration;

use super::super::networks::stored::*;
use super::super::networks::{LegReport, Legs};

const NOW: u64 = 2_000_000_000;

fn key() -> Key {
    Key {
        mode: Legs::Two.mode().into(),
        adapter: "Dante89".into(),
        script: "aa".into(),
    }
}

fn good() -> LegReport {
    LegReport {
        exit: Ok(0),
        errors: Vec::new(),
        task: Some(Ok("Running".into())),
    }
}

fn at(at: u64, report: Result<LegReport, String>) -> Stored {
    Stored {
        key: key(),
        at,
        report,
    }
}

/// How long a report stands, in seconds (the first age it does not).
fn lasts(key: Key, report: Result<LegReport, String>) -> u64 {
    let s = [Stored {
        key: key.clone(),
        at: NOW,
        report,
    }];
    let stands = |age| reusable(&s, &key, NOW + age).is_some();
    assert!(stands(0));
    let end = if stands(3600) { 24 * 3600 } else { 3600 };
    assert!(stands(end - 1));
    assert!(!stands(end));
    end
}

#[test]
fn a_clean_report_stands_a_day_and_any_other_an_hour() {
    const DAY: u64 = 24 * 3600;
    const HOUR: u64 = 3600;
    assert_eq!(lasts(key(), Ok(good())), DAY);
    let with = |change: &dyn Fn(&mut LegReport)| {
        let mut r = good();
        change(&mut r);
        Ok(r)
    };
    assert_eq!(lasts(key(), with(&|r| r.exit = Ok(1))), HOUR);
    assert_eq!(lasts(key(), with(&|r| r.exit = Err("threw".into()))), HOUR);
    assert_eq!(lasts(key(), with(&|r| r.errors.push("x".into()))), HOUR);
    assert_eq!(lasts(key(), Err("still running after 60 s".into())), HOUR);
    // The self-heal task is asked for on two networks only.
    for task in [None, Some(Ok("Ready".into())), Some(Err("gone".into()))] {
        let r = with(&|r| r.task = task.clone());
        assert_eq!(lasts(key(), r), HOUR, "{task:?}");
    }
    let one = Key {
        mode: Legs::One.mode().into(),
        ..key()
    };
    assert_eq!(lasts(one, with(&|r| r.task = None)), DAY);
}

#[test]
fn another_mode_adapter_or_script_and_a_report_from_the_future_do_not_stand() {
    let s = [at(NOW, Ok(good()))];
    assert_eq!(reusable(&s, &key(), NOW), Some(&s[0]));
    assert_eq!(reusable(&s, &key(), NOW - 1), None);
    for k in [
        Key {
            mode: Legs::One.mode().into(),
            ..key()
        },
        Key {
            adapter: "Other".into(),
            ..key()
        },
        Key {
            script: "bb".into(),
            ..key()
        },
    ] {
        assert_eq!(reusable(&s, &k, NOW), None, "{k:?}");
    }
    assert_eq!(reusable(&[], &key(), NOW), None);
}

#[test]
fn a_script_s_fingerprint_is_fnv_1a() {
    // The published test vectors.
    assert_eq!(fingerprint(b""), "cbf29ce484222325");
    assert_eq!(fingerprint(b"a"), "af63dc4c8601ec8c");
    assert_eq!(fingerprint(b"foobar"), "85944171f73967e8");
}

/// A store file of its own, removed at the end.
struct Store(PathBuf);

impl Store {
    fn new(tag: &str) -> Store {
        let name = format!("dasio-leg-store-{tag}-{}", std::process::id());
        let s = Store(std::env::temp_dir().join(name));
        let _ = std::fs::remove_file(&s.0);
        s
    }
    fn open(&self) -> Result<File, String> {
        open(&self.0, Duration::from_secs(5))
    }
    fn held(&self) -> Vec<Stored> {
        serde_json::from_str(&std::fs::read_to_string(&self.0).unwrap()).unwrap()
    }
    /// One check at `now`: its report, and whether the script ran.
    fn check(
        &self,
        key: Key,
        reuse: bool,
        now: u64,
        gives: Result<LegReport, String>,
    ) -> (Result<LegReport, String>, bool) {
        let ran = Cell::new(false);
        let got = report(self.open(), key, reuse, now, || {
            ran.set(true);
            gives
        });
        (got, ran.get())
    }
}

impl Drop for Store {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

#[test]
fn the_service_s_checks_run_the_script_once_and_repeat_its_report() {
    let s = Store::new("repeat");
    let bad = Err("still running after 60 s, ended".to_string());
    assert_eq!(s.check(key(), true, NOW, Ok(good())), (Ok(good()), true));
    let later = NOW + 600;
    assert_eq!(
        s.check(key(), true, later, bad.clone()),
        (Ok(good()), false)
    );
    // By hand it runs now, and the service repeats that report.
    assert_eq!(
        s.check(key(), false, later, bad.clone()),
        (bad.clone(), true)
    );
    assert_eq!(
        s.check(key(), true, later + 600, Ok(good())),
        (bad.clone(), false)
    );
    assert_eq!(
        s.check(key(), true, later + 3600, Ok(good())),
        (Ok(good()), true)
    );
    assert_eq!(s.held(), [at(later + 3600, Ok(good()))]);
}

#[test]
fn each_adapter_keeps_its_report_and_old_ones_go() {
    let s = Store::new("two");
    let other = Key {
        adapter: "Other".into(),
        ..key()
    };
    let one = Key {
        mode: Legs::One.mode().into(),
        ..key()
    };
    assert!(s.check(key(), true, NOW, Ok(good())).1);
    assert!(s.check(other.clone(), true, NOW + 1, Ok(good())).1);
    assert!(s.check(one.clone(), true, NOW + 2, Ok(good())).1);
    for k in [key(), other.clone(), one] {
        assert!(!s.check(k.clone(), true, NOW + 600, Ok(good())).1, "{k:?}");
    }
    // A new script replaces the old one's report.
    let new = Key {
        script: "bb".into(),
        ..key()
    };
    assert!(s.check(new.clone(), true, NOW + 700, Ok(good())).1);
    let scripts = |s: &Store| {
        s.held()
            .iter()
            .map(|h| (h.key.adapter.clone(), h.key.script.clone()))
            .collect::<Vec<_>>()
    };
    let pair = |a: &str, b: &str| (a.to_string(), b.to_string());
    assert_eq!(
        scripts(&s),
        [
            pair("Other", "aa"),
            pair("Dante89", "aa"),
            pair("Dante89", "bb")
        ]
    );
    // A day on, what nobody asked for again is gone.
    assert!(s.check(new, true, NOW + 700 + 24 * 3600, Ok(good())).1);
    assert_eq!(scripts(&s), [pair("Dante89", "bb")]);
}

#[test]
fn a_store_that_does_not_parse_is_a_run_and_is_replaced() {
    let s = Store::new("parse");
    // Longer than what replaces it: no tail may be left.
    std::fs::write(&s.0, "x".repeat(5000)).unwrap();
    assert!(s.check(key(), true, NOW, Ok(good())).1);
    assert_eq!(s.held(), [at(NOW, Ok(good()))]);
}

#[test]
fn a_run_is_noted_first_so_a_check_ended_in_it_does_not_run_again_at_once() {
    let s = Store::new("note");
    let died = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let _ = report(s.open(), key(), true, NOW, || panic!("ended in its run"));
    }));
    assert!(died.is_err());
    let note = Err("its last run did not come to an end".to_string());
    assert_eq!(s.held(), [at(NOW, note.clone())]);
    assert_eq!(s.check(key(), true, NOW + 600, Ok(good())), (note, false));
    assert!(s.check(key(), true, NOW + 3600, Ok(good())).1);
}

#[test]
fn a_store_that_cannot_be_written_is_a_finding_not_a_run_every_check() {
    let run = |store, reuse| {
        let ran = Cell::new(false);
        let got = report(store, key(), reuse, NOW, || {
            ran.set(true);
            Ok(good())
        });
        (got, ran.get())
    };
    let gone = || open(std::path::Path::new("/no/such/folder/x"), Duration::ZERO);
    let (got, ran) = run(gone(), true);
    let why = got.unwrap_err();
    assert!(
        why.starts_with("not run, its report cannot be stored: /no/such/folder/x: "),
        "{why}"
    );
    assert!(!ran);
    // It opens, but takes no write.
    let s = Store::new("readonly");
    std::fs::write(&s.0, "").unwrap();
    let (got, ran) = run(Ok(File::open(&s.0).unwrap()), true);
    let why = got.unwrap_err();
    assert!(
        why.starts_with("not run, its report cannot be stored: "),
        "{why}"
    );
    assert!(!ran);
    // By hand it runs all the same.
    assert_eq!(run(gone(), false), (Ok(good()), true));
    assert_eq!(
        run(Ok(File::open(&s.0).unwrap()), false),
        (Ok(good()), true)
    );
}

#[test]
fn a_second_check_waits_for_the_first_s_run_but_not_for_ever() {
    let s = Store::new("lock");
    let first = s.open().unwrap();
    assert_eq!(
        open(&s.0, Duration::from_millis(50)).unwrap_err(),
        format!("{}: in use for 0 s", s.0.display())
    );
    let path = s.0.clone();
    let second = std::thread::spawn(move || open(&path, Duration::from_secs(20)).map(drop));
    std::thread::sleep(Duration::from_millis(50));
    assert!(!second.is_finished());
    drop(first);
    assert_eq!(second.join().unwrap(), Ok(()));
}
