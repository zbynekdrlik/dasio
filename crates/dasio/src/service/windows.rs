//! The SCM glue: the dispatcher, the control handler and the status
//! reports around [`crate::run::run`].

use std::ffi::OsString;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use dstack::daemon::Place;
use dstack::host::ClockSource;
use tracing::{error, info, warn};
use windows_service::service::{
    ServiceControl, ServiceControlAccept, ServiceExitCode, ServiceState, ServiceStatus, ServiceType,
};
use windows_service::service_control_handler::{self, ServiceControlHandlerResult};
use windows_service::{define_windows_service, service_dispatcher};

use super::{Answer, Control, STOP_HINT, address_held, answer, exit_code, name, wait_for_address};

/// What `dasio service` was started with.
struct Args {
    instance: u32,
    config: PathBuf,
    place: Place,
    clock: ClockSource,
    tuning: crate::Tuning,
}

static ARGS: OnceLock<Args> = OnceLock::new();

define_windows_service!(ffi_service_main, service_main);

/// Hands this process to the SCM until the service stops.
pub fn dispatch(
    instance: u32,
    config: PathBuf,
    place: Place,
    clock: ClockSource,
    tuning: crate::Tuning,
) -> Result<(), String> {
    ARGS.set(Args {
        instance,
        config,
        place,
        clock,
        tuning,
    })
    .map_err(|_| "the service was dispatched twice")?;
    info!(instance, service = %name(instance), "handing the process to the SCM");
    service_dispatcher::start(name(instance), ffi_service_main)
        .map_err(|e| format!("the service dispatcher: {e}"))
}

fn status(state: ServiceState, code: u32, wait: Duration) -> ServiceStatus {
    ServiceStatus {
        service_type: ServiceType::OWN_PROCESS,
        current_state: state,
        controls_accepted: if state == ServiceState::Running {
            ServiceControlAccept::STOP | ServiceControlAccept::SHUTDOWN
        } else {
            ServiceControlAccept::empty()
        },
        exit_code: if code == 0 {
            ServiceExitCode::Win32(0)
        } else {
            ServiceExitCode::ServiceSpecific(code)
        },
        checkpoint: 0,
        wait_hint: wait,
        process_id: None,
    }
}

/// Why the address watch stopped the device.
enum Moved {
    /// The place's address moved to this one.
    To(std::net::Ipv4Addr),
    /// The watch panicked.
    WatchDied,
}

fn service_main(_args: Vec<OsString>) {
    let Some(args) = ARGS.get() else {
        error!("the service started without its arguments");
        return;
    };
    let stop = Arc::new(AtomicBool::new(false));
    let asked = Arc::clone(&stop);
    let handle: Arc<OnceLock<service_control_handler::ServiceStatusHandle>> =
        Arc::new(OnceLock::new());
    let in_handler = Arc::clone(&handle);
    let handler = move |c: ServiceControl| -> ServiceControlHandlerResult {
        let control = match c {
            ServiceControl::Stop => Control::Stop,
            ServiceControl::Shutdown => Control::Shutdown,
            ServiceControl::Interrogate => Control::Interrogate,
            _ => Control::Other,
        };
        info!(?c, "a service control");
        match answer(control) {
            Answer::Stop => {
                asked.store(true, Ordering::Release);
                if let Some(h) = in_handler.get()
                    && let Err(e) =
                        h.set_service_status(status(ServiceState::StopPending, 0, STOP_HINT))
                {
                    warn!(%e, "StopPending not reported");
                }
                ServiceControlHandlerResult::NoError
            }
            Answer::Report => ServiceControlHandlerResult::NoError,
            Answer::NotImplemented => ServiceControlHandlerResult::NotImplemented,
        }
    };
    let h = match service_control_handler::register(name(args.instance), handler) {
        Ok(h) => h,
        Err(e) => {
            error!(%e, "the control handler was not registered");
            return;
        }
    };
    let _ = handle.set(h);
    if let Err(e) = h.set_service_status(status(ServiceState::Running, 0, Duration::ZERO)) {
        error!(%e, "Running not reported");
    }
    info!(instance = args.instance, "service running");
    // The shape record first (dasio#269), before either wait: a DAW that
    // opens the ASIO driver while the device waits sees the device's real
    // channel count, not the fallback 8 x 8. A failed write is logged and
    // never stops the start.
    let published = crate::shape_publish::at_start(args.instance, &args.config);
    // Within ten minutes of a boot a bridge's media starts only once
    // Windows is calm (dasio#28, owner 23.11.2026), at most five minutes
    // later; a DAW instance, a restart outside that window and the test
    // clock (CI) start at once (dasio#269). Before the address wait, so the
    // address is looked up right before the start.
    let calm = crate::boot_calm::before_start(
        crate::boot_calm::windows::uptime(),
        args.clock == ClockSource::System,
        published.waits_for_calm(),
        || {
            let mut reader = crate::boot_calm::windows::Reader::open();
            move || reader.read()
        },
        &stop,
        std::thread::sleep,
    );
    if calm.why == crate::boot_calm::Why::Stopped {
        if let Err(e) = h.set_service_status(status(ServiceState::Stopped, 0, Duration::ZERO)) {
            error!(%e, "Stopped not reported");
        }
        return;
    }
    // At boot the service starts before the NIC has its address; after a
    // link reset it comes back later. The device starts once it is there.
    // The address (`--ip`, or `--iface`'s interface) is looked up among the
    // box's interfaces each time; the reason it is not there yet is logged
    // when it changes. While the device runs, a watch looks at the place's
    // address: when it moved (a DHCP lease after the link-local start, a
    // new lease after a replug: alex-nb 11.12.2026, dasio#287), the device
    // stops and the service ends with an error, so the SCM's recovery
    // action starts it again on the new address (a fresh process, as a
    // parked bridge driver does).
    let result = {
        let mut found = None;
        let mut said: Option<String> = None;
        let waiting_since = std::time::Instant::now();
        let held = || match crate::place::address(
            &args.place,
            waiting_since.elapsed() >= crate::place::LINK_LOCAL_AFTER,
        ) {
            Ok(ip) => {
                found = Some(ip);
                address_held(std::net::IpAddr::V4(ip))
            }
            Err(e) => {
                if said.as_deref() != Some(e.as_str()) {
                    warn!(%e, "the device's address is not on this box yet");
                    said = Some(e);
                }
                false
            }
        };
        if !wait_for_address(held, &stop, std::thread::sleep) {
            info!("service stopped before the address came");
            if let Err(e) = h.set_service_status(status(ServiceState::Stopped, 0, Duration::ZERO)) {
                error!(%e, "Stopped not reported");
            }
            return;
        }
        let Some(ip) = found else {
            // wait_for_address returns true only after `held` said so, which
            // set `found`.
            error!("the device's address was held but not recorded");
            if let Err(e) = h.set_service_status(status(ServiceState::Stopped, 1, Duration::ZERO)) {
                error!(%e, "Stopped not reported");
            }
            return;
        };
        info!(%ip, place = ?args.place, "the device's address");
        if ip.is_link_local() {
            warn!(%ip, "the device runs on a link-local address: no DHCP lease came (a network without DHCP, or a DHCP server down); it restarts on a lease when one comes");
        }
        let run_stop = Arc::new(AtomicBool::new(false));
        let moved: Arc<OnceLock<Moved>> = Arc::new(OnceLock::new());
        let watch = {
            let (stop, run_stop, moved, place) = (
                Arc::clone(&stop),
                Arc::clone(&run_stop),
                Arc::clone(&moved),
                args.place.clone(),
            );
            std::thread::spawn(move || {
                // A panic here would leave the service deaf to a Stop: the
                // device is stopped and the run ends with an error then.
                let watched = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    let mut said: Option<String> = None;
                    while !run_stop.load(Ordering::Acquire) {
                        if stop.load(Ordering::Acquire) {
                            break;
                        }
                        match dstack::host::interfaces() {
                            Ok(addrs) => {
                                said = None;
                                if let Some(to) = crate::place::moved_to(&place, ip, &addrs) {
                                    warn!(from = %ip, %to, "the device's address moved: the device stops for a restart on the new one");
                                    let _ = moved.set(Moved::To(to));
                                    break;
                                }
                            }
                            Err(e) => {
                                let e = e.to_string();
                                if said.as_deref() != Some(e.as_str()) {
                                    warn!(%e, "the address watch could not read the box's interfaces");
                                    said = Some(e);
                                }
                            }
                        }
                        std::thread::sleep(super::ADDRESS_POLL);
                    }
                }));
                if watched.is_err() {
                    let _ = moved.set(Moved::WatchDied);
                }
                run_stop.store(true, Ordering::Release);
            })
        };
        let result = crate::run::run(
            args.instance,
            args.config.clone(),
            ip,
            args.clock,
            args.tuning,
            Arc::clone(&run_stop),
        );
        run_stop.store(true, Ordering::Release);
        if watch.join().is_err() {
            error!("the address watch panicked");
        }
        match moved.get() {
            Some(Moved::To(to)) if !stop.load(Ordering::Acquire) => Err(format!(
                "the device's address moved from {ip} to {to}: the service ends for the SCM to start it on the new one (the run ended {result:?})"
            )),
            Some(Moved::WatchDied) if !stop.load(Ordering::Acquire) => Err(format!(
                "the address watch panicked: the device stopped (the run ended {result:?})"
            )),
            _ => result,
        }
    };
    let code = exit_code(&result);
    match &result {
        Ok(()) => info!("service stopped"),
        Err(e) => error!(%e, code, "the device ended with an error"),
    }
    if let Err(e) = h.set_service_status(status(ServiceState::Stopped, code, Duration::ZERO)) {
        error!(%e, "Stopped not reported");
    }
}
