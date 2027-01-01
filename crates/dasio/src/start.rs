//! The start of an instance's device, the same on Windows and on Linux:
//! its config with the control ports it may use, and the device prepared
//! on its address. What a computer adds (its CPUs, dasio's NDIS filter) is
//! [`crate::pc`]'s.

use std::sync::Arc;

use dstack::daemon::Place;
use dstack::daemon::media::Media;
use dstack::host;
use dstack::media::source::Source;
use tracing::{info, warn};

/// A prepared device: its config and sockets, its media, and its TX
/// channels, each fed by the pump or the TX fill.
pub type Ready = (host::Prepared, Arc<Media>, Vec<usize>);

/// `cfg` prepared on `ip` with the media clock from `clock`; the device
/// serves from [`host::Prepared::start`] on.
pub fn prepare(
    cfg: dstack::device::DeviceConfig,
    ip: std::net::Ipv4Addr,
    clock: host::ClockSource,
) -> Result<Ready, String> {
    let engine_tx: Vec<usize> = (0..cfg.tx.len()).collect();
    if clock == host::ClockSource::System {
        warn!(
            ?clock,
            "test clock: PTP time is this machine's clock, not the network's"
        );
    }
    // The config as read above, its slot included (Windows has no control
    // socket: none).
    let prepared = host::prepare_config(cfg, &Place::Ip(ip), None, &engine_tx, clock)
        .map_err(|e| e.to_string())?;
    let media = prepared.media();
    for &tx in &engine_tx {
        media.tx.set_source(tx, Source::Engine);
    }
    Ok((prepared, media, engine_tx))
}

/// The device config at `path`, its control ports and process id from the
/// slot it had last time or the first free one on `ip` when it names none ([`crate::place::device_config`]
/// with dstack's `slots::pick`, the rule dsend and dlisten use, dasio#89),
/// and the instance's kind ([`crate::kind`], dasio#106).
pub fn device_config(
    path: &std::path::Path,
    ip: std::net::Ipv4Addr,
) -> Result<(dstack::device::DeviceConfig, crate::kind::Kind), String> {
    use crate::place::{Slot, SlotFrom};
    let shown = path.display();
    let text = std::fs::read_to_string(path).map_err(|e| format!("{shown}: {e}"))?;
    let kind = crate::kind::kind(&text).map_err(|e| format!("{shown}: {e}"))?;
    let (cfg, from) = crate::place::device_config(&text, |state| {
        match dlink::slots::pick(&Place::Ip(ip), state, None, None) {
            (Some(p), Some(k)) => Some(Slot {
                arc: p.arc,
                cmc: p.cmc,
                flows: p.flows,
                process_id: k,
            }),
            _ => None,
        }
    })
    .map_err(|e| format!("{shown}: {e}"))?;
    let (arc, cmc, flows, process_id) =
        (cfg.arc_port, cfg.cmc_port, cfg.flows_port, cfg.process_id);
    match from {
        SlotFrom::Config => info!(
            arc,
            cmc, flows, process_id, "the device's control ports: from its config"
        ),
        SlotFrom::Picked => info!(
            arc,
            cmc,
            flows,
            process_id,
            "the device's control ports: the set it had last time, else the first free on its address"
        ),
        SlotFrom::Defaults => warn!(
            arc,
            cmc,
            flows,
            process_id,
            "the device's control ports: no slot free on its address, the stack's defaults"
        ),
    }
    Ok((cfg, kind))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_config_without_ports_gets_the_set_its_device_had_last_time() {
        let dir = std::env::temp_dir().join(format!("dasio-start-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let state = dir.join("state.toml");
        std::fs::write(state.with_extension("slot"), "11\n").unwrap();
        let path = dir.join("device.toml");
        let text = format!(
            "name = \"start-test\"\nmanufacturer = \"dasio\"\nmodel = \"dasio\"\n\
             sample_rate = 96000\nencoding = 24\nlatency_ns = 1000000\n\
             state_file = {state:?}\nrx = [\"RX 1\"]\ntx = [\"TX 1\"]\n"
        );
        std::fs::write(&path, text).unwrap();
        let (cfg, kind) = device_config(&path, std::net::Ipv4Addr::LOCALHOST).unwrap();
        assert_eq!(
            (cfg.arc_port, cfg.cmc_port, cfg.flows_port, cfg.process_id),
            (4451, 8811, 4466, 11)
        );
        assert!(matches!(kind, crate::kind::Kind::Daw));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
