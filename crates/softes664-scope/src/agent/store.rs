// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! What the agent keeps on the host disk: the recordings and notes in `captures/`, and their
//! names.

use std::collections::HashSet;
use std::fs::{self, File};
use std::io;
use std::os::fd::AsRawFd;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

use scope_file::capture::NOTE_SUFFIX;

use crate::remote::proto::{self, FileInfo, valid_stored_name};

mod recording;

pub use self::recording::{give_name, hidden_name, take_over, write_note};

/// Most names tried for one capture ([`free_name`]).
const MAX_NAME_TRIES: u32 = 1000;

/// The recordings and notes in `dir` (regular files with a valid name that can be opened), sorted by name;
/// a missing directory has none.
///
/// # Errors
/// Reading the directory.
pub fn list_files(dir: &Path) -> io::Result<Vec<FileInfo>> {
    let rd = match fs::read_dir(dir) {
        Ok(rd) => rd,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e),
    };
    let mut out = Vec::new();
    for entry in rd {
        let entry = entry?;
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        if !valid_stored_name(&name) {
            continue;
        }
        let Ok(meta) = fs::symlink_metadata(entry.path()) else {
            continue;
        };
        if !meta.is_file() {
            continue;
        }
        if open_regular(&entry.path()).is_ok() {
            out.push(FileInfo {
                name,
                size: meta.len(),
            });
        }
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(out)
}

/// The file `name` of a capture in `dir`: a valid bare name of a regular file (not a symlink).
///
/// # Errors
/// A message for a bad name or a missing file.
pub fn capture_path(dir: &Path, name: &str) -> Result<PathBuf, String> {
    if !valid_stored_name(name) {
        return Err(format!(
            "bad file name {name:?}: a bare name of [A-Za-z0-9_.-] ending in {NOTE_SUFFIX}, \
             -A.pcapng or -A.pcapng.failed (B for network B)"
        ));
    }
    let path = dir.join(name);
    match fs::symlink_metadata(&path) {
        Ok(m) if m.is_file() => Ok(path),
        Ok(_) => Err(format!("{name} is not a regular file")),
        Err(e) => Err(file_error(name, &e)),
    }
}

/// The message for a failed access to the file `name`. The text for a missing file is part
/// of the protocol: a client takes it as "already gone".
pub fn file_error(name: &str, e: &io::Error) -> String {
    if e.kind() == io::ErrorKind::NotFound {
        proto::no_such_file(name)
    } else {
        format!("{name}: {e}")
    }
}

/// Opens `path` for reading only when it is a regular file: a symlink is refused and a FIFO put in
/// its place does not block the open (it is refused after it).
///
/// # Errors
/// The open error, or `InvalidInput` for a file that is not regular.
pub fn open_regular(path: &Path) -> io::Result<File> {
    let f = File::options()
        .read(true)
        .custom_flags(libc::O_NONBLOCK | libc::O_NOFOLLOW)
        .open(path)?;
    if f.metadata()?.is_file() {
        Ok(f)
    } else {
        Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "not a regular file",
        ))
    }
}

/// Locks `f` with `flock` without waiting: exclusive (a `delete`) or
/// shared (a `fetch`). The lock lasts while the open file is. False when another holds it.
///
/// # Errors
/// The `flock` error.
#[expect(
    unsafe_code,
    reason = "libc FFI (flock), each block with its SAFETY comment"
)]
pub fn try_lock(f: &File, exclusive: bool) -> io::Result<bool> {
    let op = if exclusive {
        libc::LOCK_EX
    } else {
        libc::LOCK_SH
    };
    // SAFETY: flock(2) on a file descriptor `f` owns.
    if unsafe { libc::flock(f.as_raw_fd(), op | libc::LOCK_NB) } == 0 {
        return Ok(true);
    }
    let e = io::Error::last_os_error();
    if e.kind() == io::ErrorKind::WouldBlock {
        Ok(false)
    } else {
        Err(e)
    }
}

/// Opens the file `name` in `dir` (see [`capture_path`]) and locks it (`exclusive` for a delete, shared for
/// a fetch).
///
/// # Errors
/// A message for a bad name, a missing file, a file in use, or a name that no longer names the
/// opened file once it is locked.
pub fn open_capture(dir: &Path, name: &str, exclusive: bool) -> Result<File, String> {
    let path = capture_path(dir, name)?;
    let f = open_regular(&path).map_err(|e| file_error(name, &e))?;
    lock_opened(f, &path, name, exclusive)
}

/// Locks `f`, opened at `path`, and checks under the lock that `path` still names it: between the open
/// and the lock the file may have been deleted. Once the check passes the name stays: removing it takes
/// the exclusive lock.
fn lock_opened(f: File, path: &Path, name: &str, exclusive: bool) -> Result<File, String> {
    match try_lock(&f, exclusive) {
        Ok(true) => {}
        Ok(false) => {
            return Err(format!(
                "{} (another session sends or deletes it)",
                proto::in_use(name)
            ));
        }
        Err(e) => return Err(format!("{name}: lock: {e}")),
    }
    let same = match (f.metadata(), fs::symlink_metadata(path)) {
        (Ok(a), Ok(b)) => a.dev() == b.dev() && a.ino() == b.ino(),
        _ => false,
    };
    if same {
        Ok(f)
    } else {
        Err(format!(
            "{name} changed while it was opened (deleted or replaced); try again"
        ))
    }
}

/// The first of `stem`, `stem-2`, `stem-3`, ... that a new capture may have. Taken is a name with a
/// recording of either network, under any of its names, or a note in `dir` ([`recording::taken`]), and one
/// `given` to clients before: a client knows its capture by the name alone, also once the files are
/// deleted.
///
/// # Errors
/// Every name tried is taken.
pub fn free_name(dir: &Path, stem: &str, given: &HashSet<String>) -> Result<String, String> {
    let numbered = (2..=MAX_NAME_TRIES).map(|n| format!("{stem}-{n}"));
    let mut names = std::iter::once(stem.to_owned()).chain(numbered);
    let free = names.find(|name| !given.contains(name) && !recording::taken(dir, name));
    free.ok_or_else(|| format!("{MAX_NAME_TRIES} capture names of {stem} taken"))
}

#[cfg(test)]
mod tests;
