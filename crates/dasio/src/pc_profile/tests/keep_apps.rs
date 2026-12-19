//! The keeper's rule for an app that plays through an instance (dasio#296:
//! the songs PC's Resolume had no entry and ran on every CPU).

use super::*;
use crate::pc_profile::keep::{
    NEVER, app_line, app_wanted, apps, sound_gave_up_line, sound_held, sound_line, sound_low,
};

/// The songs PC: 12 CPUs, 1 instance (system 0-1, dasio 2-3, DAW 4-11).
const ALL: u64 = 0xFFF;

fn pc(text: &str, cpus: usize) -> Profile {
    let mut p = parse(&format!("name = \"x\"\n{text}")).unwrap();
    resolve(&mut p, cpus).unwrap();
    p
}

#[test]
fn an_app_on_every_cpu_goes_to_the_daw_s() {
    let p = pc("", 12);
    assert_eq!(app_wanted(&p, "Arena.exe", ALL, ALL), Some(0xFF0));
    // Already there, or on a mask of its own: left alone.
    for found in [0xFF0, 0x3, 0x7FF] {
        assert_eq!(app_wanted(&p, "Arena.exe", found, ALL), None, "{found:#x}");
    }
    assert_eq!(
        app_wanted(
            &pc("instances = 2\n", 32),
            "a.exe",
            0xFFFF_FFFF,
            0xFFFF_FFFF
        ),
        Some(0xFFFF_F000)
    );
}

#[test]
fn an_app_the_catch_all_had_first_still_goes_to_the_daw_s() {
    // Pinned before it attached, or started from a pinned desktop.
    let p = pc("others_affinity = \"{system}\"\n", 12);
    assert_eq!(app_wanted(&p, "Arena.exe", 0x3, ALL), Some(0xFF0));
    assert_eq!(app_wanted(&p, "Arena.exe", ALL, ALL), Some(0xFF0));
    assert_eq!(app_wanted(&p, "Arena.exe", 0x7, ALL), None);
    assert_eq!(app_wanted(&p, "Arena.exe", 0xFF0, ALL), None);
    // The catch-all on the DAW's CPUs themselves: there already, so nothing
    // is set (or it would be set again every pass, then given up).
    let p = pc("others_affinity = \"{daw}\"\n", 12);
    assert_eq!(app_wanted(&p, "Arena.exe", 0xFF0, ALL), None);
    assert_eq!(app_wanted(&p, "Arena.exe", ALL, ALL), Some(0xFF0));
}

#[test]
fn an_entry_s_affinity_wins_and_one_without_it_does_not() {
    let named = pc(
        "[[process]]\nexe = \"arena.EXE\"\naffinity = \"0x30\"\n",
        12,
    );
    assert_eq!(app_wanted(&named, "Arena.exe", ALL, ALL), None);
    assert_eq!(app_wanted(&named, "other.exe", ALL, ALL), Some(0xFF0));
    // The baseline's Live entries name its integrity only.
    let checked = pc(
        "[[process]]\nexe = \"Arena.exe\"\nintegrity = \"medium\"\n",
        12,
    );
    assert_eq!(app_wanted(&checked, "Arena.exe", ALL, ALL), Some(0xFF0));
}

#[test]
fn dasio_s_own_and_windows_core_processes_are_never_moved() {
    let p = pc("", 12);
    for exe in NEVER
        .iter()
        .chain(&["dasio.exe", "dasio-x.exe", "LSASS.EXE"])
    {
        assert_eq!(app_wanted(&p, exe, ALL, ALL), None, "{exe}");
    }
}

#[test]
fn a_pc_whose_daw_part_is_small_or_unknown_leaves_the_app_alone() {
    // 4 CPUs: the DAW has one. 6: half of them.
    assert_eq!(app_wanted(&pc("", 4), "a.exe", 0xF, 0xF), None);
    assert_eq!(app_wanted(&pc("", 5), "a.exe", 0x1F, 0x1F), None);
    assert_eq!(app_wanted(&pc("", 6), "a.exe", 0x3F, 0x3F), Some(0x38));
    // No CPU left, a layout of CPUs the PC does not have, none at all.
    assert_eq!(app_wanted(&pc("", 3), "a.exe", 0x7, 0x7), None);
    assert_eq!(app_wanted(&pc("", 12), "a.exe", 0x3FF, 0x3FF), None);
    let unresolved = parse("name = \"x\"\n").unwrap();
    assert_eq!(app_wanted(&unresolved, "a.exe", ALL, ALL), None);
}

#[test]
fn each_instance_is_asked_for_its_app() {
    let ids = |n: u32| match n {
        1 => Ok(0),
        2 => Ok(42),
        3 => Err(std::io::Error::other("no")),
        4 => Ok(7),
        n => panic!("instance {n} is not this PC's"),
    };
    assert_eq!(apps(&pc("instances = 4\n", 64), ids), [(2, 42), (4, 7)]);
    assert_eq!(apps(&pc("", 12), ids), []);
    assert_eq!(apps(&parse("name = \"x\"\n").unwrap(), ids), []);
}

#[test]
fn the_line_names_the_app_the_move_and_the_instance() {
    assert_eq!(
        app_line("Arena.exe", 16740, 1, ALL, 0xFF0),
        "kept Arena.exe (pid 16740): affinity 0xFFF -> 0xFF0 (it plays through instance 1)"
    );
}

#[test]
fn the_sound_thread_of_an_app_without_a_priority_is_raised() {
    // dasio#296: Resolume's decode threads ran at 15 beside the sound thread
    // at 15, which waited up to 4.5 ms for a CPU at every song change.
    let p = pc(
        "[[process]]\nexe = \"Live.exe\"\npriority = \"high\"\nwhy = \"x\"\n\
         [[process]]\nexe = \"Arena.exe\"\naffinity = \"{daw}\"\nwhy = \"x\"\n",
        12,
    );
    for exe in ["Arena.exe", "a.exe"] {
        assert!(sound_held(&p, exe), "{exe}");
    }
    // An entry's priority says how the app runs, its threads included.
    for exe in NEVER
        .iter()
        .chain(&["live.EXE", "dasio.exe", "dasio-x.exe"])
    {
        assert!(!sound_held(&p, exe), "{exe}");
    }
}

#[test]
fn only_a_time_critical_thread_outside_the_realtime_class_is_low() {
    // 24: raised already; 31: an app in the realtime class.
    for (base, low) in [
        (15, true),
        (14, false),
        (16, false),
        (24, false),
        (31, false),
    ] {
        assert_eq!(sound_low(base), low, "{base}");
    }
}

#[test]
fn the_sound_line_names_the_app_the_thread_and_the_instance() {
    assert_eq!(
        sound_line("Arena.exe", 16740, 1, 17220, 15),
        "kept Arena.exe (pid 16740): sound thread 17220 priority 15 -> 24 (it plays through instance 1)"
    );
}

#[test]
fn a_sound_thread_given_up_names_the_thread_and_its_app() {
    assert_eq!(
        sound_gave_up_line("Arena.exe", 16740, 17220),
        "gave up the sound thread 17220 of Arena.exe (pid 16740): something else set its priority back 5 times in 10 min; it stays as it is until the app starts its sound again"
    );
}
