//! The PC's shared Dante name service, dstack's `dmdns` (dasio#361).
//!
//! On a PC one process answers the Dante mDNS for every dstack device
//! (dstack's owner decision of 15.12.2026). Without it each app answers for
//! itself, and on a PC whose Dante leg has the 5353 rule a device is not
//! found on the network at all. The installer brings it; the check reads its
//! status on this PC.

use std::io::{ErrorKind, Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::time::{Duration, Instant};

use super::networks::Scan;
use super::{Problem, Profile, Reader};

/// The Windows service the hub runs as.
pub const SERVICE: &str = "dmdns";

/// Where the hub serves its status on the PC itself (dstack's
/// `announce::link::API_PORT`).
pub const STATUS_AT: ([u8; 4], u16) = ([127, 0, 0, 1], 8712);

/// The longest a status read takes, connect and answer together.
pub const READ_WAIT: Duration = Duration::from_secs(2);

/// The most bytes of an answer read (a status is under 2 KB).
const ANSWER_MAX: usize = 64 * 1024;

/// The hub's status text at `at` (`GET /api/status`), or why there is none,
/// within `wait`.
pub fn read(at: SocketAddr, wait: Duration) -> Result<String, String> {
    let until = Instant::now() + wait;
    let late = || format!("no whole answer within {} ms", wait.as_millis());
    let mut s = TcpStream::connect_timeout(&at, wait).map_err(|e| e.to_string())?;
    // HTTP/1.0: the answer ends with the connection.
    s.write_all(format!("GET /api/status HTTP/1.0\r\nHost: {at}\r\n\r\n").as_bytes())
        .map_err(|e| e.to_string())?;
    let mut answer = Vec::new();
    let mut buf = [0u8; 4096];
    loop {
        // No time left is no timeout to set: zero is refused.
        let left = until.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(late());
        }
        s.set_read_timeout(Some(left)).map_err(|e| e.to_string())?;
        match s.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => answer.extend_from_slice(&buf[..n]),
            Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {
                return Err(late());
            }
            Err(e) => return Err(e.to_string()),
        }
        if answer.len() > ANSWER_MAX {
            return Err(format!("more than {} KB: no status", ANSWER_MAX / 1024));
        }
    }
    body(&String::from_utf8_lossy(&answer))
}

/// The body of the HTTP answer `text`, when it is a 200.
fn body(text: &str) -> Result<String, String> {
    let (head, body) = text
        .split_once("\r\n\r\n")
        .filter(|(head, _)| head.starts_with("HTTP/"))
        .ok_or("no HTTP answer there")?;
    let line = head.lines().next().unwrap_or_default();
    if line.split(' ').nth(1) == Some("200") {
        Ok(body.to_string())
    } else {
        Err(line.to_string())
    }
}

/// The one problem of a PC whose hub is missing or not well, or without one
/// of the PC's dasio devices: only for a profile that names its Dante NIC,
/// and never at a device's start, which reads no networks either (it holds
/// no must-have item, and Windows takes 2 s to refuse a closed port). The
/// text holds none of the hub's counts: the service logs a problem again
/// only when its text changes.
pub fn check(p: &Profile, r: &dyn Reader) -> Option<Problem> {
    p.nic_guid.as_ref()?;
    if p.networks == Scan::Off {
        return None;
    }
    let found = match r.mdns_hub() {
        Ok(text) => judge(&text, || r.programs())?,
        Err(e) => format!("no answer ({e})"),
    };
    Some(Problem {
        what: "the PC's shared Dante name service (dmdns)".into(),
        found,
        want: "running with every dasio device on it (http://127.0.0.1:8712/api/status)".into(),
        why: "dstack's devices are found on the network through it; dasio's install.ps1 brings \
              it (dasio#361)"
            .into(),
        must: false,
    })
}

/// The dasio devices among the exe names `programs`, as the hub names them
/// (without `.exe`): one exe per instance, `dasio-<device name>.exe`.
fn devices(programs: &[String]) -> Vec<String> {
    let mut out: Vec<String> = programs
        .iter()
        .map(|exe| exe.to_ascii_lowercase())
        .filter_map(|exe| exe.strip_suffix(".exe").map(str::to_string))
        .filter(|exe| exe.starts_with("dasio-") && exe != "dasio-keep")
        .collect();
    out.sort();
    out
}

/// What is wrong with a hub that runs and serves `apps`, beside the
/// running `programs`. A device that started before the hub goes to it by
/// itself within 10 s (dstack 1.0.5); one that does not answers for itself.
fn left_out(apps: &[serde_json::Value], programs: &[String]) -> Option<String> {
    let served = |device: &String| {
        apps.iter()
            .filter_map(serde_json::Value::as_str)
            .any(|app| app.eq_ignore_ascii_case(device))
    };
    let out: Vec<String> = devices(programs)
        .into_iter()
        .filter(|d| !served(d))
        .collect();
    (!out.is_empty()).then(|| {
        format!(
            "{} not on it (a device goes to it within 10 s): restart them",
            out.join(", ")
        )
    })
}

/// The devices' records a hub announces under another name because another
/// host holds theirs, as its status lists them; `None` without one.
fn renamed(status: &serde_json::Value) -> Option<String> {
    let of = |r: &serde_json::Value, key: &str| {
        let text = r.get(key).and_then(serde_json::Value::as_str);
        text.unwrap_or("?").to_string()
    };
    let list: Vec<String> = status
        .get("renamed")?
        .as_array()?
        .iter()
        .map(|r| {
            let (record, now, by) = (of(r, "record"), of(r, "now"), of(r, "by"));
            format!("{record} is announced as {now}: {by} holds its name")
        })
        .collect();
    (!list.is_empty()).then(|| list.join(", "))
}

/// What is wrong with the hub that answers `text`; `None` when it is well.
/// `warn` is a hub that runs and serves: it says so for a minute after it
/// refused a lookup, which it does a few times after each start of its own,
/// and the device asks again (dstack's `announce/link/status.rs`). Its one
/// lasting reason, a name another host holds, is told by [`renamed`].
fn judge(text: &str, programs: impl FnOnce() -> Result<Vec<String>, String>) -> Option<String> {
    let status: serde_json::Value = serde_json::from_str(text).unwrap_or_default();
    let word = |key: &str| status.get(key).and_then(serde_json::Value::as_str);
    match (word("app"), word("health")) {
        (Some("dmdns"), Some("ok" | "warn")) => {
            let apps = status.get("apps")?.as_array()?;
            match programs() {
                Ok(programs) => left_out(apps, &programs).or_else(|| renamed(&status)),
                Err(e) => Some(format!("the PC's devices unknown ({e})")),
            }
        }
        (Some("dmdns"), Some(health)) => Some(format!("health {health}")),
        (Some("dmdns"), None) => Some("health not told".into()),
        (Some(app), _) => Some(format!("{app} answers there")),
        (None, _) => Some("another program answers there".into()),
    }
}
