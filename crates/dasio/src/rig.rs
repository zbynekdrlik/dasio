//! A bridge instance as a rig service (dasio#392): its gains shown and set
//! by dcontroller over the rig-service contract, version 2 (dcontroller's
//! `docs/rig-service-contract.md`), with dstack's shared server
//! (`dstack_endpoint::contract`; the Windows glue is `windows`).
//!
//! On only with [`FILE`] in the instance's folder:
//!
//! ```toml
//! addr = "0.0.0.0:8795"      # where it answers
//! machine = "soundgrid-pp"   # the PC's rig name
//! token_file = 'C:\...'      # optional: a write must carry this token
//! ```
//!
//! The store of every setting stays `gains.toml` ([`crate::gains`]): a write
//! ([`apply`]) puts the file down and answers once the running bridge has
//! taken it, so the answer is what runs, never only what was asked. A write
//! that is refused changes nothing: one the bridge does not take in time is
//! taken back, one that leaves out a gain that runs is refused (nobody asked
//! for the louder sound), and so is one over a file somebody just changed.
//!
//! **Refused, never limited** ([`refusal`]): a change that makes a channel
//! louder is refused when its highest level of the last hour would then be
//! over full scale. dasio puts no limiter into the sound. What is cut later
//! (a source became louder) shows in the status' `problems`.
//!
//! Portable and tested on every OS but for the glue.

use std::collections::{BTreeMap, BTreeSet};
use std::io::Write as _;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError, TryLockError};
use std::time::{Duration, Instant};

use serde_json::{Map, Value, json};

use crate::gains::{
    Difference, Gains, Live, MAX_DB, MAX_DIFFERENCE_DB, MIN_DB, MIN_DIFFERENCE_DB, factor,
};
use crate::levels::{self, View};

#[cfg(windows)]
pub mod windows;

/// The file in the instance's folder that switches the API on.
pub const FILE: &str = "rig.toml";

/// The config's shape (the contract's top-level `version`): raised only
/// when a key's meaning changes.
pub const VERSION: u64 = 1;

/// How long a write waits for the running bridge to take the file: the run
/// loop reads it once a second and takes it after two equal reads. Under
/// the 5 s dcontroller waits for the answer, so it hears the refusal.
pub const TAKEN_WITHIN: Duration = Duration::from_secs(4);

/// `rig.toml` as read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    pub addr: SocketAddr,
    /// The PC's rig name (contract §2), never its Windows name.
    pub machine: String,
    pub token_file: Option<PathBuf>,
}

/// Reads `rig.toml`'s `text`.
pub fn config(text: &str) -> Result<Config, String> {
    let text = text.trim_start_matches('\u{feff}');
    let table: toml::Table = text.parse().map_err(|e| format!("{FILE}: {e}"))?;
    const KEYS: [&str; 3] = ["addr", "machine", "token_file"];
    if let Some(k) = table.keys().find(|k| !KEYS.contains(&k.as_str())) {
        return Err(format!(
            "{FILE}: unknown key `{k}` (known: {})",
            KEYS.join(", ")
        ));
    }
    let string = |key: &str| match table.get(key) {
        None => Ok(None),
        Some(toml::Value::String(s)) if !s.trim().is_empty() => Ok(Some(s.trim().to_string())),
        Some(_) => Err(format!("{FILE}: `{key}` must be a non-empty string")),
    };
    let needed = |key: &str| string(key)?.ok_or_else(|| format!("{FILE}: `{key}` is missing"));
    let addr = needed("addr")?;
    Ok(Config {
        addr: addr
            .parse()
            .map_err(|_| format!("{FILE}: `addr` \"{addr}\" is no address and port"))?,
        machine: needed("machine")?,
        token_file: string("token_file")?.map(PathBuf::from),
    })
}

/// The API's config in the instance folder `dir`: `None` without the file.
pub fn setup(dir: &Path) -> Result<Option<Config>, String> {
    match std::fs::read_to_string(dir.join(FILE)) {
        Ok(text) => config(&text).map(Some),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("{FILE}: {e}")),
    }
}

/// The device's channel names as it lists them now.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Names {
    pub rx: Vec<String>,
    pub tx: Vec<String>,
}

/// A channel's key in the config: two digits, so the form's order is the
/// channels' order.
fn key(ch: usize) -> String {
    format!("{:02}", ch + 1)
}

/// A TX channel as the form and the messages name it: number and name.
fn title(ch: usize, names: &[String]) -> String {
    match names.get(ch) {
        Some(name) => format!("{} {name}", key(ch)),
        None => key(ch),
    }
}

/// The running gains as the contract's config object.
pub fn settings(live: &Live) -> Value {
    let g = live.gains();
    // By name, whatever the patch's order: the config's text (its ETag)
    // changes only with a value.
    let mut sources: BTreeMap<String, Value> = g
        .to_asio_devices
        .iter()
        .map(|(name, db)| (name.clone(), json!(db)))
        .collect();
    // Every device patched into the bridge is listed, so there is a field
    // for it; 0 dB is no gain.
    for name in live.patched().iter().flatten() {
        if !sources.keys().any(|k| k.eq_ignore_ascii_case(name)) {
            sources.insert(name.clone(), json!(0.0));
        }
    }
    let inputs: Map<String, Value> = g
        .to_asio_channels
        .iter()
        .map(|(ch, db)| (key(*ch), json!(db)))
        .collect();
    let channels: Map<String, Value> = (0..live.shown().from_asio.len())
        .map(|ch| {
            let own = g.from_asio_channels.get(&ch).copied().unwrap_or(0.0);
            let follows = g.difference.tx.contains(&ch);
            (key(ch), json!({"gain_db": own, "follows": follows}))
        })
        .collect();
    json!({
        "level_difference_db": g.difference.db,
        "sources": sources,
        "inputs": inputs,
        "channels": channels,
        "version": VERSION,
    })
}

/// The object's member `key`, required: a write carries the whole config,
/// and a key left out must never end a gain in silence.
fn member<'a>(of: &'a Map<String, Value>, at: &str, key: &str) -> Result<&'a Value, String> {
    of.get(key).ok_or_else(|| format!("{at}{key} is missing"))
}

fn object<'a>(v: &'a Value, at: &str) -> Result<&'a Map<String, Value>, String> {
    v.as_object().ok_or_else(|| format!("{at} is no object"))
}

/// No key of `of` but `known`.
fn only(of: &Map<String, Value>, at: &str, known: &[&str]) -> Result<(), String> {
    match of.keys().find(|k| !known.contains(&k.as_str())) {
        Some(k) => Err(format!("{at}{k} is not known")),
        None => Ok(()),
    }
}

fn number(v: &Value, at: &str, min: f64, max: f64) -> Result<f64, String> {
    v.as_f64()
        .filter(|n| (min..=max).contains(n))
        .ok_or_else(|| format!("{at} must be a number of dB, {min} to {max}, not {v}"))
}

/// The channel a config key names, 0-based, of `count`.
fn channel(k: &str, at: &str, count: usize) -> Result<usize, String> {
    k.parse::<usize>()
        .ok()
        .filter(|n| (1..=count).contains(n))
        .map(|n| n - 1)
        .ok_or_else(|| format!("{at}{k} is not one of the {count} channels"))
}

/// The gains of a whole config object for a device with `rx` RX and `tx` TX
/// channels, or why not (`"<field> ..."`, the contract's refusal).
pub fn gains_of(config: &Value, rx: usize, tx: usize) -> Result<Gains, String> {
    let c = object(config, "config")?;
    only(
        c,
        "",
        &[
            "version",
            "level_difference_db",
            "sources",
            "inputs",
            "channels",
        ],
    )?;
    let version = member(c, "", "version")?;
    if version.as_u64() != Some(VERSION) {
        return Err(format!("version {version} is not {VERSION}"));
    }
    let db = number(
        member(c, "", "level_difference_db")?,
        "level_difference_db",
        MIN_DIFFERENCE_DB,
        MAX_DIFFERENCE_DB,
    )?;
    let mut gains = Gains::default();
    for (name, v) in object(member(c, "", "sources")?, "sources")? {
        let at = format!("sources.{name}");
        if name.trim().is_empty() {
            return Err("sources has a device without a name".into());
        }
        if gains
            .to_asio_devices
            .keys()
            .any(|k| k.eq_ignore_ascii_case(name))
        {
            return Err(format!("{at} is given twice"));
        }
        let gain = number(v, &at, MIN_DB, MAX_DB)?;
        gains.to_asio_devices.insert(name.clone(), gain);
    }
    for (k, v) in object(member(c, "", "inputs")?, "inputs")? {
        let ch = channel(k, "inputs.", rx)?;
        let gain = number(v, &format!("inputs.{k}"), MIN_DB, MAX_DB)?;
        if gains.to_asio_channels.insert(ch, gain).is_some() {
            return Err(format!("inputs.{k} is given twice"));
        }
    }
    let mut seen = BTreeSet::new();
    let mut follow = BTreeSet::new();
    for (k, v) in object(member(c, "", "channels")?, "channels")? {
        let ch = channel(k, "channels.", tx)?;
        let at = format!("channels.{k}.");
        if !seen.insert(ch) {
            return Err(format!("channels.{k} is given twice"));
        }
        let v = object(v, at.trim_end_matches('.'))?;
        only(v, &at, &["gain_db", "follows"])?;
        let own = number(
            member(v, &at, "gain_db")?,
            &format!("{at}gain_db"),
            MIN_DB,
            MAX_DB,
        )?;
        let follows = member(v, &at, "follows")?
            .as_bool()
            .ok_or_else(|| format!("{at}follows must be true or false"))?;
        if follows {
            follow.insert(ch);
        }
        gains.from_asio_channels.insert(ch, own);
    }
    if let Some(ch) = (0..tx).find(|ch| !seen.contains(ch)) {
        return Err(format!("channels.{} is missing", key(ch)));
    }
    gains.difference = Difference { db, tx: follow };
    // 0 dB is no gain: the config that runs then equals the one written.
    gains.to_asio_devices.retain(|_, db| *db != 0.0);
    gains.to_asio_channels.retain(|_, db| *db != 0.0);
    gains.from_asio_channels.retain(|_, db| *db != 0.0);
    Ok(gains)
}

/// The running gain that `config` (a whole one, [`gains_of`]) leaves out,
/// as a refusal: it would end, and the sound could become louder, without
/// anybody having asked for it (an older scene without that device).
fn left_out(running: &Gains, config: &Value) -> Option<String> {
    let has = |part: &str, same: &dyn Fn(&str) -> bool| {
        let keys = config[part].as_object();
        keys.is_some_and(|m| m.keys().any(|k| same(k)))
    };
    let why = |at: String, db: f64| {
        format!("{at} is missing, its gain of {db:+.1} dB runs: 0 ends it, leaving it out does not")
    };
    let device = running
        .to_asio_devices
        .iter()
        .find(|(name, db)| **db != 0.0 && !has("sources", &|k| k.eq_ignore_ascii_case(name)));
    if let Some((name, db)) = device {
        return Some(why(format!("sources.{name}"), *db));
    }
    let input = running
        .to_asio_channels
        .iter()
        .find(|(ch, db)| **db != 0.0 && !has("inputs", &|k| k.parse() == Ok(**ch + 1)));
    input.map(|(ch, db)| why(format!("inputs.{}", key(*ch)), *db))
}

/// The first channel `new` raises over the range's top: `new` and `run` are
/// what each channel's gains add up to. The file clamps such a sum; here
/// somebody asked for it. One that runs already (by hand, or by a new
/// patch) may stay, or no other change could be made.
fn too_much(new: &[f64], run: &[f64]) -> Option<usize> {
    (0..new.len()).find(|&ch| new[ch] > MAX_DB && new[ch] > run[ch])
}

/// Why `new` is not taken over the running gains at `now`: it raises a
/// channel's gains to a sum over the range's top ([`too_much`]; an input
/// nobody ever fed does not count), or a channel it makes louder would, at
/// its highest level of the last hour, be over full scale. A channel that
/// was silent for an hour has no such level.
pub fn refusal(live: &Live, new: &Gains, names: &Names, now: Instant) -> Option<String> {
    let outputs = live.shown().from_asio.len();
    let sums = new.from_asio_sums(outputs);
    if let Some(ch) = too_much(&sums, &live.gains().from_asio_sums(outputs)) {
        return Some(format!(
            "channels.{}.gain_db and the level difference make {:+.1} dB: at most {MAX_DB:+.1}",
            key(ch),
            sums[ch]
        ));
    }
    // An input nobody ever fed: no sum.
    let fed = |sums: Vec<f64>| -> Vec<f64> {
        let with = sums.into_iter().zip(live.sources());
        with.map(|(db, s)| s.as_ref().map_or(0.0, |_| db)).collect()
    };
    let sums = fed(new.to_asio_sums(live.sources()));
    if let Some(ch) = too_much(&sums, &fed(live.gains().to_asio_sums(live.sources()))) {
        return Some(format!(
            "input {}: its gains and the level difference make {:+.1} dB: at most {MAX_DB:+.1}",
            title(ch, &names.rx),
            sums[ch]
        ));
    }
    let hot =
        |was: &[f64], gain: Vec<f64>, level: &dyn Fn(usize) -> View, of: &str, n: &[String]| {
            gain.iter()
                .zip(was)
                .enumerate()
                .filter(|(_, (gain, was))| gain > was)
                .filter_map(|(ch, (gain, _))| {
                    let top = level(ch).hour_before?;
                    let over = top + gain;
                    levels::is_cut(factor(over)).then(|| {
                    format!(
                        "{of} {} reached {top:.1} dBFS in the last hour: a gain of {gain:+.1} dB \
                         would cut it by {over:.1} dB",
                        title(ch, n)
                    )
                })
                })
                .collect::<Vec<_>>()
        };
    let mut why = hot(
        &live.gains().from_asio(outputs),
        new.from_asio(outputs),
        &|ch| live.from_asio_level(ch, now),
        "channel",
        &names.tx,
    );
    why.extend(hot(
        // Both by the same sources: a channel without one keeps the gain of
        // its last, which it has again when it is patched back.
        &live.gains().to_asio(live.sources()),
        new.to_asio(live.sources()),
        &|ch| live.to_asio_level(ch, now),
        "input",
        &names.rx,
    ));
    (!why.is_empty()).then(|| why.join("; "))
}

/// Writes `text` to `path` in one step, on the disk before its name is: a
/// reader sees the old or the new file, never a part, also after a power
/// cut (an empty file would be no gain at all at the next start).
fn write(path: &Path, text: &[u8]) -> Result<(), String> {
    let new = path.with_extension("toml.new");
    let put = || {
        let mut f = std::fs::File::create(&new)?;
        f.write_all(text)?;
        f.sync_all()?;
        drop(f);
        std::fs::rename(&new, path)
    };
    put().map_err(|e| {
        let _ = std::fs::remove_file(&new); // the write's own error counts
        format!("gains.toml could not be written: {e}")
    })
}

/// The file's bytes, `None` without the file. Any other error is one: a
/// file that does not read is no missing file.
fn bytes(path: &Path) -> Result<Option<Vec<u8>>, String> {
    match std::fs::read(path) {
        Ok(b) => Ok(Some(b)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("gains.toml could not be read: {e}")),
    }
}

/// Puts the file back as it was before our `text` (`None`: there was none),
/// unless somebody changed it since.
fn take_back(path: &Path, text: &str, before: Option<&[u8]>) -> Result<(), String> {
    if bytes(path)?.as_deref() != Some(text.as_bytes()) {
        return Ok(());
    }
    match before {
        Some(before) => write(path, before),
        None => std::fs::remove_file(path).map_err(|e| e.to_string()),
    }
}

/// The contract's `PUT /api/config`: checks `config`, writes the gains file
/// `path` and waits at most `within` for the running bridge (`live`, kept
/// by the run loop) to take it. The config that runs then, or the refusal,
/// which changes nothing. `one` lets one write through at a time: the
/// server's own guard ends with a caller that hangs up, this one with the
/// write; the run loop's end waits for it too.
pub fn apply(
    live: &Mutex<Live>,
    one: &Mutex<()>,
    path: &Path,
    config: &Value,
    names: &Names,
    within: Duration,
) -> Result<Value, String> {
    let start = Instant::now();
    let _one = match one.try_lock() {
        Ok(g) => g,
        Err(TryLockError::Poisoned(g)) => g.into_inner(),
        Err(TryLockError::WouldBlock) => {
            return Err("config: another change is just being taken, try again".into());
        }
    };
    let lock = || live.lock().unwrap_or_else(PoisonError::into_inner);
    let before = bytes(path)?;
    let read = std::fs::read_to_string(path);
    let new = {
        let l = lock();
        let (rx, tx) = (l.shown().to_asio.len(), l.shown().from_asio.len());
        let new = gains_of(config, rx, tx)?;
        if l.closed() {
            return Err("config: dasio is stopping, nothing changed".into());
        }
        if !l.keeper().decided_on(read) {
            return Err("config: gains.toml was just changed, try again in a few seconds".into());
        }
        if let Some(why) = left_out(l.gains(), config) {
            return Err(why);
        }
        // Nothing to write: a file made by hand keeps its comments.
        if new == *l.gains() && l.shown().problem.is_none() {
            return Ok(settings(&l));
        }
        if let Some(why) = refusal(&l, &new, names, Instant::now()) {
            return Err(why);
        }
        new
    };
    let text = new.to_toml();
    write(path, text.as_bytes())?;
    let why = loop {
        {
            let l = lock();
            if *l.gains() == new && l.shown().problem.is_none() {
                return Ok(settings(&l));
            }
            if l.closed() {
                break "dasio is stopping".to_string();
            }
        }
        let Some(left) = within.checked_sub(start.elapsed()) else {
            break format!("the bridge did not take it within {} s", within.as_secs());
        };
        std::thread::sleep(left.min(Duration::from_millis(50)));
    };
    let back = match take_back(path, &text, before.as_deref()) {
        Ok(()) => "nothing changed".to_string(),
        Err(e) => format!("and the file could not be put back, it may still be taken: {e}"),
    };
    Err(format!("config: {why}, {back}"))
}

/// The JSON Schema of the config, its fields named by the device's own
/// channels.
pub fn schema(live: &Live, names: &Names) -> Value {
    let gain = |title: &str, description: &str| {
        json!({
            "type": "number", "title": title, "description": description,
            "unit": "dB", "minimum": MIN_DB, "maximum": MAX_DB, "default": 0.0
        })
    };
    let outputs = live.shown().from_asio.len();
    let keys: Vec<String> = (0..outputs).map(key).collect();
    let channels: Map<String, Value> = (0..outputs)
        .map(|ch| {
            let v = json!({
                "type": "object",
                "title": title(ch, &names.tx),
                "properties": {
                    "gain_db": gain("Own gain", "Beside the level difference"),
                    "follows": {
                        "type": "boolean", "default": false,
                        "title": "Follows the level difference",
                        "description": "This channel gets the level difference added on its way back to Dante"
                    },
                },
                "required": ["gain_db", "follows"],
                "additionalProperties": false
            });
            (key(ch), v)
        })
        .collect();
    json!({
        "$schema": "https://json-schema.org/draft/2020-12/schema",
        "title": "The bridge's gains",
        "description": "Live, without a restart; a change plays after about two seconds",
        "type": "object",
        "properties": {
            "level_difference_db": {
                "type": "number", "title": "Desk against Dante", "unit": "dB",
                "description": "0 is no difference. From Dante to the desk every channel is lowered by it, back to Dante the channels that follow it are raised by it",
                "minimum": MIN_DIFFERENCE_DB, "maximum": MAX_DIFFERENCE_DB, "default": 0.0
            },
            "sources": {
                "type": "object", "title": "From Dante, by device",
                "additionalProperties": gain("Own gain", "Of every channel patched from this Dante device, beside the level difference")
            },
            "inputs": {
                "type": "object", "title": "From Dante, by input number",
                "propertyNames": {"pattern": "^[0-9]+$"},
                "additionalProperties": gain("Own gain", "Of this input of the bridge, beside its device's and the level difference")
            },
            "channels": {
                "type": "object", "title": "Back to Dante",
                "properties": channels, "required": keys, "additionalProperties": false
            },
            "version": {"const": VERSION},
        },
        "required": ["version", "level_difference_db", "sources", "inputs", "channels"],
        "additionalProperties": false
    })
}

/// A level for the status: a tenth of a dB, `null` for silence.
fn tenth(db: Option<f64>) -> Value {
    db.map_or(Value::Null, |d| json!((d * 10.0).round() / 10.0))
}

/// The status' own fields at `now`: `driver` names the ASIO driver,
/// `stopped` says why it does not run (`None` while it does).
pub fn status(
    live: &Live,
    names: &Names,
    driver: &str,
    stopped: Option<&str>,
    now: Instant,
) -> Map<String, Value> {
    let shown = live.shown();
    let mut problems = Vec::new();
    if let Some(why) = stopped {
        problems.push(format!("the ASIO driver {driver} does not run: {why}"));
    }
    if let Some(why) = &shown.problem {
        problems.push(format!("the gains file is not used: {why}"));
    }
    if shown.unpatched {
        problems.push(format!(
            "a device with a gain is patched to no channel ({})",
            shown.text
        ));
    }
    let mut line = |of: &str, ch: usize, n: &[String], gain: f64, level: View| {
        if level.cut {
            problems.push(format!(
                "{of} {} is cut at full scale (gain {gain:+.1} dB)",
                title(ch, n)
            ));
        }
        json!({
            "channel": ch + 1,
            "label": n.get(ch),
            "gain_db": gain,
            "level_dbfs": tenth(level.now),
            "peak_dbfs": tenth(level.top),
            "cut": level.cut,
        })
    };
    let outputs: Vec<Value> = shown
        .from_asio
        .iter()
        .enumerate()
        .map(|(ch, gain)| {
            let level = live.from_asio_level(ch, now);
            line("channel", ch, &names.tx, *gain, level)
        })
        .collect();
    let inputs: Vec<Value> = live
        .patched()
        .iter()
        .enumerate()
        .filter_map(|(ch, source)| {
            let source = source.as_ref()?;
            let gain = shown.to_asio.get(ch).copied().unwrap_or(0.0);
            let level = live.to_asio_level(ch, now);
            let mut v = line("input", ch, &names.rx, gain, level);
            v["source"] = json!(source);
            Some(v)
        })
        .collect();
    let health = match (stopped, problems.is_empty()) {
        (Some(_), _) => "bad",
        (None, false) => "warn",
        (None, true) => "ok",
    };
    Map::from_iter([
        ("health".to_string(), json!(health)),
        ("problems".to_string(), json!(problems)),
        ("state".to_string(), json!("on")),
        ("driver".to_string(), json!(driver)),
        (
            "level_difference_db".to_string(),
            json!(live.gains().difference.db),
        ),
        ("inputs".to_string(), json!(inputs)),
        ("outputs".to_string(), json!(outputs)),
    ])
}

#[cfg(test)]
mod tests;
