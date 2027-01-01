// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! Helpers of the session: the reader of the agent's events, the protocol errors for an unexpected
//! answer and a bad file name, file names, new files and the exclusive rename.

use std::fs::{self, File};
use std::io::{self, BufRead, BufReader, Read};
use std::path::Path;
use std::sync::mpsc::SyncSender;

use super::part_path;
use super::session::{Error, Item};
use crate::remote::proto::{self, Event, Finished};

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

/// The name of a capture from the agent must be a bare one: local paths begin with it.
pub(super) fn bare(cmd: &str, name: &str) -> Result<(), Error> {
    if proto::valid_capture(name) {
        Ok(())
    } else {
        Err(Error::Protocol(format!(
            "`{cmd}` answered the capture name {name:?}, not a bare name"
        )))
    }
}

/// A file name in `files` must be a bare one of a recording or a note.
pub(super) fn bare_stored(cmd: &str, name: &str) -> Result<(), Error> {
    if proto::valid_stored_name(name) {
        Ok(())
    } else {
        Err(Error::Protocol(format!(
            "`{cmd}` answered the file name {name:?}, not a bare name of a file of a capture"
        )))
    }
}

/// The capture of a result and its recordings must have bare names of their kind: each becomes a local
/// path.
pub(super) fn bare_result(cmd: &str, finished: &Finished) -> Result<(), Error> {
    bare(cmd, &finished.capture)?;
    let mut files = finished.recordings.iter();
    files
        .find(|f| !proto::valid_recording(&f.name))
        .map_or(Ok(()), |f| {
            Err(Error::Protocol(format!(
                "`{cmd}` answered the recording name {:?}, not a bare recording name",
                f.name
            )))
        })
}

/// Something is at `path`, be it a link that leads nowhere.
pub(super) fn exists(path: &Path) -> bool {
    path.symlink_metadata().is_ok()
}

/// The error of the file or folder `path`.
pub(super) fn failed(path: &Path, e: &io::Error) -> Error {
    Error::Io(if e.kind() == io::ErrorKind::AlreadyExists {
        format!("{}: exists", path.display())
    } else {
        format!("{}: {e}", path.display())
    })
}

/// Makes the folder `dir`, and those above it, where there is none.
pub(super) fn make_folder(dir: &Path) -> Result<(), Error> {
    // an error that something exists speaks of a file in place of a folder: said in full
    fs::create_dir_all(dir).map_err(|e| Error::Io(format!("{}: {e}", dir.display())))
}

/// Makes the file `dest`, and its folder when there is none, through `<dest>.part`: `write` gets that
/// file and its name for messages. The file has its name only when it is whole and synced; after an
/// error nothing of it is left. Neither file may exist before: `<dest>.part` is created new, so two
/// never write one, and a `dest` that appears meanwhile is not replaced.
///
/// # Errors
/// That of `write`; `dest` or `<dest>.part` exists; [`Error::Io`].
pub fn write_new<T>(
    dest: &Path,
    write: impl FnOnce(&mut File, &str) -> Result<T, Error>,
) -> Result<T, Error> {
    if exists(dest) {
        return Err(failed(dest, &io::ErrorKind::AlreadyExists.into()));
    }
    if let Some(dir) = dest.parent().filter(|d| !d.as_os_str().is_empty()) {
        make_folder(dir)?;
    }
    let part = part_path(dest);
    let shown = part.display().to_string();
    let mut f = File::create_new(&part).map_err(|e| match failed(&part, &e) {
        Error::Io(said) if e.kind() == io::ErrorKind::AlreadyExists => Error::Io(format!(
            "{said} (another fetch writes it, or one left it: remove it)"
        )),
        e => e,
    })?;
    let written = write(&mut f, &shown).and_then(|written| {
        f.sync_all().map_err(|e| failed(&part, &e))?;
        rename_new(&part, dest).map_err(|e| failed(dest, &e))?;
        Ok(written)
    });
    if written.is_err() {
        let _ = fs::remove_file(&part);
    }
    written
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
