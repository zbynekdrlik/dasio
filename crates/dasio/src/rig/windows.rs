//! The Windows glue of the bridge's rig service (dasio#392): dstack's
//! shared contract server over [`crate::rig`]. Its thread is one of the
//! process's helper threads (the placer keeps it off the sound's CPUs).

use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Instant, SystemTime};

use dstack::device::{DeviceConfig, DeviceState};
use dstack_asio::{RunState, Status};
use dstack_endpoint::contract::{self, Info, Service};
use serde_json::{Map, Value, json};

use super::{Names, TAKEN_WITHIN};
use crate::gains::{self, Live};

/// What the API reads and sets.
pub struct Bridge {
    /// The running gains, kept by the run loop.
    pub live: Arc<Mutex<Live>>,
    /// The ASIO runner's status.
    pub runner: Arc<Mutex<Status>>,
    /// The ASIO driver's name.
    pub driver: String,
    /// The device's config: its channels' names, with the state file's
    /// renames over them.
    pub cfg: DeviceConfig,
    /// The instance's folder.
    pub dir: PathBuf,
    /// The names as last read, and the state file's time then.
    pub names: Mutex<Option<(Option<SystemTime>, Names)>>,
    /// One write at a time ([`super::apply`]); the run loop's end waits
    /// for it.
    pub one: Arc<Mutex<()>>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Bridge {
    /// The channels' names now; the config's own while the state file does
    /// not read (a rename is being written). Read only when the file
    /// changed: the loader is the start's, it logs, and the status is asked
    /// for every two seconds.
    fn names(&self) -> Names {
        let time = std::fs::metadata(&self.cfg.state_file).and_then(|m| m.modified());
        let time = time.ok();
        let mut last = lock(&self.names);
        if let Some((at, names)) = &*last
            && *at == time
        {
            return names.clone();
        }
        match DeviceState::load_or_default(&self.cfg) {
            Ok(s) => {
                let names = Names { rx: s.rx, tx: s.tx };
                *last = Some((time, names.clone()));
                names
            }
            Err(_) => Names {
                rx: self.cfg.rx.clone(),
                tx: self.cfg.tx.clone(),
            },
        }
    }
}

impl Service for Bridge {
    fn status(&self) -> Map<String, Value> {
        let stopped = {
            let s = lock(&self.runner);
            (s.state != RunState::Running).then(|| match &s.reason {
                Some(why) => why.to_string(),
                None => format!("{:?}", s.state),
            })
        };
        let names = self.names();
        super::status(
            &lock(&self.live),
            &names,
            &self.driver,
            stopped.as_deref(),
            Instant::now(),
        )
    }

    fn config(&self) -> Value {
        super::settings(&lock(&self.live))
    }

    fn apply_config(&self, config: Value, _caller: &str) -> Result<Value, String> {
        let path = self.dir.join(gains::FILE);
        let names = self.names();
        super::apply(&self.live, &self.one, &path, &config, &names, TAKEN_WITHIN)
    }

    fn schema(&self) -> Value {
        let names = self.names();
        super::schema(&lock(&self.live), &names)
    }

    fn sources(&self) -> Value {
        json!({ "errors": [] })
    }

    fn switchable(&self) -> bool {
        false
    }

    fn set_state(&self, _on: bool, _caller: &str) -> Result<(), String> {
        Err("the bridge is never switched off from here".into())
    }
}

/// Serves `bridge` as the instance folder's `rig.toml` says: the address,
/// `None` without the file.
pub fn start(dir: &Path, bridge: Bridge) -> Result<Option<SocketAddr>, String> {
    let Some(cfg) = super::setup(dir)? else {
        return Ok(None);
    };
    let token = match &cfg.token_file {
        None => None,
        Some(f) => {
            let text = std::fs::read_to_string(f)
                .map_err(|e| format!("{}: `token_file` {}: {e}", super::FILE, f.display()))?;
            let token = text.lines().next().unwrap_or("").trim().to_string();
            if token.is_empty() {
                return Err(format!(
                    "{}: `token_file` {} is empty",
                    super::FILE,
                    f.display()
                ));
            }
            Some(token)
        }
    };
    let started = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis());
    let info = Info {
        app: "dasio".into(),
        version: crate::VERSION.into(),
        run_id: format!("{}-{started:x}", std::process::id()),
        machine: contract::machine::this_machine(Some(&cfg.machine))?,
    };
    contract::serve(cfg.addr, info, token, Arc::new(bridge)).map(|(_, at)| Some(at))
}

#[cfg(test)]
mod tests;
