// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The lock of each port that says whether a recorder may still run on it: `recorder-PORT.lock` in
//! the data folder.
//!
//! The agent takes it before it touches a card and gives the open file to the guard as its standard
//! input, which the recorder inherits; the agent keeps no copy. The lock belongs to the open file
//! (`flock`), so it is free only once guard and recorder are both gone, however they ended. As long as
//! a capture runs its locks are looked at through a [`Watch`], not by their names.

use std::fs::{self, File};
use std::io;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

use super::{Msg, store, told_to_end};

/// The name of a lock file, around the port's.
const PREFIX: &str = "recorder-";
const SUFFIX: &str = ".lock";

/// How long the start of the agent waits for the recorders of a former one;
/// `SCOPE_TEST_LOCKS_MS` shortens it.
const FORMER_LIMIT: Duration = Duration::from_secs(20);

/// The variable that shortens [`FORMER_LIMIT`] in tests.
const FORMER_LIMIT_ENV: &str = "SCOPE_TEST_LOCKS_MS";

/// Between two looks at a lock.
const EVERY: Duration = Duration::from_millis(100);

/// The lock file of `port` in the data folder `data_dir`.
pub fn path(data_dir: &Path, port: &str) -> PathBuf {
    data_dir.join(format!("{PREFIX}{port}{SUFFIX}"))
}

/// Opens the lock file at `path`, which is made when it is not there; it is not locked yet. A
/// symlink is refused.
///
/// # Errors
/// The open error.
pub fn open(path: &Path) -> io::Result<File> {
    File::options()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW)
        .open(path)
}

/// Takes the lock of `port` for a recorder; it is held as long as a copy of the open file is.
///
/// # Errors
/// A message naming the port: a recorder may still run on it, or the file cannot be opened.
pub fn take(data_dir: &Path, port: &str) -> Result<File, String> {
    let path = path(data_dir, port);
    let shown = path.display();
    let failed = |e: io::Error| format!("port {port}: lock file {shown}: {e}");
    let file = open(&path).map_err(failed)?;
    if store::try_lock(&file, true).map_err(failed)? {
        Ok(file)
    } else {
        Err(format!(
            "port {port}: a recorder may still run on it ({shown} is locked); try again when it \
             has ended"
        ))
    }
}

/// A lock file, open for looking at its lock alone, whatever becomes of its name meanwhile.
#[derive(Debug)]
pub struct Watch(File);

impl Watch {
    /// Watches the lock file of `port`, whose lock was taken.
    ///
    /// # Errors
    /// A message naming the port: the file cannot be opened.
    pub fn open(data_dir: &Path, port: &str) -> Result<Self, String> {
        let path = path(data_dir, port);
        let file = File::open(&path);
        let file = file.map_err(|e| format!("port {port}: lock file {}: {e}", path.display()))?;
        Ok(Self(file))
    }

    /// Guard and recorder of the port are gone: nobody holds the lock.
    pub fn is_free(&self) -> bool {
        let free = nobody_holds(&self.0);
        if free {
            let _ = self.0.unlock();
        }
        free
    }
}

/// Whether nobody holds the lock of the open file `file`, which then holds it shared itself: two
/// that look at the same moment do not see each other. One that cannot be asked for counts as held.
fn nobody_holds(file: &File) -> bool {
    store::try_lock(file, false).unwrap_or(false)
}

/// No recorder can run with the lock file at `path`: nobody holds its lock, or it is not there. A
/// file that cannot be looked at counts as held.
pub fn is_free(path: &Path) -> bool {
    match File::open(path) {
        Ok(file) => nobody_holds(&file),
        Err(e) => e.kind() == io::ErrorKind::NotFound,
    }
}

/// Waits until the recorders of a former agent have ended: until every lock file in `data_dir` is
/// free, also that of a port no longer configured. False when a [`Msg::Shutdown`] from `rx` ended
/// the wait.
///
/// # Errors
/// A message naming the ports whose lock is still held after [`FORMER_LIMIT`], or why the folder
/// cannot be read.
pub fn wait_for_former(data_dir: &Path, rx: &Receiver<Msg>) -> Result<bool, String> {
    let limit = crate::remote::test_ms(FORMER_LIMIT_ENV, FORMER_LIMIT);
    let t0 = Instant::now();
    let mut said = false;
    loop {
        let held = held_in(data_dir).map_err(|e| format!("{}: {e}", data_dir.display()))?;
        if held.is_empty() {
            return Ok(true);
        }
        let ports = held.join(", ");
        let left = limit.saturating_sub(t0.elapsed());
        if left.is_zero() {
            return Err(format!(
                "port {ports}: the recorder of a former agent may still run after {} s: its lock \
                 file in {} is locked",
                limit.as_secs_f64(),
                data_dir.display()
            ));
        }
        if !said {
            elog!("agent: port {ports}: waiting for the recorder of a former agent to end");
            said = true;
        }
        if told_to_end(rx, EVERY.min(left)) {
            return Ok(false);
        }
    }
}

/// The ports whose lock file in `data_dir` is held, sorted.
fn held_in(data_dir: &Path) -> io::Result<Vec<String>> {
    let mut held = Vec::new();
    for entry in fs::read_dir(data_dir)? {
        let entry = entry?;
        let name = entry.file_name();
        let port = name
            .to_str()
            .and_then(|n| n.strip_prefix(PREFIX)?.strip_suffix(SUFFIX));
        if let Some(port) = port.filter(|_| !is_free(&entry.path())) {
            held.push(port.to_owned());
        }
    }
    held.sort();
    Ok(held)
}

#[cfg(test)]
mod tests;
