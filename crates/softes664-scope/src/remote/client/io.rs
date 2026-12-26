// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! Helpers of the session: the reader of the agent's events, the protocol errors for an unexpected
//! answer and a bad file name, file names and the exclusive rename.

use std::ffi::OsString;
use std::fs;
use std::io::{self, BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::sync::mpsc::SyncSender;

use super::part_path;
use super::session::{Error, Item};
use crate::remote::proto::{self, Beside, Event, Network, Recorded, Totals, valid_file_name};

/// Largest payload chunk handed from the reader thread.
const CHUNK: usize = 1 << 16;

/// Renames `from` to `to` unless `to` exists (`AlreadyExists`), in one step where the file
/// system can (`renamex_np` with `RENAME_EXCL` on macOS, `renameat2` with `RENAME_NOREPLACE` on
/// Linux). A file system without it (e.g. FAT) gets a check before a plain rename.
///
/// # Errors
/// The error of the rename, `AlreadyExists` when `to` exists.
#[expect(
    unsafe_code,
    reason = "libc FFI (renamex_np, syscall), each block with its SAFETY comment"
)]
pub fn rename_new(from: &Path, to: &Path) -> io::Result<()> {
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;
    let c = |p: &Path| {
        CString::new(p.as_os_str().as_bytes())
            .map_err(|_| io::Error::from(io::ErrorKind::InvalidInput))
    };
    let (cf, ct): (CString, CString) = (c(from)?, c(to)?);
    #[cfg(target_os = "macos")]
    // SAFETY: two NUL-terminated paths that outlive the call.
    let rc = unsafe { libc::renamex_np(cf.as_ptr(), ct.as_ptr(), libc::RENAME_EXCL) };
    // The raw syscall: an older static libc may lack the `renameat2` wrapper.
    #[cfg(target_os = "linux")]
    // SAFETY: two NUL-terminated paths that outlive the call.
    let rc = unsafe {
        libc::syscall(
            libc::SYS_renameat2,
            libc::AT_FDCWD,
            cf.as_ptr(),
            libc::AT_FDCWD,
            ct.as_ptr(),
            libc::RENAME_NOREPLACE,
        )
    };
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    let rc = {
        let _ = (&cf, &ct);
        -1
    };
    if rc == 0 {
        return Ok(());
    }
    let e = io::Error::last_os_error();
    let unsupported = cfg!(not(any(target_os = "macos", target_os = "linux")))
        || matches!(
            e.raw_os_error(),
            Some(libc::EINVAL | libc::ENOTSUP | libc::ENOSYS)
        );
    if !unsupported {
        return Err(e);
    }
    if to.symlink_metadata().is_ok() {
        return Err(io::ErrorKind::AlreadyExists.into());
    }
    fs::rename(from, to)
}

/// The protocol error for an answer `cmd` does not expect.
pub(super) fn unexpected(cmd: &str, ev: &Event) -> Error {
    Error::Protocol(format!("unexpected answer to `{cmd}`: {ev:?}"))
}

/// A file name from the agent must be a bare capture file name: it becomes a local path.
pub(super) fn bare(cmd: &str, name: &str) -> Result<(), Error> {
    if valid_file_name(name) {
        Ok(())
    } else {
        Err(Error::Protocol(format!(
            "`{cmd}` answered the file name {name:?}, not a bare capture file name"
        )))
    }
}

/// A file name in `files` must be a bare one of a capture file or of a file beside one.
pub(super) fn bare_stored(cmd: &str, name: &str) -> Result<(), Error> {
    if proto::valid_stored_name(name) {
        Ok(())
    } else {
        Err(Error::Protocol(format!(
            "`{cmd}` answered the file name {name:?}, not a bare name of a file of a capture"
        )))
    }
}

/// The files beside a capture file, the pcaps of `totals` and the recordings of `recorded`, must have
/// the bare names of their kind: each becomes a local path.
pub(super) fn bare_beside(
    cmd: &str,
    totals: Option<&Totals>,
    recorded: Option<&Recorded>,
) -> Result<(), Error> {
    let pcaps = totals.map_or(&[][..], |t| &t.pcap);
    let recordings = recorded.map_or(&[][..], |r| &r.recording);
    for (kind, what, files) in [
        (Beside::Pcap, "pcap", pcaps),
        (Beside::Recording, "recording", recordings),
    ] {
        if let Some(f) = files.iter().find(|f| !kind.is_name(&f.name)) {
            return Err(Error::Protocol(format!(
                "`{cmd}` answered the {what} name {:?}, not a bare {what} name",
                f.name
            )));
        }
    }
    Ok(())
}

/// `dir/<file>`, or `dir/<stem>-2.scope.pcapng` (`-3`, ...) when that exists: where a fetch of
/// the host's `file` goes without overwriting an earlier local copy. With the files `beside` it the
/// whole set must be free ([`taken`]).
#[must_use]
pub fn free_set(dir: &Path, file: &str, beside: &[(Beside, Network)]) -> PathBuf {
    let stem = file.strip_suffix(proto::CAPTURE_SUFFIX).unwrap_or(file);
    let mut dest = dir.join(file);
    let mut n = 2;
    while taken(&dest, beside).is_some() {
        dest = dir.join(proto::numbered_name(stem, n));
        n += 1;
    }
    dest
}

/// The first file of the set of `dest` that exists: `dest`, then each of the files `beside` it
/// under every name it may get ([`Beside::suffixes`]), each also as its `.part`.
#[must_use]
pub fn taken(dest: &Path, beside: &[(Beside, Network)]) -> Option<PathBuf> {
    let suffixes = beside.iter().flat_map(|&(kind, net)| kind.suffixes(net));
    let set = std::iter::once(dest.to_path_buf()).chain(suffixes.map(|s| beside_dest(dest, &s)));
    set.flat_map(|p| [part_path(&p), p])
        .find(|p| p.symlink_metadata().is_ok())
}

/// Where the file whose name ends in `suffix` (one of [`Beside::suffixes`]) goes beside a capture
/// fetched to `dest`: `<stem>-A.pcap`, the stem being the name of `dest` without `.scope.pcapng`
/// (its whole name when it does not end so).
#[must_use]
pub fn beside_dest(dest: &Path, suffix: &str) -> PathBuf {
    let name = dest.file_name().unwrap_or_default();
    let stem = name
        .to_str()
        .and_then(|n| n.strip_suffix(proto::CAPTURE_SUFFIX));
    let mut local = stem.map_or_else(|| name.to_owned(), OsString::from);
    local.push(suffix);
    dest.with_file_name(local)
}

/// Reads the agent's events from `from` into `tx`, a `data` event followed by its payload in
/// chunks; every other line must be an event. A line or a payload cut short is the end of the
/// connection.
pub(super) fn read_events<R: Read>(from: R, tx: &SyncSender<Item>) {
    let mut r = BufReader::with_capacity(CHUNK, from);
    let mut line = Vec::new();
    loop {
        line.clear();
        // The end, a line cut short, or a connection that broke (reset: the agent closed it before it
        // had read all that was sent to it).
        if r.read_until(b'\n', &mut line).is_err() || line.last() != Some(&b'\n') {
            let _ = tx.send(Item::Eof);
            return;
        }
        let text = String::from_utf8_lossy(&line);
        let ev = proto::parse_event(text.trim_end_matches(['\n', '\r']));
        let item = match ev {
            Err(e) => Item::Bad(format!("{e}: {:?}", excerpt(&text))),
            Ok(Event::Data { size }) => {
                if tx.send(Item::Event(Event::Data { size })).is_err() {
                    return;
                }
                if read_chunks(&mut r, size, tx) {
                    continue;
                }
                Item::Eof
            }
            Ok(ev) => Item::Event(ev),
        };
        let last = matches!(item, Item::Bad(_) | Item::Eof);
        if tx.send(item).is_err() || last {
            return;
        }
    }
}

/// Sends `size` payload bytes from `r` as chunks; `false` when the connection ended before all of them
/// came, or the session is gone.
fn read_chunks<R: Read>(r: &mut R, size: u64, tx: &SyncSender<Item>) -> bool {
    let mut left = size;
    while left > 0 {
        let want = usize::try_from(left).unwrap_or(CHUNK).min(CHUNK);
        let mut buf = vec![0u8; want];
        let n = match r.read(&mut buf) {
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Ok(0) | Err(_) => return false,
            Ok(n) => n,
        };
        buf.truncate(n);
        left -= n as u64;
        if tx.send(Item::Chunk(buf)).is_err() {
            return false;
        }
    }
    true
}

/// At most 200 characters of `text`, for messages.
fn excerpt(text: &str) -> String {
    text.trim_end().chars().take(200).collect()
}
