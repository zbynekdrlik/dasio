//! The keeper removes what Windows put back (dasio#389).

use std::cell::RefCell;

use super::super::absent::{Fallback, Removal};
use super::super::absent_hold::{AGAIN_MS, AbsentHold, EVERY_MS, FIRST_MS, light};
use super::super::*;
use super::Pc;

const DIR: &str = r"C:\Program Files (x86)\Microsoft\EdgeUpdate";
const EXE: &str = r"C:\Program Files (x86)\Microsoft\EdgeUpdate\MicrosoftEdgeUpdate.exe";
const EDGE: &str = r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe";
const CORE: &str = r"\MicrosoftEdgeUpdateTaskMachineCore{84AC3DF2-0000-0000-0000-000000000000}";
const BOOT: &str = r"\Microsoft\Windows\PI\Secure-Boot-Update";

/// soundgrid-pp on 29.12.2026, 19:39.
fn came_back() -> Pc {
    Pc {
        files: vec![EXE.into()],
        services: vec!["edgeupdate".into(), "edgeupdatem".into()],
        task_names: vec![CORE.into()],
        ..Pc::default()
    }
}

/// A pass that writes down what it was to remove and answers `answer`.
fn pass(
    h: &mut AbsentHold,
    pc: &Pc,
    now: u64,
    answer: &Result<(), String>,
) -> (Vec<Removal>, Vec<String>) {
    let asked = RefCell::new(Vec::new());
    let lines = h.pass(
        // What every dasio PC's keeper holds.
        &baseline().unwrap(),
        pc,
        |r| {
            asked.borrow_mut().push(r.clone());
            answer.clone()
        },
        now,
    );
    (asked.into_inner(), lines)
}

#[test]
fn the_updater_is_removed_without_its_uninstaller_the_folder_first() {
    let (asked, lines) = pass(&mut AbsentHold::default(), &came_back(), 0, &Ok(()));
    assert_eq!(asked.len(), 4, "{asked:?}");
    let Removal::Folder { exe, fallback } = &asked[0] else {
        panic!("the folder first: {asked:?}");
    };
    assert_eq!((exe.as_str(), fallback.dir.as_str()), (EXE, DIR));
    assert!(fallback.stop.iter().any(|s| s == "MicrosoftEdgeUpdate.exe"));
    assert_eq!(asked[1], Removal::Service("edgeupdate".into()));
    assert_eq!(asked[2], Removal::Service("edgeupdatem".into()));
    assert_eq!(asked[3], Removal::Task(CORE.into()));
    assert_eq!(lines.len(), 4);
    assert_eq!(
        lines[1],
        "it came back and is removed: the absence of service edgeupdate (sc stop + sc delete)"
    );
}

#[test]
fn windows_secure_boot_task_is_removed_too() {
    let pc = Pc {
        task_names: vec![BOOT.into()],
        ..Pc::default()
    };
    let (asked, _) = pass(&mut AbsentHold::default(), &pc, 0, &Ok(()));
    assert_eq!(asked, [Removal::Task(BOOT.into())]);
}

#[test]
fn the_browser_is_left_to_apply() {
    let pc = Pc {
        files: vec![EDGE.into()],
        ..Pc::default()
    };
    let (asked, lines) = pass(&mut AbsentHold::default(), &pc, 0, &Ok(()));
    assert_eq!((asked.len(), lines.len()), (0, 0), "its setup writes much");
}

#[test]
fn only_a_removal_without_a_program_s_uninstaller_is_light() {
    let fb = Fallback {
        dir: DIR.into(),
        stop: vec!["MicrosoftEdgeUpdate.exe".into()],
    };
    let exe = |fallback| Removal::Exe {
        exe: EXE.into(),
        uninstall: vec![EXE.into(), "/uninstall".into()],
        before: vec![],
        windows_caller: false,
        fallback,
    };
    let folder = Removal::Folder {
        exe: EXE.into(),
        fallback: fb.clone(),
    };
    assert_eq!(light(exe(Some(fb))), Some(folder.clone()));
    assert_eq!(light(exe(None)), None);
    assert_eq!(light(folder.clone()), Some(folder.clone()));
    assert_eq!(
        folder.describe(),
        format!("the absence of {EXE} (stops MicrosoftEdgeUpdate.exe inside it, deletes {DIR})")
    );
}

#[test]
fn a_failed_removal_waits_an_hour_and_its_error_is_said_once() {
    let mut h = AbsentHold::default();
    let pc = Pc {
        services: vec!["edgeupdate".into()],
        ..Pc::default()
    };
    let no = Err("access denied".to_string());
    let (asked, lines) = pass(&mut h, &pc, 1000, &no);
    assert_eq!(asked.len(), 1);
    assert_eq!(
        lines,
        [
            "it came back and is not removed: the absence of service edgeupdate (sc stop + sc delete): access denied; the next try in 60 min"
        ]
    );
    let (asked, lines) = pass(&mut h, &pc, 1000 + AGAIN_MS - 1, &no);
    assert_eq!((asked.len(), lines.len()), (0, 0), "not hammered");
    let (asked, lines) = pass(&mut h, &pc, 1000 + AGAIN_MS, &no);
    assert_eq!((asked.len(), lines.len()), (1, 0), "tried, the same error");
    let (_, lines) = pass(&mut h, &pc, 1000 + 2 * AGAIN_MS, &Err("other".into()));
    assert_eq!(lines.len(), 1, "a new error is said");
    let (_, lines) = pass(&mut h, &pc, 1000 + 3 * AGAIN_MS, &Ok(()));
    assert!(lines[0].starts_with("it came back and is removed: "));
}

#[test]
fn a_failure_is_forgotten_when_the_thing_is_gone() {
    let mut h = AbsentHold::default();
    let pc = Pc {
        services: vec!["edgeupdate".into()],
        ..Pc::default()
    };
    let no = Err("access denied".to_string());
    pass(&mut h, &pc, 0, &no);
    pass(&mut h, &Pc::default(), EVERY_MS, &no);
    let (asked, lines) = pass(&mut h, &pc, 2 * EVERY_MS, &no);
    assert_eq!((asked.len(), lines.len()), (1, 1), "a new return");
}

#[test]
fn an_unreadable_pc_removes_nothing() {
    let pc = Pc {
        absent_err: Some("no".into()),
        ..came_back()
    };
    let (asked, lines) = pass(&mut AbsentHold::default(), &pc, 0, &Ok(()));
    assert_eq!((asked.len(), lines.len()), (0, 0), "the check reports it");
}

#[test]
fn it_looks_a_minute_after_its_start_and_then_every_five() {
    // Nothing runs `apply` at a boot, and Windows' Secure-Boot-Update comes
    // five minutes after one.
    assert_eq!((FIRST_MS, EVERY_MS), (60_000, 300_000));
    let mut h = AbsentHold::default();
    assert!(!h.due(7000));
    assert!(!h.due(7000 + FIRST_MS - 1));
    assert!(h.due(7000 + FIRST_MS));
    assert!(!h.due(7000 + FIRST_MS + EVERY_MS - 1), "once");
    assert!(h.due(7000 + FIRST_MS + EVERY_MS));
    // A PC that slept: one look, not one per missed time.
    assert!(h.due(7000 + 9 * EVERY_MS));
    assert!(!h.due(7001 + 9 * EVERY_MS));
}

#[test]
fn what_comes_back_again_and_again_is_removed_in_three_looks_an_hour() {
    let mut h = AbsentHold::default();
    // Edge's tasks may have a new GUID each time.
    let mut look = |n: u64, now: u64| {
        let pc = Pc {
            task_names: vec![format!(r"\MicrosoftEdgeUpdateTaskMachineUA{{{n}}}")],
            ..Pc::default()
        };
        let (asked, lines) = pass(&mut h, &pc, now, &Ok(()));
        (asked.len(), lines)
    };
    let one = |l: &(usize, Vec<String>)| (l.0, l.1.len());
    assert_eq!(one(&look(1, 1000)), (1, 1));
    assert_eq!(one(&look(2, 1000 + EVERY_MS)), (1, 1));
    let (asked, lines) = look(3, 1000 + 2 * EVERY_MS);
    assert_eq!((asked, lines.len()), (1, 2));
    assert_eq!(
        lines[1],
        "it was put back 3 times within 60 min; the next removal is after that time"
    );
    assert_eq!(one(&look(4, 1000 + 3 * EVERY_MS)), (0, 0));
    assert_eq!(one(&look(5, 1000 + AGAIN_MS - 1)), (0, 0));
    assert_eq!(one(&look(6, 1000 + AGAIN_MS)), (1, 1), "a new hour");
    assert_eq!(one(&look(7, 1001 + AGAIN_MS)), (1, 1));
}

#[test]
fn a_look_that_removes_nothing_is_not_counted() {
    let mut h = AbsentHold::default();
    for n in 0..5 {
        pass(&mut h, &Pc::default(), n * EVERY_MS, &Ok(()));
    }
    let (asked, lines) = pass(&mut h, &came_back(), 5 * EVERY_MS, &Ok(()));
    assert_eq!((asked.len(), lines.len()), (4, 4));
}

/// The loop is Windows only and no test runs it (dasio#386): its call is
/// pinned here.
#[test]
fn the_keeper_s_loop_asks_the_hold() {
    let main = include_str!("../../main.rs").replace("\r\n", "\n");
    let at = |s: &str| {
        assert_eq!(main.matches(s).count(), 1, "{s}");
        main.find(s).unwrap()
    };
    let new = at("absent_hold::AbsentHold::default()");
    let due = at("if gone.due(now) {");
    let pass = at("gone.pass(p, &pc, |r| pc.apply(&Action::Remove(r.clone())), now)");
    assert!(new < due && due < pass);
}
