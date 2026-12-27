//! The PC's networks as read (dasio#298): the instances' Dante adapters,
//! the default routes, the firewall's registry values, and dstack's
//! `dante-leg.ps1` run once, bounded. The decisions are
//! [`super::super::networks`]'s.

use std::io::Read;
use std::net::Ipv4Addr;
use std::os::windows::io::AsRawHandle;
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use windows_sys::Win32::Foundation::{
    ERROR_MORE_DATA, ERROR_NO_MORE_ITEMS, ERROR_SUCCESS, WAIT_OBJECT_0,
};
use windows_sys::Win32::NetworkManagement::IpHelper::{
    FreeMibTable, GetIpForwardTable2, MIB_IPFORWARD_ROW2, MIB_IPFORWARD_TABLE2,
};
use windows_sys::Win32::Networking::WinSock::AF_INET;
use windows_sys::Win32::System::Registry::{
    HKEY, HKEY_LOCAL_MACHINE, KEY_READ, REG_SZ, RegCloseKey, RegEnumValueW, RegOpenKeyExW,
};
use windows_sys::Win32::System::Threading::{
    BELOW_NORMAL_PRIORITY_CLASS, CREATE_NO_WINDOW, CREATE_SUSPENDED, SetProcessAffinityMask,
    WaitForSingleObject,
};

use super::super::networks::{
    DefaultRoute, LEG_COMMAND, LEG_LIMIT_S, LEG_SCRIPT, LegReport, Legs, Networks, SELF_HEAL_TASK,
    Scan, addresses, asked_about, is_leg_rule, legs, lets_in, parse_leg, place_of, profile_on,
    settle, shut_by, split_args, stored, verdict,
};
use super::super::{Layout, Value, hub};
use super::{cpu_count, file_there, links, resume, system_root, system32, wide};

/// The most instances a PC has (install.ps1's `-Instance` range).
const INSTANCES: u32 = 16;

const FIREWALL: &str = r"SYSTEM\CurrentControlSet\Services\SharedAccess\Parameters\FirewallPolicy";
const FIREWALL_POLICY: &str = r"SOFTWARE\Policies\Microsoft\WindowsFirewall";

/// The networks of each address an enabled instance serves on.
pub fn read(scan: Scan) -> Vec<Result<Networks, String>> {
    let found = (1..=INSTANCES).filter_map(instance_address).collect();
    let instances = (1..=INSTANCES)
        .filter_map(|n| service_program(&instance_service(n)))
        .collect();
    let shut = shut_out(&asked_about(instances, service_program(hub::SERVICE)));
    addresses(found)
        .into_iter()
        .map(|ip| {
            read_for(ip?, scan).map(|n| Networks {
                shut_out: shut.clone(),
                ..n
            })
        })
        .collect()
}

fn instance_service(n: u32) -> String {
    format!("dasio-{n}")
}

/// The program the service `name` runs; `None` when it is not installed,
/// disabled or unreadable ([`instance_address`] and the hub's own check say
/// why then).
pub fn service_program(name: &str) -> Option<String> {
    let path = enabled_service(name).ok()??;
    split_args(&path).into_iter().next()
}

/// The programs of `programs` the firewall does not let in, in a profile
/// that is on ([`shut_by`]).
pub fn shut_out(programs: &[String]) -> Result<Vec<String>, String> {
    const PROFILES: usize = 3;
    let off = profiles_off()?;
    if off.len() == PROFILES {
        return Ok(Vec::new());
    }
    let blocks = profiles_without("DefaultInboundAction", lets_in)?
        .iter()
        .any(|p| !off.contains(p));
    let mut found = vec![Vec::new(); programs.len()];
    each_rule(|rule| {
        for (exe, verdicts) in programs.iter().zip(&mut found) {
            verdicts.push(verdict(rule, exe));
        }
    })?;
    let shut = programs.iter().zip(&found);
    Ok(shut
        .filter(|(_, verdicts)| shut_by(verdicts, blocks))
        .map(|(exe, _)| exe.clone())
        .collect())
}

/// The command line of the service `name`; `None` when it is not installed
/// or disabled.
fn enabled_service(name: &str) -> Result<Option<String>, String> {
    const DISABLED: u32 = 4;
    let key = format!(r"SYSTEM\CurrentControlSet\Services\{name}");
    match super::read(&key, "ImagePath")? {
        None => Ok(None),
        Some(Value::String(path)) => {
            let disabled = super::read(&key, "Start") == Ok(Some(Value::Dword(DISABLED)));
            Ok((!disabled).then_some(path))
        }
        Some(other) => Err(format!("its service's path reads {other:?}")),
    }
}

/// Instance `n`'s address now; `None` when it is not installed, disabled,
/// or on the test clock.
fn instance_address(n: u32) -> Option<Result<Ipv4Addr, String>> {
    let place = match enabled_service(&instance_service(n)) {
        Ok(None) => return None,
        Ok(Some(path)) => place_of(&path, |config| {
            std::fs::read_to_string(config).map_err(|e| format!("{config}: {e}"))
        }),
        Err(e) => Err(e),
    };
    match place {
        Ok(None) => None,
        Ok(Some(place)) => Some(crate::place::address(&place, true)),
        Err(e) => Some(Err(e)),
    }
    .map(|r| r.map_err(|e| format!("dasio-{n}: {e}")))
}

/// The networks of a device on `ip`.
pub fn read_for(ip: Ipv4Addr, scan: Scan) -> Result<Networks, String> {
    let (dante, vlan) = crate::kernel_tx::windows::dante_adapter(ip)?;
    let ifaces = links::by_index()?;
    let adapter = ifaces
        .iter()
        .find(|i| i.if_index == dante)
        .map(|i| i.name.clone())
        .ok_or_else(|| format!("{ip}: interface {dante} is not in the PC's list"))?;
    let legs = default_routes(&ifaces).and_then(|routes| legs(dante, vlan, &routes));
    let two = legs == Ok(Legs::Two);
    let (profiles_off, group_rules) = (profiles_off(), group_rules());
    let leg = matches!(scan, Scan::Reuse | Scan::Whole).then(|| {
        let mode = legs.as_ref().map_or(Legs::One, |l| *l).mode();
        // Beside this exe: the installed one's or the bundle's.
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let script = exe.with_file_name(LEG_SCRIPT);
        if !file_there(&script.to_string_lossy())? {
            return Err(format!("{} is not there", script.display()));
        }
        let bytes = std::fs::read(&script).map_err(|e| format!("{}: {e}", script.display()))?;
        let key = stored::Key {
            mode: mode.into(),
            adapter: adapter.clone(),
            script: stored::fingerprint(&bytes),
        };
        let store = stored::open(Path::new(stored::STORE_PATH), stored::STORE_WAIT);
        // After the wait for another check's run, which is not in the
        // future then.
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        stored::report(store, key, scan == Scan::Reuse, now, || {
            run_leg(&script, mode, &adapter, two, LEG_LIMIT_S)
                .map(|r| settle(r, &profiles_off, &group_rules))
        })
    });
    Ok(Networks {
        route: if two {
            crate::kernel_tx::windows::route_of(ip)
                .map(|_| ())
                .map_err(|e| e.to_string())
        } else {
            Ok(())
        },
        profiles_off,
        group_rules,
        shut_out: Ok(Vec::new()),
        self_heal: system32().and_then(|dir| file_there(&format!(r"{dir}\Tasks\{SELF_HEAL_TASK}"))),
        leg,
        adapter,
        legs,
    })
}

/// The adapters holding an IPv4 default route.
fn default_routes(ifaces: &[links::Iface]) -> Result<Vec<DefaultRoute>, String> {
    const ETHERNET: u32 = 6;
    const WIFI: u32 = 71;
    let mut table: *mut MIB_IPFORWARD_TABLE2 = std::ptr::null_mut();
    // SAFETY: a writable pointer; the call allocates the table, freed below.
    let r = unsafe { GetIpForwardTable2(AF_INET, &mut table) };
    if r != 0 {
        return Err(format!(
            "the routes: {}",
            std::io::Error::from_raw_os_error(r as i32)
        ));
    }
    // SAFETY: the table the call returned holds `NumEntries` rows, reached
    // through a raw pointer to its start (a C flexible array).
    let rows = unsafe {
        let first = std::ptr::addr_of!((*table).Table).cast::<MIB_IPFORWARD_ROW2>();
        std::slice::from_raw_parts(first, (*table).NumEntries as usize)
    };
    let found = rows
        .iter()
        .filter(|r| r.DestinationPrefix.PrefixLength == 0)
        .map(|r| DefaultRoute {
            if_index: r.InterfaceIndex,
            lan: ifaces
                .iter()
                .any(|i| i.if_index == r.InterfaceIndex && matches!(i.kind, ETHERNET | WIFI)),
        })
        .collect();
    // SAFETY: allocated by GetIpForwardTable2, freed once, rows no longer used.
    unsafe { FreeMibTable(table.cast()) };
    Ok(found)
}

/// The firewall profiles that are off, by Windows' names.
pub fn profiles_off() -> Result<Vec<String>, String> {
    profiles_without("EnableFirewall", profile_on)
}

/// The firewall profiles whose `value` (a policy's first, then the PC's
/// own) is not as `holds` wants it, by Windows' names.
fn profiles_without(
    value: &str,
    holds: fn(&[Option<Value>]) -> bool,
) -> Result<Vec<String>, String> {
    // The private profile is `StandardProfile` in the PC's own store, and
    // either name in a policy.
    let profiles: [(&str, &[&str], &str); 3] = [
        ("Domain", &["DomainProfile"], "DomainProfile"),
        (
            "Private",
            &["PrivateProfile", "StandardProfile"],
            "StandardProfile",
        ),
        ("Public", &["PublicProfile"], "PublicProfile"),
    ];
    let mut off = Vec::new();
    for (name, policy, own) in profiles {
        let mut values = Vec::new();
        for p in policy {
            values.push(super::read(&format!(r"{FIREWALL_POLICY}\{p}"), value)?);
        }
        values.push(super::read(&format!(r"{FIREWALL}\{own}"), value)?);
        if !holds(&values) {
            off.push(name.to_string());
        }
    }
    Ok(off)
}

/// The active Block rules of dstack's group in the PC's own rule store.
pub fn group_rules() -> Result<usize, String> {
    let mut count = 0;
    each_rule(|rule| count += usize::from(is_leg_rule(rule)))?;
    Ok(count)
}

/// Every rule of the PC's own rule store.
fn each_rule(mut see: impl FnMut(&str)) -> Result<(), String> {
    let path = format!(r"{FIREWALL}\FirewallRules");
    let mut h: HKEY = std::ptr::null_mut();
    let k = wide(&path);
    // SAFETY: a valid name; the key is closed below when opened.
    let r = unsafe { RegOpenKeyExW(HKEY_LOCAL_MACHINE, k.as_ptr(), 0, KEY_READ, &mut h) };
    if r != ERROR_SUCCESS {
        return Err(format!(r"HKLM\{path}: os error {r}"));
    }
    // The longest value name Windows allows, and a rule far past any real
    // one (a longer value is an error, never skipped).
    let mut name = vec![0u16; 16_384];
    let mut data = vec![0u16; 64 * 1024];
    let mut end = ERROR_NO_MORE_ITEMS;
    for i in 0.. {
        let mut name_len = name.len() as u32;
        let mut bytes = std::mem::size_of_val(data.as_slice()) as u32;
        let mut kind = 0;
        // SAFETY: an open key; the buffers hold the sizes given with them.
        let r = unsafe {
            RegEnumValueW(
                h,
                i,
                name.as_mut_ptr(),
                &mut name_len,
                std::ptr::null(),
                &mut kind,
                data.as_mut_ptr().cast(),
                &mut bytes,
            )
        };
        if r != ERROR_SUCCESS {
            end = r;
            break;
        }
        if kind == REG_SZ {
            see(&super::from_wide(&data[..bytes as usize / 2]));
        }
    }
    // SAFETY: opened above, closed once.
    unsafe { RegCloseKey(h) };
    match end {
        ERROR_NO_MORE_ITEMS => Ok(()),
        ERROR_MORE_DATA => Err(format!(r"HKLM\{path}: a value longer than 128 KiB")),
        r => Err(format!(r"HKLM\{path}: os error {r}")),
    }
}

/// Runs dstack's `script` in one Windows PowerShell, below normal, with no
/// window, on the system CPUs (never dasio's or the DAW's), at most
/// `limit_s`. Its WMI work runs in WmiPrvSE, where none of that holds: that
/// is why it runs rarely ([`stored`]).
pub fn run_leg(
    script: &Path,
    mode: &str,
    adapter: &str,
    ask_task: bool,
    limit_s: u32,
) -> Result<LegReport, String> {
    let cpus = Layout::of(cpu_count()?, 1).system_mask() as usize;
    let shell = format!(
        r"{}\System32\WindowsPowerShell\v1.0\powershell.exe",
        system_root()?
    );
    let mut child = Command::new(&shell)
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-ExecutionPolicy",
            "Bypass",
        ])
        .args(["-Command", LEG_COMMAND])
        .env("DASIO_LEG_SCRIPT", script)
        .env("DASIO_LEG_MODE", mode)
        .env("DASIO_LEG_ADAPTER", adapter)
        .env("DASIO_LEG_TASK", if ask_task { SELF_HEAL_TASK } else { "" })
        // PowerShell 7's, when the check runs from it: Windows PowerShell
        // would load that version's modules.
        .env_remove("PSModulePath")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .creation_flags(BELOW_NORMAL_PRIORITY_CLASS | CREATE_NO_WINDOW | CREATE_SUSPENDED)
        .spawn()
        .map_err(|e| format!("{shell}: {e}"))?;
    // On its CPUs before it runs at all.
    // SAFETY: the child's process handle, open while `child` lives.
    let placed = match unsafe { SetProcessAffinityMask(child.as_raw_handle(), cpus) } {
        0 => Err(format!(
            "not moved to CPUs {cpus:#x}: {}",
            std::io::Error::last_os_error()
        )),
        _ => resume(&child),
    };
    if let Err(e) = placed {
        let _ = child.kill().and_then(|()| child.wait());
        return Err(format!("PowerShell {e}"));
    }
    // Both pipes are read while it runs: a full one would stop it.
    let out = drain(child.stdout.take());
    let err = drain(child.stderr.take());
    // SAFETY: the child's process handle, open while `child` lives.
    let waited = unsafe { WaitForSingleObject(child.as_raw_handle(), limit_s * 1000) };
    if waited != WAIT_OBJECT_0 {
        let killed = child.kill().and_then(|()| child.wait());
        let how = killed.map_or_else(|e| format!("not ended: {e}"), |_| "ended".into());
        return Err(format!("still running after {limit_s} s, {how}"));
    }
    let status = child.wait().map_err(|e| e.to_string())?;
    // Bounded too: a process it left behind could hold a pipe open.
    let text = |rx: mpsc::Receiver<Vec<u8>>| {
        rx.recv_timeout(Duration::from_secs(5))
            .map(|b| String::from_utf8_lossy(&b).into_owned())
            .unwrap_or_default()
    };
    let (out, err) = (text(out), text(err));
    let said = err.trim().lines().next().unwrap_or("").to_string();
    parse_leg(&out, format!("{status} {said}").trim())
}

/// Everything `pipe` gives, read on a thread of its own.
fn drain(pipe: Option<impl Read + Send + 'static>) -> mpsc::Receiver<Vec<u8>> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(mut p) = pipe {
            // What came before an error is still read; no result in it is
            // a finding.
            let _ = p.read_to_end(&mut buf);
        }
        let _ = tx.send(buf);
    });
    rx
}
