//! Who is logged on at the console (dasio#352): Windows' own answer (the
//! session at the console, its user, that account's SID), for the keys a
//! profile writes under `{user}`.

use windows_sys::Win32::Foundation::{ERROR_SUCCESS, LocalFree};
use windows_sys::Win32::Security::Authorization::ConvertSidToStringSidW;
use windows_sys::Win32::Security::{LookupAccountNameW, SID_NAME_USE};
use windows_sys::Win32::System::Registry::{
    HKEY, HKEY_USERS, KEY_READ, RegCloseKey, RegOpenKeyExW,
};
use windows_sys::Win32::System::RemoteDesktop::{
    WTS_CURRENT_SERVER_HANDLE, WTS_INFO_CLASS, WTSDomainName, WTSFreeMemory,
    WTSGetActiveConsoleSessionId, WTSQuerySessionInformationW, WTSUserName,
};

use super::wide;

/// The SID of the user logged on at the console, their hive loaded under
/// `HKEY_USERS`; `None` = nobody is logged on there.
pub fn sid() -> Result<Option<String>, String> {
    // SAFETY: no arguments.
    let session = unsafe { WTSGetActiveConsoleSessionId() };
    // No session is at the console (one is just being attached).
    if session == u32::MAX {
        return Ok(None);
    }
    let name = session_text(session, WTSUserName)?;
    if name.is_empty() {
        return Ok(None);
    }
    let sid = account_sid(&session_text(session, WTSDomainName)?, &name)?;
    hive_loaded(&sid)?;
    Ok(Some(sid))
}

/// One text of `session`, as Windows gives it.
fn session_text(session: u32, what: WTS_INFO_CLASS) -> Result<String, String> {
    let mut p: *mut u16 = std::ptr::null_mut();
    let mut bytes = 0u32;
    // SAFETY: two writable out values; the buffer is freed below.
    let ok = unsafe {
        WTSQuerySessionInformationW(WTS_CURRENT_SERVER_HANDLE, session, what, &mut p, &mut bytes)
    };
    if ok == 0 || p.is_null() {
        return Err(format!(
            "the console session {session}: {}",
            std::io::Error::last_os_error()
        ));
    }
    // SAFETY: Windows wrote `bytes` bytes of UTF-16 there.
    let text = super::from_wide(unsafe {
        std::slice::from_raw_parts(p, bytes as usize / size_of::<u16>())
    });
    // SAFETY: the buffer from the call above, freed once.
    unsafe { WTSFreeMemory(p.cast()) };
    Ok(text)
}

/// The SID of the account `domain\name`, as text.
pub fn account_sid(domain: &str, name: &str) -> Result<String, String> {
    let account = format!(r"{domain}\{name}");
    let failed = |what: &str| {
        format!(
            "{what} of the console user: {}",
            std::io::Error::last_os_error()
        )
    };
    // The largest SID is 68 bytes; u64 for its alignment.
    let mut sid = [0u64; 9];
    let mut sid_len = size_of_val(&sid) as u32;
    let mut found_in = [0u16; 256];
    let mut found_len = found_in.len() as u32;
    let mut kind: SID_NAME_USE = 0;
    // SAFETY: a valid name and writable buffers of the sizes given.
    let ok = unsafe {
        LookupAccountNameW(
            std::ptr::null(),
            wide(&account).as_ptr(),
            sid.as_mut_ptr().cast(),
            &mut sid_len,
            found_in.as_mut_ptr(),
            &mut found_len,
            &mut kind,
        )
    };
    if ok == 0 {
        return Err(failed("the account"));
    }
    let mut p: *mut u16 = std::ptr::null_mut();
    // SAFETY: the SID just written; Windows allocates the text.
    if unsafe { ConvertSidToStringSidW(sid.as_mut_ptr().cast(), &mut p) } == 0 {
        return Err(failed("the SID"));
    }
    // SAFETY: a NUL-terminated text of at most 184 characters + NUL, freed
    // once after it is copied.
    let text = unsafe {
        let len = (0..).take_while(|&i| *p.add(i) != 0).count();
        let text = String::from_utf16_lossy(std::slice::from_raw_parts(p, len));
        LocalFree(p.cast());
        text
    };
    Ok(text)
}

/// The hive of `sid` is loaded under `HKEY_USERS`.
fn hive_loaded(sid: &str) -> Result<(), String> {
    let mut h: HKEY = std::ptr::null_mut();
    // SAFETY: a valid name; the key is closed below.
    let r = unsafe { RegOpenKeyExW(HKEY_USERS, wide(sid).as_ptr(), 0, KEY_READ, &mut h) };
    if r != ERROR_SUCCESS {
        return Err(format!("the hive of the console user: os error {r}"));
    }
    // SAFETY: opened above.
    unsafe { RegCloseKey(h) };
    Ok(())
}
