// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The files of a capture after their end: removed, set aside, or left for later while a recorder
//! may still run.

use std::fs::{self, File};
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};
use std::process::Child;
use std::sync::Arc;
use std::sync::mpsc::{self, Sender};
use std::thread;
use std::time::{Duration, Instant};

use crate::agent::port_lock::Watch;
use crate::agent::store;
use crate::remote::proto::{FAILED_SUFFIX, FileInfo, Recorded};

/// How long the end of a capture waits for its files to be set aside or removed; what is stuck
/// longer on a stalled disk goes on in its own thread, which keeps the files' locks until it is done.
pub(super) const ASIDE_LIMIT: Duration = Duration::from_secs(2);

/// Runs on files of a capture (their folder and their names) off the command loop
/// ([`off_the_loop`]); says what was done.
pub(super) type SetOp = fn(&Path, &[String]) -> String;

/// Runs `op` on the files `names` of `dir` in its own thread with descriptors that keep `locks`
/// until `op` is done, and waits for its result `until` then: a rename or unlink stuck on a stalled
/// disk does not hold the command loop. `None` when `op` did not end in time.
pub(super) fn off_the_loop<T: Send + 'static>(
    op: fn(&Path, &[String]) -> T,
    dir: &Path,
    names: &[String],
    locks: &[File],
    until: Instant,
) -> Option<T> {
    let locks = locks.iter().map(File::try_clone);
    let Ok(locks) = locks.collect::<std::io::Result<Vec<File>>>() else {
        // No descriptors to keep the locks (out of descriptors): `op` here, the caller holds them.
        return Some(op(dir, names));
    };
    let (own_dir, own_names) = (dir.to_owned(), names.to_vec());
    let (done, said) = mpsc::channel();
    let spawned = thread::Builder::new().spawn(move || {
        let _ = done.send(op(&own_dir, &own_names));
        drop(locks);
    });
    match spawned {
        Ok(_) => {
            let left = until.saturating_duration_since(Instant::now());
            said.recv_timeout(left).ok()
        }
        Err(_) => Some(op(dir, names)),
    }
}

/// The file of a recorder that is gone.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Recording {
    pub port: String,
    /// The bare name it was written under.
    pub hidden: String,
    /// The one it gets.
    pub to: String,
    /// It gets that name, else it is removed.
    pub keep: bool,
}

/// Names one file of a folder: [`store::give_name`], or a test's stand-in.
type NameOp = fn(&Path, &str, &str) -> io::Result<Option<u64>>;

/// What became of the file of a recorder.
enum Became {
    /// It has its name and this size.
    Named(u64),
    /// It was empty, and is removed.
    Empty,
    /// It could not get its name.
    NotNamed(io::Error),
    /// It was not to be kept, and is removed (a failure is only logged).
    Removed,
}

/// Gives each of `recordings` in `dir` that is kept its name with `op`, then removes the others, off
/// the command loop, and waits for all of them `until` then; `recorded` gets the files, and why a port
/// has none.
pub(super) fn settle(
    op: NameOp,
    dir: &Path,
    recordings: &[Recording],
    recorded: &mut Recorded,
    until: Instant,
) {
    let (done, named) = mpsc::channel();
    let work = move |dir: &Path, recordings: &[Recording], done: &Sender<_>| {
        for (i, r) in recordings.iter().enumerate().filter(|(_, r)| r.keep) {
            let became = match op(dir, &r.hidden, &r.to) {
                Ok(Some(size)) => Became::Named(size),
                Ok(None) => Became::Empty,
                Err(e) => Became::NotNamed(e),
            };
            let _ = done.send((i, became));
        }
        for (i, r) in recordings.iter().enumerate().filter(|(_, r)| !r.keep) {
            remove_files(dir, std::slice::from_ref(&r.hidden));
            let _ = done.send((i, Became::Removed));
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
    for (recording, result) in recordings.iter().zip(results) {
        let Recording {
            port,
            hidden,
            to,
            keep,
        } = recording;
        let why = match result {
            Some(Became::Removed) => continue,
            Some(Became::Named(size)) => {
                let name = to.clone();
                recorded.recording.push(FileInfo { name, size });
                continue;
            }
            Some(Became::Empty) => "the recorder's file was empty and is removed".to_owned(),
            Some(Became::NotNamed(e)) if e.kind() == ErrorKind::AlreadyExists => {
                format!("{to} exists, so the recorder's file stays hidden as {hidden}")
            }
            Some(Became::NotNamed(e)) => {
                format!("the recorder's file {hidden} cannot be named {to}: {e}")
            }
            // the rename goes on, so the file may have either name later
            None if *keep => format!(
                "the recorder's file {hidden} did not get its name {to} in time (a stalled disk?)"
            ),
            None => {
                format!("the recorder's file {hidden} was not removed in time (a stalled disk?)")
            }
        };
        elog!("agent: port {port}: {why}");
        if *keep {
            recorded.recording_missing.insert(port.clone(), why);
        }
    }
}

/// Says for people where the recorders' files of `recorded` are, and why a port has none.
pub(super) fn whereabouts(recorded: &Recorded) -> String {
    let files = recorded.recording.iter();
    let files: Vec<String> = files.map(|f| format!("captures/{}", f.name)).collect();
    let mut said = match &files[..] {
        [] => Vec::new(),
        [one] => vec![format!("the recorder's own file is kept as {one}")],
        all => vec![format!(
            "the recorders' own files are kept as {}",
            all.join(" and ")
        )],
    };
    let missing = recorded.recording_missing.iter();
    said.extend(missing.map(|(port, why)| format!("port {port}: {why}")));
    said.join("; ")
}

/// Removes the files `names` in `dir`, off the command loop; a failure is only logged.
pub(super) fn remove(dir: &Path, names: &[String], locks: &[File]) {
    let until = Instant::now() + ASIDE_LIMIT;
    if off_the_loop(remove_files, dir, names, locks, until).is_none() {
        elog!(
            "agent: removing {} in {} did not end within {} s",
            names.join(", "),
            dir.display(),
            ASIDE_LIMIT.as_secs()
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

/// Renames each file of `set` in `dir` (a capture file and its pcaps) to `<name>.failed` (removes
/// it when that fails), so none is fetched as a good capture; says what was done.
pub(super) fn move_aside(dir: &Path, set: &[String]) -> String {
    let mut kept = Vec::new();
    let mut other = Vec::new();
    for name in set {
        let path = dir.join(name);
        let mut failed = path.as_os_str().to_owned();
        failed.push(FAILED_SUFFIX);
        match fs::rename(&path, &failed) {
            Ok(()) => kept.push(format!("captures/{name}{FAILED_SUFFIX}")),
            Err(e) => {
                elog!("agent: renaming {}: {e}", path.display());
                other.push(match fs::remove_file(&path) {
                    Ok(()) => format!("{name} is removed"),
                    Err(e) => format!("cannot set {name} aside: {e}"),
                });
            }
        }
    }
    if !kept.is_empty() {
        other.insert(0, format!("kept on the host as {}", kept.join(" and ")));
    }
    other.join("; ")
}

/// What is left to do for a capture that has ended while a recorder of it may still run: nothing of
/// it is renamed or removed before that recorder is gone.
#[derive(Debug)]
pub(in crate::agent) struct Left {
    /// The ports whose lock was held, and their locks.
    pub(super) held: Vec<(String, Arc<Watch>)>,
    /// The guards of all its ports, to be reaped.
    pub(super) guards: Vec<Child>,
    pub(super) dir: PathBuf,
    /// The capture file and its pcaps.
    pub(super) set: Vec<String>,
    /// The capture never started: all its files go. Else they are set aside, and those of the
    /// recorders, which hold frames that no other file may have, get their names.
    pub(super) remove: bool,
    /// The recorders' files.
    pub(super) recordings: Vec<Recording>,
    /// The locks of `set`, which keep every client from it.
    pub(super) locks: Vec<File>,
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

    /// The names that its files get, for people; `None` when they go.
    pub fn names(&self) -> Option<String> {
        let aside = self
            .set
            .iter()
            .map(|f| format!("captures/{f}{FAILED_SUFFIX}"));
        let recordings = self.recordings.iter().map(|r| format!("captures/{}", r.to));
        let names: Vec<String> = aside.chain(recordings).collect();
        (!self.remove).then(|| names.join(", "))
    }

    /// Sets the files aside and names those of the recorders, or removes all of them; to be called once
    /// [`Left::is_over`]. It takes at most [`ASIDE_LIMIT`]. Says what was done, for people and by file.
    pub fn settle(self) -> (String, Recorded) {
        // one that a signal has just ended may still be on its way out
        thread::spawn(move || {
            for mut guard in self.guards {
                let _ = guard.wait();
            }
        });
        let mut recorded = Recorded::default();
        if self.remove {
            let mut names = self.set;
            names.extend(self.recordings.into_iter().map(|r| r.hidden));
            remove(&self.dir, &names, &self.locks);
            return ("its files are removed".into(), recorded);
        }
        let until = Instant::now() + ASIDE_LIMIT;
        let aside = off_the_loop(move_aside, &self.dir, &self.set, &self.locks, until);
        let aside = aside.unwrap_or_else(|| "setting it aside goes on (a stalled disk?)".into());
        settle(
            store::give_name,
            &self.dir,
            &self.recordings,
            &mut recorded,
            until,
        );
        (format!("{aside}; {}", whereabouts(&recorded)), recorded)
    }
}

#[cfg(test)]
mod tests;
