//! The active power plan, read and set for the keeper
//! ([`plan_hold`](super::super::plan_hold), dasio#348). In process: a
//! `powercfg` every two seconds would start a program each time.

use windows_sys::Win32::System::Power::PowerSetActiveScheme;
use windows_sys::core::GUID;

use super::super::Value;
use super::super::plan_hold::Plans;
use super::super::power::ACTIVE;
use super::read;

/// This PC's power plans.
pub struct Windows;

impl Plans for Windows {
    fn active(&self) -> Result<String, String> {
        let key = r"SYSTEM\CurrentControlSet\Control\Power\User\PowerSchemes";
        match read(key, ACTIVE)? {
            Some(Value::String(g)) => Ok(g),
            other => Err(format!("{key}\\{ACTIVE} holds {other:?}")),
        }
    }

    fn activate(&self, guid: &str) -> Result<(), String> {
        let n = u128::from_str_radix(&guid.replace('-', ""), 16)
            .map_err(|e| format!("{guid} is no GUID: {e}"))?;
        // SAFETY: no root key (documented as reserved) and a GUID that
        // lives through the call.
        match unsafe { PowerSetActiveScheme(std::ptr::null_mut(), &GUID::from_u128(n)) } {
            0 => Ok(()),
            e => Err(std::io::Error::from_raw_os_error(e as i32).to_string()),
        }
    }
}
