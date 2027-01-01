// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! [`ChosenTable`], the configuration table chosen in the dialog, and [`typed_path`], the file that was
//! typed for it.

use std::fs;
use std::path::{Path, PathBuf};

use super::machine::Line;
use super::words;
use crate::remote::client::CaptureTable;

/// The configuration table chosen for the capture: a file of this computer as it was when last read,
/// which every Start does again.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChosenTable {
    pub path: PathBuf,
    /// The table, or why no capture can run with it: what to say under it.
    pub read: Result<Box<CaptureTable>, Vec<Line>>,
}

impl ChosenTable {
    /// Reads the file `path` of this computer.
    pub fn here(path: &Path) -> Self {
        let read = match fs::read(path) {
            Ok(bytes) => CaptureTable::decode(bytes)
                .map(Box::new)
                .map_err(words::bad_table),
            Err(e) => Err(words::unreadable(&e.to_string())),
        };
        let path = path.to_owned();
        Self { path, read }
    }

    /// The table, when a capture can run with it.
    pub fn good(&self) -> Option<&CaptureTable> {
        self.read.as_deref().ok()
    }
}

/// The file that `text` names, for a user whose home folder is `home`; `None` for a relative path.
pub fn typed_path(text: &str, home: Option<&Path>) -> Option<PathBuf> {
    let text = text.trim();
    let in_home = text.strip_prefix('~');
    let in_home = in_home.filter(|rest| rest.is_empty() || rest.starts_with('/'));
    let path = match (in_home, home) {
        (Some(rest), Some(home)) => home.join(rest.trim_start_matches('/')),
        _ => PathBuf::from(text),
    };
    path.is_absolute().then_some(path)
}
