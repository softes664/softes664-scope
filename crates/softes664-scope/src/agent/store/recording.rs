// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The recorders' own files in `captures/`: hidden as long as a recorder writes, since nobody may touch
//! the name before it has ended, then under a name that `files` takes.

use std::fs;
use std::io;
use std::path::Path;

use crate::remote::client::rename_new;
use crate::remote::proto::{Beside, CAPTURE_SUFFIX, FAILED_SUFFIX, Network};

/// What the hidden name ends in.
const HIDDEN_SUFFIX: &str = ".rec";

/// The name of the recorder's file of the port on `network`, beside the capture file `file`, as long
/// as it is written: `.STEM-A.rec`.
pub fn hidden_name(file: &str, network: Network) -> String {
    let stem = file.strip_suffix(CAPTURE_SUFFIX).unwrap_or(file);
    format!(".{stem}-{network}{HIDDEN_SUFFIX}")
}

/// The name it gets then: `STEM-A.pcapng` when the recorder has ended with exit status 0 (`whole`),
/// else `STEM-A.pcapng.failed`.
pub fn final_name(file: &str, network: Network, whole: bool) -> String {
    let name = Beside::Recording.name(file, network);
    if whole { name } else { name + FAILED_SUFFIX }
}

/// A recorder's file of the capture file `file` is in `dir`, of either network, under any name.
pub(super) fn taken(dir: &Path, file: &str) -> bool {
    let stem = file.strip_suffix(CAPTURE_SUFFIX).unwrap_or(file);
    Network::ALL.into_iter().any(|network| {
        let ends = Beside::Recording.suffixes(network).into_iter();
        let mut names = ends
            .map(|end| format!("{stem}{end}"))
            .chain([hidden_name(file, network)]);
        names.any(|name| dir.join(name).symlink_metadata().is_ok())
    })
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

/// The capture file and the network of the recorder's file `hidden`; `None` when no agent gives such a
/// name.
pub(super) fn of_hidden(hidden: &str) -> Option<(String, Network)> {
    let base = hidden.strip_prefix('.')?.strip_suffix(HIDDEN_SUFFIX)?;
    Network::ALL.into_iter().find_map(|network| {
        let stem = base.strip_suffix(&format!("-{network}"))?;
        Some((format!("{stem}{CAPTURE_SUFFIX}"), network))
    })
}

#[cfg(test)]
mod tests;
