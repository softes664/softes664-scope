// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! What keeps two programs off one port: the look at the lock by which the capture agent says that a
//! recorder may run on it, `recorder-PORT.lock` in the agent's data folder, held (`flock`) as long
//! as one may; and the folder of this program, [`RunFolder`], with a lock and marks of its own.

use std::fs::{self, File, TryLockError};
use std::io;
use std::os::unix::fs::{OpenOptionsExt as _, PermissionsExt as _};
use std::path::{Path, PathBuf};

use softes664_capture_agent::ends::OsError;

/// Whether somebody holds the agent's lock of `port` in its data folder `agent_data`. Without the
/// file nobody has recorded on the port yet. The lock is free again after the look.
///
/// # Errors
/// It cannot be told: the folder is not there, or the file may not be opened.
pub fn is_recorded(agent_data: &Path, port: &str) -> Result<bool, OsError> {
    let path = agent_data.join(format!("recorder-{port}.lock"));
    let failed = |error: &io::Error| OsError::of_file("look at the lock", &path, error);
    // Not a link, and no wait for the other end of a pipe.
    let opened = File::options()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(&path);
    let file = match opened {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            // A folder that is not there is a wrong path, and says nothing about the port.
            return match fs::metadata(agent_data) {
                Ok(_) => Ok(false),
                Err(error) => Err(OsError::of_file("look into", agent_data, &error)),
            };
        }
        Err(error) => return Err(failed(&error)),
    };
    // Shared, so that two that look at once do not see each other.
    match file.try_lock_shared() {
        Ok(()) => {
            // Not by closing it alone: a program that is just being started has a copy of the file.
            file.unlock().map_err(|error| failed(&error))?;
            Ok(false)
        }
        Err(TryLockError::WouldBlock) => Ok(true),
        Err(TryLockError::Error(error)) => Err(failed(&error)),
    }
}

/// The lock of a [`RunFolder`], given back when this is dropped, or by the end of the program.
#[derive(Debug)]
pub struct Lock(File);

impl Drop for Lock {
    fn drop(&mut self) {
        // Not by closing it alone: a program that is just being started has a copy of the file.
        let _ = self.0.unlock();
    }
}

/// Where the installed service has its [`RunFolder`].
pub const RUN_FOLDER: &str = "/run/softes664-traffic-sender";

/// How the name of the mark of a port begins; the port follows.
const MARK: &str = "sending-";

/// The folder in which this program keeps what outlives it when it is killed: the notes of what it
/// has changed ([`crate::notes`]), `run.lock`, held by the one program that serves or puts back, and
/// `sending-PORT`, the mark of a port that is changed or not wholly put back yet. The capture agent
/// looks for the mark.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunFolder(PathBuf);

impl RunFolder {
    /// The folder at `path`, which has to be there when it is used.
    #[must_use]
    pub fn new(path: PathBuf) -> RunFolder {
        RunFolder(path)
    }

    /// The path of the notes.
    #[must_use]
    pub fn notes(&self) -> PathBuf {
        self.0.join("notes")
    }

    /// Takes the lock, which is held until the answer is dropped; `None` when another program has it.
    ///
    /// # Errors
    /// It cannot be told.
    pub fn lock(&self) -> Result<Option<Lock>, OsError> {
        let path = self.0.join("run.lock");
        let failed = |error: &io::Error| OsError::of_file("take of the lock", &path, error);
        // Whoever may open the file can hold the lock, and so keep a put-back away: nobody else may,
        // also when the file is there with another mode.
        let mut options = File::options();
        let opened = options.create(true).append(true).mode(0o600).open(&path);
        let file = opened.and_then(|file| {
            file.set_permissions(fs::Permissions::from_mode(0o600))?;
            Ok(file)
        });
        let file = file.map_err(|error| failed(&error))?;
        match file.try_lock() {
            Ok(()) => Ok(Some(Lock(file))),
            Err(TryLockError::WouldBlock) => Ok(None),
            Err(TryLockError::Error(error)) => Err(failed(&error)),
        }
    }

    /// Marks `port`; one that is marked stays so.
    ///
    /// # Errors
    /// The mark cannot be made.
    pub fn mark(&self, port: &str) -> Result<(), OsError> {
        let path = self.0.join(format!("{MARK}{port}"));
        match File::create(&path) {
            Ok(_) => Ok(()),
            Err(error) => Err(OsError::of_file("mark", &path, &error)),
        }
    }

    /// Whether `port` has a mark. Without the folder nothing has been sent since the machine started.
    ///
    /// # Errors
    /// It cannot be told.
    pub fn is_marked(&self, port: &str) -> Result<bool, OsError> {
        let path = self.0.join(format!("{MARK}{port}"));
        match fs::symlink_metadata(&path) {
            Ok(_) => Ok(true),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
            Err(error) => Err(OsError::of_file("look for", &path, &error)),
        }
    }

    /// The ports with a mark.
    ///
    /// # Errors
    /// The folder cannot be read.
    pub fn marked(&self) -> Result<Vec<String>, OsError> {
        let names = fs::read_dir(&self.0).and_then(|entries| {
            entries
                .map(|entry| Ok(entry?.file_name()))
                .collect::<io::Result<Vec<_>>>()
        });
        let names = names.map_err(|error| OsError::of_file("look into", &self.0, &error))?;
        let port_of = |name: std::ffi::OsString| {
            let port = name.to_str()?.strip_prefix(MARK)?;
            Some(port.to_owned())
        };
        Ok(names.into_iter().filter_map(port_of).collect())
    }

    /// Takes the mark of `port` away.
    ///
    /// # Errors
    /// It is still there.
    pub fn unmark(&self, port: &str) -> Result<(), OsError> {
        let path = self.0.join(format!("{MARK}{port}"));
        fs::remove_file(&path).map_err(|error| OsError::of_file("removal of", &path, &error))
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::symlink;

    use super::*;

    #[test]
    fn a_held_lock_is_seen_and_a_free_one_is_free_again_after_the_look() {
        let folder = tempfile::tempdir().unwrap();
        let look = || is_recorded(folder.path(), "tx1").unwrap();
        assert!(!look(), "no file");
        let lock = File::create(folder.path().join("recorder-tx1.lock")).unwrap();
        assert!(!look(), "free");
        lock.try_lock().expect("the look has given the lock back");
        assert!(look(), "held");
        assert!(!is_recorded(folder.path(), "tx2").unwrap(), "another port");
        lock.unlock().unwrap();
        assert!(!look(), "free again");
    }

    #[test]
    fn what_cannot_be_told_is_an_error() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("recorder-tx1.lock");
        assert!(is_recorded(&folder.path().join("none"), "tx1").is_err());
        symlink("elsewhere", &path).unwrap();
        assert!(is_recorded(folder.path(), "tx1").is_err(), "a link");
        fs::remove_file(&path).unwrap();
        let file = File::create(&path).unwrap();
        file.set_permissions(fs::Permissions::from_mode(0o000))
            .unwrap();
        // The superuser may open it all the same.
        if File::open(&path).is_err() {
            assert!(is_recorded(folder.path(), "tx1").is_err(), "no right");
        }
    }

    #[test]
    fn the_lock_of_the_folder_is_held_by_one() {
        let folder = tempfile::tempdir().unwrap();
        let run = RunFolder::new(folder.path().to_owned());
        let held = run.lock().unwrap();
        assert!(held.is_some());
        assert!(run.lock().unwrap().is_none());
        drop(held);
        assert!(run.lock().unwrap().is_some());
        assert!(RunFolder::new(folder.path().join("none")).lock().is_err());
    }

    /// Else any user of the machine could hold it.
    #[test]
    fn the_lock_of_the_folder_can_be_opened_by_its_owner_alone() {
        let folder = tempfile::tempdir().unwrap();
        let run = RunFolder::new(folder.path().to_owned());
        let path = folder.path().join("run.lock");
        let mode = || fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        drop(run.lock().unwrap());
        assert_eq!(mode(), 0o600, "a new one");
        fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
        drop(run.lock().unwrap());
        assert_eq!(mode(), 0o600, "one that was there");
    }

    #[test]
    fn a_mark_is_there_until_it_is_taken_away() {
        let folder = tempfile::tempdir().unwrap();
        let run = RunFolder::new(folder.path().to_owned());
        fs::write(run.notes(), "").unwrap();
        assert_eq!(run.marked(), Ok(vec![]));
        run.mark("tx1").unwrap();
        run.mark("tx1").unwrap();
        assert!(folder.path().join("sending-tx1").exists());
        assert_eq!(run.marked(), Ok(vec!["tx1".to_owned()]));
        assert_eq!(run.is_marked("tx1"), Ok(true));
        assert_eq!(run.is_marked("tx2"), Ok(false));
        run.unmark("tx1").unwrap();
        assert_eq!(run.marked(), Ok(vec![]));
        assert_eq!(run.is_marked("tx1"), Ok(false));
        assert!(run.unmark("tx1").is_err());
        let none = RunFolder::new(folder.path().join("none"));
        assert!(none.marked().is_err());
        assert_eq!(none.is_marked("tx1"), Ok(false));
        let no_folder = RunFolder::new(run.notes());
        assert!(no_folder.is_marked("tx1").is_err(), "a file in its place");
    }
}
