// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The notes of what the machine was like before it was changed: a JSON object per line in a file of the
//! [`RunFolder`](crate::locks::RunFolder), written before the change is made. They are for a
//! put-back by another run of this program, after the one that made the changes was killed.

use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use softes664_capture_agent::ends::OsError;

use crate::kernel::{self, Part};
use crate::proto;

/// What a port was like.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Note {
    /// The name of its interface.
    pub port: String,
    /// One thing of it.
    pub was: Was,
}

/// One thing of a port, as it was. [`Was::Rate`] is the last note of a port: with it the notes are whole,
/// and only then the port is changed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase", deny_unknown_fields)]
pub enum Was {
    /// It was switched on, or off.
    On(bool),
    /// A setting that ethtool has.
    Ethtool {
        /// Which one.
        part: Part,
        /// Its structure as the driver gave it.
        words: Vec<u32>,
    },
    /// It had the qdiscs that the kernel gives a port by itself.
    Qdiscs {},
    /// The rate of its clock ([`Host::clock_rate`](crate::host::Host::clock_rate)).
    Rate(i64),
}

/// The notes being written.
#[derive(Debug)]
pub struct Notes {
    file: File,
    path: PathBuf,
}

impl Notes {
    /// Begins the file at `path`, which must not be there: what is noted has to be put back first.
    ///
    /// # Errors
    /// It is there, or cannot be made.
    pub fn begin(path: PathBuf) -> Result<Notes, OsError> {
        match File::create_new(&path) {
            Ok(file) => Ok(Notes { file, path }),
            Err(error) => Err(OsError::of_file("begin of the notes", &path, &error)),
        }
    }

    /// Adds `note`. When this returns, it outlives this program.
    ///
    /// # Errors
    /// It cannot be written.
    pub fn add(&mut self, note: &Note) -> Result<(), OsError> {
        proto::write_line(&mut self.file, note)
            .map_err(|error| OsError::of_file("write of the notes", &self.path, &error))
    }
}

/// The notes in the file at `path`, none without the file. A last line without its end is no note: the
/// program was killed while it wrote it, before the change.
///
/// # Errors
/// The file cannot be read, or a line of it is no note.
pub fn read(path: &Path) -> Result<Vec<Note>, OsError> {
    let failed = |error: &io::Error| OsError::of_file("read of the notes", path, error);
    let bytes = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(failed(&error)),
    };
    let lines = bytes.split_inclusive(|&byte| byte == b'\n');
    lines
        .filter_map(|line| line.strip_suffix(b"\n"))
        .map(|line| read_note(line).map_err(|why| failed(&io::Error::other(why))))
        .collect()
}

/// The note that `line` is.
fn read_note(line: &[u8]) -> Result<Note, String> {
    let note: Note = proto::read(line)?;
    if let Was::Ethtool { part, words } = &note.was {
        let whole = kernel::structure(*part, words);
        if whole.is_none_or(|whole| whole.len() != words.len()) {
            return Err(format!("the {} is not whole", part.name()));
        }
    }
    Ok(note)
}

/// Leaves `notes` alone in the file at `path`; without any there is no file.
///
/// # Errors
/// It cannot be written; the file is as it was.
pub fn replace(path: &Path, notes: &[Note]) -> Result<(), OsError> {
    let replaced = if notes.is_empty() {
        match fs::remove_file(path) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
            removed => removed,
        }
    } else {
        let new = path.with_extension("new");
        let write = || {
            let mut file = File::create(&new)?;
            for note in notes {
                proto::write_line(&mut file, note)?;
            }
            fs::rename(&new, path)
        };
        write()
    };
    replaced.map_err(|error| OsError::of_file("write of the notes", path, &error))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A note of each kind.
    fn notes() -> Vec<Note> {
        let words = |part, words: &[u32]| Was::Ethtool {
            part,
            words: words.to_vec(),
        };
        [
            Was::On(true),
            words(Part::Ring, &[0x10, 4096, 0, 0, 4096, 256, 0, 0, 256]),
            words(Part::Pause, &[0x12, 1, 0, 1]),
            Was::Qdiscs {},
            Was::Rate(-1_234_567),
        ]
        .map(|was| Note {
            port: "tx1".to_owned(),
            was,
        })
        .to_vec()
    }

    const TEXT: &str = r#"{"port":"tx1","was":{"on":true}}
{"port":"tx1","was":{"ethtool":{"part":"ring","words":[16,4096,0,0,4096,256,0,0,256]}}}
{"port":"tx1","was":{"ethtool":{"part":"pause","words":[18,1,0,1]}}}
{"port":"tx1","was":{"qdiscs":{}}}
{"port":"tx1","was":{"rate":-1234567}}
"#;

    #[test]
    fn the_notes_are_written_line_by_line_and_read_back() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("notes");
        assert_eq!(read(&path), Ok(vec![]), "no file");
        let mut file = Notes::begin(path.clone()).unwrap();
        for (count, note) in (1..).zip(notes()) {
            file.add(&note).unwrap();
            assert_eq!(read(&path).unwrap(), notes()[..count], "as they lie now");
        }
        assert_eq!(fs::read_to_string(&path).unwrap(), TEXT);
        assert!(Notes::begin(path.clone()).is_err(), "they are not lost");
        assert_eq!(read(&path), Ok(notes()));
    }

    /// Wherever the write was cut, the lines before it are there.
    #[test]
    fn a_last_line_that_is_cut_is_no_note() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("notes");
        for length in 0..=TEXT.len() {
            fs::write(&path, &TEXT[..length]).unwrap();
            let whole = TEXT[..length].matches('\n').count();
            assert_eq!(read(&path).unwrap(), notes()[..whole], "{length}");
        }
    }

    #[test]
    fn a_line_of_another_form_is_an_error() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("notes");
        for line in [
            "",
            "{}",
            r#"{"port":"tx1"}"#,
            r#"{"port":"tx1","was":{"on":1}}"#,
            // One of an earlier version, which the program of that version puts back.
            r#"{"service":"chrony.service"}"#,
            r#"{"port":"tx1","was":{"on":true},"more":1}"#,
            // A setting that it does not make.
            r#"{"port":"tx1","was":{"limits":{"limit_min":0,"limit":3028}}}"#,
            r#"{"port":"tx1","was":{"ethtool":{"part":"pause","words":[18,1,0]}}}"#,
            r#"{"port":"tx1","was":{"ethtool":{"part":"pause","words":[18,1,0,0,0]}}}"#,
            r#"{"port":"tx1","was":{"ethtool":{"part":"speed","words":[18,1,0,0]}}}"#,
        ] {
            fs::write(&path, format!("{line}\n{TEXT}")).unwrap();
            assert!(read(&path).is_err(), "{line}");
        }
    }

    #[test]
    fn what_is_left_replaces_the_file() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("notes");
        replace(&path, &[]).unwrap();
        fs::write(&path, TEXT).unwrap();
        replace(&path, &notes()[1..3]).unwrap();
        assert_eq!(read(&path).unwrap(), notes()[1..3]);
        replace(&path, &[]).unwrap();
        assert_eq!(fs::read_dir(folder.path()).unwrap().count(), 0);
    }
}
