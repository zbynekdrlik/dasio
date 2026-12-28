//! One serving of an instance's shared memory at the app's rate (dasio#107):
//! its section, the bridge (behind the rate conversion when the app's rate
//! is not the device's), the pump that runs it and the turnaround watcher.
//! The Dante device outlives a serving: a rate the DAW asks ends the
//! serving and starts the next one on the running device.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

use dstack::device::DeviceConfig;
use dstack::stream::{self, Map, Pump, PumpStats, Timing};
use shm::{Shape, Shared};
use tracing::{info, warn};

use crate::app_rate::{Counters, Plan, Served, conversion_ns, switch_to};
use crate::bridge::{Bridge, SharedLink};
use crate::turnaround::{Stamps, Turnaround};

/// What every serving of one run shares: the device and its pump's setup.
pub(super) struct Base<'a> {
    pub instance: u32,
    /// The device's shape (its channels and the pump's block).
    pub shape: Shape,
    pub cfg: &'a DeviceConfig,
    pub timing: Timing,
    pub spare: u32,
    pub media: &'a Arc<dstack::daemon::media::Media>,
    pub engine_tx: &'a [usize],
    pub stats: &'a Arc<PumpStats>,
    pub turnaround: &'a Arc<Mutex<Turnaround>>,
    /// The watch on received outputs of another ASIO host (dasio#207).
    pub watch: Option<&'a crate::miss_watch::Setup>,
}

/// What dtray's line and the run's loop read of the serving now.
#[derive(Clone)]
pub(super) struct Current {
    pub shared: Arc<Shared>,
    pub plan: Plan,
    /// The DAW's input and output latency, app samples.
    pub latency: (u32, u32),
    pub stale: Arc<AtomicU64>,
    pub waited: Arc<AtomicU64>,
    /// Blocks the bridge waited for giving its processor away: the app
    /// was behind (dasio#351).
    pub wait_gives: Arc<AtomicU64>,
}

/// A running serving.
pub(super) struct Serving {
    pub current: Current,
    pub counters: Counters,
    stop: Arc<AtomicBool>,
    pump: Option<JoinHandle<()>>,
    watcher: Option<JoinHandle<()>>,
}

impl Serving {
    /// The pump's thread ended (it should run until [`Serving::end`]).
    pub fn pump_finished(&self) -> bool {
        self.pump.as_ref().is_none_or(JoinHandle::is_finished)
    }

    /// Stops the pump and the watcher and waits for them; again is a no-op.
    pub fn end(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(p) = self.pump.take()
            && p.join().is_err()
        {
            warn!("the pump's thread panicked");
        }
        if let Some(w) = self.watcher.take()
            && w.join().is_err()
        {
            warn!("the turnaround watcher's thread panicked");
        }
    }
}

impl Base<'_> {
    /// Follows the rate the DAW asks (the driver writes it into the
    /// instance's directory): another supported rate ends `serving` and
    /// serves the next one at it; whether it did. A rate that cannot be
    /// served (an unsupported one, or a serve that fails) is warned once in
    /// `refused` and not tried again; a failed serve falls back to the
    /// device's own rate, so the device never ends over a rate. Only a
    /// failure at its own rate is an error.
    pub fn follow(&self, serving: &mut Serving, refused: &mut u32) -> Result<bool, String> {
        let asked = serving.current.shared.requested_rate();
        let now = serving.current.plan;
        if asked == *refused {
            return Ok(false);
        }
        let Some(next) = switch_to(asked, &now) else {
            if asked != 0 && asked != now.app_rate {
                *refused = asked;
                warn!(
                    asked,
                    serving = now.app_rate,
                    "the DAW asked a sample rate the device cannot serve: it keeps its rate"
                );
            }
            return Ok(false);
        };
        info!(
            from = now.app_rate,
            to = next.app_rate,
            app_block = next.app_block,
            "the DAW asked another sample rate: the shared memory is served again at it"
        );
        serving.end();
        match self.serve(next) {
            Ok(s) => {
                *serving = s;
                *refused = 0;
            }
            Err(e) => {
                *refused = asked;
                warn!(
                    err = %e,
                    asked,
                    "the asked sample rate could not be served: the device's own rate again"
                );
                let own = Plan::new(now.device_rate, now.device_rate, now.device_block)
                    .ok_or("the device's own rate cannot serve the driver")?;
                *serving = self.serve(own)?;
            }
        }
        Ok(true)
    }

    /// Serves the shared memory at `plan`'s rate: a section of the app's
    /// block (a new session when its shape is another), the bridge behind
    /// the conversion, and the pump and the turnaround watcher started.
    pub fn serve(&self, plan: Plan) -> Result<Serving, String> {
        let cfg = self.cfg;
        let device_latency = crate::latencies(cfg, self.spare);
        let conversion = conversion_ns(&plan)?;
        let latency = plan.latencies(device_latency, conversion);
        let shape = Shape::app(self.shape.rx, self.shape.tx, plan.app_block)
            .ok_or("the app's block does not fit the shared memory")?;
        let mut shared = Shared::create(self.instance, shape, plan.app_rate, latency)
            .map_err(|e| format!("the shared memory: {e}"))?;
        lock_in_memory(&mut shared);
        let shared = Arc::new(shared);
        let stamps = Arc::new(Stamps::default());
        let device_offset = crate::wait_offset(&self.timing, cfg.sample_rate);
        let offset = plan.wait_offset(device_offset);
        let bridge = Bridge::with_spare(
            SharedLink {
                shared: Arc::clone(&shared),
                stamps: Arc::clone(&stamps),
            },
            u64::from(self.spare),
        )
        .with_deadline(offset, {
            // The pump's media clock, in samples at the app's rate (the
            // bridge's blocks start in app samples).
            let clock = Arc::clone(&self.media.clock);
            let rate = plan.app_rate;
            move || clock.now_ns().map(|ns| dstack::clock::to_samples(ns, rate))
        })
        // A late block fades out and back in instead of cutting to silence
        // (dasio#1, the 8.11.2026 service clicks).
        .with_concealment(self.engine_tx.len(), shape.block as usize);
        let stale = bridge.stale_counter();
        let waited = bridge.waited_counter();
        let wait_gives = bridge.gives_counter();
        let wait_from = bridge.wait_from();
        let (processor, counters) = Served::new(
            bridge,
            &plan,
            self.shape.rx as usize,
            self.engine_tx.len(),
            wait_from,
        )?;
        let map = Map {
            rx: (0..cfg.rx.len()).collect(),
            tx: self.engine_tx.to_vec(),
        };
        // The watch reads the RX at the device rate, before any conversion
        // to the app's rate (dasio#207).
        let processor = crate::miss_watch::Watched::new(
            processor,
            self.watch.map(|w| w.watch(cfg.sample_rate)),
        );
        let pump = Pump::new(
            processor,
            map,
            self.timing,
            cfg.encoding,
            Arc::clone(&self.media.rx),
            Arc::clone(&self.media.tx),
            Arc::clone(self.stats),
        );
        let stop = Arc::new(AtomicBool::new(false));
        let watcher = super::watch_turnaround(
            Arc::clone(&shared),
            stamps,
            plan.period_ns(),
            Arc::clone(self.turnaround),
            Arc::clone(&stop),
        )
        .map_err(|e| format!("the turnaround watcher: {e}"))?;
        let pump = match stream::spawn(Arc::clone(&self.media.clock), pump, Arc::clone(&stop)) {
            Ok(p) => p,
            Err(e) => {
                stop.store(true, Ordering::Release);
                let _ = watcher.join();
                return Err(format!("the pump: {e}"));
            }
        };
        info!(
            instance = self.instance,
            rx = shape.rx,
            tx = shape.tx,
            block = shape.block,
            device_block = plan.device_block,
            sample_rate = plan.app_rate,
            device_rate = plan.device_rate,
            converts = plan.converts(),
            exact = plan.exact,
            conversion_rx_ns = conversion.0,
            conversion_tx_ns = conversion.1,
            latency_in = latency.0,
            latency_out = latency.1,
            spare_blocks = self.spare,
            wait_offset = offset,
            session = shared.session(),
            "dasio instance serving"
        );
        Ok(Serving {
            current: Current {
                shared,
                plan,
                latency,
                stale,
                waited,
                wait_gives,
            },
            counters,
            stop,
            pump: Some(pump),
            watcher: Some(watcher),
        })
    }
}

/// Locks the section's pages in the device process's memory (dasio#28
/// E11): the pump and the bridge never fault on the section and the
/// directory. Only these views: dstack's buffers, the threads' stacks and
/// the code stay pageable, and the DAW's own view can still be trimmed from
/// the DAW's working set. The page faults before and after: the lock
/// faults its own pages in (up to bytes / 4096); a jump well past that is
/// the raise trimming other pages. A failure is a WARN and the device
/// serves as before, unlocked.
fn lock_in_memory(shared: &mut Shared) {
    match shared.lock() {
        Ok(l) => info!(
            bytes = l.bytes,
            page_faults_before = l.page_faults_before,
            page_faults_after = l.page_faults_after,
            session = shared.session(),
            "the shared memory is locked in memory, the working set raised for it"
        ),
        Err(e) => warn!(
            step = e.step,
            err = %e.err,
            os_error = e.err.raw_os_error().unwrap_or(0),
            session = shared.session(),
            "the shared memory could not be locked in memory: it serves unlocked"
        ),
    }
}

/// The serving's header counts the start-up window splits (dasio#28), in
/// [`crate::app_status::DAW_STARTUP`] order: the run loop's counts tick
/// and the status read take the same.
pub(super) fn header_totals(c: &Current) -> [u64; 4] {
    let h = c.shared.header();
    [
        h.late.load(Ordering::Relaxed),
        h.missed.load(Ordering::Relaxed),
        c.stale.load(Ordering::Relaxed),
        c.waited.load(Ordering::Relaxed),
    ]
}

/// dtray's line for the instance (dstack's app status) from the serving
/// now (`current`): the header's numbers, the bridge's counters, the late
/// blocks of the last minute and the PC profile's problems
/// (`u32::MAX`: none), and the measured RX packet age at arrival
/// (dasio#128). The header's late, missed, stale and waited counts are the
/// phase's own from the run loop's `startup` split (dasio#28): the start-up
/// window's while it is on, the running ones after it. `tuning`: the spare
/// blocks and the TX path.
pub(super) fn app_status(
    media: &dstack::daemon::media::Media,
    current: Arc<Mutex<Current>>,
    late_per_min: Arc<AtomicU64>,
    pc_problems: Arc<std::sync::atomic::AtomicU32>,
    rx_arrival: crate::rx_arrival::Arrival,
    tuning: crate::Tuning,
    startup: Arc<Mutex<crate::startup::Split<4>>>,
) {
    // dstack #500's TX age view (dasio#237): it takes nothing and locks the
    // TX table, so it is read here in the status call, never on a media
    // thread.
    let tx_table = media.tx.clone();
    // The window's look count at the last call and how many calls it stood
    // still (`app_status::tx_age_fed`): a dead late watch leaves its peaks.
    let tx_age_seen = Mutex::new((0u64, 0u32));
    media.set_app_status(move || {
        let Ok(c) = current.lock() else {
            return String::new();
        };
        let h = c.shared.header();
        let (shown, part) = {
            let split = startup
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            (split.shown(header_totals(&c)), split.part())
        };
        let [late_blocks, driver_missed, stale, waited] = shown;
        crate::app_status::json(&crate::app_status::Facts {
            attached: h.host_attached.load(Ordering::Relaxed) != 0,
            block: c.plan.app_block,
            sample_rate: c.plan.app_rate,
            latency_in: c.latency.0,
            latency_out: c.latency.1,
            spare_blocks: tuning.spare,
            late_blocks,
            driver_missed,
            stale,
            waited,
            heartbeat_ms: h.heartbeat_ms.load(Ordering::Relaxed),
            late_per_min: late_per_min.load(Ordering::Relaxed),
            pc_problems: match pc_problems.load(Ordering::Relaxed) {
                u32::MAX => None,
                n => Some(n),
            },
            tx: super::tx_path(tuning.kernel_tx),
            rx: rx_arrival.report(),
            startup: part,
            tx_age: {
                let fed = crate::app_status::tx_age_fed(
                    &mut tx_age_seen
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner),
                    tx_table.tx_age_looks(),
                );
                if fed {
                    crate::app_status::worst_lane(&tx_table.tx_age_view())
                } else {
                    None
                }
            },
        })
    });
}
