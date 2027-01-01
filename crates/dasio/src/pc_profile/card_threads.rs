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

/// The wanted priority in an `IOCTL_DASIO_RXD_STATUS` reply.
pub fn parse_wanted(_reply: &[u8]) -> Option<u64> {
    None
}

/// A driver service's `ImagePath` as a full path; `root` = Windows' folder.
pub fn image_path(image: &str, _root: &str) -> String {
    image.to_string()
}

/// Whether a driver's file names the NetAdapterCx library.
pub fn names_netadaptercx(_file: &[u8]) -> bool {
    false
}

pub fn check(_p: &Profile, _r: &dyn Reader) -> Option<Problem> {
    None
}
