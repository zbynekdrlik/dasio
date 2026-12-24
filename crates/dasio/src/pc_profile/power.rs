//! Power-plan values of the active plan (dasio#128): `apply` sets them
//! with powercfg, never with a plain registry write. A value the active
//! scheme never stored is not created by a write under its key: on mbc,
//! 16.11.2026, three of the baseline's values (processor maximum, PCIe
//! link state power management, hibernate) stayed absent after
//! install.ps1's apply, and `powercfg /setacvalueindex scheme_current
//! <subgroup> <setting> <value>` + `powercfg /setactive scheme_current`
//! set them. This part decides and builds the commands; `windows.rs` runs
//! them.

use super::{Action, Profile, Reader, Value};

/// Where Windows keeps its power plans, and in [`ACTIVE`] which one runs.
pub const SCHEMES: &str = r"HKLM\SYSTEM\CurrentControlSet\Control\Power\User\PowerSchemes";

/// The value under [`SCHEMES`] naming the active plan's GUID. A profile's
/// entry for it pins the plan (dasio#348): `apply` activates it, the keeper
/// holds it ([`plan_hold`](super::plan_hold)).
pub const ACTIVE: &str = "ActivePowerScheme";

/// The active power plan's key as a profile writes it.
pub const ACTIVE_SCHEME: &str =
    r"HKLM\SYSTEM\CurrentControlSet\Control\Power\User\PowerSchemes\{active_scheme}";

/// One value of the active plan: its subgroup and setting GUIDs, and
/// whether it is the plugged-in (AC) or the battery (DC) index.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PowerSetting {
    pub subgroup: String,
    pub setting: String,
    pub ac: bool,
}

/// `key`\`name` as a value of the active plan:
/// `{active_scheme}\<subgroup GUID>\<setting GUID>` with `ACSettingIndex`
/// or `DCSettingIndex`. Anything else (another value name or depth, a part
/// that is no GUID, a literal scheme GUID) is `None`: a registry entry.
pub fn power_setting(key: &str, name: &str) -> Option<PowerSetting> {
    let ac = match name {
        "ACSettingIndex" => true,
        "DCSettingIndex" => false,
        _ => return None,
    };
    let rest = key.strip_prefix(ACTIVE_SCHEME)?.strip_prefix('\\')?;
    let (subgroup, setting) = rest.split_once('\\')?;
    if !is_guid(subgroup) || !is_guid(setting) {
        return None;
    }
    Some(PowerSetting {
        subgroup: subgroup.to_string(),
        setting: setting.to_string(),
        ac,
    })
}

/// Whether `key`\\`name` is the value naming the active plan.
fn names_the_plan(key: &str, name: &str) -> bool {
    key.eq_ignore_ascii_case(SCHEMES) && name.eq_ignore_ascii_case(ACTIVE)
}

/// Whether `a` activates the pinned plan.
pub fn activates(a: &Action) -> bool {
    matches!(a, Action::Reg { key, name, .. } if names_the_plan(key, name))
}

/// The plan the profile pins; `None` without one, or when its entry is
/// only checked.
pub fn pinned(p: &Profile) -> Option<&str> {
    p.registry
        .iter()
        .find(|e| names_the_plan(&e.key, &e.name) && !e.check_only)?
        .string
        .as_deref()
}

/// Why the profile's pin is none: Windows knows a plan by its GUID.
pub fn invalid(p: &Profile) -> Option<String> {
    let guid = pinned(p).filter(|g| !is_guid(g))?;
    Some(format!(
        "registry {SCHEMES}\\{ACTIVE}: {guid} is not a power plan's GUID (powercfg /list shows them)"
    ))
}

/// Whether the profile pins a plan and another one is active, so nothing
/// read under [`ACTIVE_SCHEME`] says what the pinned plan holds.
pub fn other_plan_active(p: &Profile, r: &dyn Reader) -> bool {
    pinned(p).is_some_and(|want| {
        !matches!(r.reg(SCHEMES, ACTIVE), Ok(Some(Value::String(s))) if s.eq_ignore_ascii_case(want))
    })
}

/// The problem of a profile that sets values of the active plan and names
/// no plan (dasio#348): any program may then put another one in its place.
pub fn unpinned(p: &Profile, r: &dyn Reader) -> Option<super::Problem> {
    let sets = p.registry.iter().any(|e| e.key.starts_with(ACTIVE_SCHEME));
    let names = p.registry.iter().any(|e| names_the_plan(&e.key, &e.name));
    if !sets || names {
        return None;
    }
    let active = match r.reg(SCHEMES, ACTIVE) {
        Ok(Some(Value::String(s))) => format!("{s} is active"),
        _ => "the active one is unreadable".to_string(),
    };
    Some(super::Problem {
        what: "the power plan".into(),
        found: format!("not pinned ({active})"),
        want: format!("a [[registry]] entry for {SCHEMES}\\{ACTIVE} with the fast plan's GUID"),
        why: "another program may switch the plan, and the audio then comes milliseconds late (songs-snv 23.12.2026, dasio#348)".into(),
        must: false,
    })
}

/// A GUID without braces: 8-4-4-4-12 hex digits.
fn is_guid(s: &str) -> bool {
    let parts: Vec<&str> = s.split('-').collect();
    parts.len() == 5
        && parts
            .iter()
            .zip([8, 4, 4, 4, 12])
            .all(|(p, n)| p.len() == n && p.chars().all(|c| c.is_ascii_hexdigit()))
}

/// The powercfg commands (arguments) that set `a`, when it is a DWORD
/// value of the active plan: the index, then `/setactive` so the running
/// plan loads it; or when it is the pinned plan itself: `/setactive` with
/// its GUID (dasio#348). `None` for every other action (a registry or ini
/// write).
pub fn powercfg_commands(a: &Action) -> Option<Vec<Vec<String>>> {
    if let Action::Reg {
        key,
        name,
        value: Value::String(guid),
    } = a
        && names_the_plan(key, name)
    {
        return Some(vec![vec!["/setactive".to_string(), guid.clone()]]);
    }
    let Action::Reg {
        key,
        name,
        value: Value::Dword(v),
    } = a
    else {
        return None;
    };
    let p = power_setting(key, name)?;
    let set = if p.ac {
        "/setacvalueindex"
    } else {
        "/setdcvalueindex"
    };
    Some(vec![
        vec![
            set.to_string(),
            "scheme_current".to_string(),
            p.subgroup,
            p.setting,
            v.to_string(),
        ],
        vec!["/setactive".to_string(), "scheme_current".to_string()],
    ])
}

/// What `apply` does for `a`, for its log line: the powercfg commands of a
/// power-plan value, else the registry value or the ini line it writes.
pub fn describe(a: &Action) -> String {
    if let Some(cmds) = powercfg_commands(a) {
        return cmds
            .iter()
            .map(|c| format!("powercfg {}", c.join(" ")))
            .collect::<Vec<_>>()
            .join(" + ");
    }
    match a {
        Action::Reg { key, name, value } => format!("registry {key}\\{name} = {value:?}"),
        Action::Ini { file, key, value } => format!("{file} {key}={value}"),
        Action::Remove(r) => r.describe(),
        Action::Disable(id) => format!("device {id} off"),
    }
}
