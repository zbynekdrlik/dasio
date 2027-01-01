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

/// The u64 fields of a `DASIO_RXD_STATUS` by its Version
/// (`scripts/test_pacer_status.py` ties them to `filteruser.h`).
const RXD_FIELDS: [(u64, usize); 5] = [(2, 11), (3, 12), (4, 17), (5, 18), (6, 19)];
const IF_INDEX: usize = 1;
/// `NicThreadWanted`, from version 4 on.
const WANTED: usize = 12;

/// The lowest priority above every sound program's (`filteruser.h`:
/// 16..23); install.ps1 gives a NetAdapterCx card this one.
const RAISED: u64 = 16;

/// What an `IOCTL_DASIO_RXD_STATUS` reply, one record per adapter, says of
/// the card `if_index`. A version this dasio does not know is an error.
pub fn filter_on(reply: &[u8], if_index: u32) -> Result<Filter, String> {
    let (words, _) = reply.as_chunks::<8>();
    let mut left = words;
    while let Some(version) = left.first().map(|w| u64::from_le_bytes(*w)) {
        let known = RXD_FIELDS.iter().find(|(v, _)| *v == version);
        let Some(&(_, fields)) = known else {
            return Err(format!("its status version {version} is not known here"));
        };
        let Some((record, rest)) = left.split_at_checked(fields) else {
            return Err("its status is cut short".into());
        };
        if u64::from_le_bytes(record[IF_INDEX]) == u64::from(if_index) {
            return Ok(record
                .get(WANTED)
                .map_or(Filter::Old, |w| Filter::Wants(u64::from_le_bytes(*w))));
        }
        left = rest;
    }
    Ok(Filter::NotOnIt)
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

/// The one problem of a card whose threads the running filter does not treat
/// as its driver needs: a filter that is not on the card, a NetAdapterCx card
/// left at Windows' priority (the filter is too old, or was told to leave
/// it), or any other card's threads raised.
pub fn check(p: &Profile, r: &dyn Reader) -> Option<Problem> {
    p.nic_guid.as_ref()?;
    let raise = format!("the filter's install.ps1 with -NicThreadPriority {RAISED}");
    let (found, want, why) = match r.card_threads() {
        Ok(None) => return None,
        Err(e) => (
            format!("unreadable ({e})"),
            "the filter's status and the card's driver readable".to_string(),
            LOW,
        ),
        Ok(Some(Card { driver, cx, filter })) => match (cx, filter) {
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
        },
    };
    Some(Problem {
        what: "the Dante card's threads".into(),
        found,
        want,
        why: why.into(),
        must: false,
    })
}
