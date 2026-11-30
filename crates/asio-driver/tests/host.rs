//! The driver through its COM entry, as a DAW drives it, with a stand-in
//! device on the instance's shared memory (plan Task 6).
#![cfg(windows)]

use core::ffi::c_void;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicPtr, AtomicU32, Ordering};
use std::time::{Duration, Instant};

use dasio_driver::abi::*;
use dasio_driver::ident::clsid;
use shm::{HostUse, Shape, Shared};
use windows_sys::Win32::Foundation::{CloseHandle, FILETIME};
use windows_sys::Win32::System::Threading::{
    GetCurrentThreadId, GetThreadTimes, OpenThread, THREAD_QUERY_LIMITED_INFORMATION,
};

mod common;
use common::{driver, play, vt};

#[test]
fn abi_layout_matches_the_sdk_x64() {
    use std::mem::{offset_of, size_of};
    assert_eq!(size_of::<ASIOChannelInfo>(), 52);
    assert_eq!(size_of::<ASIOClockSource>(), 48);
    assert_eq!(size_of::<ASIOBufferInfo>(), 24);
    assert_eq!(offset_of!(ASIOBufferInfo, buffers), 8);
    assert_eq!(size_of::<AsioTimeInfo>(), 48);
    assert_eq!(offset_of!(AsioTimeInfo, sampleRate), 24);
    assert_eq!(size_of::<ASIOTimeCode>(), 84);
    assert_eq!(size_of::<ASIOTime>(), 148);
    assert_eq!(size_of::<IAsioVtbl>(), 24 * 8);
}

// The host's callbacks (plain C functions): copy each input to its output
// in the half handed over, count the switches.
static SWITCHES: AtomicU32 = AtomicU32::new(0);
static LAST_HALF: AtomicI32 = AtomicI32::new(-1);
static BUFFERS: Mutex<Vec<[usize; 2]>> = Mutex::new(Vec::new());
static BLOCK: AtomicU32 = AtomicU32::new(0);

unsafe extern "C" fn switch(half: i32, _direct: ASIOBool) {
    let b = BUFFERS.lock().unwrap();
    let n = BLOCK.load(Ordering::Relaxed) as usize;
    // Inputs first, then outputs, one each (the test's 1/1 shape).
    if b.len() == 2 {
        let (i, o) = (
            b[0][half as usize] as *const i32,
            b[1][half as usize] as *mut i32,
        );
        // SAFETY: two buffers of `n` samples.
        unsafe { core::ptr::copy_nonoverlapping(i, o, n) };
    }
    LAST_HALF.store(half, Ordering::Release);
    SWITCHES.fetch_add(1, Ordering::AcqRel);
}

unsafe extern "C" fn message(_sel: i32, _val: i32, _m: *mut c_void, _o: *mut f64) -> i32 {
    0
}

fn callbacks() -> ASIOCallbacks {
    ASIOCallbacks {
        bufferSwitch: Some(switch),
        sampleRateDidChange: None,
        asioMessage: Some(message),
        bufferSwitchTimeInfo: None,
    }
}

fn create(d: *mut c_void, block: i32) -> ASIOError {
    let mut infos = [
        ASIOBufferInfo {
            isInput: 1,
            channelNum: 0,
            buffers: [core::ptr::null_mut(); 2],
        },
        ASIOBufferInfo {
            isInput: 0,
            channelNum: 0,
            buffers: [core::ptr::null_mut(); 2],
        },
    ];
    let cb = callbacks();
    // SAFETY: two buffer infos and the callbacks, as a host passes them.
    let e = unsafe { (vt(d).createBuffers)(d, infos.as_mut_ptr(), 2, block, &cb) };
    if e == ASE_OK {
        *BUFFERS.lock().unwrap() = infos
            .iter()
            .map(|i| [i.buffers[0] as usize, i.buffers[1] as usize])
            .collect();
        BLOCK.store(block as u32, Ordering::Relaxed);
    }
    e
}

#[test]
fn a_block_reaches_the_host_and_back_and_the_buffer_size_is_the_instance_s() {
    let shape = Shape::new(1, 1, 64).unwrap();
    let device = Shared::create(5, shape, 96_000, (64 + 24, 40)).unwrap();
    let d = driver(5);
    // SAFETY: the driver's methods as a host calls them.
    unsafe {
        assert_eq!((vt(d).init)(d, core::ptr::null_mut()), ASIO_TRUE);
        let (mut i, mut o) = (0, 0);
        assert_eq!((vt(d).getChannels)(d, &mut i, &mut o), ASE_OK);
        assert_eq!((i, o), (1, 1));
        let (mut a, mut b, mut c, mut g) = (0, 0, 0, 0);
        assert_eq!(
            (vt(d).getBufferSize)(d, &mut a, &mut b, &mut c, &mut g),
            ASE_OK
        );
        assert_eq!((a, b, c, g), (64, 64, 64, 0));
        assert_eq!((vt(d).getLatencies)(d, &mut i, &mut o), ASE_OK);
        assert_eq!((i, o), (88, 40));
        assert_eq!((vt(d).canSampleRate)(d, 22_050.0), ASE_NO_CLOCK);
        assert_eq!((vt(d).canSampleRate)(d, 96_000.0), ASE_OK);
    }
    // dasio#28 E4: the device sees each read of the latencies.
    assert_eq!(device.header().latency_reads.load(Ordering::Acquire), 1);
    assert_eq!(create(d, 32), ASE_INVALID_MODE, "only the instance's block");
    assert_eq!(create(d, 64), ASE_OK);
    // Attached only while the host's callbacks run: from start to stop. The
    // device expects an answer to every block while attached, and counts
    // the blocks without one as late.
    assert_eq!(
        device.header().host_attached.load(Ordering::Acquire),
        0,
        "buffers alone do not answer blocks"
    );
    // SAFETY: as a host.
    assert_eq!(unsafe { (vt(d).start)(d) }, ASE_OK);
    assert_eq!(device.header().host_attached.load(Ordering::Acquire), 1);
    assert_eq!(
        device.host_pid(),
        std::process::id(),
        "the device knows the DAW's process while it has the buffers"
    );
    // The device publishes block 3 in half 1: a ramp on its input.
    let input = device.buffer(1, true, 0).unwrap();
    for k in 0..64 {
        // SAFETY: 64 samples.
        unsafe { input.add(k).write((k as i32 + 1) << 8) };
    }
    device.header().seq.store(3, Ordering::Release);
    device.signal_block();
    assert!(device.wait_ready(1000), "the driver returned the outputs");
    assert_eq!(device.header().ack.load(Ordering::Acquire), 3);
    assert_eq!(LAST_HALF.load(Ordering::Acquire), 1);
    // A host with plain bufferSwitch and no outputReady: the driver
    // returned the block itself, and the device sees neither use.
    assert!(!device.header().uses(HostUse::OutputReady));
    assert!(!device.header().uses(HostUse::TimeInfo));
    let output = device.buffer(1, false, 0).unwrap();
    for k in 0..64 {
        // SAFETY: 64 samples.
        assert_eq!(unsafe { output.add(k).read() }, (k as i32 + 1) << 8);
    }
    // SAFETY: as a host ends.
    unsafe {
        assert_eq!((vt(d).stop)(d), ASE_OK);
        assert_eq!(
            device.header().host_attached.load(Ordering::Acquire),
            0,
            "a stopped host answers no block"
        );
        assert_eq!(device.host_pid(), 0, "nor is it the DAW any more");
        assert_eq!((vt(d).disposeBuffers)(d), ASE_OK);
        assert_eq!(device.header().host_attached.load(Ordering::Acquire), 0);
        (vt(d).Release)(d);
    }
}

// dasio#28 A91: a host started before its device free-runs on the
// driver's clock; once the device appears the driver asks it for one reset,
// and the host's next driver attaches. E4: the device then sees how the
// host drives it.
#[test]
fn a_host_started_before_the_device_free_runs_then_attaches() {
    // Instance 6 has no shape record here (the next test writes one).
    let _six = SIX.lock().unwrap_or_else(|p| p.into_inner());
    let d = driver(6);
    // SAFETY: as a host.
    unsafe {
        assert_eq!((vt(d).init)(d, core::ptr::null_mut()), ASIO_TRUE);
        let (mut i, mut o) = (0, 0);
        assert_eq!((vt(d).getChannels)(d, &mut i, &mut o), ASE_OK);
        assert_eq!((i, o), (8, 8));
    }
    let mut infos: Vec<ASIOBufferInfo> = (0..2)
        .map(|k| ASIOBufferInfo {
            isInput: k,
            channelNum: 0,
            buffers: [core::ptr::null_mut(); 2],
        })
        .collect();
    let cb = ASIOCallbacks {
        bufferSwitch: Some(count_only),
        sampleRateDidChange: None,
        asioMessage: Some(count_early_resets),
        bufferSwitchTimeInfo: None,
    };
    // SAFETY: as a host.
    unsafe {
        assert_eq!(
            (vt(d).createBuffers)(d, infos.as_mut_ptr(), 2, 32, &cb),
            ASE_OK
        );
        assert!(!infos[0].buffers[0].is_null());
        assert_eq!((vt(d).start)(d), ASE_OK);
    }
    let t = Instant::now();
    while FREE.load(Ordering::Acquire) < 50 && t.elapsed() < Duration::from_secs(2) {
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(
        FREE.load(Ordering::Acquire) >= 50,
        "the DAW is called on its own clock"
    );
    assert_eq!(EARLY_RESETS.load(Ordering::Acquire), 0);

    // The device starts now.
    let device = Shared::create(6, Shape::new(1, 1, 64).unwrap(), 96_000, (88, 40)).unwrap();
    let t = Instant::now();
    while EARLY_RESETS.load(Ordering::Acquire) == 0 && t.elapsed() < Duration::from_secs(3) {
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(
        EARLY_RESETS.load(Ordering::Acquire),
        1,
        "one reset request once the device appears"
    );
    // As a DAW answers a reset: this driver goes, a new one opens the device.
    // SAFETY: as a host.
    unsafe {
        (vt(d).stop)(d);
        (vt(d).disposeBuffers)(d);
        (vt(d).Release)(d);
    }
    let d = driver(6);
    TIME_HOST.store(d, Ordering::Release);
    let mut infos = [
        ASIOBufferInfo {
            isInput: 1,
            channelNum: 0,
            buffers: [core::ptr::null_mut(); 2],
        },
        ASIOBufferInfo {
            isInput: 0,
            channelNum: 0,
            buffers: [core::ptr::null_mut(); 2],
        },
    ];
    let cb = ASIOCallbacks {
        bufferSwitch: None,
        sampleRateDidChange: None,
        asioMessage: Some(takes_time_info),
        bufferSwitchTimeInfo: Some(switch_then_ready),
    };
    // SAFETY: as a host.
    unsafe {
        assert_eq!((vt(d).init)(d, core::ptr::null_mut()), ASIO_TRUE);
        let (mut i, mut o) = (0, 0);
        assert_eq!((vt(d).getLatencies)(d, &mut i, &mut o), ASE_OK);
        assert_eq!((i, o), (88, 40));
        assert_eq!(
            (vt(d).createBuffers)(d, infos.as_mut_ptr(), 2, 64, &cb),
            ASE_OK
        );
        assert_eq!((vt(d).start)(d), ASE_OK);
    }
    assert_eq!(device.header().host_attached.load(Ordering::Acquire), 1);
    device.header().seq.store(1, Ordering::Release);
    device.signal_block();
    assert!(
        device.wait_ready(1000),
        "the attached host returned block 1"
    );
    assert_eq!(device.header().ack.load(Ordering::Acquire), 1);
    assert!(TIME_SWITCHES.load(Ordering::Acquire) >= 1);
    // E4: what the device's counts line shows of this host.
    let h = device.header();
    assert!(h.uses(HostUse::OutputReady), "the host called outputReady");
    assert!(
        h.uses(HostUse::TimeInfo),
        "the host takes bufferSwitchTimeInfo"
    );
    assert_eq!(h.latency_reads.load(Ordering::Acquire), 1);
    // SAFETY: as a host ends.
    unsafe {
        (vt(d).stop)(d);
        (vt(d).disposeBuffers)(d);
        (vt(d).Release)(d);
    }
}

// Instance 6 has two tests: this lock keeps them apart (the shape record
// of the second is in the instance's data folder, which the first must
// find empty).
static SIX: Mutex<()> = Mutex::new(());

/// Instance 6's shape record in its data folder, removed when dropped.
struct Record6;

impl Record6 {
    fn write(shape: Shape) -> Record6 {
        let rec = shm::record::ShapeRecord::new(shape, 96_000).unwrap();
        shm::record::write(&shm::record::default_dir(6), &rec).unwrap();
        Record6
    }
}

impl Drop for Record6 {
    fn drop(&mut self) {
        let _ = shm::record::remove(&shm::record::default_dir(6));
    }
}

static REC_FREE: AtomicU32 = AtomicU32::new(0);
static REC_RESETS: AtomicU32 = AtomicU32::new(0);

unsafe extern "C" fn rec_switch(_half: i32, _direct: ASIOBool) {
    REC_FREE.fetch_add(1, Ordering::AcqRel);
}

unsafe extern "C" fn rec_message(sel: i32, _v: i32, _m: *mut c_void, _o: *mut f64) -> i32 {
    if sel == K_ASIO_RESET_REQUEST {
        REC_RESETS.fetch_add(1, Ordering::AcqRel);
    }
    0
}

/// What a host reads of the driver before it opens any buffer: the channel
/// counts, the buffer size and every channel's info.
fn read_shape(d: *mut c_void) -> ((i32, i32), i32) {
    let (mut i, mut o) = (0, 0);
    let (mut min, mut max, mut pref, mut gran) = (0, 0, 0, 0);
    // SAFETY: as a host.
    unsafe {
        assert_eq!((vt(d).getChannels)(d, &mut i, &mut o), ASE_OK);
        assert_eq!(
            (vt(d).getBufferSize)(d, &mut min, &mut max, &mut pref, &mut gran),
            ASE_OK
        );
    }
    assert_eq!((min, max), (pref, pref), "one buffer size only");
    for (input, count) in [(true, i), (false, o)] {
        for ch in 0..count {
            let mut info = ASIOChannelInfo {
                channel: ch,
                isInput: ASIOBool::from(input),
                isActive: -1,
                channelGroup: -1,
                type_: -1,
                name: [0; 32],
            };
            // SAFETY: as a host: `channel` and `isInput` set.
            let e = unsafe { (vt(d).getChannelInfo)(d, &mut info) };
            assert_eq!(e, ASE_OK, "getChannelInfo({input}, {ch}) of {i} in {o} out");
        }
        let mut past = ASIOChannelInfo {
            channel: count,
            isInput: ASIOBool::from(input),
            isActive: -1,
            channelGroup: -1,
            type_: -1,
            name: [0; 32],
        };
        // SAFETY: as a host.
        assert_eq!(
            unsafe { (vt(d).getChannelInfo)(d, &mut past) },
            ASE_INVALID_PARAMETER,
            "one past the count"
        );
    }
    ((i, o), pref)
}

/// dasio#269: Live on mbc opened the driver in the device's boot wait,
/// saw 8 x 8 and lost every channel above 8 for good. With the service's
/// record of 54 in / 32 out at block 256 and no device, a host must see
/// that shape from its first call, open buffers on channels above 8, and
/// see the same shape before the device starts, while it free-runs, and
/// after the reset that brings it to the device.
#[test]
fn a_host_that_opens_before_the_device_sees_the_recorded_shape_throughout() {
    let _six = SIX.lock().unwrap_or_else(|p| p.into_inner());
    let shape = Shape::new(54, 32, 256).unwrap();
    let _record = Record6::write(shape);

    let d = driver(6);
    // SAFETY: as a host.
    unsafe { assert_eq!((vt(d).init)(d, core::ptr::null_mut()), ASIO_TRUE) };
    assert_eq!(read_shape(d), ((54, 32), 256), "before the device is there");
    let (mut li, mut lo) = (0, 0);
    // SAFETY: as a host.
    unsafe { assert_eq!((vt(d).getLatencies)(d, &mut li, &mut lo), ASE_OK) };
    assert_eq!(
        (li, lo),
        (256, 256),
        "the free-run's latencies are its block"
    );

    // Channels above 8, as Live had them enabled: inputs 39 and 53,
    // outputs 30 and 31.
    let mut infos: Vec<ASIOBufferInfo> = [(1, 39), (1, 53), (0, 30), (0, 31)]
        .into_iter()
        .map(|(input, ch)| ASIOBufferInfo {
            isInput: input,
            channelNum: ch,
            buffers: [core::ptr::null_mut(); 2],
        })
        .collect();
    let cb = ASIOCallbacks {
        bufferSwitch: Some(rec_switch),
        sampleRateDidChange: None,
        asioMessage: Some(rec_message),
        bufferSwitchTimeInfo: None,
    };
    // SAFETY: as a host.
    unsafe {
        assert_eq!(
            (vt(d).createBuffers)(d, infos.as_mut_ptr(), 4, 256, &cb),
            ASE_OK,
            "buffers on channels above 8 at the recorded block"
        );
        for info in &infos {
            let [a, b] = info.buffers;
            assert!(!a.is_null() && !b.is_null());
        }
        assert_eq!((vt(d).start)(d), ASE_OK);
    }
    let t = Instant::now();
    while REC_FREE.load(Ordering::Acquire) < 20 && t.elapsed() < Duration::from_secs(2) {
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(
        REC_FREE.load(Ordering::Acquire) >= 20,
        "the DAW is called on the free-run's clock"
    );
    assert_eq!(read_shape(d), ((54, 32), 256), "while it free-runs");
    assert_eq!(REC_RESETS.load(Ordering::Acquire), 0);

    // The device starts, with the shape it was configured for.
    let device = Shared::create(6, shape, 96_000, (280, 40)).unwrap();
    let t = Instant::now();
    while REC_RESETS.load(Ordering::Acquire) == 0 && t.elapsed() < Duration::from_secs(3) {
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(
        REC_RESETS.load(Ordering::Acquire),
        1,
        "one reset request once the device appears"
    );
    assert_eq!(
        read_shape(d),
        ((54, 32), 256),
        "the same shape while the reset is asked"
    );
    // As a DAW answers a reset: this driver goes, a new one opens the device.
    // SAFETY: as a host.
    unsafe {
        (vt(d).stop)(d);
        (vt(d).disposeBuffers)(d);
        (vt(d).Release)(d);
    }
    let d = driver(6);
    // SAFETY: as a host.
    unsafe { assert_eq!((vt(d).init)(d, core::ptr::null_mut()), ASIO_TRUE) };
    assert_eq!(read_shape(d), ((54, 32), 256), "after the reset");
    // SAFETY: as a host.
    unsafe { assert_eq!((vt(d).getLatencies)(d, &mut li, &mut lo), ASE_OK) };
    assert_eq!(
        (li, lo),
        (280, 40),
        "the device's own latencies once attached"
    );
    let mut infos: Vec<ASIOBufferInfo> = [(1, 39), (1, 53), (0, 30), (0, 31)]
        .into_iter()
        .map(|(input, ch)| ASIOBufferInfo {
            isInput: input,
            channelNum: ch,
            buffers: [core::ptr::null_mut(); 2],
        })
        .collect();
    let cb = ASIOCallbacks {
        bufferSwitch: Some(ignore),
        sampleRateDidChange: None,
        asioMessage: None,
        bufferSwitchTimeInfo: None,
    };
    // SAFETY: as a host.
    unsafe {
        assert_eq!(
            (vt(d).createBuffers)(d, infos.as_mut_ptr(), 4, 256, &cb),
            ASE_OK
        );
        assert_eq!((vt(d).start)(d), ASE_OK);
    }
    assert_eq!(device.header().host_attached.load(Ordering::Acquire), 1);
    device.header().seq.store(1, Ordering::Release);
    device.signal_block();
    assert!(
        device.wait_ready(1000),
        "the attached host returned block 1"
    );
    assert_eq!(device.header().ack.load(Ordering::Acquire), 1);
    // SAFETY: as a host ends.
    unsafe {
        (vt(d).stop)(d);
        (vt(d).disposeBuffers)(d);
        (vt(d).Release)(d);
    }
}

/// One buffer on each side, as a host opens a driver with one channel each
/// way (the first channel).
fn open_one_each(d: *mut c_void, block: i32) -> ASIOError {
    let mut infos = [
        ASIOBufferInfo {
            isInput: 1,
            channelNum: 0,
            buffers: [core::ptr::null_mut(); 2],
        },
        ASIOBufferInfo {
            isInput: 0,
            channelNum: 0,
            buffers: [core::ptr::null_mut(); 2],
        },
    ];
    let cb = ASIOCallbacks {
        bufferSwitch: Some(ignore),
        sampleRateDidChange: None,
        asioMessage: None,
        bufferSwitchTimeInfo: None,
    };
    // SAFETY: as a host.
    unsafe { (vt(d).createBuffers)(d, infos.as_mut_ptr(), 2, block, &cb) }
}

/// dasio#269: no valid record means the old fallback, and the driver says
/// so; a missing record says that.
#[test]
fn a_damaged_or_missing_record_leaves_the_fallback_and_the_driver_says_so() {
    let _six = SIX.lock().unwrap_or_else(|p| p.into_inner());
    let dir = shm::record::default_dir(6);
    let _clean = Record6;
    let _ = shm::record::remove(&dir);

    let d = driver(6);
    // SAFETY: as a host.
    unsafe { assert_eq!((vt(d).init)(d, core::ptr::null_mut()), ASIO_TRUE) };
    assert_eq!(read_shape(d), ((8, 8), 32), "no record");
    let text = error_text(d);
    assert!(
        text.starts_with("free-run 8x8 block 32 (no record);"),
        "{text}"
    );
    // SAFETY: as a host ends.
    unsafe { (vt(d).Release)(d) };

    // A record cut short, one with a changed byte, and one of another size.
    let good = shm::record::ShapeRecord::new(Shape::new(54, 32, 256).unwrap(), 96_000)
        .unwrap()
        .encode();
    let mut flipped = good;
    flipped[9] ^= 0x01;
    std::fs::create_dir_all(&dir).unwrap();
    for bad in [good[..20].to_vec(), flipped.to_vec(), vec![0u8; 4096]] {
        std::fs::write(dir.join(shm::record::FILE), &bad).unwrap();
        let d = driver(6);
        // SAFETY: as a host.
        unsafe { assert_eq!((vt(d).init)(d, core::ptr::null_mut()), ASIO_TRUE) };
        assert_eq!(read_shape(d), ((8, 8), 32), "a damaged record");
        let text = error_text(d);
        assert!(
            text.starts_with("free-run 8x8 block 32 (record refused);"),
            "{text}"
        );
        // SAFETY: as a host ends.
        unsafe { (vt(d).Release)(d) };
    }
}

/// dasio#269: the shape a DAW has open never changes under it. A record
/// that changes meanwhile (the service restarted with another config)
/// reaches the driver only at an init with no buffers out.
#[test]
fn a_record_that_changes_while_a_host_holds_buffers_changes_nothing_under_it() {
    let _six = SIX.lock().unwrap_or_else(|p| p.into_inner());
    let _record = Record6::write(Shape::new(54, 32, 256).unwrap());

    let d = driver(6);
    // SAFETY: as a host.
    unsafe { assert_eq!((vt(d).init)(d, core::ptr::null_mut()), ASIO_TRUE) };
    assert_eq!(read_shape(d), ((54, 32), 256));
    assert_eq!(open_one_each(d, 256), ASE_OK);

    // The service now has another shape.
    let other = shm::record::ShapeRecord::new(Shape::new(2, 2, 64).unwrap(), 96_000).unwrap();
    shm::record::write(&shm::record::default_dir(6), &other).unwrap();
    // A host that inits again with its buffers out keeps its shape.
    // SAFETY: as a host.
    unsafe { assert_eq!((vt(d).init)(d, core::ptr::null_mut()), ASIO_TRUE) };
    assert_eq!(read_shape(d), ((54, 32), 256), "buffers are out");
    assert_eq!(open_one_each(d, 64), ASE_INVALID_MODE, "the open block");

    // Without buffers the new shape is read (as at a DAW's next open).
    // SAFETY: as a host.
    unsafe {
        assert_eq!((vt(d).disposeBuffers)(d), ASE_OK);
        assert_eq!((vt(d).init)(d, core::ptr::null_mut()), ASIO_TRUE);
    }
    assert_eq!(read_shape(d), ((2, 2), 64));
    assert_eq!(open_one_each(d, 64), ASE_OK);
    // SAFETY: as a host ends.
    unsafe {
        (vt(d).disposeBuffers)(d);
        (vt(d).Release)(d);
    }
}

// The early host's reset requests (instance 6).
static EARLY_RESETS: AtomicU32 = AtomicU32::new(0);

unsafe extern "C" fn count_early_resets(sel: i32, _v: i32, _m: *mut c_void, _o: *mut f64) -> i32 {
    if sel == K_ASIO_RESET_REQUEST {
        EARLY_RESETS.fetch_add(1, Ordering::AcqRel);
    }
    0
}

// A host that takes bufferSwitchTimeInfo and calls outputReady from it
// (instance 6's second driver).
static TIME_HOST: AtomicPtr<c_void> = AtomicPtr::new(core::ptr::null_mut());
static TIME_SWITCHES: AtomicU32 = AtomicU32::new(0);

unsafe extern "C" fn takes_time_info(sel: i32, val: i32, _m: *mut c_void, _o: *mut f64) -> i32 {
    match (sel, val) {
        (K_ASIO_SELECTOR_SUPPORTED, K_ASIO_SUPPORTS_TIME_INFO) | (K_ASIO_SUPPORTS_TIME_INFO, _) => {
            1
        }
        _ => 0,
    }
}

unsafe extern "C" fn switch_then_ready(
    t: *mut ASIOTime,
    _half: i32,
    _direct: ASIOBool,
) -> *mut ASIOTime {
    TIME_SWITCHES.fetch_add(1, Ordering::AcqRel);
    let d = TIME_HOST.load(Ordering::Acquire);
    // SAFETY: the live driver this host opened.
    unsafe { (vt(d).outputReady)(d) };
    t
}

static FREE: AtomicU32 = AtomicU32::new(0);

unsafe extern "C" fn count_only(_half: i32, _direct: ASIOBool) {
    FREE.fetch_add(1, Ordering::AcqRel);
}

// A host that counts the driver's reset requests.
static RESETS: AtomicU32 = AtomicU32::new(0);

unsafe extern "C" fn count_resets(sel: i32, _val: i32, _m: *mut c_void, _o: *mut f64) -> i32 {
    if sel == K_ASIO_RESET_REQUEST {
        RESETS.fetch_add(1, Ordering::AcqRel);
    }
    0
}

unsafe extern "C" fn ignore(_half: i32, _direct: ASIOBool) {}

#[test]
fn a_reshaped_device_gets_one_reset_request_within_the_budget() {
    let shape = Shape::new(1, 1, 32).unwrap();
    let device = Shared::create(9, shape, 96_000, (56, 40)).unwrap();
    let d = driver(9);
    let mut infos: Vec<ASIOBufferInfo> = (0..2)
        .map(|k| ASIOBufferInfo {
            isInput: k,
            channelNum: 0,
            buffers: [core::ptr::null_mut(); 2],
        })
        .collect();
    let cb = ASIOCallbacks {
        bufferSwitch: Some(ignore),
        sampleRateDidChange: None,
        asioMessage: Some(count_resets),
        bufferSwitchTimeInfo: None,
    };
    // SAFETY: as a host.
    unsafe {
        assert_eq!((vt(d).init)(d, core::ptr::null_mut()), ASIO_TRUE);
        assert_eq!(
            (vt(d).createBuffers)(d, infos.as_mut_ptr(), 2, 32, &cb),
            ASE_OK
        );
        assert_eq!((vt(d).start)(d), ASE_OK);
    }
    let wait_for = |n: u32, limit: Duration| {
        let t = Instant::now();
        while RESETS.load(Ordering::Acquire) < n && t.elapsed() < limit {
            std::thread::sleep(Duration::from_millis(5));
        }
    };
    // The device came back with another block (its tray changed it).
    device.header().block.store(64, Ordering::Release);
    wait_for(1, Duration::from_secs(3));
    assert_eq!(RESETS.load(Ordering::Acquire), 1, "one reset request");
    assert_eq!(device.header().messages(), (1, 0), "counted for the device");
    // The worker ended after asking: its position no longer advances
    // (dasio#28 E17, the SDK's ASE_SPNotAdvancing). It ends right after
    // the request returns, so give it a moment.
    let position = || {
        let (mut pos, mut stamp) = (Asio64::default(), Asio64::default());
        // SAFETY: as a host: two valid out-pointers.
        unsafe { (vt(d).getSamplePosition)(d, &mut pos, &mut stamp) }
    };
    let t = Instant::now();
    while position() != ASE_SP_NOT_ADVANCING && t.elapsed() < Duration::from_secs(1) {
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(
        position(),
        ASE_SP_NOT_ADVANCING,
        "a worker that ended on its own does not advance the position"
    );
    // And changed again at once: the budget holds the next request back.
    device.header().block.store(128, Ordering::Release);
    std::thread::sleep(Duration::from_secs(3));
    assert_eq!(
        RESETS.load(Ordering::Acquire),
        1,
        "no second request within 5 min"
    );
    // SAFETY: as a host ends.
    unsafe {
        (vt(d).stop)(d);
        (vt(d).disposeBuffers)(d);
        (vt(d).Release)(d);
    }
}

// A host whose callback never returns (until the test lets it go).
static HUNG_IN: AtomicU32 = AtomicU32::new(0);
static LET_GO: AtomicU32 = AtomicU32::new(0);

unsafe extern "C" fn hang(_half: i32, _direct: ASIOBool) {
    HUNG_IN.store(1, Ordering::Release);
    let t = Instant::now();
    while LET_GO.load(Ordering::Acquire) == 0 && t.elapsed() < Duration::from_secs(8) {
        std::thread::sleep(Duration::from_millis(1));
    }
}

#[test]
fn stop_returns_while_the_host_s_callback_hangs() {
    let d = driver(7);
    let mut infos: Vec<ASIOBufferInfo> = (0..2)
        .map(|k| ASIOBufferInfo {
            isInput: k,
            channelNum: 0,
            buffers: [core::ptr::null_mut(); 2],
        })
        .collect();
    let cb = ASIOCallbacks {
        bufferSwitch: Some(hang),
        sampleRateDidChange: None,
        asioMessage: Some(message),
        bufferSwitchTimeInfo: None,
    };
    // SAFETY: as a host.
    unsafe {
        assert_eq!((vt(d).init)(d, core::ptr::null_mut()), ASIO_TRUE);
        assert_eq!(
            (vt(d).createBuffers)(d, infos.as_mut_ptr(), 2, 32, &cb),
            ASE_OK
        );
        assert_eq!((vt(d).start)(d), ASE_OK);
    }
    let t = Instant::now();
    while HUNG_IN.load(Ordering::Acquire) == 0 && t.elapsed() < Duration::from_secs(2) {
        std::thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(HUNG_IN.load(Ordering::Acquire), 1, "the callback runs");
    let t = Instant::now();
    // SAFETY: as a host.
    unsafe {
        (vt(d).stop)(d);
        (vt(d).disposeBuffers)(d);
    }
    let took = t.elapsed();
    LET_GO.store(1, Ordering::Release);
    // SAFETY: as a host ends.
    unsafe { (vt(d).Release)(d) };
    assert!(
        took < Duration::from_secs(3),
        "stop and disposeBuffers waited {took:?} for a hung callback"
    );
}

#[test]
fn output_buffers_start_silent() {
    let shape = Shape::new(1, 2, 32).unwrap();
    let device = Shared::create(8, shape, 96_000, (56, 40)).unwrap();
    // What a previous session left in the outputs.
    for half in 0..2 {
        for ch in 0..2 {
            let p = device.buffer(half, false, ch).unwrap();
            for k in 0..32 {
                // SAFETY: 32 samples.
                unsafe { p.add(k).write(0x7f00) };
            }
        }
    }
    let d = driver(8);
    let mut infos: Vec<ASIOBufferInfo> = [(1, 0), (0, 0), (0, 1)]
        .iter()
        .map(|&(input, ch)| ASIOBufferInfo {
            isInput: input,
            channelNum: ch,
            buffers: [core::ptr::null_mut(); 2],
        })
        .collect();
    let cb = ASIOCallbacks {
        bufferSwitch: Some(count_only),
        sampleRateDidChange: None,
        asioMessage: Some(message),
        bufferSwitchTimeInfo: None,
    };
    // SAFETY: as a host.
    unsafe {
        assert_eq!((vt(d).init)(d, core::ptr::null_mut()), ASIO_TRUE);
        assert_eq!(
            (vt(d).createBuffers)(d, infos.as_mut_ptr(), 3, 32, &cb),
            ASE_OK
        );
    }
    for info in &infos[1..] {
        for half in 0..2 {
            let p = info.buffers[half] as *const i32;
            for k in 0..32 {
                // SAFETY: an output buffer of 32 samples the driver handed out.
                assert_eq!(
                    unsafe { p.add(k).read() },
                    0,
                    "output {} half {half}",
                    info.channelNum
                );
            }
        }
    }
    // SAFETY: as a host ends.
    unsafe {
        (vt(d).disposeBuffers)(d);
        (vt(d).Release)(d);
    }
}

#[test]
fn an_unknown_clsid_is_not_available() {
    let mut other = clsid(1).unwrap();
    other.data1 ^= 0xff;
    let mut f: *mut c_void = core::ptr::null_mut();
    // SAFETY: valid pointers.
    let hr = unsafe { dasio_driver::DllGetClassObject(&other, &IID_ICLASSFACTORY, &mut f) };
    assert_eq!(hr, CLASS_E_CLASSNOTAVAILABLE);
    assert!(f.is_null());
}

#[test]
fn blocks_the_driver_skipped_are_counted_in_the_header() {
    let shape = Shape::new(1, 1, 32).unwrap();
    let device = Shared::create(10, shape, 96_000, (56, 40)).unwrap();
    let d = driver(10);
    let mut infos: Vec<ASIOBufferInfo> = (0..2)
        .map(|k| ASIOBufferInfo {
            isInput: k,
            channelNum: 0,
            buffers: [core::ptr::null_mut(); 2],
        })
        .collect();
    let cb = ASIOCallbacks {
        bufferSwitch: Some(ignore),
        sampleRateDidChange: None,
        asioMessage: Some(message),
        bufferSwitchTimeInfo: None,
    };
    // SAFETY: as a host.
    unsafe {
        assert_eq!((vt(d).init)(d, core::ptr::null_mut()), ASIO_TRUE);
        assert_eq!(
            (vt(d).createBuffers)(d, infos.as_mut_ptr(), 2, 32, &cb),
            ASE_OK
        );
        assert_eq!((vt(d).start)(d), ASE_OK);
    }
    let h = device.header();
    h.seq.store(1, Ordering::Release);
    device.signal_block();
    assert!(device.wait_ready(1000), "block 1 handed over");
    assert_eq!(h.ack.load(Ordering::Acquire), 1);
    assert_eq!(h.missed.load(Ordering::Acquire), 0, "nothing skipped yet");
    // Blocks 2 and 3 were published while the driver looked away.
    h.seq.store(4, Ordering::Release);
    device.signal_block();
    assert!(device.wait_ready(1000), "block 4 handed over");
    assert_eq!(h.ack.load(Ordering::Acquire), 4);
    assert_eq!(h.missed.load(Ordering::Acquire), 2);
    // SAFETY: as a host ends.
    unsafe {
        (vt(d).stop)(d);
        (vt(d).disposeBuffers)(d);
        (vt(d).Release)(d);
    }
}

// A host that counts reset requests for the restart test (its own counter:
// the reshape test counts RESETS).
static RESTART_RESETS: AtomicU32 = AtomicU32::new(0);

unsafe extern "C" fn count_restart_resets(
    sel: i32,
    _val: i32,
    _m: *mut c_void,
    _o: *mut f64,
) -> i32 {
    if sel == K_ASIO_RESET_REQUEST {
        RESTART_RESETS.fetch_add(1, Ordering::AcqRel);
    }
    0
}

// The device restarts with another block while the DAW runs on the old
// one: the driver asks the DAW for one reset, and the driver the DAW then
// makes opens the new layout (PR #4 review).
#[test]
fn a_device_restart_with_another_block_asks_one_reset_and_the_new_driver_sees_it() {
    let device = Shared::create(11, Shape::new(1, 1, 32).unwrap(), 96_000, (56, 40)).unwrap();
    let d = driver(11);
    let mut infos: Vec<ASIOBufferInfo> = (0..2)
        .map(|k| ASIOBufferInfo {
            isInput: k,
            channelNum: 0,
            buffers: [core::ptr::null_mut(); 2],
        })
        .collect();
    let cb = ASIOCallbacks {
        bufferSwitch: Some(ignore),
        sampleRateDidChange: None,
        asioMessage: Some(count_restart_resets),
        bufferSwitchTimeInfo: None,
    };
    // SAFETY: as a host.
    unsafe {
        assert_eq!((vt(d).init)(d, core::ptr::null_mut()), ASIO_TRUE);
        assert_eq!(
            (vt(d).createBuffers)(d, infos.as_mut_ptr(), 2, 32, &cb),
            ASE_OK
        );
        assert_eq!((vt(d).start)(d), ASE_OK);
    }
    drop(device);
    let device = Shared::create(11, Shape::new(1, 1, 64).unwrap(), 96_000, (88, 40)).unwrap();
    let t = Instant::now();
    while RESTART_RESETS.load(Ordering::Acquire) < 1 && t.elapsed() < Duration::from_secs(3) {
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(
        RESTART_RESETS.load(Ordering::Acquire),
        1,
        "one reset request"
    );
    // The host resets: the old driver goes, a new one opens the device.
    // SAFETY: as a host.
    unsafe {
        (vt(d).stop)(d);
        (vt(d).disposeBuffers)(d);
        (vt(d).Release)(d);
    }
    let d = driver(11);
    let (mut min, mut max, mut pref, mut gran) = (0, 0, 0, 0);
    // SAFETY: as a host.
    unsafe {
        assert_eq!((vt(d).init)(d, core::ptr::null_mut()), ASIO_TRUE);
        assert_eq!(
            (vt(d).getBufferSize)(d, &mut min, &mut max, &mut pref, &mut gran),
            ASE_OK
        );
        (vt(d).Release)(d);
    }
    assert_eq!(
        pref, 64,
        "the new driver opens the restarted device's block"
    );
    drop(device);
}

static REINIT_RESETS: AtomicU32 = AtomicU32::new(0);

unsafe extern "C" fn count_reinit_resets(
    sel: i32,
    _val: i32,
    _m: *mut c_void,
    _o: *mut f64,
) -> i32 {
    if sel == K_ASIO_RESET_REQUEST {
        REINIT_RESETS.fetch_add(1, Ordering::AcqRel);
    }
    0
}

// A host that answers the reset by re-initing the same driver object (not
// by making a new one) must reach the restarted device's new layout too
// (PR #4 review).
#[test]
fn a_host_that_re_inits_the_same_driver_after_a_reset_sees_the_new_block() {
    let device = Shared::create(12, Shape::new(1, 1, 32).unwrap(), 96_000, (56, 40)).unwrap();
    let d = driver(12);
    let mut infos: Vec<ASIOBufferInfo> = (0..2)
        .map(|k| ASIOBufferInfo {
            isInput: k,
            channelNum: 0,
            buffers: [core::ptr::null_mut(); 2],
        })
        .collect();
    let cb = ASIOCallbacks {
        bufferSwitch: Some(ignore),
        sampleRateDidChange: None,
        asioMessage: Some(count_reinit_resets),
        bufferSwitchTimeInfo: None,
    };
    // SAFETY: as a host.
    unsafe {
        assert_eq!((vt(d).init)(d, core::ptr::null_mut()), ASIO_TRUE);
        assert_eq!(
            (vt(d).createBuffers)(d, infos.as_mut_ptr(), 2, 32, &cb),
            ASE_OK
        );
        assert_eq!((vt(d).start)(d), ASE_OK);
    }
    drop(device);
    let device = Shared::create(12, Shape::new(1, 1, 64).unwrap(), 96_000, (88, 40)).unwrap();
    let t = Instant::now();
    while REINIT_RESETS.load(Ordering::Acquire) < 1 && t.elapsed() < Duration::from_secs(3) {
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(
        REINIT_RESETS.load(Ordering::Acquire),
        1,
        "one reset request"
    );
    let (mut min, mut max, mut pref, mut gran) = (0, 0, 0, 0);
    // SAFETY: as a host: stop, dispose, init the same object again.
    unsafe {
        (vt(d).stop)(d);
        (vt(d).disposeBuffers)(d);
        assert_eq!((vt(d).init)(d, core::ptr::null_mut()), ASIO_TRUE);
        assert_eq!(
            (vt(d).getBufferSize)(d, &mut min, &mut max, &mut pref, &mut gran),
            ASE_OK
        );
        assert_eq!(
            (vt(d).createBuffers)(d, infos.as_mut_ptr(), 2, 64, &cb),
            ASE_OK
        );
        (vt(d).disposeBuffers)(d);
        (vt(d).Release)(d);
    }
    assert_eq!(
        pref, 64,
        "the re-inited driver opens the restarted device's block"
    );
    drop(device);
}

// A host that stops the driver from inside its kAsioLatenciesChanged
// handler, on the driver's own thread (dasio#28 E16).
static INNER: AtomicPtr<c_void> = AtomicPtr::new(core::ptr::null_mut());
static INNER_STOP_MS: AtomicU32 = AtomicU32::new(u32::MAX);
static INNER_STOPPED: AtomicBool = AtomicBool::new(false);
static SWITCHES_AFTER_STOP: AtomicU32 = AtomicU32::new(0);

unsafe extern "C" fn count_after_stop(_half: i32, _direct: ASIOBool) {
    if INNER_STOPPED.load(Ordering::Acquire) {
        SWITCHES_AFTER_STOP.fetch_add(1, Ordering::AcqRel);
    }
}

unsafe extern "C" fn stop_inside(sel: i32, val: i32, _m: *mut c_void, _o: *mut f64) -> i32 {
    if sel == K_ASIO_SELECTOR_SUPPORTED {
        return i32::from(val == K_ASIO_LATENCIES_CHANGED);
    }
    if sel == K_ASIO_LATENCIES_CHANGED {
        let d = INNER.load(Ordering::Acquire);
        let t = Instant::now();
        // SAFETY: the live driver, stopped by its host right here.
        unsafe { (vt(d).stop)(d) };
        INNER_STOP_MS.store(t.elapsed().as_millis() as u32, Ordering::Release);
        INNER_STOPPED.store(true, Ordering::Release);
        return 1;
    }
    0
}

#[test]
fn a_host_that_stops_the_driver_inside_a_message_gets_no_more_blocks() {
    let shape = Shape::new(1, 1, 32).unwrap();
    let device = Shared::create(16, shape, 96_000, (56, 40)).unwrap();
    let d = driver(16);
    INNER.store(d, Ordering::Release);
    let mut infos: Vec<ASIOBufferInfo> = (0..2)
        .map(|k| ASIOBufferInfo {
            isInput: k,
            channelNum: 0,
            buffers: [core::ptr::null_mut(); 2],
        })
        .collect();
    let cb = ASIOCallbacks {
        bufferSwitch: Some(count_after_stop),
        sampleRateDidChange: None,
        asioMessage: Some(stop_inside),
        bufferSwitchTimeInfo: None,
    };
    // SAFETY: as a host.
    unsafe {
        assert_eq!((vt(d).init)(d, core::ptr::null_mut()), ASIO_TRUE);
        assert_eq!(
            (vt(d).createBuffers)(d, infos.as_mut_ptr(), 2, 32, &cb),
            ASE_OK
        );
        assert_eq!((vt(d).start)(d), ASE_OK);
    }
    // The device publishes a block every ms; after 200 ms its latencies
    // change, and it goes on for 300 ms after the host's stop.
    let h = device.header();
    let t = Instant::now();
    let mut stopped_at: Option<Instant> = None;
    let mut seq = 0u64;
    while t.elapsed() < Duration::from_secs(5) {
        seq += 1;
        h.seq.store(seq, Ordering::Release);
        device.signal_block();
        if t.elapsed() > Duration::from_millis(200) {
            h.latency_in.store(80, Ordering::Release);
        }
        if stopped_at.is_none() && INNER_STOPPED.load(Ordering::Acquire) {
            stopped_at = Some(Instant::now());
        }
        if stopped_at.is_some_and(|s| s.elapsed() > Duration::from_millis(300)) {
            break;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(stopped_at.is_some(), "the latency change reached the host");
    let ms = INNER_STOP_MS.load(Ordering::Acquire);
    assert!(ms < 200, "stop inside the host's callback took {ms} ms");
    assert_eq!(
        SWITCHES_AFTER_STOP.load(Ordering::Acquire),
        0,
        "no block handed over after the host stopped the driver"
    );
    assert_eq!(device.header().messages(), (0, 1), "counted for the device");
    // SAFETY: as a host: it starts the driver again and ends.
    unsafe {
        assert_eq!((vt(d).start)(d), ASE_OK);
        (vt(d).stop)(d);
        (vt(d).disposeBuffers)(d);
        (vt(d).Release)(d);
    }
}

// dasio#28 E17: the device dies while the DAW plays, then comes back. The
// DAW keeps being called on the driver's clock with silent inputs, its
// getErrorMessage names the stopped device, and once the device beats and
// publishes again its blocks reach the DAW again (instance 4).
static DEATH_SWITCHES: AtomicU32 = AtomicU32::new(0);
/// The thread the DAW is called on: the driver's worker.
static DEATH_TID: AtomicU32 = AtomicU32::new(0);

unsafe extern "C" fn count_death(_half: i32, _direct: ASIOBool) {
    // SAFETY: plain call.
    DEATH_TID.store(unsafe { GetCurrentThreadId() }, Ordering::Release);
    DEATH_SWITCHES.fetch_add(1, Ordering::AcqRel);
}

/// The CPU time (user + kernel) thread `tid` has used so far.
fn thread_cpu(tid: u32) -> Duration {
    // SAFETY: plain call; the handle is closed below.
    let h = unsafe { OpenThread(THREAD_QUERY_LIMITED_INFORMATION, 0, tid) };
    assert!(!h.is_null(), "thread {tid} opens for its times");
    let (mut created, mut exited, mut kernel, mut user) = (
        FILETIME::default(),
        FILETIME::default(),
        FILETIME::default(),
        FILETIME::default(),
    );
    // SAFETY: a thread handle with query rights and four writable times.
    let ok = unsafe { GetThreadTimes(h, &mut created, &mut exited, &mut kernel, &mut user) };
    // SAFETY: the handle opened above.
    unsafe { CloseHandle(h) };
    assert_ne!(ok, 0, "thread {tid}'s times read");
    let ticks = |f: FILETIME| (u64::from(f.dwHighDateTime) << 32) | u64::from(f.dwLowDateTime);
    // FILETIME counts 100 ns units.
    Duration::from_nanos((ticks(kernel) + ticks(user)) * 100)
}

/// `getErrorMessage`'s text.
fn error_text(d: *mut c_void) -> String {
    let mut text = [0 as core::ffi::c_char; 128];
    // SAFETY: as a host: a buffer of at least 124 characters.
    unsafe { (vt(d).getErrorMessage)(d, text.as_mut_ptr()) };
    let bytes: Vec<u8> = text
        .iter()
        .take_while(|&&c| c != 0)
        .map(|&c| c as u8)
        .collect();
    String::from_utf8_lossy(&bytes).into_owned()
}

#[test]
fn a_device_that_dies_while_the_daw_plays_leaves_it_running_and_comes_back() {
    let device = Shared::create(4, Shape::new(1, 1, 64).unwrap(), 96_000, (88, 40)).unwrap();
    device.header().heartbeat_ms.store(1, Ordering::Release);
    let d = driver(4);
    let mut infos = [
        ASIOBufferInfo {
            isInput: 1,
            channelNum: 0,
            buffers: [core::ptr::null_mut(); 2],
        },
        ASIOBufferInfo {
            isInput: 0,
            channelNum: 0,
            buffers: [core::ptr::null_mut(); 2],
        },
    ];
    let cb = ASIOCallbacks {
        bufferSwitch: Some(count_death),
        sampleRateDidChange: None,
        asioMessage: None,
        bufferSwitchTimeInfo: None,
    };
    // SAFETY: as a host.
    unsafe {
        assert_eq!((vt(d).init)(d, core::ptr::null_mut()), ASIO_TRUE);
        assert_eq!(
            (vt(d).createBuffers)(d, infos.as_mut_ptr(), 2, 64, &cb),
            ASE_OK
        );
        assert_eq!((vt(d).start)(d), ASE_OK);
    }
    let run = AtomicBool::new(true);
    // Alive: the DAW answers the device's blocks.
    let last = std::thread::scope(|s| {
        let h = s.spawn(|| play(&device, &run, 0));
        std::thread::sleep(Duration::from_millis(300));
        run.store(false, Ordering::Release);
        h.join().unwrap()
    });
    assert!(
        device.header().ack.load(Ordering::Acquire) > 0,
        "the DAW answered the device's blocks"
    );
    assert_eq!(error_text(d), "", "a live device has nothing to report");

    // Dead: no block, no heartbeat. The DAW is still called, with silence
    // in, at the block period (the ASIO contract: the host is called at the
    // buffer rate), so its clock keeps real time (dasio#28 quiet device).
    // Only the first QUIET (50 ms) without a block is lost, once per
    // outage. The driver looks at the heartbeat once per CHECK_EVERY (1 s):
    // the first look after the death can still see it move, the next one
    // finds it STALE, so 2.5 s covers two looks and a margin.
    let dead = Duration::from_millis(2500);
    // The block this driver was created with (createBuffers, 64) at the
    // device's rate (96 kHz).
    let period = 64.0 / 96_000.0;
    let want = (dead.as_secs_f64() / period * 0.8) as u32;
    let worker = DEATH_TID.load(Ordering::Acquire);
    assert_ne!(worker, 0, "the DAW was called on the worker");
    let before = DEATH_SWITCHES.load(Ordering::Acquire);
    let cpu_before = thread_cpu(worker);
    std::thread::sleep(dead);
    let cpu = thread_cpu(worker) - cpu_before;
    let during = DEATH_SWITCHES.load(Ordering::Acquire) - before;
    assert!(
        during >= want,
        "the DAW is called at the block period while the device is dead: \
         {during} switches in 2.5 s, want at least {want}"
    );
    // The free-run waits for each tick, it does not spin through the period
    // (dasio#87: a 0.67 ms period kept one core busy, ~100 % of the dead
    // phase). The bound sits below that and above the real work: ~1500
    // callbacks a second plus the 100 us spin residue each; under the
    // coverage build's instrumentation that took 51 % (CI 43031187316).
    assert!(
        cpu < dead * 4 / 5,
        "the worker sleeps between the blocks of a dead device: \
         {cpu:?} of CPU in {dead:?}"
    );
    for half in 0..2 {
        let input = device.buffer(half, true, 0).unwrap();
        // SAFETY: 64 samples of the input buffer; the device is not writing.
        let silent = (0..64).all(|k| unsafe { input.add(k).read() } == 0);
        assert!(
            silent,
            "half {half}'s input is silence while the device is dead"
        );
    }
    assert_eq!(error_text(d), "the device stopped (no heartbeat)");

    // Back: it beats and publishes again, and its blocks reach the DAW.
    let acked = device.header().ack.load(Ordering::Acquire);
    run.store(true, Ordering::Release);
    std::thread::scope(|s| {
        let h = s.spawn(|| play(&device, &run, last));
        std::thread::sleep(Duration::from_millis(1500));
        run.store(false, Ordering::Release);
        h.join().unwrap();
    });
    assert!(
        device.header().ack.load(Ordering::Acquire) > acked,
        "the DAW answers the device again once it is back"
    );
    assert_eq!(
        error_text(d),
        "",
        "a device back alive has nothing to report"
    );
    // SAFETY: as a host ends.
    unsafe {
        assert_eq!((vt(d).stop)(d), ASE_OK);
        assert_eq!((vt(d).disposeBuffers)(d), ASE_OK);
        (vt(d).Release)(d);
    }
}

/// dasio#107: a rate the host sets reaches the device through the
/// instance's directory; `setSampleRate` returns once the device's next
/// section serves it, and the driver then holds that section (its block,
/// its rate, its latencies). The device's side is played here: it serves
/// the asked rate on a new section, as `dasio run` does.
#[test]
fn a_rate_the_host_sets_is_served_by_the_device_s_next_section() {
    let device = Shared::create(2, Shape::new(1, 1, 32).unwrap(), 96_000, (56, 40)).unwrap();
    device.header().heartbeat_ms.store(1, Ordering::Release);
    let d = driver(2);
    // SAFETY: the driver's methods as a host calls them.
    unsafe {
        assert_eq!((vt(d).init)(d, core::ptr::null_mut()), ASIO_TRUE);
        assert_eq!((vt(d).setSampleRate)(d, 22_050.0), ASE_NO_CLOCK);
        assert_eq!(device.requested_rate(), 0, "a refused rate is not asked");
        let serving = std::thread::spawn(move || {
            let t = Instant::now();
            while device.requested_rate() != 48_000 {
                assert!(t.elapsed() < Duration::from_secs(5), "no rate asked");
                std::thread::sleep(Duration::from_millis(5));
            }
            let next = Shared::create(2, Shape::app(1, 1, 16).unwrap(), 48_000, (40, 60)).unwrap();
            (device, next)
        });
        assert_eq!((vt(d).setSampleRate)(d, 48_000.0), ASE_OK);
        let (_old, next) = serving.join().unwrap();
        let mut rate = 0.0;
        assert_eq!((vt(d).getSampleRate)(d, &mut rate), ASE_OK);
        assert_eq!(rate, 48_000.0);
        let (mut a, mut b, mut c, mut g) = (0, 0, 0, 0);
        assert_eq!(
            (vt(d).getBufferSize)(d, &mut a, &mut b, &mut c, &mut g),
            ASE_OK
        );
        assert_eq!((a, b, c), (16, 16, 16), "the app's block");
        let (mut i, mut o) = (0, 0);
        assert_eq!((vt(d).getLatencies)(d, &mut i, &mut o), ASE_OK);
        assert_eq!((i, o), (40, 60));
        assert_eq!(next.header().latency_reads.load(Ordering::Acquire), 1);
        // The rate served now: kept, nothing asked again.
        assert_eq!((vt(d).setSampleRate)(d, 48_000.0), ASE_OK);
        assert_eq!(create(d, 16), ASE_OK);
        assert_eq!((vt(d).disposeBuffers)(d), ASE_OK);
        (vt(d).Release)(d);
    }
}

// controlPanel() starts dtray's settings window, found beside the driver's
// module (here the test binary): ASE_NOT_PRESENT without a dtray.exe there,
// ASE_OK with one (a copy of this binary stands in; it fails on the unknown
// `--settings` option and ends). The call never waits for the child.
#[test]
fn control_panel_opens_dtrays_settings_beside_the_driver() {
    let exe = std::env::current_exe().unwrap();
    let dtray = exe.with_file_name("dtray.exe");
    let _ = std::fs::remove_file(&dtray);
    let d = driver(1);
    // SAFETY: as a host.
    unsafe {
        assert_eq!(
            (vt(d).controlPanel)(d),
            ASE_NOT_PRESENT,
            "no dtray.exe beside the driver"
        );
        std::fs::copy(&exe, &dtray).unwrap();
        let t = Instant::now();
        assert_eq!(
            (vt(d).controlPanel)(d),
            ASE_OK,
            "dtray.exe beside the driver"
        );
        assert!(
            t.elapsed() < Duration::from_secs(5),
            "controlPanel waited for the child"
        );
        (vt(d).Release)(d);
    }
    for _ in 0..50 {
        if std::fs::remove_file(&dtray).is_ok() {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}
