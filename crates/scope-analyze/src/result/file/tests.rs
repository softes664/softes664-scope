// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The life of the result file on files held in memory, which can fail at any step.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

use super::*;

/// What the files of a run did, and what the result file holds.
#[derive(Debug, Default)]
pub(crate) struct Seen {
    /// Each call in its order; bytes written one after another are one `write`.
    pub calls: Vec<&'static str>,
    /// What the result file holds; `None` before it is made and after it was removed.
    pub file: Option<Vec<u8>>,
}

impl Seen {
    fn call(&mut self, name: &'static str) {
        if name != "write" || self.calls.last() != Some(&name) {
            self.calls.push(name);
        }
    }
}

/// Where the files of a run fail.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Faults {
    /// No file can be made.
    pub create: bool,
    /// The file takes so many bytes and no more.
    pub room: Option<usize>,
    /// The sync of this number fails, from 1.
    pub sync: Option<usize>,
    /// The file cannot be removed.
    pub remove: bool,
}

/// The files of a run, held in memory.
#[derive(Debug, Default)]
pub(crate) struct Memory {
    /// The input files by their paths; another path cannot be read.
    pub inputs: BTreeMap<String, Vec<u8>>,
    /// Where they fail.
    pub faults: Faults,
    /// What they did.
    pub seen: Rc<RefCell<Seen>>,
}

impl Files for Memory {
    type New = Held;

    fn read(&mut self, path: &Path) -> io::Result<Vec<u8>> {
        self.seen.borrow_mut().calls.push("read");
        let file = self.inputs.get(path.to_str().unwrap());
        file.cloned().ok_or(io::ErrorKind::NotFound.into())
    }

    fn create(&mut self, _: &Path) -> io::Result<Held> {
        let mut seen = self.seen.borrow_mut();
        seen.calls.push("create");
        if self.faults.create {
            return Err(io::ErrorKind::AlreadyExists.into());
        }
        assert!(seen.file.is_none(), "a second file");
        seen.file = Some(Vec::new());
        Ok(Held {
            faults: self.faults,
            syncs: 0,
            seen: Rc::clone(&self.seen),
        })
    }

    fn remove(&mut self, _: &Path) -> io::Result<()> {
        let mut seen = self.seen.borrow_mut();
        seen.calls.push("remove");
        if self.faults.remove {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        seen.file = None;
        Ok(())
    }
}

/// The result file of [`Memory`].
#[derive(Debug)]
pub(crate) struct Held {
    faults: Faults,
    syncs: usize,
    seen: Rc<RefCell<Seen>>,
}

impl Write for Held {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let mut seen = self.seen.borrow_mut();
        seen.call("write");
        let file = seen.file.as_mut().unwrap();
        let room = self.faults.room.map_or(bytes.len(), |r| r - file.len());
        let taken = bytes.len().min(room);
        file.extend(&bytes[..taken]);
        if taken == 0 {
            return Err(io::ErrorKind::StorageFull.into());
        }
        Ok(taken)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl NewFile for Held {
    fn sync(&mut self) -> io::Result<()> {
        self.seen.borrow_mut().call("sync");
        self.syncs += 1;
        if self.faults.sync == Some(self.syncs) {
            return Err(io::ErrorKind::StorageFull.into());
        }
        Ok(())
    }

    fn clear(&mut self) -> io::Result<()> {
        let mut seen = self.seen.borrow_mut();
        seen.call("clear");
        seen.file = Some(Vec::new());
        Ok(())
    }
}

/// Writes `lines` and the last line `PASS` with `faults`: how it ended, and what was done.
fn written(lines: &str, faults: Faults) -> (Result<(), FileError>, Rc<RefCell<Seen>>) {
    let mut files = Memory {
        faults,
        ..Memory::default()
    };
    let path = Path::new("r");
    let new = files.create(path).unwrap();
    let body = |out: &mut BufWriter<Held>| out.write_all(lines.as_bytes());
    let end = write(&mut files, path, new, body, "PASS");
    (end, files.seen)
}

#[test]
fn tor_txcap_136_the_last_line_is_written_after_the_sync_of_the_rest_and_synced_too() {
    let (end, seen) = written("a\nb\n", Faults::default());
    assert_eq!(end, Ok(()));
    let seen = seen.borrow();
    assert_eq!(seen.calls, ["create", "write", "sync", "write", "sync"]);
    assert_eq!(seen.file.as_deref(), Some(&b"a\nb\nPASS\n"[..]));
}

/// A file that takes any number of bytes below the whole, short of the buffer or beyond it, and a
/// failure of either sync.
#[test]
fn tor_txcap_136_a_file_that_cannot_be_written_or_synced_is_removed() {
    let long = "x".repeat(3 * BUFFER_BYTES) + "\n";
    for lines in ["a\nb\n", &long] {
        let whole = lines.len() + "PASS\n".len();
        let rooms = [0, 1, lines.len() - 1, lines.len(), whole - 1];
        let rooms = rooms.map(|room| Faults {
            room: Some(room),
            ..Faults::default()
        });
        let syncs = [1, 2].map(|sync| Faults {
            sync: Some(sync),
            ..Faults::default()
        });
        for faults in rooms.into_iter().chain(syncs) {
            let (end, seen) = written(lines, faults);
            assert_eq!(end, Err(FileError::NotWritten), "{faults:?}");
            let seen = seen.borrow();
            assert_eq!(seen.file, None, "{faults:?}");
            assert_eq!(seen.calls[seen.calls.len() - 2..], ["clear", "remove"]);
        }
        let room = Some(whole);
        let (end, seen) = written(
            lines,
            Faults {
                room,
                ..Faults::default()
            },
        );
        assert_eq!(end, Ok(()));
        assert_eq!(seen.borrow().file.as_ref().map(Vec::len), room);
    }
}

/// Nothing is written once the file was emptied: a buffer that is dropped would write its rest.
#[test]
fn tor_txcap_136_a_file_that_cannot_be_removed_is_left_empty() {
    for (room, sync) in [
        (Some(4), None),
        (Some(6), None),
        (None, Some(1)),
        (None, Some(2)),
    ] {
        let faults = Faults {
            room,
            sync,
            remove: true,
            ..Faults::default()
        };
        let (end, seen) = written("a\nb\n", faults);
        assert_eq!(end, Err(FileError::NotWritten), "{faults:?}");
        let seen = seen.borrow();
        assert_eq!(seen.calls.last(), Some(&"remove"), "{faults:?}");
        assert_eq!(seen.file.as_deref(), Some(&b""[..]), "{faults:?}");
    }
}

#[test]
fn a_function_that_reads_makes_no_file() {
    let mut files = |_: &Path| Ok(vec![1]);
    let path = Path::new("r");
    assert_eq!(files.read(path).unwrap(), [1]);
    assert!(files.create(path).is_err());
    assert!(files.remove(path).is_err());
}
