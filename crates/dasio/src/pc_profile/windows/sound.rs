//! The keeper's Windows glue for an app's sound thread (dasio#296): finds
//! the thread the ASIO driver named in the app's process and gives it a
//! priority above the app's other threads
//! ([`keep::sound_held`](super::super::keep::sound_held)).

use std::sync::OnceLock;

use windows_sys::Wdk::System::Threading::{NtSetInformationThread, ThreadActualBasePriority};
use windows_sys::Win32::Foundation::{
    CloseHandle, GetLastError, HANDLE, INVALID_HANDLE_VALUE, LUID,
};
use windows_sys::Win32::Security::{
    AdjustTokenPrivileges, LUID_AND_ATTRIBUTES, LookupPrivilegeValueW, SE_INC_BASE_PRIORITY_NAME,
    SE_PRIVILEGE_ENABLED, TOKEN_ADJUST_PRIVILEGES, TOKEN_PRIVILEGES,
};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, TH32CS_SNAPTHREAD, THREADENTRY32, Thread32First, Thread32Next,
};
use windows_sys::Win32::System::Threading::{
    GetCurrentProcess, GetProcessIdOfThread, OpenProcessToken, OpenThread,
    THREAD_QUERY_LIMITED_INFORMATION, THREAD_SET_INFORMATION,
};

use super::super::keep::{SOUND_PRIORITY, SOUND_THREAD, sound_low};

/// A thread as the system's list gives it.
#[derive(Debug, Clone, Copy)]
pub struct Listed {
    pub pid: u32,
    pub tid: u32,
    /// Its base priority.
    pub base: i32,
}

/// Every thread of the processes `pids`, from one Toolhelp list.
pub fn threads(pids: &[u32]) -> Result<Vec<Listed>, String> {
    // SAFETY: a thread snapshot, closed below.
    let snap = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0) };
    if snap == INVALID_HANDLE_VALUE {
        return Err(format!(
            "the thread list is unreadable ({})",
            std::io::Error::last_os_error()
        ));
    }
    // SAFETY: a zeroed entry with its size set, as the API wants.
    let mut e: THREADENTRY32 = unsafe { std::mem::zeroed() };
    e.dwSize = std::mem::size_of::<THREADENTRY32>() as u32;
    let mut list = Vec::new();
    // SAFETY: a valid snapshot and entry.
    let mut ok = unsafe { Thread32First(snap, &mut e) } != 0;
    while ok {
        if pids.contains(&e.th32OwnerProcessID) {
            list.push(Listed {
                pid: e.th32OwnerProcessID,
                tid: e.th32ThreadID,
                base: e.tpBasePri,
            });
        }
        // SAFETY: as above.
        ok = unsafe { Thread32Next(snap, &mut e) } != 0;
    }
    // SAFETY: the snapshot opened above.
    unsafe { CloseHandle(snap) };
    Ok(list)
}

/// One thread, opened once: named and set through the same handle, so a
/// thread id reused meanwhile is never touched.
pub struct Sound(HANDLE);

impl Drop for Sound {
    fn drop(&mut self) {
        // SAFETY: the handle `open` returned, closed once.
        unsafe { CloseHandle(self.0) };
    }
}

impl Sound {
    /// `t`, when it is the driver's sound thread and not raised yet.
    pub fn open(t: &Listed) -> Option<Sound> {
        if !sound_low(t.base) {
            return None;
        }
        // SAFETY: plain arguments; the handle is closed by Drop.
        let h = unsafe {
            OpenThread(
                THREAD_SET_INFORMATION | THREAD_QUERY_LIMITED_INFORMATION,
                0,
                t.tid,
            )
        };
        if h.is_null() {
            return None;
        }
        let s = Sound(h);
        // SAFETY: a valid handle with THREAD_QUERY_LIMITED_INFORMATION.
        let (pid, name) = unsafe {
            (
                GetProcessIdOfThread(h),
                crate::cpu_snap::windows::thread_name(h),
            )
        };
        (pid == t.pid && name == SOUND_THREAD).then_some(s)
    }

    /// Gives it [`SOUND_PRIORITY`].
    pub fn raise(&self) -> Result<(), String> {
        privilege()?;
        let base = SOUND_PRIORITY;
        // SAFETY: a valid handle with THREAD_SET_INFORMATION and a KPRIORITY
        // (i32), which this class reads.
        let status = unsafe {
            NtSetInformationThread(
                self.0,
                ThreadActualBasePriority,
                (&raw const base).cast(),
                size_of::<i32>() as u32,
            )
        };
        if status < 0 {
            return Err(format!(
                "sound thread priority {SOUND_PRIORITY}: status 0x{status:08X}"
            ));
        }
        Ok(())
    }
}

/// Lets this process set a priority above 15 (the keeper is SYSTEM, which
/// holds the privilege), once for its life.
fn privilege() -> Result<(), String> {
    static DONE: OnceLock<Result<(), String>> = OnceLock::new();
    DONE.get_or_init(|| enable().map_err(|e| format!("the privilege to raise a sound thread: {e}")))
        .clone()
}

/// Enables SeIncreaseBasePriorityPrivilege in this process's token.
fn enable() -> std::io::Result<()> {
    let mut luid = LUID {
        LowPart: 0,
        HighPart: 0,
    };
    // SAFETY: this PC, a NUL-terminated constant name, a writable LUID.
    if unsafe { LookupPrivilegeValueW(std::ptr::null(), SE_INC_BASE_PRIORITY_NAME, &mut luid) } == 0
    {
        return Err(std::io::Error::last_os_error());
    }
    let mut token: HANDLE = std::ptr::null_mut();
    // SAFETY: this process's pseudo-handle and a writable handle, closed
    // below.
    if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_ADJUST_PRIVILEGES, &mut token) } == 0 {
        return Err(std::io::Error::last_os_error());
    }
    let want = TOKEN_PRIVILEGES {
        PrivilegeCount: 1,
        Privileges: [LUID_AND_ATTRIBUTES {
            Luid: luid,
            Attributes: SE_PRIVILEGE_ENABLED,
        }],
    };
    // SAFETY: the token opened above and one privilege; no old state asked.
    // It succeeds also when the token lacks the privilege: the last error
    // says so, read before the close can change it.
    let error = unsafe {
        let ok = AdjustTokenPrivileges(
            token,
            0,
            &want,
            0,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        );
        let error = GetLastError();
        CloseHandle(token);
        if ok != 0 && error == 0 { 0 } else { error }
    };
    if error == 0 {
        Ok(())
    } else {
        Err(std::io::Error::from_raw_os_error(error as i32))
    }
}
