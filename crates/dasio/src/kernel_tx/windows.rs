//! The filter's control device: opened once at start, one
//! `DeviceIoControl` per TX tick.

use std::io;
use std::net::Ipv4Addr;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use tracing::{debug, info, warn};

use windows_sys::Win32::Foundation::{
    CloseHandle, GENERIC_READ, GENERIC_WRITE, HANDLE, INVALID_HANDLE_VALUE,
};
use windows_sys::Win32::NetworkManagement::IpHelper::{
    ConvertInterfaceIndexToLuid, ConvertInterfaceLuidToGuid, FreeMibTable, GAA_FLAG_SKIP_ANYCAST,
    GAA_FLAG_SKIP_DNS_SERVER, GAA_FLAG_SKIP_MULTICAST, GetAdaptersAddresses, GetIfStackTable,
    IP_ADAPTER_ADDRESSES_LH, MIB_IFSTACK_ROW, MIB_IFSTACK_TABLE,
};
use windows_sys::Win32::NetworkManagement::Ndis::NET_LUID_LH;
use windows_sys::Win32::Networking::WinSock::{AF_INET, SOCKADDR_IN};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
};
use windows_sys::Win32::System::IO::DeviceIoControl;

use dstack::media::bypass::FrameSender;

use super::{
    DEVICE_PATH, HEADER, IOCTL_DASIO_KTX_STATUS, IOCTL_DASIO_RXD_STATUS, IOCTL_DASIO_TX_SEND,
    IOCTL_DASIO_TX_TAG_STATUS, KtxStatus, MAX_FRAME, MAX_RXD_FIELDS, MAX_STATUS_FIELDS,
    MAX_STATUS_RECORDS, Relookup, StatusWatch, TAG_FIELDS, TxRoute, below, inserts_tags, mark,
    pack, parse_status, parse_tagging, route, vlan_of,
};

/// Set while the filter is found unbound from the device's adapter after
/// the start: the run loop ends the device (dasio#125, never a silent UDP
/// fallback); the SCM restarts it, and its start checks the binding.
static UNBOUND: AtomicBool = AtomicBool::new(false);
/// The filter's last 10 s window for this adapter: frames that went to the
/// socket and frames the NIC refused (the tray's TX part, dasio#125).
static WINDOW_NO_SLOT: AtomicU64 = AtomicU64::new(0);
static WINDOW_FAILED: AtomicU64 = AtomicU64::new(0);

/// The last window's frames to the socket and frames refused.
pub fn window() -> (u64, u64) {
    (
        WINDOW_NO_SLOT.load(Ordering::Relaxed),
        WINDOW_FAILED.load(Ordering::Relaxed),
    )
}

/// Whether the filter was found unbound from the device's adapter.
pub fn unbound() -> bool {
    UNBOUND.load(Ordering::Relaxed)
}

/// The reply to a status IOCTL, at most `len` bytes.
fn ask(handle: HANDLE, code: u32, len: usize) -> io::Result<Vec<u8>> {
    let mut reply = vec![0u8; len];
    let mut returned: u32 = 0;
    // SAFETY: a handle the caller keeps open; the output buffer outlives
    // the synchronous call.
    let ok = unsafe {
        DeviceIoControl(
            handle,
            code,
            std::ptr::null(),
            0,
            reply.as_mut_ptr().cast(),
            reply.len() as u32,
            &mut returned,
            std::ptr::null_mut(),
        )
    };
    if ok == 0 {
        return Err(io::Error::last_os_error());
    }
    reply.truncate(returned as usize);
    Ok(reply)
}

/// The filter's status records (one per bound adapter).
fn read_status(handle: HANDLE) -> io::Result<Vec<KtxStatus>> {
    let len = MAX_STATUS_RECORDS * MAX_STATUS_FIELDS * 8;
    ask(handle, IOCTL_DASIO_KTX_STATUS, len).map(|r| parse_status(&r))
}

/// The adapters whose filter tags media frames (none: an older filter).
fn read_tagging(handle: HANDLE) -> io::Result<Vec<u32>> {
    let len = MAX_STATUS_RECORDS * TAG_FIELDS * 8;
    ask(handle, IOCTL_DASIO_TX_TAG_STATUS, len).map(|r| parse_tagging(&r))
}

/// Win32 `ERROR_NOT_FOUND`: the filter's STATUS_NOT_FOUND, no bound
/// adapter with the input's IfIndex.
const ERROR_NOT_FOUND: i32 = 1168;

const STATE_BOUND: u8 = 0;
const STATE_UNBOUND: u8 = 1;
const STATE_NO_ADAPTER: u8 = 2;

/// How often the adapter thread reads the filter's media-TX counters.
const STATUS_EVERY: Duration = Duration::from_secs(10);
/// A clean window is logged once a minute; a window with frames on the
/// socket or lost logs at once.
const STATUS_QUIET_EVERY: u32 = 6;

/// The adapter kernel TX sends on. The TX thread only reads the route
/// and flags a miss; the `kernel-tx-adapter` thread looks the adapter up
/// again, logs each change of state once, and reads the filter's counters
/// for it (dasio#27 A124).
struct Adapter {
    /// The device handle (`KernelTx` closes it only after this thread
    /// ended).
    handle: usize,
    ip: Ipv4Addr,
    /// The [`TxRoute`] as one word ([`route_word`]): the tag and the
    /// IfIndex always belong together.
    route: AtomicU64,
    lost: AtomicBool,
    stop: AtomicBool,
    state: AtomicU8,
}

/// A route as one word: the tag above the IfIndex.
fn route_word(r: TxRoute) -> u64 {
    (u64::from(r.tag) << 32) | u64::from(r.if_index)
}

impl Adapter {
    /// Where the next batch goes.
    fn route(&self) -> TxRoute {
        let w = self.route.load(Ordering::Relaxed);
        TxRoute {
            if_index: w as u32,
            tag: (w >> 32) as u16,
        }
    }

    fn watch(&self) {
        let since = Instant::now();
        let mut gate = Relookup::default();
        let mut counters = StatusWatch::default();
        let mut next_status = Instant::now() + STATUS_EVERY;
        let mut quiet: u32 = 0;
        while !self.stop.load(Ordering::Relaxed) {
            std::thread::sleep(Duration::from_millis(100));
            if Instant::now() >= next_status {
                next_status += STATUS_EVERY;
                self.counters(&mut counters, &mut quiet);
            }
            if !self.lost.load(Ordering::Relaxed) {
                continue;
            }
            if !gate.due(since.elapsed().as_millis() as u64) {
                continue;
            }
            self.lost.store(false, Ordering::Relaxed);
            let old = self.route();
            let state = match find_route(self.handle as HANDLE, self.ip) {
                Ok(new) => {
                    // The same route: the filter is bound there again (the
                    // rule needs its binding), the next send goes through.
                    if new != old {
                        self.route.store(route_word(new), Ordering::Relaxed);
                        info!(
                            old = old.if_index,
                            new = new.if_index,
                            old_vlan = old.tag,
                            vlan = new.tag,
                            ip = %self.ip,
                            "kernel TX: the adapter came back on another route"
                        );
                    }
                    STATE_BOUND
                }
                Err(NoRoute::NoAdapter) => STATE_NO_ADAPTER,
                Err(NoRoute::Refused(e)) => {
                    warn!(error = %e, "kernel TX: no route through the filter");
                    STATE_UNBOUND
                }
                Err(NoRoute::Unread(e)) => {
                    // Not known, so nothing is decided: asked again.
                    warn!(error = %e, "kernel TX: the route could not be read, trying again");
                    self.lost.store(true, Ordering::Relaxed);
                    continue;
                }
            };
            UNBOUND.store(state == STATE_UNBOUND, Ordering::Relaxed);
            if self.state.swap(state, Ordering::Relaxed) != state {
                match state {
                    STATE_UNBOUND => warn!(
                        if_index = old.if_index,
                        vlan = old.tag,
                        ip = %self.ip,
                        "kernel TX: the filter is not bound to the adapter: the device ends (dasio#125)"
                    ),
                    STATE_NO_ADAPTER => warn!(
                        ip = %self.ip,
                        "kernel TX: no adapter holds the device's address: audio TX is on the UDP sockets"
                    ),
                    _ => {}
                }
            }
        }
    }

    /// Reads the filter's status and logs this adapter's media-TX window.
    fn counters(&self, watch: &mut StatusWatch, quiet: &mut u32) {
        let reply = match read_status(self.handle as HANDLE) {
            Ok(r) => r,
            Err(e) => {
                debug!(error = %e, "kernel TX: the filter's status could not be read");
                return;
            }
        };
        let TxRoute { if_index, tag } = self.route();
        // A VLAN adapter can change over a NIC that stays, and no send fails
        // then: the route is checked again here (dasio#151).
        if tag != 0
            && !matches!(find_route(self.handle as HANDLE, self.ip), Ok(now) if now == self.route())
        {
            self.lost.store(true, Ordering::Relaxed);
        }
        let Some(r) = watch.step(&reply, if_index) else {
            return;
        };
        WINDOW_NO_SLOT.store(r.no_slot, Ordering::Relaxed);
        WINDOW_FAILED.store(r.failed, Ordering::Relaxed);
        if r.bad() {
            *quiet = 0;
            warn!(
                if_index,
                vlan = tag,
                frames = r.frames,
                no_slot = r.no_slot,
                failed = r.failed,
                fail_events = r.fail_events,
                no_slot_events = r.no_slot_events,
                last_no_slot_ms_ago = ?r.last_no_slot_ago_ms,
                last_fail_ms_ago = ?r.last_fail_ago_ms,
                max_out = r.max_out,
                tx_max_out = r.tx_max_out,
                last_fail_status = format_args!("{:#x}", r.last_fail_status),
                "kernel TX: frames went to the socket (no_slot) or the NIC refused them (failed) in the last 10 s"
            );
            return;
        }
        *quiet += 1;
        if *quiet >= STATUS_QUIET_EVERY {
            *quiet = 0;
            info!(
                if_index,
                vlan = tag,
                frames = r.frames,
                max_out = r.max_out,
                tx_max_out = r.tx_max_out,
                out = r.out,
                "kernel TX: the filter took every frame, none failed (last 10 s)"
            );
        }
    }
}

/// Frames one batch carries at most: a TX tick sends one packet per slot.
pub const MAX_BATCH: usize = 64;

/// The open device and the adapter it sends on.
pub struct KernelTx {
    handle: HANDLE,
    adapter: Arc<Adapter>,
    /// The adapter thread, joined before the handle closes.
    thread: Mutex<Option<std::thread::JoinHandle<()>>>,
    /// The batch's input, sized once ([`MAX_BATCH`] full frames); only
    /// the TX thread sends, so the lock is never contended.
    buf: Mutex<Vec<u8>>,
}

// SAFETY: the handle is a kernel object handle, usable from any thread;
// the buffer is behind a lock.
unsafe impl Send for KernelTx {}
unsafe impl Sync for KernelTx {}

impl KernelTx {
    /// Opens the filter's device for the adapter that holds `ip`.
    pub fn open(ip: Ipv4Addr) -> io::Result<KernelTx> {
        // Named before the filter: an address no adapter holds.
        adapter_of(ip).map_err(|e| e.named(ip))?;
        let handle = open_device()?;
        // The filter must carry this adapter's frames, not only be installed.
        let route = match find_route(handle, ip) {
            Ok(r) => r,
            Err(e) => {
                // SAFETY: opened just above, closed once.
                unsafe { CloseHandle(handle) };
                return Err(e.named(ip));
            }
        };
        UNBOUND.store(false, Ordering::Relaxed);
        let adapter = Arc::new(Adapter {
            handle: handle as usize,
            ip,
            route: AtomicU64::new(route_word(route)),
            lost: AtomicBool::new(false),
            stop: AtomicBool::new(false),
            state: AtomicU8::new(STATE_BOUND),
        });
        let watcher = Arc::clone(&adapter);
        let thread = match std::thread::Builder::new()
            .name("kernel-tx-adapter".into())
            .spawn(move || watcher.watch())
        {
            Ok(t) => t,
            Err(e) => {
                // SAFETY: opened just above, closed once.
                unsafe { CloseHandle(handle) };
                return Err(e);
            }
        };
        Ok(KernelTx {
            handle,
            adapter,
            thread: Mutex::new(Some(thread)),
            buf: Mutex::new(Vec::with_capacity(HEADER + MAX_BATCH * (2 + MAX_FRAME))),
        })
    }

    /// The adapter the frames go out on and their VLAN tag (0 = untagged).
    pub fn route(&self) -> TxRoute {
        self.adapter.route()
    }

    /// Sends `frames` and returns how many the filter took, in order.
    pub fn send_batch(&self, frames: &[&[u8]]) -> io::Result<u32> {
        let Ok(mut buf) = self.buf.try_lock() else {
            return Err(io::Error::from(io::ErrorKind::WouldBlock));
        };
        let TxRoute { if_index, tag } = self.route();
        pack(frames, if_index, tag, &mut buf)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidInput, format!("{e:?}")))?;
        let mut accepted: u32 = 0;
        let mut returned: u32 = 0;
        // SAFETY: the input and the output outlive the synchronous call,
        // which reads `buf.len()` bytes and writes at most 4.
        let ok = unsafe {
            DeviceIoControl(
                self.handle,
                IOCTL_DASIO_TX_SEND,
                buf.as_ptr().cast(),
                buf.len() as u32,
                (&raw mut accepted).cast(),
                std::mem::size_of::<u32>() as u32,
                &mut returned,
                std::ptr::null_mut(),
            )
        };
        if ok == 0 {
            let e = io::Error::last_os_error();
            drop(buf);
            if e.raw_os_error() == Some(ERROR_NOT_FOUND) {
                // Looked up off the TX thread (it must not block).
                self.adapter.lost.store(true, Ordering::Relaxed);
            }
            return Err(e);
        }
        // Bound again: a later loss warns again.
        if self.adapter.state.load(Ordering::Relaxed) != STATE_BOUND {
            self.adapter.state.store(STATE_BOUND, Ordering::Relaxed);
        }
        Ok(accepted)
    }
}

impl FrameSender for KernelTx {
    fn send(&self, frames: &[&[u8]], sent: &mut [bool]) -> io::Result<()> {
        let accepted = self.send_batch(frames)?;
        mark(accepted, sent);
        Ok(())
    }
}

impl Drop for KernelTx {
    fn drop(&mut self) {
        self.adapter.stop.store(true, Ordering::Relaxed);
        // The thread reads the status on this handle: let it end first
        // (it checks `stop` every 100 ms).
        if let Some(t) = self.thread.get_mut().ok().and_then(Option::take) {
            let _ = t.join();
        }
        // SAFETY: the handle was opened by `open` and is closed once.
        unsafe { CloseHandle(self.handle) };
    }
}

/// Opens the filter's control device.
fn open_device() -> io::Result<HANDLE> {
    let path: Vec<u16> = DEVICE_PATH.encode_utf16().chain(Some(0)).collect();
    // SAFETY: a NUL-terminated path; the result is checked.
    let handle = unsafe {
        CreateFileW(
            path.as_ptr(),
            GENERIC_READ | GENERIC_WRITE,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            std::ptr::null(),
            OPEN_EXISTING,
            0,
            std::ptr::null_mut(),
        )
    };
    if handle == INVALID_HANDLE_VALUE {
        return Err(io::Error::last_os_error());
    }
    Ok(handle)
}

/// The filter's `DASIO_RXD_STATUS` records as they come; `Ok(None)` when
/// there is no filter on this PC or it does not run.
pub fn rxd_status() -> io::Result<Option<Vec<u8>>> {
    let handle = match open_device() {
        Ok(h) => h,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    };
    let len = MAX_STATUS_RECORDS * MAX_RXD_FIELDS * 8;
    let reply = ask(handle, IOCTL_DASIO_RXD_STATUS, len);
    // SAFETY: opened just above, closed once.
    unsafe { CloseHandle(handle) };
    reply.map(Some)
}

/// Where a device on `ip` would send now (`dasio tx-nic`, the installer's
/// check): the start's own rule, with nothing started.
pub fn route_of(ip: Ipv4Addr) -> io::Result<TxRoute> {
    let handle = open_device()?;
    let found = find_route(handle, ip).map_err(|e| e.named(ip));
    // SAFETY: opened just above, closed once.
    unsafe { CloseHandle(handle) };
    found
}

/// Why frames from an address have no route now.
enum NoRoute {
    /// No adapter holds the address.
    NoAdapter,
    /// The rule refuses: the filter or the VLAN setting is not there.
    Refused(String),
    /// Windows or the filter could not be read.
    Unread(String),
}

impl NoRoute {
    /// The error a start reports for `ip`.
    fn named(self, ip: Ipv4Addr) -> io::Error {
        match self {
            NoRoute::NoAdapter => {
                io::Error::new(io::ErrorKind::NotFound, format!("no adapter holds {ip}"))
            }
            NoRoute::Refused(e) | NoRoute::Unread(e) => io::Error::other(format!("{ip}: {e}")),
        }
    }
}

/// Where frames from `ip` go now: the adapter holding it, its VLAN ID, the
/// adapters below it and the filter's bindings ([`route`]); for a tagged
/// route the NIC must insert tags ([`inserts_tags`]).
fn find_route(handle: HANDLE, ip: Ipv4Addr) -> Result<TxRoute, NoRoute> {
    use crate::pc_profile::windows::nic_value;
    let unread = |what: &str, e: &dyn std::fmt::Display| NoRoute::Unread(format!("{what}: {e}"));
    let (dante, guid) = adapter_of(ip)?;
    let vlan = vlan_id(&guid)?;
    let reply = read_status(handle).map_err(|e| unread("the filter's status", &e))?;
    let tagging = read_tagging(handle).map_err(|e| unread("the filter's tag status", &e))?;
    let stack = interface_stack().map_err(|e| unread("the interface stack", &e))?;
    let found =
        route(dante, vlan, &below(dante, &stack), &reply, &tagging).map_err(NoRoute::Refused)?;
    if found.tag != 0 {
        let nic = guid_of(found.if_index).map_err(|e| unread("the NIC's GUID", &e))?;
        let setting = nic_value(&nic, "*PriorityVLANTag")
            .map_err(|e| unread("the NIC's VLAN setting", &e))?;
        inserts_tags(setting.as_ref()).map_err(NoRoute::Refused)?;
    }
    Ok(found)
}

/// The VLAN ID of the adapter `guid` (0: none).
fn vlan_id(guid: &str) -> Result<u16, NoRoute> {
    let value = crate::pc_profile::windows::nic_value(guid, "VlanID")
        .map_err(|e| NoRoute::Unread(format!("the adapter's VLAN ID: {e}")))?;
    vlan_of(value.as_ref()).map_err(NoRoute::Refused)
}

/// The adapter holding `ip`: its IfIndex and its VLAN ID, as the route
/// reads them (the PC profile's networks, dasio#298).
pub(crate) fn dante_adapter(ip: Ipv4Addr) -> Result<(u32, Result<u16, String>), String> {
    let (if_index, guid) = adapter_of(ip).map_err(|e| e.named(ip).to_string())?;
    Ok((
        if_index,
        vlan_id(&guid).map_err(|e| e.named(ip).to_string()),
    ))
}

/// The GUID (`{...}`) of the adapter `if_index`.
fn guid_of(if_index: u32) -> io::Result<String> {
    let mut luid = NET_LUID_LH { Value: 0 };
    let mut g = windows_sys::core::GUID::from_u128(0);
    // SAFETY: each call fills the variable it is given.
    let r = unsafe {
        match ConvertInterfaceIndexToLuid(if_index, &mut luid) {
            0 => ConvertInterfaceLuidToGuid(&luid, &mut g),
            e => e,
        }
    };
    if r != 0 {
        return Err(io::Error::from_raw_os_error(r as i32));
    }
    let d = g.data4;
    Ok(format!(
        "{{{:08X}-{:04X}-{:04X}-{:02X}{:02X}-{:02X}{:02X}{:02X}{:02X}{:02X}{:02X}}}",
        g.data1, g.data2, g.data3, d[0], d[1], d[2], d[3], d[4], d[5], d[6], d[7]
    ))
}

/// Windows' interface stack: pairs of higher and lower IfIndex.
fn interface_stack() -> io::Result<Vec<(u32, u32)>> {
    let mut table: *mut MIB_IFSTACK_TABLE = std::ptr::null_mut();
    // SAFETY: the call allocates the table; freed below.
    let r = unsafe { GetIfStackTable(&mut table) };
    if r != 0 {
        return Err(io::Error::from_raw_os_error(r as i32));
    }
    // SAFETY: a table of `NumEntries` rows the call filled; the rows'
    // pointer comes from the table's, so it covers all of them.
    let stack = unsafe {
        let rows = (&raw const (*table).Table).cast::<MIB_IFSTACK_ROW>();
        std::slice::from_raw_parts(rows, (*table).NumEntries as usize)
            .iter()
            .map(|r| (r.HigherLayerInterfaceIndex, r.LowerLayerInterfaceIndex))
            .collect()
    };
    // SAFETY: allocated by GetIfStackTable, freed once.
    unsafe { FreeMibTable(table.cast()) };
    Ok(stack)
}

/// The IfIndex and the GUID (`{...}`) of the adapter with the unicast
/// address `ip`.
fn adapter_of(ip: Ipv4Addr) -> Result<(u32, String), NoRoute> {
    let mut size: u32 = 16 * 1024;
    loop {
        let mut mem = vec![0u64; (size as usize).div_ceil(8)];
        let first = mem.as_mut_ptr().cast::<IP_ADAPTER_ADDRESSES_LH>();
        // SAFETY: `mem` holds `size` bytes, 8-byte aligned; the call
        // writes at most that and says how much it needs otherwise.
        let r = unsafe {
            GetAdaptersAddresses(
                u32::from(AF_INET),
                GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST | GAA_FLAG_SKIP_DNS_SERVER,
                std::ptr::null(),
                first,
                &mut size,
            )
        };
        const ERROR_BUFFER_OVERFLOW: u32 = 111;
        if r == ERROR_BUFFER_OVERFLOW {
            continue;
        }
        if r != 0 {
            return Err(NoRoute::Unread(format!(
                "the adapters' addresses: {}",
                io::Error::from_raw_os_error(r as i32)
            )));
        }
        let mut a = first;
        while !a.is_null() {
            // SAFETY: a list the call built inside `mem`, which lives on.
            let ad = unsafe { &*a };
            let mut u = ad.FirstUnicastAddress;
            while !u.is_null() {
                // SAFETY: as above.
                let ua = unsafe { &*u };
                let sa = ua.Address.lpSockaddr;
                // SAFETY: an AF_INET address is a SOCKADDR_IN.
                if !sa.is_null() && unsafe { (*sa).sa_family } == AF_INET {
                    let sin = unsafe { &*sa.cast::<SOCKADDR_IN>() };
                    // SAFETY: the union's IPv4 view.
                    let addr = Ipv4Addr::from(u32::from_be(unsafe { sin.sin_addr.S_un.S_addr }));
                    if addr == ip {
                        // SAFETY: the IfIndex view of the anonymous union;
                        // AdapterName is a NUL-terminated string in `mem`.
                        return Ok(unsafe {
                            (
                                ad.Anonymous1.Anonymous.IfIndex,
                                std::ffi::CStr::from_ptr(ad.AdapterName.cast())
                                    .to_string_lossy()
                                    .into_owned(),
                            )
                        });
                    }
                }
                u = ua.Next;
            }
            a = ad.Next;
        }
        return Err(NoRoute::NoAdapter);
    }
}
