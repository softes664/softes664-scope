// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! What the agent keeps on the host disk: the table roots and their tables, the capture files in
//! `captures/` with tcpdump's own pcaps beside them, and their names.

use std::collections::HashSet;
use std::ffi::OsString;
use std::fs::{self, File};
use std::io::{self, Read};
use std::os::fd::AsRawFd;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use scope_core::table;

use crate::remote::proto::{
    self, CAPTURE_SUFFIX, FileInfo, Network, TableInfo, numbered_name, pcap_name, valid_stored_name,
};

/// Most names tried for one capture (`<stem>.scope.pcapng`, `<stem>-2...`).
const MAX_NAME_TRIES: u32 = 1000;

/// Suffix a capture file (and each of its pcaps) gets when it could not be written in full: no
/// longer a name that `files`, `fetch` and `delete` take; it stays on the host for a look by hand.
pub const FAILED_SUFFIX: &str = ".failed";

/// `head` starts a configuration table this program reads: magic (`ESCT`) and format version
/// [`table::VERSION`] ([`table::check_head`]).
fn is_table_head(head: [u8; 6]) -> bool {
    table::check_head(&head).is_ok()
}

/// `name` matches `pat` (`*` any run, `?` one character).
fn wildcard(pat: &[u8], name: &[u8]) -> bool {
    match (pat.split_first(), name.split_first()) {
        (None, None) => true,
        (Some((b'*', p)), _) => {
            wildcard(p, name) || name.split_first().is_some_and(|(_, n)| wildcard(pat, n))
        }
        (Some((b'?', p)), Some((_, n))) => wildcard(p, n),
        (Some((c, p)), Some((d, n))) => c == d && wildcard(p, n),
        _ => false,
    }
}

/// The existing directories matching the absolute `glob` (`*` and `?` within one path component),
/// canonicalised.
fn expand_glob(glob: &str) -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = vec![PathBuf::new()];
    for comp in Path::new(glob).components() {
        let part = match comp {
            Component::Normal(p) => p,
            other => {
                for f in &mut found {
                    f.push(other.as_os_str());
                }
                continue;
            }
        };
        let pat = part.as_encoded_bytes();
        if !pat.contains(&b'*') && !pat.contains(&b'?') {
            for f in &mut found {
                f.push(part);
            }
            continue;
        }
        let mut next = Vec::new();
        for dir in &found {
            let Ok(rd) = fs::read_dir(dir) else { continue };
            let mut names: Vec<OsString> = rd.filter_map(|e| Some(e.ok()?.file_name())).collect();
            names.sort();
            for name in names {
                let n = name.as_encoded_bytes();
                // As in a shell, `*` does not match a leading dot.
                if n.first() == Some(&b'.') && pat.first() != Some(&b'.') {
                    continue;
                }
                if wildcard(pat, n) {
                    next.push(dir.join(&name));
                }
            }
        }
        found = next;
    }
    found
        .into_iter()
        .filter(|p| p.is_dir())
        .filter_map(|p| fs::canonicalize(p).ok())
        .collect()
}

/// The table roots: `<data_dir>/tables` and the directories of `globs`, canonicalised, without
/// duplicates.
#[must_use]
pub fn table_roots(data_dir: &Path, globs: &[String]) -> Vec<PathBuf> {
    let mut roots: Vec<PathBuf> = Vec::new();
    let own = fs::canonicalize(data_dir.join("tables")).ok();
    for r in own
        .into_iter()
        .chain(globs.iter().flat_map(|g| expand_glob(g)))
    {
        if !roots.contains(&r) {
            roots.push(r);
        }
    }
    roots
}

/// The table file `path` resolved (symlinks too) to a file under one of `roots`.
///
/// # Errors
/// A message naming `path` when it does not resolve or lies outside every root.
fn resolve_table(path: &str, roots: &[PathBuf]) -> Result<PathBuf, String> {
    let real = fs::canonicalize(path).map_err(|e| format!("table {path}: {e}"))?;
    if !roots.iter().any(|r| real.starts_with(r)) {
        return Err(format!(
            "table {path} is not under a table root (resolved: {})",
            real.display()
        ));
    }
    if !real.is_file() {
        return Err(format!("table {path} is not a file"));
    }
    Ok(real)
}

/// Opens the table file `path`, found by [`resolve_table`], and gives its size.
///
/// # Errors
/// As [`resolve_table`], the open error, or a file larger than [`proto::MAX_TABLE`].
pub fn open_table(path: &str, roots: &[PathBuf]) -> Result<(File, u64), String> {
    let real = resolve_table(path, roots)?;
    let (file, size) = open_regular(&real)
        .and_then(|f| Ok((f.metadata()?.len(), f)))
        .map(|(size, f)| (f, size))
        .map_err(|e| format!("table {path}: {e}"))?;
    if size > proto::MAX_TABLE {
        let mib = proto::MAX_TABLE >> 20;
        return Err(format!("table {path}: larger than {mib} MiB"));
    }
    Ok((file, size))
}

/// Seconds since the Unix epoch of `t` (negative before it).
fn epoch_secs(t: SystemTime) -> i64 {
    match t.duration_since(UNIX_EPOCH) {
        Ok(d) => i64::try_from(d.as_secs()).unwrap_or(i64::MAX),
        Err(e) => -i64::try_from(e.duration().as_secs()).unwrap_or(i64::MAX),
    }
}

/// The tables directly in the `roots` (files starting with `ESCT` and version 5, resolved
/// under a root), sorted by path.
#[must_use]
pub fn list_tables(roots: &[PathBuf]) -> Vec<TableInfo> {
    let mut out: Vec<TableInfo> = Vec::new();
    for root in roots {
        let Ok(rd) = fs::read_dir(root) else { continue };
        for entry in rd.flatten() {
            let Ok(real) = fs::canonicalize(entry.path()) else {
                continue;
            };
            if !roots.iter().any(|r| real.starts_with(r)) {
                continue;
            }
            let Ok(meta) = fs::metadata(&real) else {
                continue;
            };
            if !meta.is_file() || !is_table(&real) {
                continue;
            }
            let path = real.to_string_lossy().into_owned();
            if out.iter().any(|t| t.path == path) {
                continue;
            }
            out.push(TableInfo {
                path,
                size: meta.len(),
                mtime: meta.modified().map_or(0, epoch_secs),
            });
        }
    }
    out.sort_by(|a, b| a.path.cmp(&b.path));
    out
}

/// The file starts like a configuration table of the version the viewer reads.
fn is_table(path: &Path) -> bool {
    let mut head = [0u8; 6];
    File::open(path)
        .and_then(|mut f| f.read_exact(&mut head))
        .is_ok()
        && is_table_head(head)
}

/// The capture files and pcaps in `dir` (regular files with a valid name, not being written by a
/// capture), sorted by name; a missing directory has none.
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
        // A file locked by the running capture is not offered.
        let free = open_regular(&entry.path()).and_then(|f| try_lock(&f, false));
        if matches!(free, Ok(true)) {
            out.push(FileInfo {
                name,
                size: meta.len(),
            });
        }
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(out)
}

/// A capture file or pcap `name` in `dir`: a valid bare name of a regular file (not a symlink).
///
/// # Errors
/// A message for a bad name or a missing file.
pub fn capture_path(dir: &Path, name: &str) -> Result<PathBuf, String> {
    if !valid_stored_name(name) {
        return Err(format!(
            "bad file name {name:?}: a bare name of [A-Za-z0-9_.-] ending in {CAPTURE_SUFFIX}, \
             -A.pcap or -B.pcap"
        ));
    }
    let path = dir.join(name);
    match fs::symlink_metadata(&path) {
        Ok(m) if m.is_file() => Ok(path),
        Ok(_) => Err(format!("{name} is not a regular file")),
        Err(e) => Err(file_error(name, &e)),
    }
}

/// The message for a failed access to the capture file `name`. The text for a missing file is part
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
fn open_regular(path: &Path) -> io::Result<File> {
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

/// Locks `f` with `flock` without waiting: exclusive (a capture being written, a `delete`) or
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

/// Opens the capture file `name` in `dir` (see [`capture_path`]) and locks it (`exclusive` for a
/// delete, shared for a fetch); a file that the running capture writes is refused.
///
/// # Errors
/// A message for a bad name, a missing file, a file in use, or a name that no longer names the
/// opened file once it is locked.
pub fn open_capture(dir: &Path, name: &str, exclusive: bool) -> Result<File, String> {
    let path = capture_path(dir, name)?;
    let f = open_regular(&path).map_err(|e| file_error(name, &e))?;
    lock_opened(f, &path, name, exclusive)
}

/// Locks `f`, opened at `path`, and checks under the lock that `path` still names it: between
/// the open and the lock the file may have been set aside (a failed capture), or deleted and its
/// name reused. Once the check passes the name stays: renaming or removing it takes the
/// exclusive lock.
fn lock_opened(f: File, path: &Path, name: &str, exclusive: bool) -> Result<File, String> {
    match try_lock(&f, exclusive) {
        Ok(true) => {}
        Ok(false) => {
            return Err(format!(
                "{} (a capture writes it, or another session sends or deletes it)",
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
            "{name} changed while it was opened (set aside, deleted or replaced); try again"
        ))
    }
}

/// A new capture file and its pcaps, each locked exclusively while it is open (it is not listed,
/// fetched or deleted then).
pub struct Created {
    /// The capture file's name.
    pub name: String,
    pub file: File,
    /// The pcap of each network asked for, in that order: name and file.
    pub pcaps: Vec<(String, File)>,
}

/// Creates a new capture file `<stamp>-<end system>.scope.pcapng` in `dir` (`-2`, `-3`, ... before
/// the suffix when the name is taken) and beside it a pcap for each of `pcaps`
/// ([`pcap_name`]); an existing file is never opened.
///
/// Taken is a name whose capture file or pcap is in `dir`, set aside or not, and a name `given` to
/// clients before: a client knows its capture by the name alone, also once the file is deleted.
///
/// Each file is created and locked under a hidden temporary name (not a name `files` takes, so
/// nothing else opens it) and only then linked to its own name: whoever lists the files and
/// briefly locks each one cannot take the lock of a new file first.
///
/// # Errors
/// Creating, locking or linking a file, or every name taken.
pub fn create_capture(
    dir: &Path,
    stamp: &str,
    end_system: &str,
    given: &HashSet<String>,
    pcaps: &[Network],
) -> io::Result<Created> {
    static SEQ: AtomicU32 = AtomicU32::new(0);
    let seq = SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp = |part: &str| {
        let pid = std::process::id();
        dir.join(format!(".{stamp}-{end_system}.{pid}-{seq}{part}.new"))
    };
    let mut temps = vec![(tmp(""), None)];
    temps.extend(
        pcaps
            .iter()
            .map(|&net| (tmp(&format!("-{net}")), Some(net))),
    );
    let mut files = Vec::new();
    let mut made = Ok(String::new());
    for (path, _) in &temps {
        match File::options().write(true).create_new(true).open(path) {
            Ok(f) => files.push(f),
            Err(e) => {
                made = Err(e);
                break;
            }
        }
    }
    if made.is_ok() {
        let stem = format!("{stamp}-{end_system}");
        made = lock_and_link(&files, dir, &temps, &stem, given);
    }
    // The temporary names go in every case; the names linked (if any) keep the files.
    for (path, _) in temps.iter().take(files.len()) {
        let _ = fs::remove_file(path);
    }
    let name = made?;
    let mut files = files.into_iter();
    let file = files
        .next()
        .ok_or_else(|| io::Error::other("no capture file"))?;
    let pcaps = pcaps
        .iter()
        .map(|&net| pcap_name(&name, net))
        .zip(files)
        .collect();
    Ok(Created { name, file, pcaps })
}

/// Locks the new `files` (at the paths of `temps`, the capture file first, then the pcap of each
/// network) and links them to the first free `<stem>[-N].scope.pcapng` and its pcaps
/// ([`create_capture`]).
fn lock_and_link(
    files: &[File],
    dir: &Path,
    temps: &[(PathBuf, Option<Network>)],
    stem: &str,
    given: &HashSet<String>,
) -> io::Result<String> {
    for f in files {
        if !try_lock(f, true)? {
            // Not reachable: nobody else opens a hidden temporary name.
            return Err(io::Error::other("a new file is locked"));
        }
    }
    'names: for n in 1..=MAX_NAME_TRIES {
        let name = numbered_name(stem, n);
        let names: Vec<String> = temps
            .iter()
            .map(|(_, net)| net.map_or_else(|| name.clone(), |net| pcap_name(&name, net)))
            .collect();
        let exists = |n: &String| {
            dir.join(n).symlink_metadata().is_ok()
                || dir
                    .join(format!("{n}{FAILED_SUFFIX}"))
                    .symlink_metadata()
                    .is_ok()
        };
        if given.contains(&name) || names.iter().any(exists) {
            continue;
        }
        for (i, ((tmp, _), to)) in temps.iter().zip(&names).enumerate() {
            match fs::hard_link(tmp, dir.join(to)) {
                Ok(()) => {}
                Err(e) => {
                    // Not the whole set: the names linked so far go again.
                    for linked in &names[..i] {
                        let _ = fs::remove_file(dir.join(linked));
                    }
                    if e.kind() == io::ErrorKind::AlreadyExists {
                        continue 'names;
                    }
                    return Err(e);
                }
            }
        }
        return Ok(name);
    }
    Err(io::Error::new(
        io::ErrorKind::AlreadyExists,
        format!("{MAX_NAME_TRIES} capture names of {stem} taken"),
    ))
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::*;

    /// A new capture of `es-1` in `dir`, no name given before.
    fn new_capture(dir: &Path) -> io::Result<(String, File)> {
        create_capture(dir, "20261211T101500Z", "es-1", &HashSet::new(), &[])
            .map(|c| (c.name, c.file))
    }

    #[test]
    fn colliding_names_get_a_counter_and_keep_the_old_file() {
        let dir = tempfile::tempdir().unwrap();
        let first = dir.path().join("20261211T101500Z-es-1.scope.pcapng");
        fs::write(&first, b"first").unwrap();
        let (name, _) = new_capture(dir.path()).unwrap();
        assert_eq!(name, "20261211T101500Z-es-1-2.scope.pcapng");
        let (name, _) = new_capture(dir.path()).unwrap();
        assert_eq!(name, "20261211T101500Z-es-1-3.scope.pcapng");
        assert_eq!(fs::read(&first).unwrap(), b"first");
        assert!(proto::valid_file_name(&name));
    }

    /// The names that End Systems and counters make are compared whole: the second capture of `es`
    /// and the first one of `es-2` want the same one.
    #[test]
    fn a_name_is_taken_once_given_or_set_aside() {
        let dir = tempfile::tempdir().unwrap();
        let mut given = HashSet::new();
        let mut next = |end_system| {
            let name = create_capture(dir.path(), "s", end_system, &given, &[])
                .unwrap()
                .name;
            fs::remove_file(dir.path().join(&name)).unwrap();
            given.insert(name.clone());
            name
        };
        assert_eq!(next("es"), "s-es.scope.pcapng");
        assert_eq!(next("es"), "s-es-2.scope.pcapng");
        assert_eq!(next("es-2"), "s-es-2-2.scope.pcapng");
        assert_eq!(next("es"), "s-es-3.scope.pcapng");

        // Set aside by an agent that has ended since: the file is not overwritten.
        fs::write(dir.path().join("s-es-4.scope.pcapng.failed"), b"").unwrap();
        assert_eq!(next("es"), "s-es-5.scope.pcapng");
    }

    /// A file set aside, or deleted and its name reused, between the open and the lock is
    /// refused: neither the failed file is sent nor the new file deleted.
    #[test]
    fn a_name_that_changed_before_the_lock_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.scope.pcapng");
        fs::write(&path, b"old").unwrap();
        let f = open_regular(&path).unwrap();
        fs::rename(&path, dir.path().join("a.scope.pcapng.failed")).unwrap();
        let err = lock_opened(f, &path, "a.scope.pcapng", false).unwrap_err();
        assert!(err.contains("changed"), "{err}");

        fs::write(&path, b"old").unwrap();
        let f = open_regular(&path).unwrap();
        fs::remove_file(&path).unwrap();
        fs::write(&path, b"new").unwrap();
        for exclusive in [false, true] {
            let f = f.try_clone().unwrap();
            let err = lock_opened(f, &path, "a.scope.pcapng", exclusive).unwrap_err();
            assert!(err.contains("changed"), "{err}");
        }
        assert_eq!(fs::read(&path).unwrap(), b"new");
        let f = open_regular(&path).unwrap();
        assert!(lock_opened(f, &path, "a.scope.pcapng", true).is_ok());
    }

    /// Waits until the lock of a dropped file is `free`: a child that another test spawns at this
    /// moment holds a copy of the file until it runs its program.
    #[track_caller]
    fn wait_free(free: impl Fn() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(10);
        while !free() {
            assert!(Instant::now() < deadline, "still locked");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn a_capture_being_written_is_not_listed_fetched_or_deleted() {
        let dir = tempfile::tempdir().unwrap();
        let d = dir.path();
        fs::write(d.join("old.scope.pcapng"), b"old").unwrap();
        let (name, writing) = new_capture(d).unwrap();
        let names: Vec<String> = list_files(d).unwrap().into_iter().map(|f| f.name).collect();
        assert_eq!(names, ["old.scope.pcapng"]);
        for exclusive in [false, true] {
            let err = open_capture(d, &name, exclusive).unwrap_err();
            assert!(err.contains("in use"), "{err}");
        }
        // Two fetches may read the same file; a delete is refused while one does.
        let a = open_capture(d, "old.scope.pcapng", false).unwrap();
        let b = open_capture(d, "old.scope.pcapng", false).unwrap();
        assert!(open_capture(d, "old.scope.pcapng", true).is_err());
        drop((a, b));
        wait_free(|| open_capture(d, "old.scope.pcapng", true).is_ok());
        // Finished (closed): listed and fetchable.
        drop(writing);
        wait_free(|| open_capture(d, &name, false).is_ok());
        assert_eq!(list_files(d).unwrap().len(), 2);
    }

    /// A name is free only when no file of its set is there, set aside or not; every file of the
    /// set is locked.
    #[test]
    fn a_name_is_free_only_with_its_whole_set() {
        let dir = tempfile::tempdir().unwrap();
        let d = dir.path();
        fs::write(d.join("s-es-A.pcap"), b"").unwrap();
        fs::write(d.join("s-es-2-B.pcap.failed"), b"").unwrap();
        let both = [Network::A, Network::B];
        let made = create_capture(d, "s", "es", &HashSet::new(), &both).unwrap();
        assert_eq!(made.name, "s-es-3.scope.pcapng");
        let pcaps: Vec<&str> = made.pcaps.iter().map(|(n, _)| n.as_str()).collect();
        assert_eq!(pcaps, ["s-es-3-A.pcap", "s-es-3-B.pcap"]);
        let mut entries: Vec<String> = fs::read_dir(d)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        entries.sort();
        let want = [
            "s-es-2-B.pcap.failed",
            "s-es-3-A.pcap",
            "s-es-3-B.pcap",
            "s-es-3.scope.pcapng",
            "s-es-A.pcap",
        ];
        assert_eq!(entries, want);
        for name in [&made.name, &made.pcaps[0].0, &made.pcaps[1].0] {
            let other = File::open(d.join(name)).unwrap();
            assert!(!try_lock(&other, false).unwrap(), "{name}");
        }
        let names: Vec<String> = list_files(d).unwrap().into_iter().map(|f| f.name).collect();
        assert_eq!(names, ["s-es-A.pcap"]);
    }

    #[test]
    fn a_new_capture_is_locked_under_its_name_and_leaves_no_temporary_file() {
        let dir = tempfile::tempdir().unwrap();
        let d = dir.path();
        let (name, writing) = new_capture(d).unwrap();
        let entries: Vec<String> = fs::read_dir(d)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        assert_eq!(entries, std::slice::from_ref(&name));
        // The lock taken under the temporary name holds for the capture name.
        let other = File::open(d.join(&name)).unwrap();
        assert!(!try_lock(&other, false).unwrap());
        drop(writing);
        wait_free(|| try_lock(&other, false).unwrap());
    }

    #[test]
    #[expect(
        unsafe_code,
        reason = "libc FFI (mkfifo), each block with its SAFETY comment"
    )]
    fn a_fifo_with_a_capture_name_does_not_block_files_or_fetch() {
        let dir = tempfile::tempdir().unwrap();
        let d = dir.path().to_path_buf();
        fs::write(d.join("a.scope.pcapng"), b"1").unwrap();
        let fifo = std::ffi::CString::new(d.join("f.scope.pcapng").as_os_str().as_encoded_bytes())
            .unwrap();
        // SAFETY: mkfifo(3) with a valid C string.
        assert_eq!(unsafe { libc::mkfifo(fifo.as_ptr(), 0o600) }, 0);
        // Bounded: a blocking open of the FIFO would hang the thread, not the test.
        let (tx, rx) = std::sync::mpsc::channel();
        let dd = d.clone();
        std::thread::spawn(move || {
            let names: Vec<String> = list_files(&dd)
                .unwrap()
                .into_iter()
                .map(|f| f.name)
                .collect();
            let opened = open_regular(&dd.join("f.scope.pcapng")).is_ok();
            let _ = tx.send((names, opened));
        });
        let (names, opened) = rx
            .recv_timeout(std::time::Duration::from_secs(5))
            .expect("files blocked on a FIFO");
        assert_eq!(names, ["a.scope.pcapng"]);
        assert!(!opened);
        assert!(open_capture(&d, "f.scope.pcapng", false).is_err());
    }

    #[test]
    fn create_capture_in_a_missing_dir_fails() {
        let dir = tempfile::tempdir().unwrap();
        assert!(new_capture(&dir.path().join("none")).is_err());
    }

    #[test]
    fn wildcards() {
        assert!(wildcard(b"wt-*", b"wt-abc"));
        assert!(wildcard(b"wt-*", b"wt-"));
        assert!(wildcard(b"*", b"x"));
        assert!(wildcard(b"a?c", b"abc"));
        assert!(!wildcard(b"wt-*", b"w"));
        assert!(!wildcard(b"a?c", b"ac"));
        assert!(wildcard(b"*-*-x", b"a-b-c-x"));
    }

    #[test]
    fn globs_find_the_table_dirs() {
        let dir = tempfile::tempdir().unwrap();
        let base = fs::canonicalize(dir.path()).unwrap();
        for d in [
            "main/build/case-1/tables",
            "main/build/other/tables",
            "main/build/notables",
            "wt-fix/build/case-1/tables",
            "wt-.hidden/build/x/tables",
            ".main/build/x/tables",
        ] {
            fs::create_dir_all(base.join(d)).unwrap();
        }
        fs::write(base.join("main/build/file"), b"").unwrap();
        let found = |data_dir: &str, globs: &[&str]| -> Vec<String> {
            let globs: Vec<String> = globs
                .iter()
                .map(|g| format!("{}/{g}", base.display()))
                .collect();
            table_roots(&base.join(data_dir), &globs)
                .iter()
                .map(|r| r.strip_prefix(&base).unwrap().display().to_string())
                .collect()
        };
        assert_eq!(
            found("data", &["main/build/*/tables", "wt-*/build/*/tables"]),
            [
                "main/build/case-1/tables",
                "main/build/other/tables",
                "wt-.hidden/build/x/tables",
                "wt-fix/build/case-1/tables",
            ]
        );
        // As in a shell, `*` takes no leading dot; a folder found twice is one root.
        assert_eq!(
            found("data", &["*/build/other/tables", "main/build/o????/tables"]),
            ["main/build/other/tables"]
        );
        // The agent's own `tables/` comes first when it exists.
        fs::create_dir_all(base.join("data/tables")).unwrap();
        assert_eq!(
            found("data", &["main/build/other/tables"]),
            ["data/tables", "main/build/other/tables"]
        );
    }

    #[test]
    fn table_heads_of_version_5_only_are_known() {
        assert!(!is_table_head(*b"ESCT\x00\x04"));
        assert!(is_table_head(*b"ESCT\x00\x05"));
        assert!(!is_table_head(*b"ESCT\x00\x06"));
        assert!(!is_table_head(*b"XSCT\x00\x05"));
    }

    #[test]
    fn tables_and_paths_stay_under_the_roots() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("root");
        fs::create_dir_all(&root).unwrap();
        let mut table = b"ESCT\x00\x05".to_vec();
        table.resize(64, 0);
        fs::write(root.join("a.bin"), &table).unwrap();
        fs::write(root.join("b.txt"), b"text").unwrap();
        fs::write(dir.path().join("out.bin"), &table).unwrap();
        std::os::unix::fs::symlink(dir.path().join("out.bin"), root.join("link.bin")).unwrap();
        let roots = vec![fs::canonicalize(&root).unwrap()];
        let tables = list_tables(&roots);
        assert_eq!(tables.len(), 1, "{tables:?}");
        assert!(tables[0].path.ends_with("/root/a.bin"));
        assert_eq!(tables[0].size, 64);

        assert!(resolve_table(root.join("a.bin").to_str().unwrap(), &roots).is_ok());
        let err = resolve_table(root.join("link.bin").to_str().unwrap(), &roots).unwrap_err();
        assert!(err.contains("not under a table root"), "{err}");
        let err = resolve_table(root.to_str().unwrap(), &roots).unwrap_err();
        assert!(err.contains("not a file"), "{err}");
        assert!(resolve_table("/nonexistent/t.bin", &roots).is_err());
    }

    #[test]
    fn capture_files_are_bare_regular_files() {
        let dir = tempfile::tempdir().unwrap();
        let d = dir.path();
        fs::write(d.join("b.scope.pcapng"), b"12").unwrap();
        fs::write(d.join("a.scope.pcapng"), b"1").unwrap();
        fs::write(d.join("notes.txt"), b"").unwrap();
        fs::create_dir(d.join("dir.scope.pcapng")).unwrap();
        std::os::unix::fs::symlink("/etc/hosts", d.join("l.scope.pcapng")).unwrap();
        let names: Vec<String> = list_files(d).unwrap().into_iter().map(|f| f.name).collect();
        assert_eq!(names, ["a.scope.pcapng", "b.scope.pcapng"]);
        let files = list_files(&d.join("none")).unwrap();
        assert!(files.is_empty(), "{files:?}");

        assert!(capture_path(d, "a.scope.pcapng").is_ok());
        for bad in [
            "l.scope.pcapng",
            "dir.scope.pcapng",
            "../a.scope.pcapng",
            "notes.txt",
            "none.scope.pcapng",
        ] {
            assert!(capture_path(d, bad).is_err(), "{bad}");
        }
        for dir in [d, &d.join("no-folder")] {
            assert_eq!(
                open_capture(dir, "none.scope.pcapng", false).unwrap_err(),
                "none.scope.pcapng: no such file"
            );
        }
    }
}
