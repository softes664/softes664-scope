// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! [`Search`], the quick search in the open list of configuration tables, without egui: the typed
//! text, the rows it leaves and the marked one.

use crate::remote::proto::TableInfo;

/// A row of the list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    /// Its table, by its place among all of them.
    pub table: usize,
    pub name: String,
    /// What stands beside the name, or empty.
    pub detail: String,
}

/// To the row above or below.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Up,
    Down,
}

/// The typed text and the mark, which is the row that Enter takes. A new one is that of a list just
/// opened.
#[derive(Debug, Clone, Default)]
pub struct Search {
    pub text: String,
    /// The marked table.
    mark: Option<usize>,
}

impl Search {
    /// The tables whose path holds every word of the text, upper and lower case alike: first those
    /// whose name is the text, then those whose name alone holds it, then those that need their
    /// folder for it, each in the order of `tables`. `labels` are those of
    /// [`super::table::labels`]; the folder takes their place where they do not show a word.
    pub fn rows(&self, tables: &[TableInfo], labels: &[(String, String)]) -> Vec<Row> {
        let text = self.text.to_lowercase();
        let words: Vec<&str> = text.split_whitespace().collect();
        let all_in = |text: &str| words.iter().all(|w| text.contains(w));
        let mut rows = Vec::new();
        for (table, (info, (name, detail))) in tables.iter().zip(labels).enumerate() {
            if !all_in(&info.path.to_lowercase()) {
                continue;
            }
            let shown = [name.to_lowercase(), detail.to_lowercase()];
            let shows = |w: &&str| shown.iter().any(|s| s.contains(w));
            let detail = if words.iter().all(shows) {
                detail.clone()
            } else {
                let namesakes = !detail.is_empty();
                folder(&info.path, |end| {
                    let apart = |t: &TableInfo| t.path == info.path || !t.path.ends_with(end);
                    all_in(&end.to_lowercase()) && (!namesakes || tables.iter().all(apart))
                })
            };
            rows.push(Row {
                table,
                name: name.clone(),
                detail,
            });
        }
        if !words.is_empty() {
            // keeps the order of equal ones
            rows.sort_by_key(|r| {
                let name = r.name.to_lowercase();
                (!is_name(&name, text.trim()), !all_in(&name))
            });
        }
        rows
    }

    /// The marked one of `rows`, by its place there.
    pub fn marked(&self, rows: &[Row]) -> Option<usize> {
        rows.iter().position(|r| Some(r.table) == self.mark)
    }

    /// Marks where to begin after the list was opened or the text changed: the first of `rows`, or
    /// without a text the table `chosen`, if there is one.
    pub fn begin(&mut self, rows: &[Row], chosen: Option<usize>) {
        let listed = self.text.trim().is_empty();
        let chosen = rows.iter().find(|r| listed && Some(r.table) == chosen);
        self.mark = chosen.or(rows.first()).map(|r| r.table);
    }

    /// Moves the mark by one of `rows`; at the ends it stays.
    pub fn step(&mut self, rows: &[Row], step: Step) {
        let Some(at) = self.marked(rows) else { return };
        let to = match step {
            Step::Up => at.saturating_sub(1),
            Step::Down => at + 1,
        };
        if let Some(row) = rows.get(to) {
            self.mark = Some(row.table);
        }
    }

    /// Marks `table`.
    pub fn mark(&mut self, table: usize) {
        self.mark = Some(table);
    }
}

/// `text` is the file name `name`, whole or without its ending: the last one, which may be any as
/// the agent knows a table by what is in it, and a `.table` before that.
fn is_name(name: &str, text: &str) -> bool {
    let stem = name.rsplit_once('.').map_or(name, |(stem, _)| stem);
    let case = stem.strip_suffix(".table").unwrap_or(stem);
    [name, stem, case].contains(&text)
}

/// The folder of `path`, cut at its left to the shortest end for which `enough` takes the end of
/// the path; the whole folder when it takes none.
fn folder(path: &str, enough: impl Fn(&str) -> bool) -> String {
    let Some((folder, _)) = path.rsplit_once('/') else {
        return String::new();
    };
    if folder.is_empty() {
        return "/".to_owned();
    }
    let cut = folder
        .rmatch_indices('/')
        .map(|(at, _)| at)
        .take_while(|at| *at > 0)
        .find(|at| enough(&path[*at..]));
    cut.map_or_else(|| folder.to_owned(), |at| format!("…{}", &folder[at..]))
}
