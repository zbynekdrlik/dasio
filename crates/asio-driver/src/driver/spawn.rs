//! What the Hardware Setup button needs from Windows (dasio#248): this
//! DLL's own path and a detached start of dtray beside it.

use windows_sys::Win32::System::LibraryLoader::{
    GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
    GetModuleFileNameW, GetModuleHandleExW,
};

/// The path of the module this code is in (the driver's DLL, or the test
/// binary that links it); `None` when Windows does not say.
pub(super) fn own_module_path() -> Option<std::path::PathBuf> {
    use std::os::windows::ffi::OsStringExt;
    let mut module = core::ptr::null_mut();
    // SAFETY: an address in this module; the refcount stays as it is, so
    // there is nothing to release.
    let found = unsafe {
        GetModuleHandleExW(
            GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
            super::control_panel as *const () as *const u16,
            &mut module,
        )
    };
    if found == 0 {
        return None;
    }
    let mut buf = vec![0u16; 32_768];
    // SAFETY: `buf` holds `buf.len()` units.
    let n = unsafe { GetModuleFileNameW(module, buf.as_mut_ptr(), buf.len() as u32) } as usize;
    // 0 is a failure; a full buffer is a path cut short.
    if n == 0 || n >= buf.len() {
        return None;
    }
    Some(std::ffi::OsString::from_wide(&buf[..n]).into())
}

/// Starts `program` and returns at once: nothing waits for the child. Not
/// `std::process::Command`: it always passes bInheritHandles = TRUE, which
/// would hand the DAW's inheritable handles to dtray. Here none are
/// inherited, there is no console and no window of its own, the child
/// leaves the DAW's process group, and it starts in the program's folder.
/// Both returned handles are closed at once.
pub(super) fn spawn_detached(program: &std::path::Path, args: &[&str]) -> std::io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{
        CREATE_NEW_PROCESS_GROUP, CreateProcessW, DETACHED_PROCESS, PROCESS_INFORMATION,
        STARTUPINFOW,
    };
    let wide = |s: &std::ffi::OsStr| -> Vec<u16> { s.encode_wide().chain(Some(0)).collect() };
    // The command line `"<program>" <args>`; CreateProcessW may write to it.
    let mut line: Vec<u16> = Vec::new();
    line.push(u16::from(b'"'));
    line.extend(program.as_os_str().encode_wide());
    line.push(u16::from(b'"'));
    for a in args {
        line.push(u16::from(b' '));
        line.extend(a.encode_utf16());
    }
    line.push(0);
    // The child starts in the program's own folder; a program without one is refused
    // (panel::dtray_beside never gives one, so this only guards a future caller).
    let dir = match program.parent() {
        Some(d) if !d.as_os_str().is_empty() => wide(d.as_os_str()),
        _ => {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "the program has no folder to start in",
            ));
        }
    };
    // SAFETY: all-zero is a valid STARTUPINFOW / PROCESS_INFORMATION; `cb`
    // is set as the API requires.
    let mut si: STARTUPINFOW = unsafe { core::mem::zeroed() };
    si.cb = core::mem::size_of::<STARTUPINFOW>() as u32;
    // SAFETY: as above.
    let mut pi: PROCESS_INFORMATION = unsafe { core::mem::zeroed() };
    // SAFETY: `line` and `dir` are NUL-terminated and outlive the call; no
    // security attributes or environment; the out-structs are live.
    let ok = unsafe {
        CreateProcessW(
            core::ptr::null(),
            line.as_mut_ptr(),
            core::ptr::null(),
            core::ptr::null(),
            0,
            // DETACHED_PROCESS: no console at all (CREATE_NO_WINDOW is ignored with it).
            DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP,
            core::ptr::null(),
            dir.as_ptr(),
            &si,
            &mut pi,
        )
    };
    if ok == 0 {
        return Err(std::io::Error::last_os_error());
    }
    // SAFETY: the two handles CreateProcessW just returned.
    unsafe {
        CloseHandle(pi.hThread);
        CloseHandle(pi.hProcess);
    }
    Ok(())
}
