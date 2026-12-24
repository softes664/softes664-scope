// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! [`ChosenTable`], the configuration table chosen in the dialog, and how the tables of the
//! capture machine are named in its list.

use std::fs;
use std::path::Path;

use super::machine::Line;
use super::words;
use crate::remote::client::CaptureTable;
use crate::remote::proto::TableInfo;

/// Where the chosen table lies.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Origin {
    /// On this computer.
    Here,
    /// At this path on the capture machine.
    Machine(String),
}

impl Origin {
    /// Its words beside the name of the table.
    pub fn words(&self) -> &'static str {
        match self {
            Self::Here => "this computer",
            Self::Machine(_) => "capture machine",
        }
    }
}

/// What reading the chosen table gave.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TableState {
    /// It is being read.
    Reading,
    Good(Box<CaptureTable>),
    /// No capture can run with it: what to say under it.
    Bad(Vec<Line>),
}

/// The configuration table chosen for the capture.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChosenTable {
    /// Its file name.
    pub name: String,
    pub origin: Origin,
    pub state: TableState,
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
        Self {
            name: name_of(path),
            origin: Origin::Here,
            state: read.into(),
        }
    }

    /// The table at `path` on the capture machine, still to be read.
    pub fn on_machine(path: &str) -> Self {
        Self {
            name: name_of(Path::new(path)),
            origin: Origin::Machine(path.to_owned()),
            state: TableState::Reading,
        }
    }

    /// The table, once it is read and a capture can run with it.
    pub fn good(&self) -> Option<&CaptureTable> {
        match &self.state {
            TableState::Good(table) => Some(table),
            TableState::Reading | TableState::Bad(_) => None,
        }
    }
}

impl From<Result<Box<CaptureTable>, Vec<Line>>> for TableState {
    fn from(read: Result<Box<CaptureTable>, Vec<Line>>) -> Self {
        match read {
            Ok(table) => Self::Good(table),
            Err(why) => Self::Bad(why),
        }
    }
}

fn name_of(path: &Path) -> String {
    path.file_name()
        .unwrap_or(path.as_os_str())
        .to_string_lossy()
        .into_owned()
}

/// The name of each of `tables` and, when others have the same name, the folder that tells it
/// apart from them, or its whole path where no folder does (else empty). No two are the same.
pub fn labels(tables: &[TableInfo]) -> Vec<(String, String)> {
    let named: Vec<(&Path, String)> = tables
        .iter()
        .map(|t| (Path::new(&t.path), name_of(Path::new(&t.path))))
        .collect();
    let folder = |path: &Path, up: usize| {
        path.ancestors()
            .nth(up)
            .and_then(Path::file_name)
            .map(|n| n.to_string_lossy().into_owned())
    };
    let labels: Vec<(String, String)> = named
        .iter()
        .enumerate()
        .map(|(i, (path, name))| {
            let twins: Vec<&Path> = named
                .iter()
                .enumerate()
                .filter(|(j, (_, other))| *j != i && other == name)
                .map(|(_, (path, _))| *path)
                .collect();
            let apart = || {
                (1..path.ancestors().count())
                    .filter_map(|up| Some((up, folder(path, up)?)))
                    .find(|(up, own)| twins.iter().all(|t| folder(t, *up).as_ref() != Some(own)))
                    .map_or_else(|| path.display().to_string(), |(_, own)| own)
            };
            let detail = if twins.is_empty() {
                String::new()
            } else {
                apart()
            };
            (name.clone(), detail)
        })
        .collect();
    // the folders that differ may have one name at two heights
    let twice = |label| labels.iter().filter(|l| *l == label).count() > 1;
    labels
        .iter()
        .zip(tables)
        .map(|(label, table)| {
            if twice(label) {
                (label.0.clone(), table.path.clone())
            } else {
                label.clone()
            }
        })
        .collect()
}
