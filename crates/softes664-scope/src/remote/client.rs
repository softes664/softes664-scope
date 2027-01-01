// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The client side of the agent protocol: a session with the agent at an address
//! ([`Session::open`]), on this machine or through an ssh tunnel.
//!
//! A session reads the agent's answers on a thread (events, and payloads in chunks) through a
//! bounded channel, so every wait has a deadline. An abort flag ends the waits of a fetch and of
//! what is asked before a capture.

use std::path::{Path, PathBuf};
use std::time::Duration;

mod follow;
mod home;
mod io;
mod ports;
mod session;
mod table;

pub use follow::Followed;
pub use home::{Place, count_frames, make_pcap};
pub use io::{rename_new, write_new};
pub use ports::{end_systems, ports_of};
#[cfg(feature = "gui")]
pub use session::Closer;
pub(super) use session::with_said;
pub use session::{ANSWER, Error, Fetched, Session, Status, Timeouts, Unreached};
#[cfg(feature = "gui")]
pub use table::BadTable;
pub use table::CaptureTable;

/// Where captures go without `-o`, under `HOME` (the capture dialog's too).
pub const DEFAULT_OUT_DIR: &str = "Documents/softes664-scope/captures";

/// How often a client asks the agent for the status of its running capture.
pub const STATUS_EVERY: Duration = Duration::from_secs(1);

/// How often a wait for the agent checks its abort flag.
const ABORT_CHECK: Duration = Duration::from_millis(100);

/// The environment variable that holds the id of the reservation a command runs in (`reserve`
/// sets it for its COMMAND).
pub const RESERVATION_ENV: &str = "SCOPE_RESERVATION";

/// The id in [`RESERVATION_ENV`]; an empty value counts as not set.
#[must_use]
pub fn reservation() -> Option<String> {
    std::env::var(RESERVATION_ENV)
        .ok()
        .filter(|id| !id.is_empty())
}

/// Who holds a reservation when nobody gives a name, `USER@HOST`: the environment variable `USER`
/// (`?` without it) and the host name.
#[must_use]
pub fn default_who() -> String {
    let user = std::env::var("USER").ok().filter(|u| !u.is_empty());
    format!("{}@{}", user.as_deref().unwrap_or("?"), host_name())
}

/// The name that `gethostname` gives, `?` when it fails.
#[expect(
    unsafe_code,
    reason = "libc FFI (gethostname), with its SAFETY comment"
)]
fn host_name() -> String {
    let mut buf = [0u8; 256];
    // SAFETY: gethostname(3) writes at most `buf.len()` bytes to `buf`.
    let rc = unsafe { libc::gethostname(buf.as_mut_ptr().cast(), buf.len()) };
    if rc != 0 {
        return "?".into();
    }
    let end = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
    String::from_utf8_lossy(&buf[..end]).into_owned()
}

/// `HOME`, when set and not empty.
#[must_use]
pub fn home() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .filter(|h| !h.is_empty())
        .map(PathBuf::from)
}

/// Where fetched captures go without `-o`: [`DEFAULT_OUT_DIR`] under `home`.
///
/// # Errors
/// `HOME` is not set.
pub fn out_dir(home: Option<&Path>) -> Result<PathBuf, String> {
    home.map(|h| h.join(DEFAULT_OUT_DIR))
        .ok_or_else(|| "HOME is not set: no directory for the capture files".to_owned())
}

/// `<dest>.part`: the file a fetch writes until the bytes are verified.
#[must_use]
pub fn part_path(dest: &Path) -> PathBuf {
    let mut s = dest.as_os_str().to_os_string();
    s.push(".part");
    PathBuf::from(s)
}

#[cfg(test)]
mod tests;
