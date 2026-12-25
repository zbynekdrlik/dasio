//! A written `PlatformAoAcOverride` has not yet taken Modern Standby away
//! (dasio#351).
//!
//! Windows reads the value at boot only, so right after `apply` the check
//! reads it as wanted while "display off" still puts the PC to sleep and off
//! the network (songs-snv, 25.12.2026: until somebody pressed its button).
//! The check asks Windows whether it runs with Modern Standby now.
//!
//! This part is portable and tested everywhere; asking Windows is
//! [`windows`](super::windows).

use super::{Problem, Profile, Reader, Value, applies, want_reg};

/// The key of the value, as the baseline names it.
const KEY: &str = r"HKLM\SYSTEM\CurrentControlSet\Control\Power";
/// The value's name.
const NAME: &str = "PlatformAoAcOverride";

/// The one problem a written, not yet booted `PlatformAoAcOverride` = 0
/// gives: only when the profile's entry applies and reads as the profile
/// wants (a mismatch is its own problem already) and Windows still runs with
/// Modern Standby. `Ok(None)` from the reader says nothing.
pub fn check(p: &Profile, r: &dyn Reader) -> Option<Problem> {
    let off = Value::Dword(0);
    p.registry.iter().find(|e| {
        e.key.eq_ignore_ascii_case(KEY)
            && e.name.eq_ignore_ascii_case(NAME)
            && applies(e, r)
            && want_reg(e).as_ref() == Some(&off)
            && r.reg(&e.key, &e.name) == Ok(Some(off.clone()))
    })?;
    let found = match r.modern_standby() {
        Ok(None | Some(false)) => return None,
        Ok(Some(true)) => "written, but Windows still runs with Modern Standby: it reads the \
                           value at boot, so a reboot is pending"
            .into(),
        Err(e) => {
            format!("unreadable ({e}): cannot tell whether the written value is in effect")
        }
    };
    Some(Problem {
        what: "no Modern Standby (PlatformAoAcOverride)".into(),
        found,
        want: "a reboot after the write; if this stays after one, the PC ignores the value \
               (dasio#351)"
            .into(),
        why: "until then `display off` puts this PC to sleep and off the network".into(),
        must: false,
    })
}
