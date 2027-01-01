//! Whether the running NDIS filter raises the Dante card's own threads
//! (dasio#396).
//!
//! A NetAdapterCx card (every USB card of ours) receives and sends in system
//! threads of priority 8, below every sound program; only the filter can
//! raise them (`NicThreadPriority`, dasio#24). On 1.1.2027 a PC moved to such
//! a card under a filter older than that: it lost packets 46 times in six
//! minutes while the registry already said 16 and this check said "as it
//! should be". So the check asks the filter that runs, not the registry.
//!
//! This part is portable and tested everywhere; asking the filter and
//! reading the driver's file is [`windows`](super::windows).

use super::{Problem, Profile, Reader};

/// The Dante card as the check needs it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Card {
    /// Its driver service (`rtucx22x64`).
    pub driver: String,
    /// Its driver is a NetAdapterCx one ([`names_netadaptercx`]).
    pub cx: bool,
    pub filter: Filter,
    pub rxd: Rxd,
    /// The one CPU Windows sends every interrupt to ([`steered_cpu`]).
    pub irq_cpu: Option<u32>,
}

/// The running filter on the Dante card.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Filter {
    /// Its status has no record of this card.
    NotOnIt,
    /// Its status has no priority for a card's threads: it is too old.
    Old,
    /// The priority it wants for the card's threads, 0 = left alone.
    Wants(u64),
}

/// The CPU of the filter's receive of other traffic (`RxdCpu`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rxd {
    Off,
    /// None of its own: the one each packet came in on.
    Anywhere,
    On(u32),
}

/// The u64 fields of a `DASIO_RXD_STATUS` by its Version
/// (`scripts/test_pacer_status.py` ties them to `filteruser.h`).
const RXD_FIELDS: [(u64, usize); 5] = [(2, 11), (3, 12), (4, 17), (5, 18), (6, 19)];
const IF_INDEX: usize = 1;
const ENABLED: usize = 2;
const CPU: usize = 3;
/// `NicThreadWanted`, from version 4 on.
const WANTED: usize = 12;

/// The lowest priority above every sound program's (`filteruser.h`:
/// 16..23); install.ps1 gives a NetAdapterCx card this one.
const RAISED: u64 = 16;

/// The record of the card `if_index` in an `IOCTL_DASIO_RXD_STATUS` reply
/// (one per adapter). A version this dasio does not know is an error.
fn record_of(reply: &[u8], if_index: u32) -> Result<Option<Vec<u64>>, String> {
    let (words, _) = reply.as_chunks::<8>();
    let words: Vec<u64> = words.iter().map(|w| u64::from_le_bytes(*w)).collect();
    let mut left = words.as_slice();
    while let Some(version) = left.first() {
        let Some(&(_, fields)) = RXD_FIELDS.iter().find(|(v, _)| v == version) else {
            return Err(format!("its status version {version} is not known here"));
        };
        let Some((record, rest)) = left.split_at_checked(fields) else {
            return Err("its status is cut short".into());
        };
        if record[IF_INDEX] == u64::from(if_index) {
            return Ok(Some(record.to_vec()));
        }
        left = rest;
    }
    Ok(None)
}

/// What the running filter's status says of the card `if_index`: how it
/// treats the card's threads, and the CPU of its receive.
pub fn filter_on(reply: &[u8], if_index: u32) -> Result<(Filter, Rxd), String> {
    let Some(record) = record_of(reply, if_index)? else {
        return Ok((Filter::NotOnIt, Rxd::Off));
    };
    let filter = record
        .get(WANTED)
        .map_or(Filter::Old, |w| Filter::Wants(*w));
    let rxd = match u32::try_from(record[CPU]) {
        _ if record[ENABLED] == 0 => Rxd::Off,
        Ok(cpu) => Rxd::On(cpu),
        // -1
        Err(_) => Rxd::Anywhere,
    };
    Ok((filter, rxd))
}

/// The CPU the power plan's interrupt steering fixes (`SUB_INTSTEER`, on
/// mains and on battery): modes 5 and 6; `None` = Windows moves them.
pub fn steered_cpu(mains: Option<u32>, battery: Option<u32>) -> Option<u32> {
    match (mains, battery) {
        (Some(5), Some(5)) => Some(0),
        (Some(6), Some(6)) => Some(1),
        _ => None,
    }
}

/// A driver service's `ImagePath` as a full path; `root` = Windows' folder.
/// It is written from that folder (`\SystemRoot\...`, `%SystemRoot%\...`, or
/// without any root) or as a full path, with `\??\` or not.
pub fn image_path(image: &str, root: &str) -> String {
    let full = image.strip_prefix(r"\??\").unwrap_or(image);
    if full.as_bytes().get(1) == Some(&b':') {
        return full.to_string();
    }
    let lower = full.to_ascii_lowercase();
    let below = [r"\systemroot\", r"%systemroot%\"]
        .iter()
        .find(|p| lower.starts_with(**p))
        .map_or(full, |p| &full[p.len()..]);
    format!(r"{root}\{below}")
}

/// Whether a driver's file names the NetAdapterCx library (UTF-16), as
/// `nic-threads.ps1` of the filter's installer asks.
pub fn names_netadaptercx(file: &[u8]) -> bool {
    let name: Vec<u8> = "NetAdapterCx"
        .encode_utf16()
        .flat_map(u16::to_le_bytes)
        .collect();
    file.windows(name.len()).any(|w| w == name)
}

const LOW: &str =
    "at priority 8 a USB card's threads wait for every sound program and lose packets (dasio#396)";

/// The problems of the Dante card under the running filter: how the filter
/// treats the card's threads, and whether both may share a CPU.
pub fn check(p: &Profile, r: &dyn Reader) -> Vec<Problem> {
    if p.nic_guid.is_none() {
        return Vec::new();
    }
    match r.card_threads() {
        Ok(None) => Vec::new(),
        Ok(Some(card)) => threads(&card).into_iter().chain(shared(&card)).collect(),
        Err(e) => vec![Problem {
            what: "the Dante card's threads".into(),
            found: format!("unreadable ({e})"),
            want: "the filter's status and the card's driver readable".into(),
            why: LOW.into(),
            must: false,
        }],
    }
}

/// A card whose threads the running filter does not treat as its driver
/// needs: a filter that is not on the card, a NetAdapterCx card left at
/// Windows' priority (the filter is too old, or was told to leave it), or
/// any other card's threads raised.
fn threads(card: &Card) -> Option<Problem> {
    let driver = &card.driver;
    let raise = format!("the filter's install.ps1 with -NicThreadPriority {RAISED}");
    let (found, want, why) = match (card.cx, card.filter) {
        (true, Filter::Wants(n)) if n >= RAISED => return None,
        (false, Filter::Old | Filter::Wants(0)) => return None,
        (_, Filter::NotOnIt) => (
            format!("the running filter is not on the Dante card ({driver})"),
            "the filter's install.ps1 for this card".to_string(),
            "dasio sends nothing past the filter, and a USB card's threads stay low without it",
        ),
        (true, Filter::Old) => (
            format!("the running filter is too old to raise them ({driver})"),
            format!("the current filter: {raise}"),
            LOW,
        ),
        (true, Filter::Wants(n)) => (
            format!("the running filter wants priority {n} ({driver})"),
            raise,
            LOW,
        ),
        (false, Filter::Wants(n)) => (
            format!(
                "the running filter wants priority {n}, but {driver} is no NetAdapterCx driver"
            ),
            "the filter's install.ps1 with -NicThreadPriority 0".to_string(),
            "this driver completes sends in the sender's own thread, which would be raised",
        ),
    };
    Some(Problem {
        what: "the Dante card's threads".into(),
        found,
        want,
        why: why.into(),
        must: false,
    })
}

/// A USB card whose interrupts may run on the CPU of the filter's receive:
/// Windows moves them over the system CPUs until the power plan fixes them.
/// Both on CPU 0 is the layout of a PC with one system CPU.
fn shared(card: &Card) -> Option<Problem> {
    if !card.cx {
        return None;
    }
    let found = match (card.rxd, card.irq_cpu) {
        (Rxd::Off, _) | (Rxd::On(0), Some(0)) => return None,
        (Rxd::On(rxd), Some(cpu)) if cpu != rxd => return None,
        (Rxd::Anywhere, _) => "the filter works on other traffic on any CPU, also on theirs".into(),
        (Rxd::On(rxd), Some(_)) => {
            format!("on CPU {rxd}, where the filter works on other traffic")
        }
        (Rxd::On(rxd), None) => format!(
            "Windows moves them, also to CPU {rxd}, where the filter works on other traffic"
        ),
    };
    Some(Problem {
        what: "the USB Dante card's interrupts".into(),
        found,
        want: "powercfg SUB_INTSTEER MODE 5 on mains and battery (all on CPU 0), and the filter's RxdCpu of the profile (rxd.ps1 on -Cpu)".into(),
        why: "the card stands still while the filter hands a burst to Windows: 12.4 ms and 720 lost frames a flow (dasio#396)".into(),
        must: false,
    })
}
