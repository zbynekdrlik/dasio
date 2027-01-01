//! Asks the running filter and reads the card driver's file for
//! [`card_threads`](super::super::card_threads) (dasio#396).

use super::super::Value;
use super::super::card_threads::{Card, image_path, names_netadaptercx, parse_wanted};
use crate::kernel_tx::windows::rxd_status;

/// The Dante card on the driver `service`; `Ok(None)` without one, or
/// without a running filter.
pub fn read(service: Option<&str>) -> Result<Option<Card>, String> {
    let Some(driver) = service else {
        return Ok(None);
    };
    let Some(reply) = rxd_status().map_err(|e| format!("the filter: {e}"))? else {
        return Ok(None);
    };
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
        wanted: parse_wanted(&reply),
    }))
}
