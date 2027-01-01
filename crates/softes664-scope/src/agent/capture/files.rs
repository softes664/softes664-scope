// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The recordings of a capture after its end: named, or left for later while a recorder may still run;
//! and the agent's note of it.

use std::fs;
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};
use std::process::Child;
use std::sync::Arc;
use std::sync::mpsc::{self, Sender};
use std::thread;
use std::time::{Duration, Instant};

use scope_file::capture::Note;

use crate::agent::port_lock::Watch;
use crate::agent::store;
use crate::remote::proto::{FileInfo, Finished, note_name};

/// How long the end of a capture waits for its recordings to be named or removed and for its note; what
/// is stuck longer on a stalled disk goes on in its own thread.
pub(super) const FILES_LIMIT: Duration = Duration::from_secs(2);

/// Runs `op` in its own thread and waits for its result `until` then: a write or unlink stuck on a
/// stalled disk does not hold the command loop. `None` when `op` did not end in time.
fn off_the_loop<T: Send + 'static>(
    op: impl FnOnce() -> T + Clone + Send + 'static,
    until: Instant,
) -> Option<T> {
    let own = op.clone();
    let (done, said) = mpsc::channel();
    let spawned = thread::Builder::new().spawn(move || {
        let _ = done.send(own());
    });
    if spawned.is_err() {
        return Some(op());
    }
    let left = until.saturating_duration_since(Instant::now());
    said.recv_timeout(left).ok()
}

/// The file of a recorder that is gone.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Recording {
    pub port: String,
    /// The bare name it was written under.
    pub hidden: String,
    /// The one it gets.
    pub to: String,
}

/// Names one file of a folder: [`store::give_name`], or a test's stand-in.
type NameOp = fn(&Path, &str, &str) -> io::Result<Option<u64>>;

/// Writes the note of a capture in a folder: [`store::write_note`], or a test's stand-in.
type NoteOp = fn(&Path, &str, &Note) -> io::Result<()>;

/// Gives each of `recordings` in `dir` its name with `op`, off the command loop, and waits for all of
/// them `until` then; `finished` gets the files, and why a port has none.
pub(super) fn settle(
    op: NameOp,
    dir: &Path,
    recordings: &[Recording],
    finished: &mut Finished,
    until: Instant,
) {
    let (done, named) = mpsc::channel();
    let work = move |dir: &Path, recordings: &[Recording], done: &Sender<_>| {
        for (i, r) in recordings.iter().enumerate() {
            let _ = done.send((i, op(dir, &r.hidden, &r.to)));
        }
    };
    let (own_dir, own, own_done) = (dir.to_owned(), recordings.to_vec(), done.clone());
    let spawned = thread::Builder::new().spawn(move || work(&own_dir, &own, &own_done));
    if spawned.is_err() {
        work(dir, recordings, &done);
    }
    drop(done);
    // by their place: one that comes late is never taken for the next one
    let mut results: Vec<_> = recordings.iter().map(|_| None).collect();
    while results.iter().any(Option::is_none) {
        let left = until.saturating_duration_since(Instant::now());
        let Ok((i, result)) = named.recv_timeout(left) else {
            break;
        };
        results[i] = Some(result);
    }
    for (Recording { port, hidden, to }, result) in recordings.iter().zip(results) {
        let why = match result {
            Some(Ok(Some(size))) => {
                let name = to.clone();
                finished.recordings.push(FileInfo { name, size });
                continue;
            }
            Some(Ok(None)) => "the recorder's file was empty and is removed".to_owned(),
            Some(Err(e)) if e.kind() == ErrorKind::AlreadyExists => {
                format!("{to} exists, so the recorder's file stays hidden as {hidden}")
            }
            Some(Err(e)) => format!("the recorder's file {hidden} cannot be named {to}: {e}"),
            // the rename goes on, so the file may have either name later
            None => format!(
                "the recorder's file {hidden} did not get its name {to} in time (a stalled disk?)"
            ),
        };
        elog!("agent: port {port}: {why}");
        finished.missing.insert(port.clone(), why);
    }
}

/// Removes `recordings` in `dir`, those of a capture that never started, off the command loop; a failure
/// is only logged.
pub(super) fn remove(dir: &Path, recordings: &[Recording]) {
    let names: Vec<String> = recordings.iter().map(|r| r.hidden.clone()).collect();
    let (shown, own) = (names.join(", "), dir.to_owned());
    let removed = off_the_loop(
        move || remove_files(&own, &names),
        Instant::now() + FILES_LIMIT,
    );
    if removed.is_none() {
        elog!(
            "agent: removing {shown} in {} did not end within {} s",
            dir.display(),
            FILES_LIMIT.as_secs()
        );
    }
}

/// Removes each file of `names` in `dir` that is there; logs a failure.
fn remove_files(dir: &Path, names: &[String]) {
    for name in names {
        let path = dir.join(name);
        match fs::remove_file(&path) {
            Err(e) if e.kind() != ErrorKind::NotFound => {
                elog!("agent: removing {}: {e}", path.display());
            }
            _ => {}
        }
    }
}

/// The agent's note of a capture that has ended, not written yet: its cards come first.
#[derive(Debug)]
pub(in crate::agent) struct Unwritten {
    pub(super) dir: PathBuf,
    /// The name of the capture.
    pub(super) capture: String,
    pub(super) note: Box<Note>,
    /// The time it may take: what the names of the capture's files have left of [`FILES_LIMIT`].
    pub(super) within: Duration,
}

impl Unwritten {
    /// Writes it, off the command loop, with the time `cards_back` at which every card was put back.
    ///
    /// # Errors
    /// Why it is not there, or not in time; the recordings are good without it.
    pub fn write(self, cards_back: Option<String>) -> Result<(), String> {
        self.write_with(store::write_note, cards_back)
    }

    /// [`Self::write`] with `op`.
    fn write_with(self, op: NoteOp, cards_back: Option<String>) -> Result<(), String> {
        let Self {
            dir,
            capture,
            mut note,
            within,
        } = self;
        note.cards_back = cards_back;
        let name = note_name(&capture);
        let write = move || op(&dir, &capture, &note);
        let why = match off_the_loop(write, Instant::now() + within) {
            Some(Ok(())) => return Ok(()),
            Some(Err(e)) => format!("the note {name} cannot be written: {e}"),
            None => format!("the note {name} was not written in time (a stalled disk?)"),
        };
        elog!("agent: {why}");
        Err(why)
    }
}

/// What is left to do for a capture whose recorders were ended: nothing of it is renamed or removed
/// before each of them is gone.
#[derive(Debug, Default)]
pub(in crate::agent) struct Left {
    /// The ports whose lock was held after that, and their locks.
    pub(super) held: Vec<(String, Arc<Watch>)>,
    /// The guards of all its ports, to be reaped.
    pub(super) guards: Vec<Child>,
    pub(super) dir: PathBuf,
    pub(super) recordings: Vec<Recording>,
    /// The note; `None` for a capture that never started, whose recordings are removed.
    pub(super) note: Option<Box<Note>>,
}

impl Left {
    /// The ports whose recorder may still run, for people.
    pub fn ports(&self) -> String {
        let held: Vec<&str> = self.held.iter().map(|(port, _)| port.as_str()).collect();
        held.join(", ")
    }

    /// Every recorder of the capture is gone.
    pub fn is_over(&self) -> bool {
        self.held.iter().all(|(_, lock)| lock.is_free())
    }

    /// Names the recordings of the capture `finished`, which gets them, or removes them when it never
    /// started; to be called once [`Left::is_over`]. It takes at most [`FILES_LIMIT`], together with the
    /// note it gives, which is to be written after the cards.
    pub fn settle(self, finished: &mut Finished) -> Option<Unwritten> {
        // one that a signal has just ended may still be on its way out
        thread::spawn(move || {
            for mut guard in self.guards {
                let _ = guard.wait();
            }
        });
        let Some(note) = self.note else {
            remove(&self.dir, &self.recordings);
            return None;
        };
        let until = Instant::now() + FILES_LIMIT;
        settle(
            store::give_name,
            &self.dir,
            &self.recordings,
            finished,
            until,
        );
        Some(Unwritten {
            dir: self.dir,
            capture: finished.capture.clone(),
            note,
            within: until.saturating_duration_since(Instant::now()),
        })
    }
}

#[cfg(test)]
mod tests;
