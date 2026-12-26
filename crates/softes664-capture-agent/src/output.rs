// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The output file (TOR-CAPAG-003, 033): made as a new file, never over anything that exists, and
//! written so that every failure is seen.
//!
//! Input: the path of the request and the bytes of the blocks. Output: the file, and the answer of
//! the system to each step. The set-up and the pass loop work with the trait [`Output`], so that
//! the tests can make every step fail; [`OutputFile`] is the file behind it.

use std::fs::{self, File, Metadata, OpenOptions};
use std::io::{self, ErrorKind, Write};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

use crate::ends::{OsError, Refusal};
use crate::sys;

/// What a recording does with its output file, in the order of a run.
pub trait Output {
    /// Looks, changing nothing, whether the file can be made: nothing is at the path, a symbolic
    /// link included, its folder is there and the system does not say that no file may be made in
    /// it. [`create`] has the last word.
    ///
    /// # Errors
    /// `AlreadyExists` when something is at the path, else the answer of the system.
    ///
    /// [`create`]: Output::create
    fn look(&mut self) -> io::Result<()>;

    /// Makes the file, empty.
    ///
    /// # Errors
    /// The answer of the system, `AlreadyExists` when something has come to the path; nothing is
    /// made or changed then.
    fn create(&mut self) -> io::Result<()>;

    /// Takes the file away after a refusal, when the path still names the one [`create`] made;
    /// anything else there stays.
    ///
    /// # Errors
    /// The answer of the system.
    ///
    /// [`create`]: Output::create
    fn remove(&mut self) -> io::Result<()>;

    /// Writes `bytes` at the end of the file.
    ///
    /// # Errors
    /// The answer of the system; a part of `bytes` may be in the file then.
    fn append(&mut self, bytes: &[u8]) -> io::Result<()>;

    /// Brings everything written to the storage (fsync).
    ///
    /// # Errors
    /// The answer of the system.
    fn sync(&mut self) -> io::Result<()>;

    /// Cuts the file back to its first `bytes` bytes, which it has at least. After the close, a
    /// failed one too, the file is opened again when the path still names it.
    ///
    /// # Errors
    /// The answer of the system, or that another file is at the path.
    fn cut_back(&mut self, bytes: u64) -> io::Result<()>;

    /// Closes the file, once: it is closed for this program whatever the answer.
    ///
    /// # Errors
    /// The answer of the system: a write that failed late can show here.
    fn close(&mut self) -> io::Result<()>;
}

/// The file at the output path of the request.
#[derive(Debug)]
pub struct OutputFile {
    path: PathBuf,
    /// The open file, from `create` to `close`.
    file: Option<File>,
    /// Which file `create` made.
    made: Option<Identity>,
}

/// What tells a file from every other one at the same time (stat(2)).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Identity {
    device: u64,
    inode: u64,
}

impl Identity {
    fn of(metadata: &Metadata) -> Identity {
        Identity {
            device: metadata.dev(),
            inode: metadata.ino(),
        }
    }
}

impl OutputFile {
    /// The output file at `path`; nothing is looked at or made yet.
    #[must_use]
    pub fn new(path: &Path) -> OutputFile {
        OutputFile {
            path: path.to_owned(),
            file: None,
            made: None,
        }
    }

    /// The open file.
    fn open_file(&mut self) -> io::Result<&mut File> {
        self.file.as_mut().ok_or_else(not_open)
    }

    /// Whether `metadata` is that of the file this run made.
    ///
    /// Implements: TOR-CAPAG-033
    fn is_own(&self, metadata: &Metadata) -> bool {
        self.made == Some(Identity::of(metadata))
    }

    /// The file this run made, opened again by its path. The path is looked at before the open,
    /// since the open follows a link and can act on a device, and the open file once more, since
    /// only that is certain to be the one changed.
    ///
    /// Implements: TOR-CAPAG-033
    fn open_again(&self) -> io::Result<File> {
        if self.is_own(&fs::symlink_metadata(&self.path)?) {
            self.open_own()
        } else {
            Err(another_file())
        }
    }

    /// Opens what is at the path, which has to be the file this run made. `O_NONBLOCK`: a pipe put
    /// there since the look would hold the program until somebody reads it (fifo(7)), with the stop
    /// signals blocked. It changes nothing for a regular file (open(2)).
    ///
    /// Implements: TOR-CAPAG-033
    fn open_own(&self) -> io::Result<File> {
        let file = OpenOptions::new()
            .write(true)
            .custom_flags(libc::O_NONBLOCK)
            .open(&self.path)?;
        if self.is_own(&file.metadata()?) {
            Ok(file)
        } else {
            Err(another_file())
        }
    }
}

impl Output for OutputFile {
    /// Implements: TOR-CAPAG-024, TOR-CAPAG-033
    fn look(&mut self) -> io::Result<()> {
        match fs::symlink_metadata(&self.path) {
            Ok(_) => Err(ErrorKind::AlreadyExists.into()),
            Err(error) if error.kind() == ErrorKind::NotFound => {
                // `Path` leaves such an end out, and the system makes no file there.
                let name = self.path.as_os_str().as_encoded_bytes();
                if name.ends_with(b"/") || name.ends_with(b"/.") {
                    return Err(io::Error::other("the path names a folder"));
                }
                let folder = match self.path.parent() {
                    Some(folder) if folder.as_os_str().is_empty() => Path::new("."),
                    Some(folder) => folder,
                    // The empty path, which names nothing.
                    None => &self.path,
                };
                fs::metadata(folder)?;
                unless_denied(sys::may_make_in(folder))
            }
            Err(error) => Err(error),
        }
    }

    /// Implements: TOR-CAPAG-033
    fn create(&mut self) -> io::Result<()> {
        // `create_new` is O_CREAT with O_EXCL (open(2)): a link at the path is not followed.
        let file = OpenOptions::new()
            .append(true)
            .create_new(true)
            .open(&self.path)?;
        match file.metadata() {
            Ok(metadata) => self.made = Some(Identity::of(&metadata)),
            Err(error) => {
                // Without its identity `remove` could not take it away later.
                let _ = fs::remove_file(&self.path);
                return Err(error);
            }
        }
        self.file = Some(file);
        Ok(())
    }

    /// Implements: TOR-CAPAG-003, TOR-CAPAG-033
    fn remove(&mut self) -> io::Result<()> {
        if self.made.is_none() {
            return Ok(());
        }
        match fs::symlink_metadata(&self.path) {
            Ok(metadata) if self.is_own(&metadata) => {
                fs::remove_file(&self.path)?;
                // Kept open until here, so that no other file can have got its inode.
                self.file = None;
                self.made = None;
                Ok(())
            }
            Ok(_) => Ok(()),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
            Err(error) => Err(error),
        }
    }

    /// Implements: TOR-CAPAG-033
    fn append(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.open_file()?.write_all(bytes)
    }

    /// Implements: TOR-CAPAG-033
    fn sync(&mut self) -> io::Result<()> {
        self.open_file()?.sync_all()
    }

    /// Implements: TOR-CAPAG-033
    fn cut_back(&mut self, bytes: u64) -> io::Result<()> {
        match &self.file {
            Some(file) => file.set_len(bytes),
            None => self.open_again()?.set_len(bytes),
        }
    }

    /// Implements: TOR-CAPAG-033
    fn close(&mut self) -> io::Result<()> {
        sys::close(self.file.take().ok_or_else(not_open)?)
    }
}

/// `answer`, given for a folder, when it says for certain that no file can be made there: without
/// the right or on a read-only storage. Every other error is left to the making of the file: an
/// `EPERM` can come from a filter of system calls that does not know the question.
///
/// Implements: TOR-CAPAG-024, TOR-CAPAG-033
fn unless_denied(answer: io::Result<()>) -> io::Result<()> {
    match answer {
        Err(error) if matches!(error.raw_os_error(), Some(libc::EACCES | libc::EROFS)) => {
            Err(error)
        }
        _ => Ok(()),
    }
}

fn another_file() -> io::Error {
    io::Error::other("another file is at the path")
}

fn not_open() -> io::Error {
    io::Error::other("the output file is not open")
}

/// The refusal for `error`, the answer of [`Output::look`] or [`Output::create`] for `path`.
///
/// Implements: TOR-CAPAG-033
#[must_use]
pub fn refusal(path: &Path, error: &io::Error) -> Refusal {
    if error.kind() == ErrorKind::AlreadyExists {
        Refusal::OutputExists {
            path: path.to_owned(),
        }
    } else {
        Refusal::OutputNotMade(OsError::of_file("making of", path, error))
    }
}

#[cfg(test)]
mod tests;
