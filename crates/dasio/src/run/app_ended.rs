//! An app that ended without letting go of the driver (dasio#351): killed,
//! or gone in a crash. Its `host_attached` stays set, so the pump went on
//! waiting for every block's answer and counted each one late: 3.9 million
//! in 48 minutes on the songs PC (28.12.2026).

use std::sync::atomic::Ordering;

use shm::Shared;
use windows_sys::Win32::Foundation::{
    CloseHandle, ERROR_INVALID_PARAMETER, GetLastError, HANDLE, WAIT_OBJECT_0,
};
use windows_sys::Win32::System::Threading::{
    OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject,
};

/// The looks without an answer after the app's process ended (1 s) before
/// the buffers are nobody's.
pub const LOOKS: u32 = 10;

/// What is known of the process that has the buffers.
#[derive(Debug, Default)]
enum App {
    /// Nobody, a process that cannot be opened, or one that ended while
    /// another app goes on answering: the buffers are left as they are.
    #[default]
    Unknown,
    /// The process, its handle open: Windows gives its id to no other one
    /// meanwhile.
    Open(HANDLE),
    /// It ended when `ack` stood there, `looks` looks ago. Another app that
    /// started on the instance before may still answer: only an `ack` that
    /// stands for [`LOOKS`] means that nobody does.
    Ended { ack: u64, looks: u32 },
}

/// Watches the process that has the driver's buffers, a look each tick of
/// the run loop.
#[derive(Debug, Default)]
pub struct AppWatch {
    pid: u32,
    app: App,
}

impl AppWatch {
    /// The id of the app that has ended with the buffers still attached;
    /// they are nobody's then.
    pub fn look(&mut self, shared: &Shared) -> Option<u32> {
        let pid = shared.host_pid();
        if pid != self.pid {
            self.close();
            self.pid = pid;
            self.app = open(pid, shared.header().ack.load(Ordering::Acquire));
        }
        let now = shared.header().ack.load(Ordering::Acquire);
        match &mut self.app {
            App::Unknown => return None,
            App::Open(h) => {
                // SAFETY: the handle is open until `close`; no wait.
                if unsafe { WaitForSingleObject(*h, 0) } == WAIT_OBJECT_0 {
                    self.close();
                    self.app = App::Ended { ack: now, looks: 0 };
                }
                return None;
            }
            App::Ended { ack, .. } if *ack != now => {
                self.app = App::Unknown;
                return None;
            }
            App::Ended { looks, .. } => {
                *looks += 1;
                if *looks < LOOKS {
                    return None;
                }
            }
        }
        self.app = App::Unknown;
        shared.app_ended(pid).then_some(pid)
    }

    fn close(&mut self) {
        if let App::Open(h) = std::mem::take(&mut self.app) {
            // SAFETY: our handle, closed once.
            unsafe { CloseHandle(h) };
        }
    }
}

impl Drop for AppWatch {
    fn drop(&mut self) {
        self.close();
    }
}

fn open(pid: u32, ack: u64) -> App {
    if pid == 0 {
        return App::Unknown;
    }
    // SAFETY: a handle to wait on, closed by `AppWatch::close`.
    let h = unsafe { OpenProcess(PROCESS_SYNCHRONIZE, 0, pid) };
    if !h.is_null() {
        return App::Open(h);
    }
    // SAFETY: no arguments.
    match unsafe { GetLastError() } {
        // No process has the id any more.
        ERROR_INVALID_PARAMETER => App::Ended { ack, looks: 0 },
        _ => App::Unknown,
    }
}
