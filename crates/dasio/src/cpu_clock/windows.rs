//! Reads a CPU's own clock counters: RDPRU, an instruction of AMD's Zen 2
//! and newer that gives a program without rights what others need a driver
//! for. APERF counts the clocks the core really ran, MPERF the clocks at its
//! base rate, which is the TSC's.

use std::arch::{asm, x86_64};
use std::time::Instant;

use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0, WAIT_TIMEOUT};
use windows_sys::Win32::System::Threading::{
    CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, CreateWaitableTimerExW, GetCurrentProcess,
    GetCurrentThread, SetProcessAffinityMask, SetThreadAffinityMask, SetThreadPriority,
    SetWaitableTimer, THREAD_PRIORITY_TIME_CRITICAL, TIMER_ALL_ACCESS, WaitForSingleObject,
};

use super::{Counters, Sample};

/// How long one sample is.
const SAMPLE_MS: i64 = 10;

fn has_rdpru() -> bool {
    x86_64::__cpuid(0x8000_0000).eax >= 0x8000_0008
        && x86_64::__cpuid(0x8000_0008).ebx >> 4 & 1 == 1
}

/// Only after [`has_rdpru`]: 0 is MPERF, 1 is APERF.
fn rdpru(counter: u32) -> u64 {
    let (low, high): (u32, u32);
    // SAFETY: RDPRU reads a counter into EDX:EAX and touches nothing else.
    unsafe {
        asm!(".byte 0x0f, 0x01, 0xfd", in("ecx") counter, out("eax") low, out("edx") high,
            options(nomem, nostack));
    }
    u64::from(high) << 32 | u64::from(low)
}

/// Two reads of MPERF further apart than this had something between them:
/// 100,000 clocks are 20 to 50 us.
const TORN: u64 = 100_000;

/// Both counters of one moment. A DAW's thread that takes the CPU between
/// the two reads would look like a drop, so such a pair is read again.
fn counters() -> Counters {
    let mut base = rdpru(0);
    loop {
        let (real, after) = (rdpru(1), rdpru(0));
        if after.wrapping_sub(base) < TORN {
            return Counters { real, base };
        }
        base = after;
    }
}

struct Timer(HANDLE);

impl Timer {
    fn new() -> Result<Self, String> {
        // SAFETY: an unnamed timer without attributes.
        let timer = unsafe {
            CreateWaitableTimerExW(
                std::ptr::null(),
                std::ptr::null(),
                CREATE_WAITABLE_TIMER_HIGH_RESOLUTION,
                TIMER_ALL_ACCESS,
            )
        };
        if timer.is_null() {
            return Err(format!("no timer: {}", std::io::Error::last_os_error()));
        }
        Ok(Self(timer))
    }

    fn wait(&self, ms: i64) -> Result<(), String> {
        let due = -ms * 10_000;
        // SAFETY: the handle lives in `self`, `due` outlives the call.
        let woke = unsafe {
            if SetWaitableTimer(self.0, &due, 0, None, std::ptr::null(), 0) == 0 {
                return Err(format!("the timer: {}", std::io::Error::last_os_error()));
            }
            WaitForSingleObject(self.0, 1_000)
        };
        match woke {
            WAIT_OBJECT_0 => Ok(()),
            WAIT_TIMEOUT => Err("the timer did not wake this thread within 1 s".into()),
            _ => Err(format!("the timer: {}", std::io::Error::last_os_error())),
        }
    }
}

impl Drop for Timer {
    fn drop(&mut self) {
        // SAFETY: the handle is this value's own.
        unsafe { CloseHandle(self.0) };
    }
}

/// The samples of one CPU, taken by a thread pinned to it.
fn sample(cpu: usize, seconds: u64) -> Result<Vec<Sample>, String> {
    // SAFETY: this thread's pseudo handle.
    unsafe {
        if SetThreadAffinityMask(GetCurrentThread(), 1 << cpu) == 0 {
            return Err(format!("CPU {cpu}: {}", std::io::Error::last_os_error()));
        }
        // The highest a program gets without the REALTIME class; a DAW's
        // audio threads (MMCSS) stay above it.
        SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_TIME_CRITICAL);
    }
    let timer = Timer::new()?;
    // SAFETY: reads the time stamp counter.
    let tsc = || unsafe { x86_64::_rdtsc() };
    let (start, tsc_start) = (Instant::now(), tsc());
    let (mut at, mut last) = (start, counters());
    let mut samples = Vec::new();
    while start.elapsed().as_secs() < seconds {
        timer.wait(SAMPLE_MS)?;
        let (now, read) = (Instant::now(), counters());
        if let Some(ratio) = read.since(last) {
            samples.push(Sample {
                ms: (now - at).as_secs_f64() * 1e3,
                // Times the base rate below.
                ghz: ratio,
            });
        }
        (at, last) = (now, read);
    }
    let base_ghz = (tsc() - tsc_start) as f64 / start.elapsed().as_nanos().max(1) as f64;
    for s in &mut samples {
        s.ghz *= base_ghz;
    }
    Ok(samples)
}

/// Samples all of `cpus` at once for `seconds`, in their order.
pub fn samples(cpus: &[usize], seconds: u64) -> Result<Vec<Vec<Sample>>, String> {
    if !has_rdpru() {
        return Err("this CPU does not show its clock (no RDPRU: AMD Zen 2 and newer)".into());
    }
    if cpus.iter().any(|&c| c >= 64) {
        return Err("CPU past the first group".into());
    }
    let all = cpus.iter().fold(0usize, |mask, &c| mask | 1 << c);
    // SAFETY: this process's pseudo handle. Its set first: a thread cannot
    // leave it (error 87).
    if unsafe { SetProcessAffinityMask(GetCurrentProcess(), all) } == 0 {
        return Err(format!("CPUs: {}", std::io::Error::last_os_error()));
    }
    let threads: Vec<_> = cpus
        .iter()
        .map(|&cpu| std::thread::spawn(move || sample(cpu, seconds)))
        .collect();
    threads
        .into_iter()
        .map(|t| t.join().map_err(|_| "a measuring thread panicked")?)
        .collect()
}
