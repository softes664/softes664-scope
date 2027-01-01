// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The way home of a capture: the [`Place`] of its files here, the copies of the agent's note and of the
//! recordings, verified before the agent's are deleted, and a pcap made from a recording. No file that
//! was there before is removed or replaced.

use std::ffi::OsString;
use std::fs::{self, File};
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use scope_file::capture::{
    NOTE_SUFFIX, Note, TABLE_SUFFIX, ToPcapError, USER_SUFFIX, User, to_pcap,
};
use sha2::{Digest, Sha256};

use super::io::{exists, failed, make_folder, write_new};
use super::session::{Error, Fetched, Session};
use super::{STATUS_EVERY, part_path};
use crate::remote::proto::{self, FileInfo, Finished, HashingWriter, Network, recording_suffixes};

/// What the name of a file of the viewer ends in; a user may name a capture by one.
const CAPTURE_SUFFIX: &str = ".scope.pcapng";

/// The name of the log of the user's own commands, behind that of the capture once it has one.
#[cfg(feature = "gui")]
const COMMANDS_LOG: &str = "commands.log";

/// How long a client waits for a recorder that outlived the stop.
const SETTLE: Duration = Duration::from_secs(10);

/// The end of the name of the pcap that is made from the recording of `net`.
fn pcap_suffix(net: Network) -> String {
    format!("-{net}.pcap")
}

/// Where the files of a capture go here, and which of them do not come from the agent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Place {
    /// The folder in which the capture gets one of its own; `None` where the user chose the place.
    captures: Option<PathBuf>,
    /// The folder of the files; empty until one of its own is made, and for the working folder.
    dir: PathBuf,
    /// The name of the capture, with which every file begins; empty until its own folder is made.
    name: OsString,
    /// Table and user's file, as the ends of their names, as long as they are not written.
    to_write: Vec<(&'static str, Vec<u8>)>,
    /// Those that were written.
    written: Vec<Fetched>,
}

impl Place {
    /// The place that the user named `out`: its folder, and as the name of the capture its name without
    /// `.scope.pcapng`; one that ends otherwise counts whole.
    #[must_use]
    pub fn at(out: &Path) -> Self {
        let name = out.file_name().unwrap_or_default();
        let stem = name
            .to_str()
            .and_then(|n| n.strip_suffix(CAPTURE_SUFFIX))
            .filter(|stem| !stem.is_empty());
        Self {
            captures: None,
            dir: out.parent().unwrap_or(Path::new("")).to_owned(),
            name: stem.map_or_else(|| name.to_owned(), OsString::from),
            to_write: Vec::new(),
            written: Vec::new(),
        }
    }

    /// A new folder in `captures`, with the name that the agent gives the capture: it is made when the
    /// capture has started.
    #[must_use]
    pub fn under(captures: PathBuf) -> Self {
        Self {
            captures: Some(captures),
            ..Self::at(Path::new(""))
        }
    }

    /// The folder `stem` in `captures` that a former run of the viewer has made for this capture, with the
    /// table it left there, when nothing was copied into it yet; else a new folder, as [`Place::under`].
    #[cfg(any(feature = "gui", test))]
    #[must_use]
    pub fn again(captures: &Path, stem: &str) -> Self {
        let new = Self::under(captures.into());
        let there = Self {
            dir: captures.join(stem),
            name: stem.into(),
            ..new.clone()
        };
        let is_free = |end: String| there.with_part(&end).iter().all(|path| !exists(path));
        if there.dir.is_dir() && from_the_agent().all(is_free) {
            there
        } else {
            new
        }
    }

    /// The file whose name ends in `suffix`.
    fn path(&self, suffix: &str) -> PathBuf {
        let mut name = self.name.clone();
        name.push(suffix);
        self.dir.join(name)
    }

    /// [`Place::path`] and the file that becomes it.
    fn with_part(&self, suffix: &str) -> [PathBuf; 2] {
        let path = self.path(suffix);
        [part_path(&path), path]
    }

    /// The pcap of the network `net`.
    #[must_use]
    pub fn pcap(&self, net: Network) -> PathBuf {
        self.path(&pcap_suffix(net))
    }

    /// What the user's own commands of this capture write goes there: beside its recordings, or into the folder
    /// of all captures as long as it has none of its own.
    #[cfg(feature = "gui")]
    #[must_use]
    pub fn commands_log(&self) -> PathBuf {
        match &self.captures {
            Some(captures) if self.name.is_empty() => captures.join(COMMANDS_LOG),
            _ => self.path(&format!(".{COMMANDS_LOG}")),
        }
    }

    /// The first file that is in the way in a place the user chose: every name that a reader takes for a
    /// file of this capture has to be free, whatever is captured, and the pcaps of `pcaps`; each also
    /// with `.part`. The table may be there when it has the very bytes of `table`.
    #[must_use]
    pub fn taken(&self, pcaps: &[Network], table: Option<&[u8]>) -> Option<PathBuf> {
        let others = [USER_SUFFIX, TABLE_SUFFIX].map(str::to_owned);
        let pcaps = pcaps.iter().map(|&net| pcap_suffix(net));
        let suffixes = from_the_agent().chain(others).chain(pcaps);
        let own = table.map(|table| (self.path(TABLE_SUFFIX), table));
        let is_own = |path: &PathBuf| own.as_ref().is_some_and(|(p, t)| p == path && holds(p, t));
        suffixes
            .flat_map(|suffix| self.with_part(&suffix))
            .find(|path| exists(path) && !is_own(path))
    }

    /// Takes the `table` and what the `user` typed, if anything, in memory: the next [`Place::ready`] writes
    /// them, however late the name of the capture is known.
    pub fn hold(&mut self, table: Option<&[u8]>, user: &User) {
        if *user != User::default() {
            let json = serde_json::to_vec_pretty(user).expect("the user's file serializes");
            self.to_write.push((USER_SUFFIX, json));
        }
        let table = table.map(|table| (TABLE_SUFFIX, table.to_vec()));
        self.to_write.extend(table);
    }

    /// Makes the folder of its own for the capture that the agent calls `stem`, and writes the files that are
    /// still to be written; what is done already stays as it is. Called as soon as the capture has started,
    /// so that they are here whatever happens to the connection.
    ///
    /// # Errors
    /// A file or the folder cannot be made; [`Session::bring`] tries again.
    pub fn ready(&mut self, stem: &str) -> Result<(), Error> {
        if let Some(captures) = self.captures.as_ref().filter(|_| self.name.is_empty()) {
            self.dir = new_folder(captures, stem)?;
            self.name = stem.into();
        }
        while let Some((suffix, bytes)) = self.to_write.last() {
            let path = self.path(suffix);
            // the user's own table may lie there
            if !holds(&path, bytes) {
                write_new(&path, |f, _| {
                    f.write_all(bytes).map_err(|e| failed(&path, &e))
                })?;
                self.written.push(Fetched {
                    size: bytes.len() as u64,
                    sha256: proto::hex(&Sha256::digest(bytes)),
                    path,
                });
            }
            self.to_write.pop();
        }
        Ok(())
    }

    /// The table and the user's file, those of them that were written.
    #[must_use]
    pub fn written(&self) -> &[Fetched] {
        &self.written
    }

    /// Syncs the folder, so that the names in it last, and the one above it. That one must do so only when
    /// the folder was made for this capture: the user's may lie in one that nobody may read.
    fn sync(&self) -> Result<(), Error> {
        let sync = |dir: &Path| {
            let synced = File::open(dir).and_then(|d| d.sync_all());
            synced.map_err(|e| failed(dir, &e))
        };
        let dir = Path::new(".").join(&self.dir);
        sync(&dir)?;
        let above = sync(&dir.join(".."));
        if self.captures.is_some() {
            above
        } else {
            Ok(())
        }
    }
}

/// `path` is a file with exactly these `bytes`.
fn holds(path: &Path, bytes: &[u8]) -> bool {
    fs::read(path).is_ok_and(|there| there == bytes)
}

/// The ends of the names of the files that come from the agent.
fn from_the_agent() -> impl Iterator<Item = String> {
    let recordings = Network::ALL.map(recording_suffixes);
    let note = [NOTE_SUFFIX.to_owned()];
    recordings.into_iter().flatten().chain(note)
}

/// Makes the first of the folders `stem`, `stem-2`, `stem-3`, ... in `captures` that does not exist.
fn new_folder(captures: &Path, stem: &str) -> Result<PathBuf, Error> {
    make_folder(captures)?;
    let mut dir = captures.join(stem);
    let mut n = 1;
    loop {
        match fs::create_dir(&dir) {
            Ok(()) => return Ok(dir),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => n += 1,
            Err(e) => return Err(failed(&dir, &e)),
        }
        dir = captures.join(format!("{stem}-{n}"));
    }
}

/// Removes `files`, which this run has made.
fn remove<'a>(files: impl IntoIterator<Item = &'a Fetched>) {
    for f in files {
        let _ = fs::remove_file(&f.path);
    }
}

/// What [`Session::bring`] has brought.
#[derive(Debug, Default)]
pub struct Brought {
    /// The agent's note; `None` when the agent has none.
    pub note: Option<Fetched>,
    /// The recordings, in the order of the ports.
    pub recordings: Vec<(Network, Fetched)>,
    /// The networks whose recording the agent does not have, although the result of the capture does not say
    /// so: somebody else took it, or nobody knows the result.
    pub missing: Vec<Network>,
    /// The agent's copies that were not deleted, and why.
    pub left: Vec<(String, Error)>,
}

impl Brought {
    /// What the note says; `None` without one that can be read.
    #[must_use]
    pub fn read_note(&self) -> Option<Note> {
        let json = fs::read(&self.note.as_ref()?.path).ok()?;
        Note::from_json(&json).ok()
    }

    /// The networks of `note` without a recording here.
    #[must_use]
    pub fn lacks(&self, note: &Note) -> Vec<Network> {
        let captured = |net: &Network| note.ports.iter().any(|p| p.network == (*net).into());
        let is_here = |net: &Network| self.recordings.iter().any(|(here, _)| here == net);
        let captured = Network::ALL.into_iter().filter(captured);
        captured.filter(|net| !is_here(net)).collect()
    }
}

/// A recording on the agent.
struct Recording {
    net: Network,
    /// The end of its name, after that of the capture.
    suffix: String,
    size: u64,
}

impl Session {
    /// Waits for the recordings of a capture that has ended as `finished` says, when a recorder outlived
    /// the stop: asks once a second, for 10 s at most. Gives how the capture ended by then, as
    /// [`Followed::Ended`](super::Followed::Ended) does.
    ///
    /// # Errors
    /// [`Error::StillRuns`] when the recorder goes on after the 10 s. As [`Session::status`];
    /// [`Error::Aborted`] once `abort` is set.
    pub fn settled(
        &mut self,
        mut finished: Option<Finished>,
        abort: &AtomicBool,
    ) -> Result<Option<Finished>, Error> {
        let until = Instant::now() + SETTLE;
        while let Some(waiting) = finished.take_if(|f| f.waits.is_some()) {
            if Instant::now() >= until {
                return Err(Error::StillRuns);
            }
            self.idle(Instant::now() + STATUS_EVERY, abort)?;
            let last = self.status(Some(abort))?.last;
            finished = last.into_iter().find(|l| l.capture == waiting.capture);
        }
        Ok(finished)
    }

    /// Brings the ended capture `stem` to `place`: the agent's note, then the recordings. They are those
    /// that its result `finished` names or, without one, those that the agent has; `copying` gets where they
    /// go, and the size of all, before the first copy. Nothing is brought when there are none. Once every copy is
    /// verified and synced the agent's are deleted; with a recording [`missing`](Brought::missing) nothing is
    /// deleted there.
    ///
    /// # Errors
    /// A copy failed: what this call copied is removed again, and the agent keeps everything.
    /// [`Error::Gone`]: somebody else took every recording. [`Error::Aborted`]: `abort` was set before
    /// the last copy was there; one set later only ends the deleting.
    pub fn bring(
        &mut self,
        stem: &str,
        finished: Option<&Finished>,
        place: &mut Place,
        copying: &mut dyn FnMut(Vec<PathBuf>, u64),
        abort: &AtomicBool,
    ) -> Result<Brought, Error> {
        let mut brought = Brought::default();
        let recordings = self.recordings(stem, finished, abort)?;
        if recordings.is_empty() {
            return Ok(brought);
        }
        place.ready(stem)?;
        let files = recordings.iter().map(|r| place.path(&r.suffix)).collect();
        copying(files, recordings.iter().map(|r| r.size).sum());
        let copied = self.copy(stem, &recordings, place, abort, &mut brought);
        if let Err(e) = copied.and_then(|()| place.sync()) {
            // so that the next try starts clean
            remove(&brought.note);
            remove(brought.recordings.iter().map(|(_, f)| f));
            return Err(e);
        }
        if finished.is_none()
            && let Some(note) = brought.read_note()
        {
            // the agent leaves out of its list what it cannot open now
            let mut unlisted = brought.lacks(&note);
            unlisted.retain(|net| !brought.missing.contains(net));
            brought.missing.extend(unlisted);
        }
        if brought.missing.is_empty() {
            let mut names: Vec<String> = recordings
                .iter()
                .map(|r| stem.to_owned() + &r.suffix)
                .collect();
            names.extend(brought.note.as_ref().map(|_| stem.to_owned() + NOTE_SUFFIX));
            for name in names {
                let deleted = if abort.load(Ordering::SeqCst) {
                    Err(Error::Aborted)
                } else {
                    self.discard(&name, Some(abort))
                };
                brought.left.extend(deleted.err().map(|e| (name, e)));
            }
        }
        Ok(brought)
    }

    /// The recordings of the capture `stem`, those of its result `finished` or those on the agent.
    fn recordings(
        &mut self,
        stem: &str,
        finished: Option<&Finished>,
        abort: &AtomicBool,
    ) -> Result<Vec<Recording>, Error> {
        let find = |f: &FileInfo| {
            let end = f.name.strip_prefix(stem)?;
            let is_of = |net: &Network| recording_suffixes(*net).iter().any(|s| s == end);
            Some(Recording {
                net: Network::ALL.into_iter().find(is_of)?,
                suffix: end.to_owned(),
                size: f.size,
            })
        };
        let Some(finished) = finished else {
            let files = self.files(Some(abort))?;
            let mut found: Vec<Recording> = files.iter().filter_map(find).collect();
            found.sort_by_key(|r| Network::ALL.iter().position(|net| *net == r.net));
            return Ok(found);
        };
        let known = |f: &FileInfo| {
            let named = &f.name;
            find(f).ok_or_else(|| {
                Error::Protocol(format!("the recording {named:?} is not one of {stem}"))
            })
        };
        finished.recordings.iter().map(known).collect()
    }

    /// Copies the note and the `recordings` of the capture `stem` to `place`; `brought` gets each as soon
    /// as it is here.
    fn copy(
        &mut self,
        stem: &str,
        recordings: &[Recording],
        place: &Place,
        abort: &AtomicBool,
        brought: &mut Brought,
    ) -> Result<(), Error> {
        let name = format!("{stem}{NOTE_SUFFIX}");
        match self.fetch(&name, &place.path(NOTE_SUFFIX), abort) {
            Ok(note) => brought.note = Some(note),
            // the agent could not write one
            Err(Error::Gone(_)) => {}
            Err(e) => return Err(e),
        }
        let mut gone = Vec::new();
        for Recording { net, suffix, .. } in recordings {
            match self.fetch(&format!("{stem}{suffix}"), &place.path(suffix), abort) {
                Ok(recording) => brought.recordings.push((*net, recording)),
                Err(Error::Gone(name)) => {
                    brought.missing.push(*net);
                    gone.push(name);
                }
                Err(e) => return Err(e),
            }
        }
        if brought.recordings.is_empty() {
            return Err(Error::Gone(gone.join(", ")));
        }
        Ok(())
    }
}

/// Makes the pcap `dest`, which must not exist, from the recording `recording`; gives it, the number of
/// its frames and, when the recording is cut or damaged, why it ends early.
///
/// # Errors
/// The pcap cannot be made, or `abort` was set: nothing of it is left.
pub fn make_pcap(
    recording: &Path,
    dest: &Path,
    abort: &AtomicBool,
) -> Result<(Fetched, u64, Option<String>), Error> {
    let (sha256, frames, cut) = write_new(dest, |inner, shown| {
        let hasher = Sha256::new();
        let mut out = HashingWriter { inner, hasher };
        let made = to_pcap(recording, &mut out, abort);
        let (frames, cut) = made.map_err(|e| match e {
            ToPcapError::Cancelled => Error::Aborted,
            ToPcapError::Write(e) => Error::Io(format!("{shown}: {e}")),
            e => Error::Io(format!("{}: {e}", recording.display())),
        })?;
        Ok((proto::hex(&out.hasher.finalize()), frames, cut))
    })?;
    let size = fs::metadata(dest).map_err(|e| failed(dest, &e))?.len();
    let path = dest.to_path_buf();
    Ok((Fetched { path, size, sha256 }, frames, cut))
}

/// The frames of the recording `recording`, up to where it is cut or damaged; `None` when it cannot be
/// read, or `abort` was set.
#[must_use]
pub fn count_frames(recording: &Path, abort: &AtomicBool) -> Option<u64> {
    let (frames, _) = to_pcap(recording, io::sink(), abort).ok()?;
    Some(frames)
}
