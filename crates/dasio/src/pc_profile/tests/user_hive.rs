//! Registry entries in the hive of the user at the console (dasio#352):
//! whether Windows asks for the password after the display was off, and
//! whether anything can lock the PC, are settings of that user.

use super::*;

const DESKTOP: &str = r"{user}\Control Panel\Desktop";
const POLICY: &str = r"{user}\Software\Microsoft\Windows\CurrentVersion\Policies\System";
const WINLOGON: &str = r"HKLM\SOFTWARE\Microsoft\Windows NT\CurrentVersion\Winlogon";

fn profile() -> Profile {
    parse(&format!(
        "name = \"x\"\n[[registry]]\nkey = '{DESKTOP}'\nname = \"DelayLockInterval\"\ndword = 4294967295\n"
    ))
    .unwrap()
}

/// A PC whose user is logged on, with `v` seconds until the password.
fn pc(v: Option<u32>) -> Pc {
    let mut pc = Pc {
        user: true,
        ..Pc::default()
    };
    if let Some(v) = v {
        pc.reg.insert(
            (DESKTOP.into(), "DelayLockInterval".into()),
            Value::Dword(v),
        );
    }
    pc
}

#[test]
fn a_key_of_the_user_is_known_by_its_first_part() {
    assert_eq!(user_key(DESKTOP), Some(r"\Control Panel\Desktop"));
    // Any other key is not the user's; neither is one that only starts so.
    assert_eq!(user_key(WINLOGON), None);
    assert_eq!(user_key(r"{username}\X"), None);
    assert_eq!(user_key("{user}"), None);
    assert_eq!(user_entries(&profile()), 1);
    assert_eq!(user_entries(&parse("name = \"x\"\n").unwrap()), 0);
}

#[test]
fn the_user_s_value_is_checked_and_set() {
    for (have, found) in [(Some(900), "900 (0x384)"), (None, "absent")] {
        let pc = pc(have);
        let problems = check(&profile(), &pc);
        assert_eq!(problems.len(), 1, "{have:?}");
        assert_eq!(problems[0].found, found);
        assert_eq!(
            plan(&profile(), &pc),
            vec![Action::Reg {
                key: DESKTOP.into(),
                name: "DelayLockInterval".into(),
                value: Value::Dword(u32::MAX),
            }]
        );
    }
    assert!(check(&profile(), &pc(Some(u32::MAX))).is_empty());
    assert!(plan(&profile(), &pc(Some(u32::MAX))).is_empty());
}

#[test]
fn with_nobody_logged_on_the_user_s_values_are_neither_checked_nor_set() {
    let nobody = Pc {
        user: false,
        ..pc(Some(900))
    };
    assert!(check(&profile(), &nobody).is_empty());
    assert!(plan(&profile(), &nobody).is_empty());
    // It says so, and only then: a PC where they were read says nothing.
    let line = user_waits(&profile(), &nobody).unwrap();
    assert!(
        line.starts_with("nobody is logged on at the console: 1 settings"),
        "{line}"
    );
    assert_eq!(user_waits(&profile(), &pc(Some(900))), None);
    assert_eq!(user_waits(&parse("name = \"x\"\n").unwrap(), &nobody), None);
}

#[test]
fn a_user_s_setting_is_promised_for_the_next_logon() {
    let set = |key: &str| Action::Reg {
        key: key.into(),
        name: "X".into(),
        value: Value::Dword(1),
    };
    assert_eq!(
        takes_effect(&set(DESKTOP)),
        "the user's next logon at the latest"
    );
    assert_ne!(
        takes_effect(&set(WINLOGON)),
        "the user's next logon at the latest"
    );
}

#[test]
fn a_user_who_is_not_known_is_one_problem_not_a_pc_as_it_should_be() {
    let unknown = Pc {
        user_err: Some("no answer".into()),
        ..pc(Some(900))
    };
    let problems = check(&profile(), &unknown);
    assert_eq!(problems.len(), 1);
    assert_eq!(problems[0].what, "the user at the console");
    assert_eq!(problems[0].found, "unreadable (no answer)");
    assert!(plan(&profile(), &unknown).is_empty());
    // The preview (`apply --plan`) runs no check, so the line names it too.
    let line = user_waits(&profile(), &unknown).unwrap();
    assert!(
        line.starts_with("the user at the console is not known (no answer): 1 settings"),
        "{line}"
    );
    // A profile without the user's keys asks nothing of them.
    assert!(check(&parse("name = \"x\"\n").unwrap(), &unknown).is_empty());
}

#[test]
fn every_dasio_pc_never_locks_and_logs_in_by_itself() {
    let b = baseline().unwrap();
    let of = |key: &str, name: &str| {
        b.registry
            .iter()
            .find(|e| e.key == key && e.name == name)
            .unwrap_or_else(|| panic!("the baseline misses {name}"))
    };
    assert_eq!(of(DESKTOP, "DelayLockInterval").dword, Some(u32::MAX));
    assert_eq!(of(POLICY, "DisableLockWorkstation").dword, Some(1));
    // Turned on by hand together with the stored password, so only checked.
    let login = of(WINLOGON, "AutoAdminLogon");
    assert_eq!(login.string.as_deref(), Some("1"));
    assert!(login.check_only);
}

#[test]
fn somebody_s_own_notebook_keeps_its_lock() {
    let own = parse(&format!(
        "name = \"x\"\n[[registry]]\nkey = '{DESKTOP}'\nname = \"DelayLockInterval\"\ndword = 0\n"
    ))
    .unwrap();
    let merged = merge(&baseline().unwrap(), &own);
    let held: Vec<_> = merged
        .registry
        .iter()
        .filter(|e| e.name == "DelayLockInterval")
        .map(|e| e.dword)
        .collect();
    assert_eq!(held, [Some(0)]);
}
