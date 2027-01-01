//! Asks the running filter and reads the card driver's file for
//! [`card_threads`](super::super::card_threads) (dasio#396).

use super::super::Value;
use super::super::card_threads::{Card, filter_on, image_path, names_netadaptercx, steered_cpu};
use super::super::power::ACTIVE;
use super::super::single_nic::same_guid;
use super::links;
use crate::kernel_tx::windows::rxd_status;

/// The Dante card `guid` on the driver `service`; `Ok(None)` without one,
/// or without a running filter.
pub fn read(guid: Option<&str>, service: Option<&str>) -> Result<Option<Card>, String> {
    let (Some(guid), Some(driver)) = (guid, service) else {
        return Ok(None);
    };
    let Some(reply) = rxd_status().map_err(|e| format!("the filter: {e}"))? else {
        return Ok(None);
    };
    let Some(if_index) = links::index_of(|g| same_guid(g, guid))? else {
        return Ok(None);
    };
    let (filter, rxd_cpu) = filter_on(&reply, if_index).map_err(|e| format!("the filter: {e}"))?;
    let key = format!(r"SYSTEM\CurrentControlSet\Services\{driver}");
    let image = match super::read(&key, "ImagePath")? {
        Some(Value::String(path)) => path,
        other => return Err(format!("the driver {driver}'s path reads {other:?}")),
    };
    let path = image_path(&image, &super::system_root()?);
    let file = std::fs::read(&path).map_err(|e| format!("{path}: {e}"))?;
    Ok(Some(Card {
        driver: driver.to_string(),
        cx: names_netadaptercx(&file),
        filter,
        rxd_cpu,
        irq_cpu: irq_cpu()?,
    }))
}

/// The interrupt steering of the active power plan (`SUB_INTSTEER MODE`).
fn irq_cpu() -> Result<Option<u32>, String> {
    const SCHEMES: &str = r"SYSTEM\CurrentControlSet\Control\Power\User\PowerSchemes";
    const MODE: &str = r"48672f38-7a9a-4bb2-8bf8-3d85be19de4e\2bfc24f9-5ea2-4801-8213-3dbae01aa39d";
    let Some(Value::String(plan)) = super::read(SCHEMES, ACTIVE)? else {
        return Ok(None);
    };
    let mode = |name| match super::read(&format!(r"{SCHEMES}\{plan}\{MODE}"), name)? {
        Some(Value::Dword(n)) => Ok::<_, String>(Some(n)),
        _ => Ok(None),
    };
    Ok(steered_cpu(
        mode("ACSettingIndex")?,
        mode("DCSettingIndex")?,
    ))
}
