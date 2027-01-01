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
    /// The priority the running filter wants for the card's threads, 0 = left
    /// alone; `None` for a filter older than that.
    pub wanted: Option<u64>,
}

/// `DASIO_RXD_STATUS`'s first version with the wanted priority, and its word
/// there. Fields are only ever added at the end, so later versions keep it.
const WANTED_SINCE: u64 = 4;
const WANTED_WORD: usize = 12;

/// The lowest priority above every sound program's (`filteruser.h`:
/// 16..23); install.ps1 gives a NetAdapterCx card this one.
const RAISED: u64 = 16;

/// The wanted priority in an `IOCTL_DASIO_RXD_STATUS` reply: the driver has
/// one for all its adapters, so the first record says it. `None` from a
/// filter older than it, or one on no adapter.
pub fn parse_wanted(reply: &[u8]) -> Option<u64> {
    let (words, _) = reply.as_chunks::<8>();
    let version = u64::from_le_bytes(*words.first()?);
    if version < WANTED_SINCE {
        return None;
    }
    words.get(WANTED_WORD).map(|w| u64::from_le_bytes(*w))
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

/// The one problem of a card whose threads the running filter does not treat
/// as its driver needs: a NetAdapterCx card left at Windows' priority (the
/// filter is too old, or was told to leave it), or any other card's threads
/// raised (that driver completes sends in the sender's own thread).
pub fn check(p: &Profile, r: &dyn Reader) -> Option<Problem> {
    p.nic_guid.as_ref()?;
    let (found, want) = match r.card_threads() {
        Ok(None) => return None,
        Err(e) => (
            format!("unreadable ({e})"),
            "the filter's status and the card's driver readable".to_string(),
        ),
        Ok(Some(c)) => match (c.cx, c.wanted) {
            (true, Some(n)) if n >= RAISED => return None,
            (false, None | Some(0)) => return None,
            (true, None) => (
                format!(
                    "the running filter is older than this: {} receives and sends at priority 8",
                    c.driver
                ),
                format!("the current filter, its install.ps1 with -NicThreadPriority {RAISED}"),
            ),
            (true, Some(n)) => (
                format!("the running filter wants priority {n} for {}", c.driver),
                format!("the filter's install.ps1 with -NicThreadPriority {RAISED}"),
            ),
            (false, Some(n)) => (
                format!(
                    "the running filter wants priority {n} for {}, which is no NetAdapterCx driver",
                    c.driver
                ),
                "the filter's install.ps1 with -NicThreadPriority 0".to_string(),
            ),
        },
    };
    Some(Problem {
        what: "the Dante card's threads".into(),
        found,
        want,
        why: "a USB card's own threads run below every sound program and then lose packets \
              (dasio#24, dasio#396)"
            .into(),
        must: false,
    })
}
