//! The PC profile (dasio#5, owner 4.11.2026): the Windows settings a PC
//! must keep for dasio, declared once in a private TOML file on the PC
//! (`C:\ProgramData\dasio\pc-profile.toml`, site data, never in the repo),
//! so a Windows upgrade or a reinstall never means finding them again.
//! The service checks it at start and every [`CHECK_EVERY_S`], in a child
//! process off the media CPUs ([`ChildCheck`]), and reports what differs;
//! `dasio pc-profile apply` sets what differs.
//!
//! The kinds of entries:
//! - `[[registry]]`: one value under `HKLM\...` (a DWORD, a string, a
//!   list of strings (REG_MULTI_SZ, e.g. a NIC's `SubnetMask`), or binary
//!   as hex). `{nic_class}` and `{nic_device}` in a key stand for
//!   the Dante NIC's class key and its Enum `Device Parameters` key, found
//!   from `nic_guid`. `{device:service=X}` / `{device:class=X}` stands for
//!   the `Device Parameters` key of every present PCI device of that driver
//!   service or setup class, one entry each ([`device_keys`], dasio#26).
//!   Also under [`SYSTEM_HIVE`] (dasio#191): SYSTEM's own
//!   hive, the HKCU of dasio's process, where a driver dasio loads keeps
//!   its per-user settings (the SoundGrid ASIO buffer).
//!   Also under [`USER_HIVE`] (dasio#352): the hive of the user at the
//!   console, held only while they are logged on.
//! - `[[ini]]`: one `key=value` line of an ini file (Process Lasso's).
//! - `[[process]]`: what a running process must have (affinity, priority
//!   class, I/O, memory and GPU priority, its thread priority boost), held
//!   by dasio's keeper (`dasio pc-profile keep`, [`keep`],
//!   dasio#185, what Process Lasso did), and its integrity level (a DAW at
//!   medium, not elevated: dasio#128, checked only); skipped while the
//!   process does not run. `others_affinity` is Lasso's `*` rule: the
//!   affinity of every process no entry names, held by the keeper too. An
//!   app that plays through an instance needs no entry for its CPUs
//!   ([`keep::app_wanted`], dasio#296).
//! - `[[disk]]`: a floor of free space on a drive, so a filling disk shows
//!   as a problem before it hurts (FOH's C: had 26.5 GB left, owner
//!   9.11.2026, dasio#1); checked only, never applied.
//! - `[[bcd]]`: one setting of the boot entry Windows runs from
//!   (`bcdedit /enum {current}`, e.g. `disabledynamictick Yes`); checked
//!   only, never applied: a change takes a reboot.
//! - `[[task]]`: one Task Scheduler task, whether it is on and its triggers
//!   (`schtasks /query /tn <name> /xml`, e.g. FOH's fleetbackup moved from
//!   every 2 h to daily 04:00); checked only, never applied: the task is
//!   another tool's install.
//! - `[[absent]]`: a program, service or task that must not exist (Edge
//!   and its updater, dasio#128); `apply` removes it ([`absent`]).
//! - `[[nic_driver]]`: the driver package a family of Dante NICs must run
//!   (by hardware ID, dasio#128); checked only, `install.ps1 -NicDriver`
//!   installs it ([`nic_driver`]). Its driver is must-have, its version a
//!   WARN (dasio#298).
//! - `[[nic_driver_deviation]]`: a driver this PC runs on purpose instead
//!   of a family's pinned one, with the reason (site data, dasio#298); a
//!   WARN quoting it then, never must-have ([`nic_driver::Deviation`]).
//! - `[[device]]`: a device the PC does not need, held off (by its device
//!   instance path, site data, dasio#181); `apply` disables it now and for
//!   every boot, never one that can cut a network path ([`device`]).
//! - `[[gpu_driver]]`: the oldest driver a maker's graphics card may run
//!   on a PC with two graphics cards (dasio#296); a WARN, never applied
//!   ([`gpu_driver`]).
//!
//! A site profile's `single_nic = true` makes the check name every
//! physical adapter up beside the Dante NIC, and the Dante NIC not up
//! ([`single_nic`], dasio#26); checked only, never applied.
//!
//! On every PC the check also reads the Dante leg's firewall, its VLAN and
//! the LAN self-heal ([`networks`], dasio#298), and whether the running
//! filter raises a USB card's own threads ([`card_threads`], dasio#396);
//! warnings, never applied.
//!
//! Besides, the service holds the services Windows turns back on by itself
//! (UsoSvc, dasio#158; DoSvc, dasio#26) off before each check ([`hold`]).
//!
//! Every PC is held to the built-in baseline merged with its own profile
//! ([`baseline`](self::baseline), dasio#128); the baseline's CPU masks are
//! computed from the PC's CPU count ([`layout`](self::layout)), and its
//! `must = true` items stop dasio when missing.
//!
//! This part is portable and tested everywhere; reading and writing the
//! PC is [`windows`](self::windows).

use serde::Deserialize;

pub mod absent;
pub mod absent_hold;
mod baseline;
pub mod card_threads;
pub mod device;
pub mod device_keys;
pub mod gpu_driver;
pub mod hold;
pub mod hub;
pub mod keep;
pub mod layout;
pub mod networks;
pub mod nic_driver;
pub mod nic_restart;
pub mod nic_standard;
mod os_text;
pub mod plan_hold;
pub(crate) mod power;
mod process;
pub mod reserved;
pub mod single_nic;
mod standby;
#[cfg(windows)]
pub mod windows;

pub use absent::{AbsentEntry, Removal};
pub use baseline::{
    BASELINE, MUST_HAVE, baseline, baseline_only, load, load_merged, merge, must_have_failure,
};
pub use device::{Adapter, DevState, DeviceEntry, Devices};
pub use device_keys::PciDevice;
pub use gpu_driver::GpuDriverEntry;
pub use layout::{Layout, resolve};
pub use nic_driver::NicDriverEntry;
pub use os_text::{parse_bcdedit, parse_task_xml};
pub use power::{PowerSetting, describe, power_setting, powercfg_commands};
pub use process::{
    ExtraAccess, Extras, GPU_PRIORITIES, INTEGRITIES, IO_PRIORITIES, IO_READ, MEMORY_PRIORITIES,
    ProcEntry, ProcState, boost_name, integrity_name, level_name, level_value,
};
pub use single_nic::Link;

/// Where the service looks for the profile.
pub const DEFAULT_PATH: &str = r"C:\ProgramData\dasio\pc-profile.toml";
/// Seconds between the service's checks.
pub const CHECK_EVERY_S: u64 = 600;

/// Seconds after the service's first check to its second (dasio#237).
pub const RECHECK_AFTER_START_S: u64 = 30;

/// Seconds from the service's check number `done` (from 1) to the next:
/// the second comes [`RECHECK_AFTER_START_S`] after the first, so a
/// process the keeper had not yet set at start (the instance's own
/// affinity, dasio#237) is read again once it has; then every
/// [`CHECK_EVERY_S`].
pub fn next_check_s(done: u32) -> u64 {
    if done == 1 {
        RECHECK_AFTER_START_S
    } else {
        CHECK_EVERY_S
    }
}

/// Whether the DAW kind's service starts a check now: at once without one
/// before (`since_s` None), else once [`next_check_s`] of the checks
/// started so far passed since the last try.
pub fn check_due(since_s: Option<u64>, done: u32) -> bool {
    since_s.is_none_or(|s| s >= next_check_s(done))
}

/// The checks started after a try: a try that did not start (one still
/// ran) is not counted, so the next try comes after the same gap
/// (dasio#237: a skipped second check is tried again 30 s later, not
/// 600 s).
pub fn checks_after(done: u32, started: bool) -> u32 {
    if started {
        done.saturating_add(1)
    } else {
        done
    }
}

/// One PC's profile.
#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Profile {
    /// The PC it belongs to (shown in the log and the tray).
    pub name: String,
    /// The Dante NIC's GUID (NetCfgInstanceId), for `{nic_class}` and
    /// `{nic_device}`.
    #[serde(default)]
    pub nic_guid: Option<String>,
    /// How many dasio instances the PC runs, for the CPU layout
    /// ([`layout`]); 1 when not given.
    #[serde(default)]
    pub instances: Option<usize>,
    #[serde(default)]
    pub registry: Vec<RegEntry>,
    #[serde(default)]
    pub ini: Vec<IniEntry>,
    #[serde(default)]
    pub process: Vec<ProcEntry>,
    #[serde(default)]
    pub disk: Vec<DiskEntry>,
    #[serde(default)]
    pub bcd: Vec<BcdEntry>,
    #[serde(default)]
    pub task: Vec<TaskEntry>,
    /// What must not exist on the PC ([`absent`], dasio#128).
    #[serde(default)]
    pub absent: Vec<AbsentEntry>,
    /// The driver package each Dante NIC family must run ([`nic_driver`],
    /// dasio#128).
    #[serde(default)]
    pub nic_driver: Vec<NicDriverEntry>,
    /// The drivers this PC runs on purpose instead of a family's pinned one
    /// ([`nic_driver::Deviation`], dasio#298). Site data: the baseline's
    /// are never taken ([`merge`]).
    #[serde(default)]
    pub nic_driver_deviation: Vec<nic_driver::Deviation>,
    /// The devices that must be off ([`device`], dasio#181).
    #[serde(default)]
    pub device: Vec<DeviceEntry>,
    /// The oldest graphics driver of a maker on a PC with two graphics
    /// cards ([`gpu_driver`], dasio#296).
    #[serde(default)]
    pub gpu_driver: Vec<GpuDriverEntry>,
    /// Ini files this PC does not have: the baseline's and its own
    /// `[[ini]]` entries for them are left out (dasio#185: a PC whose
    /// Process Lasso dasio's keeper replaced).
    #[serde(default)]
    pub no_ini: Vec<String>,
    /// The affinity of every running process no `[[process]]` entry names
    /// (dasio#185, Process Lasso's `*` rule): a hex mask or a layout
    /// placeholder, as a process entry's `affinity`. The keeper sets it on
    /// a process still on every CPU, never on one that set its own
    /// ([`keep::catch_all_takes`], [`keep::others_wanted`]).
    #[serde(default)]
    pub others_affinity: Option<String>,
    /// A one-leg PC (dstack two-networks standard §6 item 1, owner
    /// 7.12.2026, dasio#26): the Dante NIC (`nic_guid`) must be up and no
    /// other physical adapter may be ([`single_nic`]). Site data only,
    /// never the baseline (dsg runs two NICs); checked, never applied.
    #[serde(default)]
    pub single_nic: bool,
    /// The PC's CPU layout, put in by [`resolve`] (never read from a
    /// file): the check judges each instance's CPUs by it
    /// ([`layout::shares`], dasio#199).
    #[serde(skip)]
    pub layout: Option<Layout>,
    /// How much of the PC's networks the check reads ([`networks`],
    /// dasio#298), put in by [`resolve`] (never read from a file).
    #[serde(skip)]
    pub networks: networks::Scan,
}

impl Profile {
    /// How many entries it holds, of every kind.
    pub fn entries(&self) -> usize {
        self.registry.len()
            + self.ini.len()
            + self.process.len()
            + self.disk.len()
            + self.bcd.len()
            + self.task.len()
            + self.absent.len()
            + self.nic_driver.len()
            + self.nic_driver_deviation.len()
            + self.device.len()
            + self.gpu_driver.len()
            + usize::from(self.others_affinity.is_some())
            + usize::from(self.single_nic)
    }
}

/// An expected registry value: exactly one of `dword`, `string`,
/// `multi_sz`, `binary`.
#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct RegEntry {
    /// `HKLM\...`, possibly with `{nic_class}` / `{nic_device}`, or a
    /// device selector `{device:service=X}` / `{device:class=X}`
    /// ([`device_keys`]).
    pub key: String,
    pub name: String,
    #[serde(default)]
    pub dword: Option<u32>,
    #[serde(default)]
    pub string: Option<String>,
    /// A REG_MULTI_SZ, e.g. `["255.255.255.0"]`.
    #[serde(default)]
    pub multi_sz: Option<Vec<String>>,
    /// Hex bytes, e.g. `"0f00000000000000"`.
    #[serde(default)]
    pub binary: Option<String>,
    /// A REG_QWORD.
    #[serde(default)]
    pub qword: Option<u64>,
    /// An absent value (or key) is fine too: e.g. the `Start` of a service
    /// that may be uninstalled. A value other than the wanted one is still
    /// a problem, and nothing is created for an absent one.
    #[serde(default)]
    pub absent_ok: bool,
    /// Only when the Dante NIC's driver service is this one (its Enum
    /// key's `Service`, e.g. `rt640x64`, case ignored): a NIC family's
    /// own settings in the baseline (dasio#128). Unset: always.
    #[serde(default)]
    pub nic_service: Option<String>,
    /// Checked, never set by `apply`: a value that reports a state (e.g.
    /// a driver's `DriverVersion`), which only installing the thing fixes.
    #[serde(default)]
    pub check_only: bool,
    /// The value comes from the PC's CPU layout instead of being given:
    /// one of [`layout::COMPUTED`] (dasio#128).
    #[serde(default)]
    pub computed: Option<String>,
    /// dasio does not run without it (dasio#128): the service ends, the
    /// check exits 2, `install.ps1` refuses.
    #[serde(default)]
    pub must: bool,
    /// Why (the evidence): shown with a mismatch.
    #[serde(default)]
    pub why: String,
    /// Not on a Dante NIC of these driver services (case ignored): an entry
    /// held on every Dante NIC that leaves its keyword to a NIC family's own
    /// entry for it, as dstack's NIC standard leaves an every-wired-NIC
    /// keyword to the chip's entry ([`nic_standard`], dasio#278). Built in
    /// only, never read from a file.
    #[serde(skip)]
    pub not_on: Vec<String>,
}

/// An expected `key=value` line in an ini file.
#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct IniEntry {
    pub file: String,
    pub key: String,
    pub value: String,
    #[serde(default)]
    pub why: String,
}

/// A floor of free space on a drive.
#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct DiskEntry {
    /// The drive, e.g. `C:`.
    pub drive: String,
    /// The least free space it may have, in GB (2^30 bytes, as Explorer
    /// shows it).
    pub min_free_gb: u64,
    #[serde(default)]
    pub why: String,
}

/// An expected setting of the running boot entry (`bcdedit /enum
/// {current}`): its element name and value, both compared without case.
#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct BcdEntry {
    /// The element as bcdedit lists it, e.g. `disabledynamictick`.
    pub name: String,
    /// Its value as bcdedit lists it, e.g. `Yes`.
    pub value: String,
    /// dasio does not run without it (dasio#128), as [`RegEntry::must`].
    #[serde(default)]
    pub must: bool,
    #[serde(default)]
    pub why: String,
}

/// An expected scheduled task.
#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct TaskEntry {
    /// The task's path as schtasks shows it, e.g. `\fleetbackup-main`.
    pub name: String,
    /// Whether the task is on; unchecked when not given.
    #[serde(default)]
    pub enabled: Option<bool>,
    /// Its triggers in order, as [`parse_task_xml`] describes them, e.g.
    /// `["daily 04:00"]`; unchecked when not given.
    #[serde(default)]
    pub triggers: Option<Vec<String>>,
    /// An absent task is fine too (the tool may be uninstalled).
    #[serde(default)]
    pub absent_ok: bool,
    #[serde(default)]
    pub why: String,
}

/// A scheduled task as read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskState {
    pub enabled: bool,
    pub triggers: Vec<String>,
}

/// Bytes in the GB the profile and its problems use.
const GB: u64 = 1 << 30;

/// A registry value as read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Value {
    Dword(u32),
    /// A REG_QWORD (e.g. a QoS policy's ThrottleRate, dasio#128).
    Qword(u64),
    String(String),
    MultiSz(Vec<String>),
    Binary(Vec<u8>),
}

/// What the PC shows, for the check.
pub trait Reader {
    /// The value `name` under `key`; `Ok(None)` when it (or the key) is
    /// absent.
    fn reg(&self, key: &str, name: &str) -> Result<Option<Value>, String>;
    /// The value of the first `key=` line of `file`; `Ok(None)` without one.
    fn ini(&self, file: &str, key: &str) -> Result<Option<String>, String>;
    /// The first running process with `e`'s image; `None` when none runs
    /// (or it cannot be opened for a limited query, which a SYSTEM or admin
    /// reader always can for a DAW: it counts as not running). Of the
    /// [`Extras`] only what `e` names is read.
    fn process(&self, e: &ProcEntry) -> Option<ProcState>;
    /// The free bytes on `drive` (e.g. `C:`) for the reading account.
    fn free_bytes(&self, drive: &str) -> Result<u64, String>;
    /// The running boot entry's settings, name and value
    /// ([`parse_bcdedit`] of `bcdedit /enum {current}`).
    fn bcd(&self) -> Result<Vec<(String, String)>, String>;
    /// The scheduled task `name` ([`parse_task_xml`] of its XML); `Ok(None)`
    /// when there is no such task.
    fn task(&self, name: &str) -> Result<Option<TaskState>, String>;
    /// The Dante NIC's driver service (e.g. `rt640x64`); `None` when the
    /// NIC or its service was not found.
    fn nic_service(&self) -> Option<String>;
    /// Whether the Dante NIC's keys (its class key, and its device key
    /// through `DeviceInstanceID`) were found from the profile's GUID.
    /// Without them no entry on the NIC's keys can be read (dasio#24).
    fn nic_found(&self) -> bool;
    /// Whether a user is logged on at the console, so the keys under
    /// [`USER_HIVE`] are there (dasio#352); an error = it is not known.
    /// Read only for a profile with such keys.
    fn console_user(&self) -> Result<bool, String>;
    /// What of `e`'s thing the PC has ([`absent`]): the exe's path, the
    /// service's name, each task the pattern matches by its full path;
    /// empty when there is none.
    fn absent(&self, e: &AbsentEntry) -> Result<Vec<String>, String>;
    /// The Dante NIC's PnP hardware IDs (its Enum key's `HardwareID`),
    /// most specific first; empty when the NIC was not found.
    fn nic_hardware_ids(&self) -> Vec<String>;
    /// When the Dante NIC's registry keys were last written and its adapter
    /// last started ([`nic_restart`], dasio#26); `Ok(None)` when the NIC
    /// was not found.
    fn nic_times(&self) -> Result<Option<nic_restart::NicTimes>, String>;
    /// The group-0 CPUs Windows reserves now (their CPU sets carry the
    /// `Allocated` flag), for a written `ReservedCpuSets` ([`reserved`],
    /// dasio#237); `Ok(None)` where there is nothing to read.
    fn reserved_cpus(&self) -> Result<Option<u64>, String>;
    /// Whether Windows runs with Modern Standby now, for a written
    /// `PlatformAoAcOverride` ([`standby`], dasio#351); `Ok(None)` where
    /// there is nothing to read. Read only for a profile naming the value.
    fn modern_standby(&self) -> Result<Option<bool>, String>;
    /// The PC's devices, for `[[device]]` ([`device`]) and whether a graphics
    /// card is off ([`gpu_driver`]).
    fn devices(&self) -> &dyn Devices;
    /// The present PCI devices with their driver service and setup class,
    /// for `{device:...}` keys ([`device_keys`], dasio#26) and
    /// `[[gpu_driver]]` ([`gpu_driver`], dasio#296); read only for a profile
    /// naming one of them.
    fn pci_devices(&self) -> Result<Vec<PciDevice>, String>;
    /// Every running process the keeper could open to set, with the PC's
    /// CPUs, for `others_affinity` ([`keep::others_problem`], dasio#185);
    /// read only for a profile naming it.
    fn processes(&self) -> Result<keep::Processes, String>;
    /// The app each of the profile's instances serves now
    /// ([`keep::app_problems`], dasio#351).
    fn apps(&self, p: &Profile) -> Result<Vec<keep::App>, String>;
    /// The status text of the PC's shared Dante name service ([`hub`],
    /// dasio#361), or why there is none; read only for a profile naming the
    /// Dante NIC.
    fn mdns_hub(&self) -> Result<String, String>;
    /// The exe name of every running program but the instances without a
    /// device (`crate::kind::with_a_device`), for the same check ([`hub`]).
    fn programs(&self) -> Result<Vec<String>, String>;
    /// Every network interface but a filter driver's, with its link state,
    /// for `single_nic` ([`single_nic`], dasio#26); read only for a profile
    /// setting it.
    fn links(&self) -> Result<Vec<Link>, String>;
    /// The Dante card's driver and what the running filter wants for the
    /// card's own threads ([`card_threads`], dasio#396); `Ok(None)` without
    /// the card or the filter. Read only for a profile naming the Dante NIC.
    fn card_threads(&self) -> Result<Option<card_threads::Card>, String>;
    /// The networks of each Dante adapter dasio's installed instances run
    /// on ([`networks`], dasio#298), or why one is not known; `scan` =
    /// whether dstack's script, a process, is run.
    fn networks(&self, scan: networks::Scan) -> Vec<Result<networks::Networks, String>>;
}

/// A key on the Dante NIC's own registry keys (its class or device key).
fn on_nic(key: &str) -> bool {
    key.contains("{nic_class}") || key.contains("{nic_device}")
}

/// The profile names a Dante NIC whose entries cannot be judged: its keys
/// were not found from the GUID (e.g. a wrong GUID) while entries sit on
/// them or need its driver, or its driver is unknown while driver-scoped
/// entries need it. One problem says so (dasio#128).
fn nic_missing(p: &Profile, r: &dyn Reader) -> bool {
    p.nic_guid.is_some()
        && ((!r.nic_found()
            && p.registry
                .iter()
                .any(|e| on_nic(&e.key) || e.nic_service.is_some()))
            || (r.nic_service().is_none() && p.registry.iter().any(|e| e.nic_service.is_some())))
}

/// An entry on the NIC's keys while those keys are not found: not read or
/// written one by one (Windows reads each as unreadable), the missing-NIC
/// problem stands for it, must-have included (dasio#24).
fn nic_unread(e: &RegEntry, r: &dyn Reader) -> bool {
    on_nic(&e.key) && !r.nic_found()
}

/// Whether `e` applies on the PC `r` reads: an entry for one NIC driver
/// family only where the Dante NIC runs that driver, one of the user's own
/// ([`USER_HIVE`]) only while they are logged on (dasio#352).
fn applies(e: &RegEntry, r: &dyn Reader) -> bool {
    if user_key(&e.key).is_some() && r.console_user() != Ok(true) {
        return false;
    }
    match &e.nic_service {
        None => !r
            .nic_service()
            .is_some_and(|have| e.not_on.iter().any(|skip| skip.eq_ignore_ascii_case(&have))),
        Some(want) => r
            .nic_service()
            .is_some_and(|have| have.eq_ignore_ascii_case(want)),
    }
}

/// One setting that is not as the profile says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    pub what: String,
    pub found: String,
    pub want: String,
    pub why: String,
    /// A must-have item (dasio#128): its text starts with [`MUST_HAVE`].
    pub must: bool,
}

impl std::fmt::Display for Problem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.must {
            f.write_str(MUST_HAVE)?;
        }
        write!(
            f,
            "{}: {} (the profile wants {})",
            self.what, self.found, self.want
        )?;
        if !self.why.is_empty() {
            write!(f, " — {}", self.why)?;
        }
        Ok(())
    }
}

/// The dasio instances the site profile at `path` names (`instances`,
/// default 1; no profile: 1), for the CPU layout (dasio#128, #120). From
/// the site file alone, so a layout whose placeholders do not fit still
/// reads.
pub fn site_instances(path: &std::path::Path) -> Result<usize, String> {
    match std::fs::read_to_string(path) {
        Ok(text) => parse(&text).map(|p| p.instances.unwrap_or(1)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(1),
        Err(e) => Err(e.to_string()),
    }
}

/// Reads a PC's profile; the error names what is wrong in it.
pub fn parse(text: &str) -> Result<Profile, String> {
    parse_with(text, true)
}

/// SYSTEM's own hive under `HKEY_USERS` (dasio#191). dasio runs as
/// SYSTEM, so this is its HKCU: an ASIO driver loaded in dasio's process
/// keeps its per-user settings there (dsg's SoundGrid ASIO buffer).
pub const SYSTEM_HIVE: &str = r"HKU\S-1-5-18\";

/// The hive of the user at the console, as a profile writes it (dasio#352):
/// `{user}\Control Panel\Desktop`. There only while that user is logged on.
pub const USER_HIVE: &str = "{user}";

/// What follows [`USER_HIVE`] in `key` (`\Control Panel\Desktop`); `None`
/// for a key of no user.
pub fn user_key(key: &str) -> Option<&str> {
    key.strip_prefix(USER_HIVE).filter(|r| r.starts_with('\\'))
}

/// How many entries of `p` are the console user's own ([`USER_HIVE`]).
pub fn user_entries(p: &Profile) -> usize {
    p.registry
        .iter()
        .filter(|e| user_key(&e.key).is_some())
        .count()
}

/// The line that says the console user's own entries were neither checked
/// nor set, since nobody is logged on or it is not known who is
/// (dasio#352).
pub fn user_waits(p: &Profile, r: &dyn Reader) -> Option<String> {
    let n = user_entries(p);
    if n == 0 {
        return None;
    }
    let why = match r.console_user() {
        Ok(true) => return None,
        Ok(false) => "nobody is logged on at the console".to_string(),
        Err(e) => format!("the user at the console is not known ({e})"),
    };
    Some(format!(
        "{why}: {n} settings of the console user are neither checked nor set (run apply again after the logon)"
    ))
}

/// The registry root a profile key is under.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Root {
    /// `HKLM\`.
    Machine,
    /// `HKEY_USERS`, only [`SYSTEM_HIVE`].
    Users,
}

/// `key` as its root and the path under it: `HKLM\x` is `x` under
/// HKLM, `HKU\S-1-5-18\x` is `S-1-5-18\x` under HKEY_USERS. Anything
/// else under HKU\ (another user's hive, loaded only while that user is
/// logged on, or SYSTEM's spelled otherwise) is refused, so is any other
/// root: a problem of that entry, the rest of the profile stays.
pub fn split_root(key: &str) -> Result<(Root, &str), String> {
    if let Some(rest) = key.strip_prefix(r"HKLM\") {
        return Ok((Root::Machine, rest));
    }
    if key.starts_with(SYSTEM_HIVE) {
        return Ok((Root::Users, &key[r"HKU\".len()..]));
    }
    if key.starts_with(r"HKU\") {
        return Err(format!(
            "{key}: under HKU\\ only SYSTEM's own hive, written {SYSTEM_HIVE}... (another user's hive is loaded only while that user is logged on)"
        ));
    }
    Err(format!(
        "{key}: only HKLM\\, {SYSTEM_HIVE} or {USER_HIVE}\\ keys"
    ))
}

fn parse_with(text: &str, need_nic_guid: bool) -> Result<Profile, String> {
    let p: Profile = toml::from_str(text).map_err(|e| e.to_string())?;
    if p.instances == Some(0) {
        return Err("instances must be 1 or more".into());
    }
    for r in &p.registry {
        if let Some(c) = &r.computed {
            if !layout::COMPUTED.contains(&c.as_str()) {
                return Err(format!(
                    "registry {}\\{}: computed {c} is not one of {:?}",
                    r.key,
                    r.name,
                    layout::COMPUTED
                ));
            }
            if want_reg(r).is_some() {
                return Err(format!(
                    "registry {}\\{}: give computed or a value, not both",
                    r.key, r.name
                ));
            }
        } else if want_reg(r).is_none() {
            return Err(format!(
                "registry {}\\{}: give exactly one of dword, string, binary (binary as hex), multi_sz, qword",
                r.key, r.name
            ));
        }
        if device_keys::has_selector(&r.key) {
            device_keys::split(&r.key).map_err(|e| format!("registry {e}"))?;
        }
        if need_nic_guid && on_nic(&r.key) && p.nic_guid.is_none() {
            return Err(format!("registry {}: needs nic_guid", r.key));
        }
    }
    for e in &p.process {
        if let Some(a) = &e.affinity
            && !layout::affinity_ok(a)
        {
            return Err(format!(
                "process {}: affinity {a} is not a hex mask, {{system}}, {{dasio:N}} or {{daw}}",
                e.exe
            ));
        }
        if let Some(c) = &e.priority
            && !PRIORITIES.contains(&c.as_str())
        {
            return Err(format!(
                "process {}: priority {c} is not one of {PRIORITIES:?}",
                e.exe
            ));
        }
        if let Some(i) = &e.integrity
            && !INTEGRITIES.contains(&i.as_str())
        {
            return Err(format!(
                "process {}: integrity {i} is not one of {INTEGRITIES:?}",
                e.exe
            ));
        }
        for (key, value, names) in [
            ("io_priority", &e.io_priority, &IO_PRIORITIES[..]),
            (
                "memory_priority",
                &e.memory_priority,
                &MEMORY_PRIORITIES[..],
            ),
            ("gpu_priority", &e.gpu_priority, &GPU_PRIORITIES[..]),
        ] {
            if let Some(v) = value
                && !names.contains(&v.as_str())
            {
                return Err(format!(
                    "process {}: {key} {v} is not one of {names:?}",
                    e.exe
                ));
            }
        }
    }
    if let Some(why) = keep::others_invalid(&p).or_else(|| power::invalid(&p)) {
        return Err(why);
    }
    for d in &p.disk {
        let b = d.drive.as_bytes();
        if b.len() != 2 || !b[0].is_ascii_alphabetic() || b[1] != b':' {
            return Err(format!(
                "disk {}: give the drive as a letter and a colon, e.g. C:",
                d.drive
            ));
        }
        if d.min_free_gb == 0 {
            return Err(format!("disk {}: min_free_gb must be above 0", d.drive));
        }
    }
    for b in &p.bcd {
        if b.name.is_empty() || b.name.contains(char::is_whitespace) {
            return Err(format!(
                "bcd {:?}: give the element as bcdedit lists it, one word, e.g. disabledynamictick",
                b.name
            ));
        }
        if b.value.trim().is_empty() {
            return Err(format!("bcd {}: value must not be empty", b.name));
        }
    }
    for e in &p.task {
        if !e.name.starts_with('\\') {
            return Err(format!(
                "task {:?}: give the path as schtasks shows it, e.g. \\fleetbackup-main",
                e.name
            ));
        }
        if e.enabled.is_none() && e.triggers.is_none() {
            return Err(format!("task {}: give enabled, triggers or both", e.name));
        }
    }
    for e in &p.absent {
        absent::validate(e)?;
    }
    for e in &p.nic_driver {
        nic_driver::validate(e)?;
    }
    nic_driver::validate_deviations(&p.nic_driver_deviation)?;
    for e in &p.gpu_driver {
        gpu_driver::validate(e)?;
    }
    for (i, e) in p.device.iter().enumerate() {
        device::validate(e)?;
        if p.device[..i]
            .iter()
            .any(|d| d.instance_id.eq_ignore_ascii_case(&e.instance_id))
        {
            return Err(format!("device {:?} is named twice", e.instance_id));
        }
    }
    Ok(p)
}

/// The priority class names, as [`ProcState::priority`] gives them.
pub const PRIORITIES: [&str; 6] = [
    "idle",
    "below normal",
    "normal",
    "above normal",
    "high",
    "realtime",
];

/// The value a registry entry wants; `None` unless exactly one of
/// `dword`, `string`, `multi_sz`, `binary` (valid hex) is given.
pub fn want_reg(r: &RegEntry) -> Option<Value> {
    match (&r.dword, &r.string, &r.multi_sz, &r.binary, &r.qword) {
        (Some(d), None, None, None, None) => Some(Value::Dword(*d)),
        (None, Some(s), None, None, None) => Some(Value::String(s.clone())),
        (None, None, Some(m), None, None) => Some(Value::MultiSz(m.clone())),
        (None, None, None, Some(b), None) => hex(b).map(Value::Binary),
        (None, None, None, None, Some(q)) => Some(Value::Qword(*q)),
        _ => None,
    }
}

/// Whether `found` under `key` is the value the profile wants. On the Dante
/// NIC's class key a REG_DWORD of the wanted decimal string's number is it
/// too: an NDIS keyword may be stored as an integer or as a string, and
/// after a restart of FOH's NIC (17.12.2026, dasio#286) the key held `ASPM`
/// as a DWORD where the profile had read its string before. Writing the
/// string again would only ask for one more NIC restart. On any other key
/// the type counts.
fn holds(key: &str, found: &Value, want: &Value) -> bool {
    if found == want {
        return true;
    }
    match (found, want) {
        (Value::Dword(d), Value::String(s)) => {
            key.eq_ignore_ascii_case("{nic_class}") && *s == d.to_string()
        }
        // The active power plan's GUID, in either case (dasio#348).
        (Value::String(f), Value::String(w)) => {
            key.eq_ignore_ascii_case(power::SCHEMES) && f.eq_ignore_ascii_case(w)
        }
        _ => false,
    }
}

/// A REG_MULTI_SZ's UTF-16 data as its strings: each ends with a NUL, an
/// empty string ends the list (missing terminators are tolerated).
pub fn multi_sz_from_wide(w: &[u16]) -> Vec<String> {
    w.split(|&c| c == 0)
        .take_while(|s| !s.is_empty())
        .map(String::from_utf16_lossy)
        .collect()
}

/// The UTF-16 data Windows stores for a REG_MULTI_SZ of `strings`: each
/// with its NUL, then one more NUL.
pub fn multi_sz_to_wide(strings: &[String]) -> Vec<u16> {
    let mut w: Vec<u16> = strings
        .iter()
        .flat_map(|s| s.encode_utf16().chain(Some(0)))
        .collect();
    w.push(0);
    if strings.is_empty() {
        w.push(0);
    }
    w
}

fn hex(s: &str) -> Option<Vec<u8>> {
    let s = s.trim();
    if !s.len().is_multiple_of(2) {
        return None;
    }
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(s.get(i..i + 2)?, 16).ok())
        .collect()
}

/// A hex mask, `0x` optional.
pub fn parse_mask(s: &str) -> Option<u64> {
    let s = s.trim();
    let s = s
        .strip_prefix("0x")
        .or_else(|| s.strip_prefix("0X"))
        .unwrap_or(s);
    u64::from_str_radix(s, 16).ok()
}

fn show(v: &Value) -> String {
    match v {
        Value::Dword(d) => format!("{d} (0x{d:X})"),
        Value::Qword(q) => format!("{q} (0x{q:X}, qword)"),
        Value::String(s) => format!("\"{s}\""),
        Value::MultiSz(m) => format!("{m:?}"),
        Value::Binary(b) => b.iter().map(|x| format!("{x:02x}")).collect(),
    }
}

/// Every setting of `p` the PC does not have.
pub fn check(p: &Profile, r: &dyn Reader) -> Vec<Problem> {
    let mut out = Vec::new();
    // A profile naming a Dante NIC whose entries cannot be judged (e.g. a
    // wrong GUID, or an unreadable driver service) says so in one line
    // (`nic_missing`). A driver-scoped must-have, which the unknown driver
    // leaves unjudged, makes that line must-have whether or not the NIC's
    // keys are found. While they are not found, the line also stands for
    // every entry on them (`nic_unread`), so a must-have among those makes
    // that line must-have too; while they are found, those entries are
    // judged on their own lines.
    if let Some(guid) = &p.nic_guid
        && nic_missing(p, r)
    {
        out.push(Problem {
            what: format!("the Dante NIC {guid}"),
            found: "not found (or its driver service unreadable)".into(),
            want: "the adapter with that NetCfgInstanceId".into(),
            why: "the baseline's NIC settings need it (dasio#128)".into(),
            must: p
                .registry
                .iter()
                .any(|e| e.must && (e.nic_service.is_some() || nic_unread(e, r))),
        });
    }
    // The console user's own entries while it is not known who that is: one
    // problem, not a PC as it should be (dasio#352).
    if user_entries(p) > 0
        && let Err(e) = r.console_user()
    {
        out.push(Problem {
            what: "the user at the console".into(),
            found: format!("unreadable ({e})"),
            want: "known, for their own settings".into(),
            why: "whether the PC asks for a password is that user's setting (dasio#352)".into(),
            must: false,
        });
    }
    // Each `{device:...}` entry as one entry per matching device
    // (dasio#26); an unreadable device list is one problem.
    let (registry, unread) = device_keys::expand(&p.registry, r);
    let devices_unread = unread.is_some();
    out.extend(unread);
    for e in &registry {
        let Some(want) = want_reg(e) else { continue };
        if !applies(e, r) || nic_unread(e, r) {
            continue;
        }
        let found = r.reg(&e.key, &e.name);
        let found_text = match &found {
            Ok(Some(v)) if holds(&e.key, v, &want) => continue,
            Ok(None) if e.absent_ok => continue,
            Ok(Some(v)) => show(v),
            Ok(None) => "absent".to_string(),
            Err(err) => format!("unreadable ({err})"),
        };
        out.push(Problem {
            what: format!("registry {}\\{}", e.key, e.name),
            found: found_text,
            want: show(&want),
            why: e.why.clone(),
            must: e.must,
        });
    }
    out.extend(power::unpinned(p, r));
    // A file that cannot be read is one problem, not one per key: a PC
    // without Process Lasso shows it once (dasio#128).
    let mut unreadable: Vec<&str> = Vec::new();
    for e in &p.ini {
        if unreadable.iter().any(|f| f.eq_ignore_ascii_case(&e.file)) {
            continue;
        }
        let found = match r.ini(&e.file, &e.key) {
            Ok(Some(v)) if v == e.value => continue,
            Ok(Some(v)) => format!("\"{v}\""),
            Ok(None) => "absent".to_string(),
            Err(err) => {
                unreadable.push(&e.file);
                let keys = p
                    .ini
                    .iter()
                    .filter(|x| x.file.eq_ignore_ascii_case(&e.file))
                    .count();
                out.push(Problem {
                    what: e.file.clone(),
                    found: format!("unreadable ({err})"),
                    want: format!("the file, with the {keys} key(s) the profile names"),
                    why: e.why.clone(),
                    must: false,
                });
                continue;
            }
        };
        out.push(Problem {
            what: format!("{} {}", e.file, e.key),
            found,
            want: format!("\"{}\"", e.value),
            why: e.why.clone(),
            must: false,
        });
    }
    process::problems(p, r, &mut out);
    out.extend(layout::shares(p));
    out.extend(keep::others_problem(p, r, std::process::id()));
    out.extend(keep::app_problems(p, r));
    for e in &p.disk {
        // The text stays the same while the drive stays under its floor:
        // the service logs a problem again only when its text changes, so
        // the live amount (which moves all the time) is not in it. The
        // check command prints the amount on its own line ([`gb_down`]).
        let found = match r.free_bytes(&e.drive) {
            Ok(free) if free >= e.min_free_gb.saturating_mul(GB) => continue,
            Ok(_) => "below the floor".to_string(),
            Err(err) => format!("unreadable ({err})"),
        };
        out.push(Problem {
            what: format!("disk {} free space", e.drive),
            found,
            want: format!("at least {} GB", e.min_free_gb),
            why: e.why.clone(),
            must: false,
        });
    }
    if !p.bcd.is_empty() {
        let found = r.bcd();
        for e in &p.bcd {
            let text = match &found {
                Ok(list) => match list.iter().find(|(n, _)| n.eq_ignore_ascii_case(&e.name)) {
                    Some((_, v)) if v.eq_ignore_ascii_case(e.value.trim()) => continue,
                    Some((_, v)) => format!("\"{v}\""),
                    None => "absent".to_string(),
                },
                Err(err) => format!("unreadable ({err})"),
            };
            out.push(Problem {
                what: format!("bcd {}", e.name),
                found: text,
                want: format!("\"{}\"", e.value.trim()),
                why: e.why.clone(),
                must: e.must,
            });
        }
    }
    for e in &p.task {
        let state = match r.task(&e.name) {
            Ok(Some(s)) => s,
            Ok(None) if e.absent_ok => continue,
            Ok(None) => {
                out.push(Problem {
                    what: format!("task {}", e.name),
                    found: "absent".into(),
                    want: "the task".into(),
                    why: e.why.clone(),
                    must: false,
                });
                continue;
            }
            Err(err) => {
                out.push(Problem {
                    what: format!("task {}", e.name),
                    found: format!("unreadable ({err})"),
                    want: "the task".into(),
                    why: e.why.clone(),
                    must: false,
                });
                continue;
            }
        };
        if let Some(want) = e.enabled
            && state.enabled != want
        {
            let on = |b: bool| if b { "on" } else { "off" };
            out.push(Problem {
                what: format!("task {}", e.name),
                found: on(state.enabled).into(),
                want: on(want).into(),
                why: e.why.clone(),
                must: false,
            });
        }
        if let Some(want) = &e.triggers
            && state.triggers != *want
        {
            out.push(Problem {
                what: format!("task {} triggers", e.name),
                found: format!("{:?}", state.triggers),
                want: format!("{want:?}"),
                why: e.why.clone(),
                must: false,
            });
        }
    }
    out.extend(absent::check(&p.absent, r));
    out.extend(nic_restart::check(p, r));
    out.extend(reserved::check(p, r));
    out.extend(standby::check(p, r));
    out.extend(card_threads::check(p, r));
    out.extend(hub::check(p, r));
    out.extend(single_nic::check(p, r));
    out.extend(networks::check(p, r));
    out.extend(nic_driver::check(&p.nic_driver, &p.nic_driver_deviation, r));
    out.extend(device::check(&p.device, r.devices()));
    // A device list named as unreadable above is not named twice.
    if !devices_unread {
        out.extend(gpu_driver::check(&p.gpu_driver, r));
    }
    out
}

/// `bytes` in GB with one decimal, rounded down, so an amount under a
/// floor never reads as the floor itself.
pub fn gb_down(bytes: u64) -> String {
    let tenths = u128::from(bytes) * 10 / u128::from(GB);
    format!("{}.{} GB", tenths / 10, tenths % 10)
}

/// One change `apply` makes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    Reg {
        key: String,
        name: String,
        value: Value,
    },
    Ini {
        file: String,
        key: String,
        value: String,
    },
    /// Removes what an `[[absent]]` entry names (dasio#128).
    Remove(Removal),
    /// Disables the device with this instance path, now and for every boot
    /// (dasio#181).
    Disable(String),
}

/// Values Windows writes into a driver's class key when it installs the
/// driver: they say which driver runs, so `apply` never sets them there,
/// whatever the entry says (only checked). FOH 28.11.2026 (dasio#26): a site
/// `DriverVersion` entry without `check_only` wrote the old version back over
/// the new driver's.
const DRIVER_OWNED: [&str; 10] = [
    "DriverVersion",
    "ProviderName",
    "DriverDate",
    "DriverDateData",
    "DriverDesc",
    "InfPath",
    "InfSection",
    "InfSectionExt",
    "MatchingDeviceId",
    "ComponentId",
];

/// A driver's class key: `{nic_class}`, or a literal key under
/// `HKLM\SYSTEM\CurrentControlSet\Control\Class\`.
const CLASS_KEY: &str = r"HKLM\SYSTEM\CurrentControlSet\Control\Class\";

fn driver_owned(key: &str, name: &str) -> bool {
    let class = key.eq_ignore_ascii_case("{nic_class}")
        || key
            .get(..CLASS_KEY.len())
            .is_some_and(|k| k.eq_ignore_ascii_case(CLASS_KEY));
    class && DRIVER_OWNED.iter().any(|n| n.eq_ignore_ascii_case(name))
}

/// What has to change for the PC to match (processes are only checked:
/// the tool that sets them, Lasso, is configured through its ini). An
/// unreadable value is planned too: the write says why it fails. Entries
/// on the keys of a Dante NIC not found are not planned (the check's
/// missing-NIC problem names it).
pub fn plan(p: &Profile, r: &dyn Reader) -> Vec<Action> {
    let mut out = Vec::new();
    // A device list that cannot be read plans nothing for its entries (the
    // check names it).
    let (registry, _) = device_keys::expand(&p.registry, r);
    // With another plan active, every value of the plan is set again once
    // the pinned one is (dasio#348).
    let switch = power::other_plan_active(p, r);
    for e in &registry {
        let Some(want) = want_reg(e) else { continue };
        if !applies(e, r) || e.check_only || driver_owned(&e.key, &e.name) || nic_unread(e, r) {
            continue;
        }
        let fine = match r.reg(&e.key, &e.name) {
            Ok(Some(v)) => holds(&e.key, &v, &want),
            Ok(None) => e.absent_ok,
            Err(_) => false,
        };
        if !fine || (switch && power_setting(&e.key, &e.name).is_some()) {
            out.push(Action::Reg {
                key: e.key.clone(),
                name: e.name.clone(),
                value: want,
            });
        }
    }
    // The pinned plan first: powercfg sets the values of the active one.
    out.sort_by_key(|a| !power::activates(a));
    // A file that cannot be read gets one write (it says why it fails),
    // not one per key (dasio#128).
    let mut unreadable: Vec<&str> = Vec::new();
    for e in &p.ini {
        if unreadable.iter().any(|f| f.eq_ignore_ascii_case(&e.file)) {
            continue;
        }
        let found = r.ini(&e.file, &e.key);
        if found.is_err() {
            unreadable.push(&e.file);
        }
        if !matches!(found, Ok(Some(ref v)) if *v == e.value) {
            out.push(Action::Ini {
                file: e.file.clone(),
                key: e.key.clone(),
                value: e.value.clone(),
            });
        }
    }
    out.extend(absent::plan(&p.absent, r).into_iter().map(Action::Remove));
    out.extend(
        device::plan(&p.device, r.devices())
            .into_iter()
            .map(Action::Disable),
    );
    out
}

/// What an applied action needs before it takes effect.
pub fn takes_effect(a: &Action) -> &'static str {
    match a {
        Action::Reg { key, .. } if key.starts_with("{nic_") => "a restart of the Dante NIC",
        // Which of them Windows reads at once is not proven (dasio#352).
        Action::Reg { key, .. } if user_key(key).is_some() => "the user's next logon at the latest",
        // A device's own parameters (its interrupt pin, `{device:...}`,
        // dasio#26) are read when its driver starts.
        Action::Reg { key, .. }
            if key
                .to_ascii_lowercase()
                .starts_with(r"hklm\system\currentcontrolset\enum\") =>
        {
            "a restart of that device (or a reboot)"
        }
        // apply sets a power-plan value with powercfg and activates the
        // plan (dasio#128).
        a if powercfg_commands(a).is_some() => "nothing more (apply ran powercfg /setactive)",
        Action::Reg { key, .. } if key.contains("{active_scheme}") => {
            "powercfg /setactive of the active plan (install.ps1 runs it) or a reboot"
        }
        Action::Reg { key, .. }
            if key
                .to_ascii_lowercase()
                .contains(r"\policies\microsoft\windows\qos") =>
        {
            "gpupdate /target:computer (install.ps1 runs it) or a reboot"
        }
        Action::Reg { key, name, .. }
            if name == "Start" && key.to_ascii_lowercase().contains(r"\services\") =>
        {
            "a reboot"
        }
        // Environment is read at logon (services read it at boot); every
        // other Session Manager key (kernel, Memory Management, Power, ...)
        // is read at boot.
        Action::Reg { key, .. }
            if key
                .to_ascii_lowercase()
                .contains(r"\control\session manager\environment") =>
        {
            "a new logon (a reboot for services)"
        }
        Action::Reg { key, .. }
            if key
                .to_ascii_lowercase()
                .contains(r"\control\session manager") =>
        {
            "a reboot"
        }
        // The power key's own values (Modern Standby, hibernation) are read
        // at boot (dasio#351); the plans below it are handled above.
        Action::Reg { key, .. } if key.to_ascii_lowercase().ends_with(r"\control\power") => {
            "a reboot"
        }
        // Virtualization-based security and HVCI are set up at boot
        // (dasio#201).
        Action::Reg { key, .. } if key.to_ascii_lowercase().contains(r"\control\deviceguard") => {
            "a reboot"
        }
        Action::Reg { key, .. }
            if key
                .to_ascii_lowercase()
                .contains(r"\multimedia\systemprofile") =>
        {
            "a restart of the MMCSS service (or a reboot)"
        }
        Action::Reg { key, .. } if key.to_ascii_lowercase().contains(r"\services\dasiopacer") => {
            "a reinstall of the filter (or a reboot)"
        }
        Action::Ini { .. } => "Process Lasso's next read of its ini (a restart of Process Lasso)",
        Action::Remove(Removal::Service(_)) => {
            "nothing more (a service still held open goes at the next reboot)"
        }
        Action::Remove(_) => "nothing more",
        Action::Disable(_) => {
            "nothing more (the device stops now; ConfigFlags keeps it off at every boot)"
        }
        Action::Reg { .. } => "nothing more",
    }
}

/// `text` (an ini file) with the first `key=` line's value set to `value`;
/// a key with no line is added at the end. Line endings are kept.
pub fn set_ini(text: &str, key: &str, value: &str) -> String {
    let prefix = format!("{key}=");
    let eol = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let mut done = false;
    let mut out: Vec<String> = text
        .split(eol)
        .map(|l| {
            if !done && l.starts_with(&prefix) {
                done = true;
                format!("{prefix}{value}")
            } else {
                l.to_string()
            }
        })
        .collect();
    if !done {
        if out.last().is_some_and(|l| l.is_empty()) {
            out.pop();
            out.push(format!("{prefix}{value}"));
            out.push(String::new());
        } else {
            out.push(format!("{prefix}{value}"));
        }
    }
    out.join(eol)
}

/// The value of the first `key=` line of `text`.
pub fn get_ini(text: &str, key: &str) -> Option<String> {
    let prefix = format!("{key}=");
    text.lines().find_map(|l| {
        l.trim_end_matches('\r')
            .strip_prefix(&prefix)
            .map(str::to_string)
    })
}

/// What a `dasio pc-profile check` child process found: the service runs
/// the periodic check in a child at normal priority, off the media CPUs.
/// On dasio's own thread the check held a CPU a media thread's spin tail
/// yielded for a whole quantum: 16 ms gaps at the receivers every 10 min
/// (FOH, dasio#1, 4.11.2026).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChildCheck {
    /// The profile was read: its problems (none when the PC is as it says).
    Problems(Vec<String>),
    /// The profile was not read (absent or broken): why, as the child said.
    NoProfile(String),
}

/// The part of `p` a check reads without starting a process: a bridge
/// instance checks in its own process, since a child started while an
/// ASIO driver is loaded makes SoundGrid resync (dasio#106, dasio#120).
/// `[[bcd]]` and `[[task]]` need `bcdedit` / `schtasks`: they are left to
/// `dasio pc-profile check` and the boot-time `pc-profile apply`. A
/// `gpu_priority` is left to them too: its read loads gdi32, never into a
/// media process (dasio#185). So is `others_affinity`: its read opens every
/// process of the PC, not work for a media process. dstack's network script
/// is left to `dasio pc-profile check` the same way ([`networks`]).
pub fn in_process(p: &Profile) -> Profile {
    Profile {
        bcd: Vec::new(),
        task: Vec::new(),
        others_affinity: None,
        networks: match p.networks {
            networks::Scan::Off => networks::Scan::Off,
            _ => networks::Scan::InProcess,
        },
        process: p
            .process
            .iter()
            .map(|e| ProcEntry {
                gpu_priority: None,
                ..e.clone()
            })
            .filter(ProcEntry::checks)
            .collect(),
        ..p.clone()
    }
}

/// The problems of `now` not in `before` (they appeared) and of `before`
/// not in `now` (they were fixed), each in its list's order.
pub fn changes<'a>(before: &'a [String], now: &'a [String]) -> (Vec<&'a str>, Vec<&'a str>) {
    let appeared = now
        .iter()
        .filter(|t| !before.contains(t))
        .map(String::as_str)
        .collect();
    let fixed = before
        .iter()
        .filter(|t| !now.contains(t))
        .map(String::as_str)
        .collect();
    (appeared, fixed)
}

/// The child's output: `PROBLEM <text>` lines and a `PC profile ...`
/// summary when the profile was read; otherwise only an error on stderr.
pub fn read_child_check(stdout: &str, stderr: &str) -> ChildCheck {
    let lines = || stdout.lines().map(|l| l.trim_end_matches('\r'));
    if !lines().any(|l| l.starts_with("PC profile ")) {
        return ChildCheck::NoProfile(stderr.trim().to_string());
    }
    ChildCheck::Problems(
        lines()
            .filter_map(|l| l.strip_prefix("PROBLEM "))
            .map(str::to_string)
            .collect(),
    )
}

#[cfg(test)]
mod tests;
