//! A whole bridge instance (dasio#106) with a sound device of its own in
//! place of an ASIO driver, on Linux and on Windows: a tone goes into the
//! bridge from the sound device, out through the instance's Dante device,
//! over loopback back into the same device (RX 1 is subscribed to its own
//! TX 1) and through the bridge to the sound device again. So the loop, both
//! clock crossings and the stop run as they do on a PC; only the computer's
//! own part ([`dasio`]'s `pc`: NDIS filter, CPUs, service) is not under test.
//!
//! The device serves on loopback because this is a test run
//! (`DSTACK_TEST_LOOPBACK=1` from `.cargo/config.toml`), on the test clock.

use std::f64::consts::TAU;
use std::net::Ipv4Addr;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use dasio::kind::Kind;
use dasio::run_bridge::{self, Instance};
use dasio::{Tuning, start};
use dstack::device::{DeviceConfig, DeviceState, Subscription};
use dstack::host::ClockSource;
use dstack_asio::format::Sample;
use dstack_asio::state::{DeviceEvents, Reason};
use dstack_asio::{BlockSizes, Channels, Device, Engine, Inputs, Opened, Started};

const RATE: u32 = 96_000;
const FRAMES: usize = 64;
const CHANNELS: usize = 2;
/// The tone the sound device plays into the bridge on its first input.
const HZ: f64 = 1000.0;
const AMPLITUDE: f64 = 0.5;
/// The stretch of the heard sound that is looked at: 0.1 s.
const LOOK: usize = RATE as usize / 10;
/// How long the tone may take to come back clean: a shared runner begins
/// slowly and schedules late now and then.
const HEARD_WITHIN: Duration = Duration::from_secs(40);
/// How long the instance may take to end after its stop.
const STOP: Duration = Duration::from_secs(20);

/// What the sound device's outputs heard last, and how often it was opened.
#[derive(Default)]
struct Heard {
    last: Mutex<Vec<f64>>,
    opens: AtomicU64,
    closes: AtomicU64,
}

/// A sound device with a clock of its own: a thread that plays the tone into
/// the bridge and keeps what the bridge plays.
struct Tone {
    heard: Arc<Heard>,
    opened: Option<Opened>,
    running: Option<(Arc<AtomicBool>, JoinHandle<()>)>,
    consumed: Arc<AtomicU64>,
}

impl Tone {
    fn new(heard: Arc<Heard>) -> Self {
        Self {
            heard,
            opened: None,
            running: None,
            consumed: Arc::default(),
        }
    }
}

/// One block: the tone on the first input, silence on the others.
fn one_block(engine: &mut Engine, inputs: &[u32], at: u64, heard: &Heard) {
    for (i, channel) in inputs.iter().enumerate() {
        let bytes: Vec<u8> = (0..FRAMES as u64)
            .map(|n| match channel {
                0 => (TAU * HZ * (at + n) as f64 / f64::from(RATE)).sin() * AMPLITUDE,
                _ => 0.0,
            })
            .flat_map(|s| (s as f32).to_le_bytes())
            .collect();
        engine.decode_input(i, &bytes);
    }
    engine.run();
    let mut out = vec![0u8; FRAMES * 4];
    engine.encode_output(0, &mut out);
    let mut last = heard.last.lock().unwrap();
    last.extend(
        out.as_chunks::<4>()
            .0
            .iter()
            .map(|b| f64::from(f32::from_le_bytes(*b))),
    );
    let more = last.len().saturating_sub(LOOK);
    last.drain(..more);
}

impl Device for Tone {
    fn open(&mut self, driver: &str, channels: &Channels) -> Result<Opened, Reason> {
        assert_eq!(driver, "Test sound");
        let Inputs::Exact(inputs) = channels.inputs.clone() else {
            panic!("a bridge names its inputs: {channels:?}");
        };
        let opened = Opened {
            rate: f64::from(RATE),
            buffer_frames: FRAMES as u32,
            driver_inputs: CHANNELS as u32,
            driver_outputs: CHANNELS as u32,
            inputs,
            outputs: channels.outputs.clone(),
            input_sample: Some(Sample::Float32),
            output_sample: Sample::Float32,
            offers: BlockSizes::only(FRAMES as i32),
        };
        self.heard.opens.fetch_add(1, Ordering::Relaxed);
        self.opened = Some(opened.clone());
        Ok(opened)
    }

    fn start(&mut self, mut engine: Engine) -> Result<Started, Reason> {
        let inputs = self.opened.as_ref().expect("opened first").inputs.clone();
        let stop = Arc::new(AtomicBool::new(false));
        let (heard, consumed) = (Arc::clone(&self.heard), Arc::clone(&self.consumed));
        let thread_stop = Arc::clone(&stop);
        let thread = std::thread::spawn(move || {
            let begun = Instant::now();
            let mut at = 0u64;
            while !thread_stop.load(Ordering::Acquire) {
                let due = Duration::from_secs_f64(at as f64 / f64::from(RATE));
                std::thread::sleep(due.saturating_sub(begun.elapsed()));
                one_block(&mut engine, &inputs, at, &heard);
                engine.note_callback(begun.elapsed().as_nanos() as i64);
                at += FRAMES as u64;
                consumed.store(at, Ordering::Release);
            }
        });
        self.running = Some((stop, thread));
        Ok(Started::default())
    }

    fn poll(&mut self) -> DeviceEvents {
        DeviceEvents {
            callbacks: self.consumed_frames() / FRAMES as u64,
            ..DeviceEvents::default()
        }
    }

    fn consumed_frames(&self) -> u64 {
        self.consumed.load(Ordering::Acquire)
    }

    fn latencies(&self) -> Started {
        Started::default()
    }

    fn close(&mut self) {
        if let Some((stop, thread)) = self.running.take() {
            stop.store(true, Ordering::Release);
            thread.join().expect("the sound device's thread");
            self.heard.closes.fetch_add(1, Ordering::Relaxed);
        }
    }
}

/// The instance's config in `dir`, RX 1 subscribed to its own TX 1.
fn config_in(dir: &Path) -> PathBuf {
    let state = dir.join("state.toml");
    let device = format!(
        "name = \"bridge-test\"\nmanufacturer = \"dasio\"\nmodel = \"dasio\"\n\
         sample_rate = {RATE}\nencoding = 24\nlatency_ns = 10000000\n\
         arc_port = 4447\ncmc_port = 8807\nflows_port = 4462\nprocess_id = 7\n\
         state_file = {state:?}\nrx = [\"RX 1\", \"RX 2\"]\ntx = [\"TX 1\", \"TX 2\"]\n"
    );
    let cfg = DeviceConfig::from_toml(&device).unwrap();
    let mut saved = DeviceState::from_config(&cfg);
    saved.subscriptions = vec![None; cfg.rx.len()];
    saved.subscriptions[0] = Some(Subscription {
        tx_channel: cfg.tx[0].clone(),
        tx_device: cfg.name.clone(),
    });
    saved.save(&state).unwrap();
    let path = dir.join("device.toml");
    let bridge = "\n[bridge]\ndriver = \"Test sound\"\nto_asio = [1, 2]\nfrom_asio = [1, 2]\n\
                  app_buffer_ns = 20000000\n";
    std::fs::write(&path, device + bridge).unwrap();
    path
}

/// The tone's amplitude in `heard` and what is left beside it, as a part of
/// the tone: a least-squares fit of the sine at [`HZ`].
fn tone_in(heard: &[f64]) -> (f64, f64) {
    let n = heard.len() as f64;
    let w = TAU * HZ / f64::from(RATE);
    let (mut s, mut c) = (0.0, 0.0);
    for (i, x) in heard.iter().enumerate() {
        s += x * (w * i as f64).sin();
        c += x * (w * i as f64).cos();
    }
    let (s, c) = (2.0 * s / n, 2.0 * c / n);
    let rest: f64 = heard
        .iter()
        .enumerate()
        .map(|(i, x)| (x - s * (w * i as f64).sin() - c * (w * i as f64).cos()).powi(2))
        .sum();
    let amplitude = s.hypot(c);
    (amplitude, (2.0 * rest / n).sqrt() / amplitude.max(1e-9))
}

#[test]
fn a_bridge_instance_carries_a_tone_through_dante_and_back() {
    assert_eq!(
        std::env::var(dstack::host::test_run::LOOPBACK_ENV).as_deref(),
        Ok("1"),
        "run this test through cargo (.cargo/config.toml sets the test run's flag)"
    );
    let dir = std::env::temp_dir().join(format!("dasio-bridge-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = config_in(&dir);
    let heard = Arc::new(Heard::default());
    let stop = Arc::new(AtomicBool::new(false));
    let (ip, clock) = (Ipv4Addr::LOCALHOST, ClockSource::System);
    let instance = {
        let (heard, stop, dir) = (Arc::clone(&heard), Arc::clone(&stop), dir.clone());
        std::thread::spawn(move || {
            let (cfg, kind) = start::device_config(&path, ip)?;
            let Kind::Bridge(bridge) = kind else {
                panic!("the config's [bridge] table was not read: {kind:?}");
            };
            let at = Instance {
                number: 17,
                dir: &dir,
                ip,
                clock,
                tuning: Tuning::default(),
            };
            run_bridge::run(at, bridge, move || Tone::new(heard), cfg, stop)
        })
    };
    let begun = Instant::now();
    let mut seen = (0.0, 1.0);
    let clean = loop {
        std::thread::sleep(Duration::from_millis(100));
        assert!(
            !instance.is_finished(),
            "the instance ended by itself: {:?}",
            instance.join()
        );
        let last = heard.last.lock().unwrap().clone();
        if last.len() == LOOK {
            seen = tone_in(&last);
        }
        if (seen.0 - AMPLITUDE).abs() < 0.01 && seen.1 < 0.05 {
            break true;
        }
        if begun.elapsed() > HEARD_WITHIN {
            break false;
        }
    };
    stop.store(true, Ordering::Release);
    let asked = Instant::now();
    while !instance.is_finished() && asked.elapsed() < STOP {
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(instance.is_finished(), "the instance did not stop");
    assert_eq!(instance.join().unwrap(), Ok(()));
    assert!(
        clean,
        "the tone did not come back within {HEARD_WITHIN:?}: amplitude {:.3} of {AMPLITUDE}, beside it {:.3}",
        seen.0, seen.1
    );
    let (opens, closes) = (
        heard.opens.load(Ordering::Relaxed),
        heard.closes.load(Ordering::Relaxed),
    );
    assert_eq!((opens, closes), (1, 1), "opened once, closed at the stop");
    println!(
        "the tone came back after {:?}: amplitude {:.4}, beside it {:.4}",
        asked - begun,
        seen.0,
        seen.1
    );
    std::fs::remove_dir_all(&dir).unwrap();
}
