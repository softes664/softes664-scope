// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! What a former agent that was killed or crashed left in `captures/`. A recorder's file is hidden
//! until the capture file is finished, so a hidden one with a capture file without an end means that
//! the capture was cut. Without a hidden file nothing is touched: a file that lacks its end may be an
//! old one.

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{self, Read as _};
use std::os::unix::fs::FileExt;
use std::path::Path;

use scope_file::{blocks, pcapng};

use super::open_regular;
use super::recording::{final_name, give_name, of_hidden};
use crate::remote::client::rename_new;
use crate::remote::proto::{Beside, FAILED_SUFFIX, Network, valid_stored_name};

/// The shortest custom block, with its kind and no content.
const SHORTEST_BLOCK: usize = 20;

/// The longest statistics block looked for; one of two ports is far shorter.
const LONGEST_END: usize = 1 << 16;

/// As much of the start of a capture file as is read for its `meta` block.
const HEAD: u64 = 1 << 16;

/// A capture that was cut by the end of its agent.
pub struct Cut {
    /// The name of its file, which it has no longer when it was set `aside`.
    pub file: String,
    /// As its file says; `None` when that cannot be read.
    pub end_system: Option<String>,
    /// What happened and where its files are, for people.
    pub error: String,
    /// It was set aside with its pcaps. Otherwise some of them still have their names: nobody may be
    /// given them ([`Cut::names`]).
    pub aside: bool,
}

impl Cut {
    /// `name` is that of its file or of one of its pcaps.
    pub fn names(&self, name: &str) -> bool {
        self.file == name || pcaps(&self.file).iter().any(|pcap| pcap == name)
    }
}

/// The names of the pcaps that may be beside the capture `file`.
fn pcaps(file: &str) -> [String; 2] {
    Network::ALL.map(|network| Beside::Pcap.name(file, network))
}

/// Sets the captures that were cut aside in `dir`, each with its pcaps, and names what the recorders
/// left hidden, for every port: `.failed`, since nobody saw how they ended. To be called when none of
/// them runs any more and before anybody is served. What cannot be renamed stays for the next start;
/// all of it is said on stderr. Gives the captures that were cut, the oldest first, also those that
/// could not be set aside.
pub fn take_over(dir: &Path) -> Vec<Cut> {
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Vec::new(),
        Err(e) => {
            elog!("agent: {}: {e}", dir.display());
            return Vec::new();
        }
    };
    let names = entries.filter_map(|entry| entry.ok()?.file_name().into_string().ok());
    let mut left: BTreeMap<String, Vec<(Network, String)>> = BTreeMap::new();
    for hidden in names {
        if let Some((file, network)) = of_hidden(&hidden)
            && valid_stored_name(&final_name(&file, network, false))
        {
            left.entry(file).or_default().push((network, hidden));
        }
    }
    let cut = left.into_iter().filter_map(|(file, mut hidden)| {
        hidden.sort_by_key(|(network, _)| network.to_string());
        take_over_one(dir, file, &hidden)
    });
    cut.collect()
}

/// The same for the capture `file` with the recorders' files `hidden`; `None` when it was not cut.
fn take_over_one(dir: &Path, file: String, hidden: &[(Network, String)]) -> Option<Cut> {
    let moved = is_cut(dir, &file).and_then(|cut| {
        if cut {
            set_aside(dir, &file)
        } else {
            Ok(Vec::new())
        }
    });
    let was_cut =
        format!("the agent was killed or crashed during the capture {file}, so its end is missing");
    let (error, aside) = match moved {
        // The hidden files stay with it: by them the next start tries again.
        Err(e) => (
            format!(
                "{was_cut}; its files could not be set aside and are not given to anybody: {e}; the \
                 next start of the agent tries again"
            ),
            false,
        ),
        Ok(mut kept) => {
            let none = kept.is_empty();
            kept.extend(name_recordings(dir, &file, hidden));
            if none {
                return None;
            }
            let kept: Vec<String> = kept.iter().map(|name| format!("captures/{name}")).collect();
            let kept = kept.join(", ");
            (format!("{was_cut}; kept on the host as {kept}"), true)
        }
    };
    elog!("agent: {error}");
    Some(Cut {
        end_system: end_system(dir, &file),
        file,
        error,
        aside,
    })
}

/// Names the recorders' files `hidden` of the capture `file`; gives the new names.
fn name_recordings(dir: &Path, file: &str, hidden: &[(Network, String)]) -> Vec<String> {
    let mut named = Vec::new();
    for (network, hidden) in hidden {
        let to = final_name(file, *network, false);
        match give_name(dir, hidden, &to) {
            Ok(Some(_)) => {
                elog!("agent: a recorder's file of a former agent is now {to}");
                named.push(to);
            }
            Ok(None) => elog!("agent: {hidden} of a former agent was empty and is removed"),
            Err(e) => elog!("agent: {hidden} of a former agent keeps its name, not {to}: {e}"),
        }
    }
    named
}

/// The name that the file `name` gets when it is set aside.
fn failed(name: &str) -> String {
    format!("{name}{FAILED_SUFFIX}")
}

/// The capture `file` in `dir`, of which a recorder's file is hidden, was cut: its file has no end, or
/// is set aside already, by its former agent or by a start before this one, which may not have come as
/// far as its pcaps. False when it is whole or not there.
fn is_cut(dir: &Path, file: &str) -> io::Result<bool> {
    match open_regular(&dir.join(file)) {
        Ok(f) => Ok(!has_end(&f)?),
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            Ok(dir.join(failed(file)).symlink_metadata().is_ok())
        }
        Err(e) => Err(io::Error::new(e.kind(), format!("{file}: {e}"))),
    }
}

/// Renames the cut capture `file` in `dir` and its pcaps to `<name>.failed`; gives the new names. An
/// error leaves those after it as they are.
fn set_aside(dir: &Path, file: &str) -> io::Result<Vec<String>> {
    let mut aside = Vec::new();
    for name in std::iter::once(file).chain(pcaps(file).iter().map(String::as_str)) {
        let to = failed(name);
        match rename_new(&dir.join(name), &dir.join(&to)) {
            Ok(()) => aside.push(to),
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(io::Error::new(e.kind(), format!("{name}: {e}"))),
        }
    }
    Ok(aside)
}

/// The capture file `f` ends with its statistics block, which is written last.
fn has_end(f: &File) -> io::Result<bool> {
    let len = f.metadata()?.len();
    let Some(at) = len.checked_sub(4) else {
        return Ok(false);
    };
    let mut word = [0; 4];
    f.read_exact_at(&mut word, at)?;
    let block_len = u32::from_le_bytes(word);
    let size = usize::try_from(block_len).unwrap_or(usize::MAX);
    let Some(start) = len.checked_sub(u64::from(block_len)) else {
        return Ok(false);
    };
    if !(SHORTEST_BLOCK..=LONGEST_END).contains(&size) {
        return Ok(false);
    }
    let mut block = vec![0; size];
    f.read_exact_at(&mut block, start)?;
    let head = [blocks::BLOCK_TYPE.to_le_bytes(), word].concat();
    let is_stats = |body| matches!(blocks::parse(body), Ok(Some((blocks::KIND_STATS, _))));
    Ok(block.starts_with(&head) && is_stats(&block[8..size - 4]))
}

/// The End System that the capture `file` in `dir` names, under its name or set aside.
fn end_system(dir: &Path, file: &str) -> Option<String> {
    let f = open_regular(&dir.join(file)).or_else(|_| open_regular(&dir.join(failed(file))));
    let mut head = Vec::new();
    f.ok()?.take(HEAD).read_to_end(&mut head).ok()?;
    pcapng::read(&head).ok()?.meta?.board
}

#[cfg(test)]
mod tests;
