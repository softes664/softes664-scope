// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The recorders' own files in `captures/`: hidden as long as a recorder writes, since nobody may touch
//! the name before it has ended, then under a name that `files` takes. And the agent's note beside them.
//! What a former agent that was killed left of both: [`take_over`].

use std::fs::{self, File};
use std::io::{self, Write as _};
use std::path::Path;

use scope_file::capture::{NOTE_SUFFIX, Note};

use crate::remote::client::rename_new;
use crate::remote::proto::{
    Network, note_name, recording_name, recording_suffixes, valid_stored_name,
};

/// What the hidden name ends in.
const HIDDEN_SUFFIX: &str = ".rec";

/// What the name of a note ends in as long as it is written.
const UNFINISHED_SUFFIX: &str = ".new";

/// The name of the recorder's file of the port on `network` of the capture `capture` as long as it is
/// written: `.STAMP-ES-A.rec`.
pub fn hidden_name(capture: &str, network: Network) -> String {
    format!(".{capture}-{network}{HIDDEN_SUFFIX}")
}

/// A recorder's file of the capture `capture` is in `dir`, of either network, under any name, or its note.
pub(super) fn taken(dir: &Path, capture: &str) -> bool {
    let exists = |name: String| dir.join(name).symlink_metadata().is_ok();
    let recording = Network::ALL.into_iter().any(|network| {
        let ends = recording_suffixes(network).into_iter();
        let mut names = ends
            .map(|end| format!("{capture}{end}"))
            .chain([hidden_name(capture, network)]);
        names.any(exists)
    });
    recording || exists(note_name(capture))
}

/// Gives the file `hidden` of `dir`, whose recorder is gone, the name `to` and says its size. One that
/// holds nothing is removed instead: `None`.
///
/// # Errors
/// `AlreadyExists` when `to` is there, which is never replaced, and every other failure; the file then
/// keeps its hidden name.
pub fn give_name(dir: &Path, hidden: &str, to: &str) -> io::Result<Option<u64>> {
    let from = dir.join(hidden);
    let meta = from.symlink_metadata()?;
    if !meta.is_file() {
        let why = "not a regular file";
        return Err(io::Error::new(io::ErrorKind::InvalidInput, why));
    }
    if meta.len() == 0 {
        return fs::remove_file(from).map(|()| None);
    }
    rename_new(&from, &dir.join(to)).map(|()| Some(meta.len()))
}

/// Writes the `note` of the capture `capture` in `dir`: synced under a hidden name, then renamed, so
/// that nobody is given a part of it.
///
/// # Errors
/// `AlreadyExists` when the capture has a note, which is never replaced, and every other failure;
/// nothing is left then.
pub fn write_note(dir: &Path, capture: &str, note: &Note) -> io::Result<()> {
    let mut json = serde_json::to_vec_pretty(note)?;
    json.push(b'\n');
    let name = note_name(capture);
    let hidden = dir.join(format!(".{name}{UNFINISHED_SUFFIX}"));
    let mut f = File::options().write(true).create_new(true).open(&hidden)?;
    let written = f
        .write_all(&json)
        .and_then(|()| f.sync_all())
        .and_then(|()| rename_new(&hidden, &dir.join(name)));
    if written.is_err() {
        let _ = fs::remove_file(&hidden);
    }
    written
}

/// Names what the recorders of a former agent that was killed left hidden in `dir`: `.failed`, since nobody
/// saw how they ended. An empty file goes, and so does a note that was not finished; no other file is
/// touched. To be called when no recorder runs any more and before anybody is served. What cannot be renamed
/// stays for the next start; all of it is said on stderr.
pub fn take_over(dir: &Path) {
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return,
        Err(e) => return elog!("agent: {}: {e}", dir.display()),
    };
    // all of them before the first gets another name
    let names: Vec<_> = entries
        .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
        .collect();
    for hidden in names {
        if let Some(to) = failed_name(&hidden) {
            match give_name(dir, &hidden, &to) {
                Ok(Some(_)) => elog!("agent: a recorder's file of a former agent is now {to}"),
                Ok(None) => elog!("agent: {hidden} of a former agent was empty and is removed"),
                Err(e) => elog!("agent: {hidden} of a former agent keeps its name, not {to}: {e}"),
            }
        } else if is_unfinished_note(&hidden) {
            match fs::remove_file(dir.join(&hidden)) {
                Ok(()) => elog!("agent: the unfinished {hidden} is removed"),
                Err(e) => elog!("agent: removing {hidden} of a former agent: {e}"),
            }
        }
    }
}

/// The name that the recorder's file `hidden` gets when nobody saw how its recorder ended; `None` when no
/// agent gives such a hidden name.
fn failed_name(hidden: &str) -> Option<String> {
    let base = hidden.strip_prefix('.')?.strip_suffix(HIDDEN_SUFFIX)?;
    let name = Network::ALL.into_iter().find_map(|network| {
        let capture = base.strip_suffix(&format!("-{network}"))?;
        Some(recording_name(capture, network, false))
    });
    name.filter(|name| valid_stored_name(name))
}

/// `hidden` is the name under which [`write_note`] writes.
fn is_unfinished_note(hidden: &str) -> bool {
    let name = hidden.strip_prefix('.');
    name.and_then(|name| name.strip_suffix(UNFINISHED_SUFFIX))
        .is_some_and(|name| name.ends_with(NOTE_SUFFIX) && valid_stored_name(name))
}

#[cfg(test)]
mod tests;
