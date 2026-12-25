//! The keeper's rule for an app that plays through an instance (dasio#296:
//! the songs PC's Resolume had no entry and ran on every CPU).

use super::*;
use crate::pc_profile::keep::{
    App, FIGHT_LIMIT, Fights, NEVER, Note, Raise, app_class, app_line, app_problems, app_wanted,
    apps, class_key, class_line, class_rests_line, raise, sound_held, sound_line, sound_low,
    sound_rests_line,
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
    // is set (or it would be set again every pass until it rests).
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
fn a_sound_thread_that_rests_names_the_thread_and_its_app() {
    assert_eq!(
        sound_rests_line("Arena.exe", 16740, 17220),
        "the sound thread 17220 of Arena.exe (pid 16740) rests: something else set its priority back 5 times within 10 min, the next try is after that time"
    );
}

#[test]
fn an_app_in_the_realtime_class_goes_back_to_high() {
    // dasio#351: a Resolume started elevated got the realtime class from
    // Windows' MIDI library and went before all of Windows on 8 of 12 CPUs.
    let p = pc(
        "[[process]]\nexe = \"Live.exe\"\npriority = \"realtime\"\nwhy = \"x\"\n\
         [[process]]\nexe = \"Arena.exe\"\naffinity = \"{daw}\"\nwhy = \"x\"\n",
        12,
    );
    for exe in ["Arena.exe", "a.exe"] {
        for token in [Ok("high"), Ok("medium"), Err("denied")] {
            let token = token.map(String::from).map_err(String::from);
            assert_eq!(app_class(&p, exe, "realtime", &token), Some("high"));
            for found in ["high", "normal", "idle", "unknown"] {
                assert_eq!(app_class(&p, exe, found, &token), None, "{exe} {found}");
            }
        }
        // A service of Windows: it only has the id of an app that crashed.
        for token in ["system", "protected"] {
            assert_eq!(app_class(&p, exe, "realtime", &Ok(token.into())), None);
        }
    }
    // An entry's priority says how the app runs.
    for exe in NEVER.iter().chain(&["live.EXE", "dasio-x.exe"]) {
        let token = Ok("high".to_string());
        assert_eq!(app_class(&p, exe, "realtime", &token), None, "{exe}");
    }
}

#[test]
fn a_class_is_held_while_the_app_s_cpus_rest() {
    // Resolume sets its CPUs back at each new NDI receiver and rests for it.
    let mut f = Fights::default();
    for _ in 0..FIGHT_LIMIT {
        f.note(16740, 0);
    }
    assert!(f.rests(16740, 1));
    assert!(!f.rests(class_key(16740), 1));
    assert_eq!(f.note(class_key(16740), 1), Note::Changed);
    // Windows' ids are multiples of 4: the key is never another process's
    // or thread's id.
    for pid in [4, 16740, u32::MAX - 3] {
        assert_ne!(class_key(pid) % 4, 0, "{pid}");
    }
    assert_ne!(class_key(4), class_key(8));
    assert_eq!(class_key(class_key(4)), class_key(4));
    f.keep_only(&[16740]);
    assert_eq!(f.note(class_key(16740), 2), Note::Changed);
}

#[test]
fn the_class_lines_name_the_app_the_change_and_the_instance() {
    assert_eq!(
        class_line("Arena.exe", 17028, 1, "realtime", "high"),
        "kept Arena.exe (pid 17028): priority realtime -> high (it plays through instance 1)"
    );
    assert_eq!(
        class_rests_line("Arena.exe", 17028),
        "the priority class of Arena.exe (pid 17028): something else set it back 5 times within 10 min; it is still taken out each time, the next line is after that time"
    );
}

#[test]
fn a_sound_thread_the_class_change_lowered_is_raised_every_time() {
    // Taking the app out of the realtime class puts its raised thread back
    // to 15: nobody fights over it, so it is no reason to rest.
    let own = |class_rests| raise(true, true, class_rests);
    assert_eq!(
        own(false),
        Some(Raise {
            count: false,
            say: true
        })
    );
    assert_eq!(
        own(true),
        Some(Raise {
            count: false,
            say: false
        })
    );
    for class_rests in [false, true] {
        assert_eq!(raise(false, true, class_rests), None);
        assert_eq!(
            raise(false, false, class_rests),
            Some(Raise {
                count: true,
                say: true
            })
        );
    }
}

fn plays(exe: &str, priority: &str, integrity: Result<&str, &str>) -> App {
    App {
        instance: 1,
        exe: exe.into(),
        state: ProcState {
            affinity: 0xFF0,
            priority: priority.into(),
            integrity: integrity.map(Into::into).map_err(Into::into),
            extra: Extras::default(),
        },
    }
}

/// What and found of each problem of `apps` on the PC `text`.
fn named(text: &str, apps: &[App]) -> Vec<(String, String)> {
    let r = super::Pc {
        apps: apps.to_vec(),
        ..Default::default()
    };
    app_problems(&pc(text, 12), &r)
        .into_iter()
        .map(|p| {
            assert!(!p.must && p.why.contains("dasio#351"), "{p:?}");
            (p.what, format!("{} -> {}", p.found, p.want))
        })
        .collect()
}

#[test]
fn the_check_names_an_app_that_runs_elevated_or_realtime() {
    let one = |what: &str, found: &str| vec![(what.to_string(), found.to_string())];
    let integrity = "app Arena.exe on instance 1, integrity";
    assert_eq!(
        named("", &[plays("Arena.exe", "high", Ok("high"))]),
        one(integrity, "high -> medium")
    );
    assert_eq!(
        named("", &[plays("Arena.exe", "high", Err("denied"))]),
        one(integrity, "unreadable (denied) -> medium")
    );
    // A user starts no app as SYSTEM: that is a service which got the id of
    // an app that crashed.
    for level in ["medium", "medium plus", "low", "system", "protected"] {
        assert_eq!(
            named("", &[plays("Arena.exe", "high", Ok(level))]),
            [],
            "{level}"
        );
    }
    assert_eq!(named("", &[plays("x.exe", "realtime", Ok("system"))]), []);
    assert_eq!(
        named("", &[plays("Arena.exe", "realtime", Ok("medium"))]),
        one("app Arena.exe on instance 1, priority", "realtime -> high")
    );
    assert_eq!(
        named("", &[plays("Arena.exe", "realtime", Ok("high"))]).len(),
        2
    );
}

#[test]
fn dasio_s_own_and_windows_core_processes_are_never_named() {
    for exe in NEVER.iter().chain(&["dasio-x.exe", "dasio.exe"]) {
        for level in ["high", "system"] {
            assert_eq!(
                named("", &[plays(exe, "realtime", Ok(level))]),
                [],
                "{exe} {level}"
            );
        }
        assert_eq!(named("", &[plays(exe, "high", Err("denied"))]), [], "{exe}");
    }
}

#[test]
fn an_entry_that_names_it_is_the_one_that_checks_it() {
    let app = [plays("arena.EXE", "realtime", Ok("high"))];
    let entry = |field: &str| format!("[[process]]\nexe = \"Arena.exe\"\n{field}\nwhy = \"x\"\n");
    let whats = |text: &str| -> Vec<String> {
        named(text, &app)
            .into_iter()
            .map(|(what, _)| what)
            .collect()
    };
    assert_eq!(
        whats(&entry("integrity = \"medium\"")),
        ["app arena.EXE on instance 1, priority"]
    );
    assert_eq!(
        whats(&entry("priority = \"realtime\"")),
        ["app arena.EXE on instance 1, integrity"]
    );
    assert_eq!(whats(&entry("affinity = \"0x30\"")).len(), 2);
    assert_eq!(named("", &[]), []);
}

#[test]
fn the_check_runs_the_apps_and_says_when_it_cannot() {
    let p = pc("", 12);
    let r = super::Pc {
        apps: vec![plays("Arena.exe", "high", Ok("high"))],
        ..Default::default()
    };
    let has = |r: &super::Pc, what: &str| check(&p, r).iter().any(|p| p.what == what);
    assert!(has(&r, "app Arena.exe on instance 1, integrity"));
    let blind = super::Pc {
        apps_err: Some("the process list is unreadable (5)".into()),
        ..Default::default()
    };
    let got = app_problems(&p, &blind);
    assert_eq!(got.len(), 1);
    assert_eq!(got[0].what, "the apps that play through an instance");
    assert_eq!(
        got[0].found,
        "unreadable (the process list is unreadable (5))"
    );
}
