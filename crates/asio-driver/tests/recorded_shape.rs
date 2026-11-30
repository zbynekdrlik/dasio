//! The driver's shape while no device runs (dasio#269), through its COM
//! entry as a DAW drives it. An instance's shape record is read from its
//! data folder under `ProgramData`: these tests point `ProgramData` at a
//! folder of their own (once), so no record of a real instance 6 on the PC
//! is ever read, written or removed.
#![cfg(windows)]

use core::ffi::c_void;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use dasio_driver::abi::*;
use shm::{Shape, Shared};

// This binary uses only `driver` and `vt` of the shared helpers.
#[allow(dead_code)]
mod common;
use common::{driver, vt};

/// Points `ProgramData` at a fresh folder of this process's own, once.
fn private_program_data() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let dir = std::env::temp_dir().join(format!("dasio-recorded-shape-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        // SAFETY: runs once, before any test of this binary opens a driver
        // or reads a record; nothing else here reads the environment.
        unsafe { std::env::set_var("ProgramData", &dir) };
    });
}

// Instance 6 (all 16 numbers are taken; cargo runs test binaries one after
// another, host.rs's early-host test is the other user of 6): its tests share
// this binary's process, so they take turns.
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
    private_program_data();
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
        bufferSwitch: Some(ignore_block),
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
        bufferSwitch: Some(ignore_block),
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
    private_program_data();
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
    private_program_data();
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

unsafe extern "C" fn ignore_block(_half: i32, _direct: ASIOBool) {}

/// What `getErrorMessage` says (at most 124 characters).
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
