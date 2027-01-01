// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! [`Job`]: the runs of the analyzer on an open capture, one after the other on a thread, and their
//! results, stored beside it together when all runs are over.
//!
//! A job can be cancelled until then, and leaves nothing. Its thread gives the results their names while it
//! holds [`State`] and has seen there that the job goes on.

use std::borrow::Cow;
use std::fs::{self, File};
use std::io::{self, Write as _};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::Duration;

use scope_file::results::{Bound, Inputs, Outcome, Slot, read_regular};

use super::Run;
use crate::remote::client::rename_new;

/// Pause between two looks at a run.
const POLL: Duration = Duration::from_millis(20);

/// What a job does.
pub struct Setup {
    /// The analyzer, by its whole path.
    pub program: PathBuf,
    pub inputs: Inputs,
    /// The runs, in their order.
    pub slots: Vec<Slot>,
    /// The folder that gets the private folders of the runs.
    pub temp: PathBuf,
    /// Called after every report.
    pub wake: Box<dyn Fn() + Send>,
    /// Called right before the results get their names.
    #[cfg(test)]
    pub before_rename: Box<dyn Fn() + Send>,
}

/// What a job tells.
#[derive(Debug, Clone, PartialEq)]
pub enum Report {
    /// The run of this slot goes on.
    Started(Slot),
    /// Its result, of the open files.
    Done(Slot, Box<Bound>),
    /// The run gave no result, for this reason.
    NoResult(Slot, String),
    /// All runs are over and their results lie beside the capture, but for these, each with the reason.
    End(Vec<(Slot, String)>),
}

/// The runs that go on. Dropped, it ends at once as with [`Job::cancel`].
pub struct Job {
    reports: Receiver<Report>,
    state: Arc<Mutex<State>>,
}

/// How far a job is, and what must go away when it is cancelled.
#[derive(Default)]
struct State {
    /// Its thread touches nothing any more.
    cancelled: bool,
    /// The results have their names: it can no longer be cancelled.
    stored: bool,
    /// The run that goes on, or whose result is being read.
    run: Option<Run>,
    /// The files beside the capture that have not got their names yet.
    hidden: Vec<PathBuf>,
}

impl State {
    fn remove_hidden(&mut self) {
        for hidden in self.hidden.drain(..) {
            let _ = fs::remove_file(hidden);
        }
    }
}

impl Job {
    /// Starts the runs of `setup`.
    #[must_use]
    pub fn start(setup: Setup) -> Self {
        let (tx, reports) = mpsc::channel();
        let state = Arc::new(Mutex::new(State::default()));
        let shared = Arc::clone(&state);
        thread::spawn(move || {
            let worker = Worker { setup, tx, shared };
            // `None`: the job was cancelled
            let _ = worker.work();
        });
        Self { reports, state }
    }

    /// The next report, if there is one.
    pub fn report(&self) -> Option<Report> {
        self.reports.try_recv().ok()
    }

    /// Kills the program and removes what the job has made; no report comes after this. `false` when its
    /// results have their names by now: they stay, and the last reports come.
    pub fn cancel(&self) -> bool {
        let mut state = lock(&self.state);
        if state.stored {
            return false;
        }
        state.cancelled = true;
        state.run = None;
        state.remove_hidden();
        while self.reports.try_recv().is_ok() {}
        true
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        self.cancel();
    }
}

fn lock(state: &Mutex<State>) -> MutexGuard<'_, State> {
    state.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What lay under the name of a result when the job began.
enum Before {
    /// Nothing.
    Free,
    /// This result file, which a new one replaces.
    Stale(FileMark),
    /// The file of somebody else, or one that this viewer cannot judge.
    Kept,
}

/// Which file it is and since when it has its bytes, to know it again without reading it.
#[derive(PartialEq, Eq)]
struct FileMark {
    device: u64,
    inode: u64,
    size: u64,
    modified: (i64, i64),
}

impl FileMark {
    /// That of the regular file `path`; a link is none.
    fn of(path: &Path) -> Option<Self> {
        let m = fs::symlink_metadata(path)
            .ok()
            .filter(fs::Metadata::is_file)?;
        Some(Self {
            device: m.dev(),
            inode: m.ino(),
            size: m.size(),
            modified: (m.mtime(), m.mtime_nsec()),
        })
    }
}

/// A result that is to be stored.
struct Made {
    slot: Slot,
    before: Before,
    text: Vec<u8>,
}

/// The thread of a job.
struct Worker {
    setup: Setup,
    tx: Sender<Report>,
    shared: Arc<Mutex<State>>,
}

impl Worker {
    /// Makes the runs and stores their results; `None` when the job was cancelled.
    fn work(&self) -> Option<()> {
        let mut runs = Vec::new();
        for &slot in &self.setup.slots {
            match self.look(slot) {
                // it came since the capture was opened
                Ok(bound) => self.report(Report::Done(slot, Box::new(bound)))?,
                Err(before) => runs.push((slot, before)),
            }
        }
        let mut made = Vec::new();
        for (slot, before) in runs {
            self.report(Report::Started(slot))?;
            match self.run(slot)? {
                Ok((bound, text)) => {
                    made.push(Made { slot, before, text });
                    self.report(Report::Done(slot, Box::new(bound)))?;
                }
                Err(why) => self.report(Report::NoResult(slot, why))?,
            }
        }
        let unsaved = self.store(&made)?;
        self.report(Report::End(unsaved))
    }

    /// Sends `report`, unless the job was cancelled.
    fn report(&self, report: Report) -> Option<()> {
        let state = self.go_on()?;
        self.tx.send(report).ok()?;
        drop(state);
        (self.setup.wake)();
        Some(())
    }

    /// The state, as long as the job goes on; it cannot be cancelled while this is held.
    fn go_on(&self) -> Option<MutexGuard<'_, State>> {
        let state = lock(&self.shared);
        (!state.cancelled).then_some(state)
    }

    /// The result `slot` when one of the open files lies under its name, or else what does.
    fn look(&self, slot: Slot) -> Result<Bound, Before> {
        let inputs = &self.setup.inputs;
        let path = inputs.result_path(slot);
        // before it is read: a change since then is noticed
        let stale = FileMark::of(&path).map_or(Before::Kept, Before::Stale);
        let text = match read_regular(&path) {
            Ok(text) => text,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Err(Before::Free),
            Err(_) => return Err(Before::Kept),
        };
        match inputs.bind(slot, &text) {
            Outcome::Shown(bound) => Ok(bound),
            Outcome::Cut
            | Outcome::Damaged(_)
            | Outcome::OtherFiles { .. }
            | Outcome::AnotherRun(_) => Err(stale),
            Outcome::NotAResult | Outcome::Unreadable(_) | Outcome::Newer(_) => Err(Before::Kept),
        }
    }

    /// Runs the analyzer for `slot`; its result and the bytes of that, or why there is none.
    fn run(&self, slot: Slot) -> Option<Result<(Bound, Vec<u8>), String>> {
        let Some(options) = self.setup.inputs.options(slot) else {
            return Some(Err("a file has no path".to_owned()));
        };
        let result = {
            let mut state = self.go_on()?;
            match Run::start(&self.setup.program, &options, &self.setup.temp) {
                Ok(run) => state.run.insert(run).result(),
                Err(why) => return Some(Err(why)),
            }
        };
        let last_words = loop {
            thread::sleep(POLL);
            let mut state = self.go_on()?;
            let run = state.run.as_mut()?;
            if run.is_over() {
                break run.last_words();
            }
        };
        // long for a long result, so without the state; its folder stays until then
        let text = read_regular(&result);
        self.go_on()?.run = None;
        let Ok(text) = text else {
            return Some(Err(last_words));
        };
        Some(match self.setup.inputs.bind(slot, &text) {
            Outcome::Shown(bound) => Ok((bound, text)),
            Outcome::OtherFiles { differ, .. } if !differ.is_empty() => {
                Err("the files changed since they were opened".to_owned())
            }
            Outcome::Newer(form) => Err(format!(
                "form {form} of the result does not tell this viewer which network was judged"
            )),
            _ => Err(last_words),
        })
    }

    /// Stores the results `made`, all in one step that a cancel comes before or after; gives those that do
    /// not lie beside the capture, each with the reason.
    fn store(&self, made: &[Made]) -> Option<Vec<(Slot, String)>> {
        let mut written = Vec::new();
        for result in made {
            written.push(match result.before {
                Before::Kept => Err(io::ErrorKind::AlreadyExists.into()),
                _ => self.write_hidden(result)?,
            });
        }
        #[cfg(test)]
        (self.setup.before_rename)();
        let mut state = self.go_on()?;
        state.stored = true;
        let path = |result: &Made| self.setup.inputs.result_path(result.slot);
        let named = made.iter().zip(written).map(|(result, hidden)| {
            hidden.and_then(|hidden| give_name(&hidden, &path(result), &result.before))
        });
        let named: Vec<_> = named.collect();
        // those that have got no name
        state.remove_hidden();
        drop(state);
        let mut unsaved = Vec::new();
        for (result, named) in made.iter().zip(named) {
            let path = path(result);
            // another viewer may have made the same result
            if let Err(e) = named
                && read_regular(&path).ok().as_ref() != Some(&result.text)
            {
                unsaved.push((result.slot, not_saved(&e, &path)));
            }
        }
        Some(unsaved)
    }

    /// Writes `result` to a new hidden file beside the capture.
    fn write_hidden(&self, result: &Made) -> Option<io::Result<PathBuf>> {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let path = self.setup.inputs.result_path(result.slot);
        let hidden = format!(".{}.{}-{n}", name_of(&path), std::process::id());
        let hidden = path.with_file_name(hidden);
        let file = {
            let mut state = self.go_on()?;
            let file = File::create_new(&hidden);
            if file.is_ok() {
                state.hidden.push(hidden.clone());
            }
            file
        };
        let mut file = match file {
            Ok(file) => file,
            Err(e) => return Some(Err(e)),
        };
        let written = file.write_all(&result.text).and_then(|()| file.sync_all());
        Some(match written {
            Ok(()) => Ok(hidden),
            Err(e) => {
                // now, for the room that the next one needs
                let _ = fs::remove_file(&hidden);
                Err(e)
            }
        })
    }
}

/// Gives the file `hidden` the name `path`: a name that is free, or that of the file that was there `before`.
/// A file that came since stays. Reads nothing: the window may wait for it.
fn give_name(hidden: &Path, path: &Path, before: &Before) -> io::Result<()> {
    match before {
        Before::Stale(stale) if FileMark::of(path).as_ref() == Some(stale) => {
            fs::rename(hidden, path)
        }
        _ => rename_new(hidden, path),
    }
}

/// Why the result `path` was not saved, from the error `e`.
fn not_saved(e: &io::Error, path: &Path) -> String {
    if e.kind() == io::ErrorKind::AlreadyExists {
        format!("not saved: another file has the name {}", name_of(path))
    } else {
        format!("not saved: {e}")
    }
}

fn name_of(path: &Path) -> Cow<'_, str> {
    path.file_name().unwrap_or_default().to_string_lossy()
}

#[cfg(test)]
mod tests;
