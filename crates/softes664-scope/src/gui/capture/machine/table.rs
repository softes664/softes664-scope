// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The configuration table of the [`Machine`]: the chosen file, and the path that is being typed.

use std::path::{Path, PathBuf};

use super::{Line, Machine};
use crate::gui::capture::table::{ChosenTable, typed_path};
use crate::gui::capture::words;
use crate::remote::client;

impl Machine {
    /// The table of the capture.
    pub fn set_table(&mut self, table: ChosenTable) {
        self.put_table(Some(table));
        self.refusal.clear();
    }

    /// `table` in place of the one there was and of what was typed.
    pub(super) fn put_table(&mut self, table: Option<ChosenTable>) {
        self.table = table;
        self.table_typed = None;
    }

    /// What stands in the field of the table: the path of its file, or what was typed.
    pub fn table_text(&self) -> String {
        let path = || Some(self.table.as_ref()?.path.display().to_string());
        self.table_typed.clone().or_else(path).unwrap_or_default()
    }

    /// `text` was typed in the field of the table: the table there was no longer counts.
    pub fn type_table(&mut self, text: String) {
        self.table_typed = Some(text);
    }

    /// The file that was typed is not read yet.
    pub fn table_unread(&self) -> bool {
        self.table_typed.is_some()
    }

    /// The file that was typed and is not read yet; `None` also for a relative path.
    pub(super) fn typed_file(&self) -> Option<PathBuf> {
        typed_path(self.table_typed.as_ref()?, client::home().as_deref())
    }

    /// A table is chosen or typed, a good one or not.
    pub fn has_table(&self) -> bool {
        self.table.is_some() || !self.table_text().trim().is_empty()
    }

    /// Reads the file that the field of the table names. A relative path stays as it was typed.
    pub fn read_table(&mut self) {
        let path = match self.table_typed.as_deref().map(str::trim) {
            Some("") => return self.put_table(None),
            Some(_) => self.typed_file(),
            None => self.table.as_ref().map(|t| t.path.clone()),
        };
        if let Some(path) = path {
            self.set_table(ChosenTable::here(&path));
        }
    }

    /// Why no capture can run with what stands in the field of the table, as far as it is known.
    pub fn table_lines(&self) -> Vec<Line> {
        if let Some(text) = &self.table_typed {
            let relative = self.typed_file().is_none() && !text.trim().is_empty();
            return Vec::from_iter(relative.then(|| Line::error(words::FULL_PATH_TABLE)));
        }
        let read = self.table.as_ref().map(|t| &t.read);
        read.and_then(|r| r.clone().err()).unwrap_or_default()
    }

    /// The file chooser opens for a table of this computer.
    pub fn ask_table_here(&mut self) {
        self.table_here = true;
    }

    /// The table asked for has no place any more: [`Self::table_here`] will drop it.
    pub fn forget_table_here(&mut self) {
        self.table_here = false;
    }

    /// The file chooser's answer, `None` for a cancel, which changes nothing.
    pub fn table_here(&mut self, file: Option<&Path>) {
        if std::mem::take(&mut self.table_here)
            && let Some(path) = file
        {
            self.set_table(ChosenTable::here(path));
        }
    }

    /// The speed of the chosen table in Mb/s, when a capture can run with it.
    pub fn speed_mbps(&self) -> Option<u32> {
        if self.table_unread() {
            return None;
        }
        Some(self.table.as_ref()?.good()?.speed_mbps())
    }
}
