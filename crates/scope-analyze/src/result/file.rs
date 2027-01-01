// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The life of the result file (TOR-TXCAP-135, 136): made where nothing is, whole on the disk
//! before anything of the judgement is printed, and gone when it cannot be written.
//!
//! The library does no I/O of its own: the files come from the caller's [`Files`].

use std::convert::Infallible;
use std::fmt;
use std::io::{self, BufWriter, Write};
use std::path::Path;

use crate::cli::Opt;

/// The bytes written to the file at once: many lines, so that a long file takes few writes.
const BUFFER_BYTES: usize = 64 * 1024;

/// The files of a run.
pub trait Files {
    /// A new file.
    type New: NewFile;

    /// The bytes of the file at `path`.
    ///
    /// # Errors
    /// It cannot be read.
    fn read(&mut self, path: &Path) -> io::Result<Vec<u8>>;

    /// Makes a new, empty file at `path` and changes nothing that is there already.
    ///
    /// # Errors
    /// Something is at `path`, also a link that leads to nothing, or no file can be made there.
    fn create(&mut self, path: &Path) -> io::Result<Self::New>;

    /// Removes the file that [`create`](Files::create) made at `path`.
    ///
    /// # Errors
    /// It cannot be removed.
    fn remove(&mut self, path: &Path) -> io::Result<()>;
}

/// A file made by [`Files::create`].
pub trait NewFile: Write {
    /// Puts everything written on the disk.
    ///
    /// # Errors
    /// It cannot be put there.
    fn sync(&mut self) -> io::Result<()>;

    /// Takes everything written out of the file.
    ///
    /// # Errors
    /// The file stays as it is.
    fn clear(&mut self) -> io::Result<()>;
}

/// The files of a run that writes none: a function that reads one.
impl<F: FnMut(&Path) -> io::Result<Vec<u8>>> Files for F {
    type New = NoFile;

    fn read(&mut self, path: &Path) -> io::Result<Vec<u8>> {
        self(path)
    }

    fn create(&mut self, _: &Path) -> io::Result<NoFile> {
        Err(io::ErrorKind::Unsupported.into())
    }

    fn remove(&mut self, _: &Path) -> io::Result<()> {
        Err(io::ErrorKind::Unsupported.into())
    }
}

/// The file of a caller that makes none: there is no such value.
#[derive(Debug)]
pub struct NoFile(Infallible);

impl Write for NoFile {
    fn write(&mut self, _: &[u8]) -> io::Result<usize> {
        match self.0 {}
    }

    fn flush(&mut self) -> io::Result<()> {
        match self.0 {}
    }
}

impl NewFile for NoFile {
    fn sync(&mut self) -> io::Result<()> {
        match self.0 {}
    }

    fn clear(&mut self) -> io::Result<()> {
        match self.0 {}
    }
}

/// Why a run has no result file: an input error.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FileError {
    /// None could be made.
    NotMade,
    /// It could not be written, and it was removed.
    NotWritten,
}

/// Implements: TOR-TXCAP-135, TOR-TXCAP-136
impl fmt::Display for FileError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let what = match self {
            FileError::NotMade => "no new file can be made at its path",
            FileError::NotWritten => "the file cannot be written",
        };
        write!(f, "option {} {what}", Opt::Result)
    }
}

/// Writes the result file `new`, made at `path` of `files`: what `body` writes, and `last` as its
/// last line only once the rest is on the disk. It is whole on the disk when this returns.
///
/// # Errors
/// [`FileError::NotWritten`] when a write or a sync fails. The file is removed
/// then; one that cannot be removed is emptied, so that it is not taken for a whole one.
///
/// Implements: TOR-TXCAP-136
pub(crate) fn write<F: Files>(
    files: &mut F,
    path: &Path,
    new: F::New,
    body: impl FnOnce(&mut BufWriter<F::New>) -> io::Result<()>,
    last: &str,
) -> Result<(), FileError> {
    let mut out = BufWriter::with_capacity(BUFFER_BYTES, new);
    let written = body(&mut out)
        .and_then(|()| synced(&mut out))
        .and_then(|()| writeln!(out, "{last}"))
        .and_then(|()| synced(&mut out));
    if written.is_ok() {
        return Ok(());
    }
    // Taken apart, not dropped: a dropped buffer would write what it still holds.
    let (mut new, _) = out.into_parts();
    // The run ends in the one error of the write; nothing more can be done about these two.
    let _ = new.clear();
    drop(new);
    let _ = files.remove(path);
    Err(FileError::NotWritten)
}

/// Puts everything written to `out` on the disk.
fn synced<N: NewFile>(out: &mut BufWriter<N>) -> io::Result<()> {
    out.flush()?;
    out.get_mut().sync()
}

#[cfg(test)]
#[expect(
    clippy::arithmetic_side_effects,
    reason = "test arithmetic on the sizes of the files"
)]
pub(crate) mod tests;
