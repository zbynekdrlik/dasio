//! The PC's network interfaces and their link state, for `single_nic`
//! (dasio#26): iphlpapi's `GetIfTable2`, one row per NDIS interface.

use windows_sys::Win32::NetworkManagement::IpHelper::{
    FreeMibTable, GetIfTable2, MIB_IF_ROW2, MIB_IF_TABLE2,
};
use windows_sys::Win32::NetworkManagement::Ndis::IfOperStatusUp;
use windows_sys::core::GUID;

use super::super::single_nic::Link;

/// `MIB_IF_ROW2.InterfaceAndOperStatusFlags` bits (C bit fields, first
/// declared = lowest bit): HardwareInterface, FilterInterface,
/// ConnectorPresent, ...
const FILTER_INTERFACE: u8 = 1 << 1;
const CONNECTOR_PRESENT: u8 = 1 << 2;

/// A GUID as Windows writes a NetCfgInstanceId: `{XXXXXXXX-XXXX-...}`.
pub fn guid_text(g: &GUID) -> String {
    let d = g.data4;
    format!(
        "{{{:08X}-{:04X}-{:04X}-{:02X}{:02X}-{:02X}{:02X}{:02X}{:02X}{:02X}{:02X}}}",
        g.data1, g.data2, g.data3, d[0], d[1], d[2], d[3], d[4], d[5], d[6], d[7]
    )
}

/// A NUL-terminated (or full) UTF-16 buffer as text.
fn text(w: &[u16]) -> String {
    let end = w.iter().position(|&c| c == 0).unwrap_or(w.len());
    String::from_utf16_lossy(&w[..end])
}

/// Every interface but a filter driver's, hidden ones included: its GUID,
/// name, description, whether it is physical (a connector present, as
/// `Get-NetAdapter -Physical -IncludeHidden` lists) and up (`OperStatus`
/// up).
pub fn read() -> Result<Vec<Link>, String> {
    rows(|row| Link {
        guid: guid_text(&row.InterfaceGuid),
        name: text(&row.Alias),
        description: text(&row.Description),
        physical: row.InterfaceAndOperStatusFlags._bitfield & CONNECTOR_PRESENT != 0,
        up: row.OperStatus == IfOperStatusUp,
    })
}

/// An interface by its index (dasio#298).
pub struct Iface {
    pub if_index: u32,
    pub name: String,
    /// IANA's interface type (6 Ethernet, 71 Wi-Fi).
    pub kind: u32,
}

/// The same interfaces by index.
pub fn by_index() -> Result<Vec<Iface>, String> {
    rows(|row| Iface {
        if_index: row.InterfaceIndex,
        name: text(&row.Alias),
        kind: row.Type,
    })
}

/// The index of the interface whose GUID `is` the wanted one (dasio#396).
pub fn index_of(is: impl Fn(&str) -> bool) -> Result<Option<u32>, String> {
    let all = rows(|row| (guid_text(&row.InterfaceGuid), row.InterfaceIndex))?;
    Ok(all.into_iter().find(|(g, _)| is(g)).map(|(_, i)| i))
}

/// `read` of every interface row but a filter driver's.
fn rows<T>(read: impl Fn(&MIB_IF_ROW2) -> T) -> Result<Vec<T>, String> {
    let mut table: *mut MIB_IF_TABLE2 = std::ptr::null_mut();
    // SAFETY: a writable pointer; the call allocates the table, freed below.
    let r = unsafe { GetIfTable2(&mut table) };
    if r != 0 {
        return Err(format!(
            "GetIfTable2: {}",
            std::io::Error::from_raw_os_error(r as i32)
        ));
    }
    if table.is_null() {
        return Err("GetIfTable2: no table".into());
    }
    // SAFETY: the table the call returned: `Table` is a C flexible array
    // holding `NumEntries` rows in a row, so the rows are reached through a
    // raw pointer to its start, never through the one-row Rust array.
    let rows = unsafe {
        let first = std::ptr::addr_of!((*table).Table).cast::<MIB_IF_ROW2>();
        std::slice::from_raw_parts(first, (*table).NumEntries as usize)
    };
    let links = rows
        .iter()
        .filter(|row| row.InterfaceAndOperStatusFlags._bitfield & FILTER_INTERFACE == 0)
        .map(read)
        .collect();
    // SAFETY: the table GetIfTable2 allocated, freed once, rows no longer used.
    unsafe { FreeMibTable(table.cast()) };
    Ok(links)
}
