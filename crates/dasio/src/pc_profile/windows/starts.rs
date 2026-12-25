//! The starts of processes as they happen (dasio#24), for the keeper: a DAW
//! counts its CPUs about a second after its start
//! ([`keep::start_wakes`](super::super::keep::start_wakes)), and a pass over
//! the process list every 2 s comes too late for some of them. Reading the
//! list more often takes a lock of every process each time.
//!
//! A real-time event session of Windows with one provider,
//! Microsoft-Windows-Kernel-Process, and its process keyword only: nothing
//! runs for it while no process starts or ends but a look at one buffer
//! every [`FLUSH_MS`]. Needs an administrator (the keeper runs as SYSTEM).

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread::JoinHandle;

use windows_sys::Win32::Foundation::{ERROR_ALREADY_EXISTS, ERROR_SUCCESS, GetLastError};
use windows_sys::Win32::System::Diagnostics::Etw::{
    CONTROLTRACE_HANDLE, CloseTrace, ControlTraceW, EVENT_CONTROL_CODE_ENABLE_PROVIDER,
    EVENT_RECORD, EVENT_TRACE_CONTROL_STOP, EVENT_TRACE_LOGFILEW, EVENT_TRACE_LOGFILEW_0,
    EVENT_TRACE_LOGFILEW_1, EVENT_TRACE_NO_PER_PROCESSOR_BUFFERING, EVENT_TRACE_PROPERTIES,
    EVENT_TRACE_REAL_TIME_MODE, EnableTraceEx2, OpenTraceW, PROCESS_TRACE_MODE_EVENT_RECORD,
    PROCESS_TRACE_MODE_REAL_TIME, ProcessTrace, StartTraceW, TRACE_LEVEL_INFORMATION,
    WNODE_FLAG_TRACED_GUID,
};
use windows_sys::core::GUID;

use super::wide;

/// The provider Microsoft-Windows-Kernel-Process.
const KERNEL_PROCESS: GUID = GUID::from_u128(0x22fb2cd6_0e7b_422b_a0c7_2fad1fd0e716);
/// Its keyword WINEVENT_KEYWORD_PROCESS: starts and ends of processes.
const KEYWORD_PROCESS: u64 = 0x10;
/// Its event ProcessStart, whose data begins with the new process's id.
const PROCESS_START: u16 = 1;
/// `EVENT_TRACE_USE_MS_FLUSH_TIMER` (evntrace.h, not in windows-sys):
/// `FlushTimer` counts milliseconds.
const MS_FLUSH_TIMER: u32 = 0x10;
/// How often Windows hands over what the session has, in ms.
const FLUSH_MS: u32 = 100;

/// The session's properties with room for its name behind them, as
/// `StartTraceW` wants.
#[repr(C)]
struct Properties {
    head: EVENT_TRACE_PROPERTIES,
    name: [u16; 64],
}

impl Properties {
    fn new() -> Properties {
        let mut p = Properties {
            head: EVENT_TRACE_PROPERTIES::default(),
            name: [0; 64],
        };
        p.head.Wnode.BufferSize = size_of::<Properties>() as u32;
        p.head.Wnode.Flags = WNODE_FLAG_TRACED_GUID;
        // Kilobytes, one set of buffers for the PC: these events are rare.
        p.head.BufferSize = 16;
        p.head.MinimumBuffers = 2;
        p.head.MaximumBuffers = 8;
        p.head.LogFileMode =
            EVENT_TRACE_REAL_TIME_MODE | EVENT_TRACE_NO_PER_PROCESSOR_BUFFERING | MS_FLUSH_TIMER;
        p.head.FlushTimer = FLUSH_MS;
        p.head.LoggerNameOffset = std::mem::offset_of!(Properties, name) as u32;
        p
    }
}

/// Ends the session `name`; an error means there was none.
fn stop(name: &[u16]) {
    let mut p = Properties::new();
    // SAFETY: a zero handle with a name that ends in 0, and properties with
    // room for the name.
    unsafe {
        ControlTraceW(
            CONTROLTRACE_HANDLE { Value: 0 },
            name.as_ptr(),
            &mut p.head,
            EVENT_TRACE_CONTROL_STOP,
        )
    };
}

/// A running watch of process starts; its session ends with it.
pub struct Starts {
    ids: Receiver<u32>,
    name: Vec<u16>,
    /// `None` once joined.
    reader: Option<JoinHandle<()>>,
    /// The Windows error the reader ended with, 0 for a plain end.
    end: Arc<AtomicU32>,
}

impl Starts {
    /// Watches under the session name `name` (up to 63 characters). One of
    /// the same name left by a killed keeper is ended first.
    pub fn watch(name: &str) -> Result<Starts, String> {
        let name = wide(name);
        let mut session = CONTROLTRACE_HANDLE { Value: 0 };
        let mut begin = || {
            let mut p = Properties::new();
            // SAFETY: a writable handle, a name that ends in 0 and
            // properties with room for it.
            unsafe { StartTraceW(&mut session, name.as_ptr(), &mut p.head) }
        };
        let mut e = begin();
        if e == ERROR_ALREADY_EXISTS {
            stop(&name);
            e = begin();
        }
        if e != ERROR_SUCCESS {
            return Err(format!("the event session does not start: {}", text(e)));
        }
        Self::listen(session, name.clone()).inspect_err(|_| stop(&name))
    }

    /// The watch on the session just started as `name`.
    fn listen(session: CONTROLTRACE_HANDLE, name: Vec<u16>) -> Result<Starts, String> {
        // SAFETY: the session just started and a static provider id.
        let e = unsafe {
            EnableTraceEx2(
                session,
                &KERNEL_PROCESS,
                EVENT_CONTROL_CODE_ENABLE_PROVIDER,
                TRACE_LEVEL_INFORMATION as u8,
                KEYWORD_PROCESS,
                0,
                0,
                std::ptr::null(),
            )
        };
        if e != ERROR_SUCCESS {
            return Err(format!("Windows does not tell of processes: {}", text(e)));
        }
        let (tx, ids) = channel();
        let (opened, is_open) = channel();
        let end = Arc::new(AtomicU32::new(0));
        let (logger, ended) = (name.clone(), end.clone());
        let reader = std::thread::Builder::new()
            .name("process-starts".into())
            .spawn(move || ended.store(read(logger, tx, opened), Ordering::Release))
            .map_err(|e| format!("no thread for the event session: {e}"))?;
        let starts = Starts {
            ids,
            name,
            reader: Some(reader),
            end,
        };
        match is_open.recv() {
            Ok(ERROR_SUCCESS) => Ok(starts),
            Ok(e) => Err(format!("the event session does not open: {}", text(e))),
            Err(_) => Err("the event session's thread ended at its start".into()),
        }
    }

    /// The ids of processes as they start.
    pub fn ids(&self) -> &Receiver<u32> {
        &self.ids
    }

    /// Why no start comes any more; `None` while it runs.
    pub fn ended(&self) -> Option<String> {
        let reader = self.reader.as_ref()?;
        reader
            .is_finished()
            .then(|| match self.end.load(Ordering::Acquire) {
                ERROR_SUCCESS => "something else ended the event session".into(),
                e => text(e),
            })
    }
}

impl Drop for Starts {
    fn drop(&mut self) {
        let Some(reader) = self.reader.take() else {
            return;
        };
        // A session that ended is not this one's any more: another keeper
        // may run under its name by now.
        if !reader.is_finished() {
            stop(&self.name);
        }
        let _ = reader.join();
    }
}

/// Reads the events of the session `name` until it ends, each start's
/// process id into `tx`; `opened` gets the Windows error of its start (0:
/// it reads). Returns the one it ended with. Everything Windows points to while it runs
/// lives in this call.
fn read(mut name: Vec<u16>, tx: Sender<u32>, opened: Sender<u32>) -> u32 {
    let mut log = EVENT_TRACE_LOGFILEW {
        LoggerName: name.as_mut_ptr(),
        Anonymous1: EVENT_TRACE_LOGFILEW_0 {
            ProcessTraceMode: PROCESS_TRACE_MODE_REAL_TIME | PROCESS_TRACE_MODE_EVENT_RECORD,
        },
        Anonymous2: EVENT_TRACE_LOGFILEW_1 {
            EventRecordCallback: Some(on_event),
        },
        Context: (&raw const tx).cast_mut().cast(),
        ..Default::default()
    };
    // SAFETY: the name and the context outlive the trace, closed below.
    let trace = unsafe { OpenTraceW(&mut log) };
    if trace.Value == u64::MAX {
        // SAFETY: no arguments; the open's error.
        let e = unsafe { GetLastError() };
        let _ = opened.send(e);
        return e;
    }
    let _ = opened.send(ERROR_SUCCESS);
    // SAFETY: the trace opened above; blocks until its session ends.
    let e = unsafe { ProcessTrace(&trace, 1, std::ptr::null(), std::ptr::null()) };
    // SAFETY: closed once; no event comes after ProcessTrace.
    unsafe { CloseTrace(trace) };
    e
}

/// One event of the session, on its reader thread.
unsafe extern "system" fn on_event(event: *mut EVENT_RECORD) {
    // SAFETY: Windows gives a valid record for the length of the call, its
    // data `UserDataLength` bytes long, and the context `read` set: the
    // sender the reader thread keeps alive.
    let (id, data, tx) = unsafe {
        let e = &*event;
        let data = if e.UserData.is_null() {
            &[][..]
        } else {
            std::slice::from_raw_parts(e.UserData.cast::<u8>(), e.UserDataLength as usize)
        };
        (
            e.EventHeader.EventDescriptor.Id,
            data,
            &*e.UserContext.cast_const().cast::<Sender<u32>>(),
        )
    };
    if id != PROCESS_START {
        return;
    }
    if let Some(pid) = data.first_chunk::<4>() {
        // The keeper ends: nobody listens.
        let _ = tx.send(u32::from_le_bytes(*pid));
    }
}

/// A Windows error in words.
fn text(e: u32) -> String {
    std::io::Error::from_raw_os_error(e as i32).to_string()
}
