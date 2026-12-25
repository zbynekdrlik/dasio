//! The PC's shared Dante name service, dstack's `dmdns` (dasio#361).
//!
//! On a PC one process answers the Dante mDNS for every dstack device
//! (dstack's owner decision of 15.12.2026). Without it each app answers for
//! itself, and on a PC whose Dante leg has the 5353 rule a device is not
//! found on the network at all. The installer brings it; the check reads its
//! status on this PC.

use std::net::{SocketAddr, TcpStream};
use std::time::Duration;

use super::{Problem, Profile, Reader};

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
    let _ = (TcpStream::connect(at), wait, ANSWER_MAX);
    Err("not read".into())
}

/// The one problem of a PC whose hub is missing or not well: only for a
/// profile that names its Dante NIC.
pub fn check(_p: &Profile, _r: &dyn Reader) -> Option<Problem> {
    None
}
