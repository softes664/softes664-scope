// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The search bar's state: the query text, its matches in the open run and the match shown.
//! No egui; `app/search_bar.rs` draws it.

use scope_core::model::Run;
use scope_core::query::{self, FindError, Query, QueryError, Target};

/// Why the text gives no matches to step through.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SearchError {
    /// A term does not parse: the field turns red with the hint under it.
    Term(QueryError),
    /// The query names a VL or a network the run does not have.
    Find(FindError),
}

/// The search: whether the bar is open, its text, the matches of the text in the run (sorted
/// by time, as [`query::find`] gives them) and the one shown last.
#[derive(Debug, Clone, Default)]
pub struct Search {
    pub open: bool,
    pub text: String,
    pub error: Option<SearchError>,
    pub targets: Vec<Target>,
    /// Index into `targets` of the match shown last; `None` before the first.
    pub current: Option<usize>,
}

impl Search {
    /// Sets the text to `text`, parses it and finds its matches in `run`; no match is shown
    /// yet. Blank text is no search (no matches), not the query that matches every frame.
    pub fn set_text(&mut self, run: &Run, text: &str) {
        text.clone_into(&mut self.text);
        self.error = None;
        self.targets.clear();
        self.current = None;
        if text.trim().is_empty() {
            return;
        }
        match query::parse(text) {
            Err(e) => self.error = Some(SearchError::Term(e)),
            Ok(q) => match query::find(run, &q) {
                Ok(t) => self.targets = t,
                Err(e) => self.error = Some(SearchError::Find(e)),
            },
        }
    }

    /// Sets the text to the normalised text of `q` and its matches to `targets`, which
    /// [`query::find`] gave for it, as [`Self::set_text`] would without parsing and finding
    /// again; no match is shown yet. An empty query is no search, as blank text is there.
    pub fn set_found(&mut self, q: &Query, targets: Vec<Target>) {
        self.text = q.to_string();
        self.error = None;
        self.targets = if self.text.is_empty() {
            Vec::new()
        } else {
            targets
        };
        self.current = None;
    }

    /// The next match (the previous when `back`), wrapping round at both ends; the first (the
    /// last when `back`) when none is shown yet. `None` when there is no match.
    pub fn go(&mut self, back: bool) -> Option<Target> {
        self.current = query::next(self.targets.len(), self.current, back);
        self.shown()
    }

    /// The first match at or after `t_ns`, wrapping round to the first match when none is
    /// later (a chip's click from the view centre). `None` when there is no match.
    pub fn go_from(&mut self, t_ns: i64) -> Option<Target> {
        self.current = query::first_from_wrapping(&self.targets, t_ns);
        self.shown()
    }

    fn shown(&self) -> Option<Target> {
        self.current.and_then(|i| self.targets.get(i).copied())
    }

    /// There is a match to step to: the ▲ and ▼ buttons are enabled.
    #[must_use]
    pub fn can_step(&self) -> bool {
        self.error.is_none() && !self.targets.is_empty()
    }

    /// A term of the text does not parse.
    #[must_use]
    pub fn bad_term(&self) -> bool {
        matches!(self.error, Some(SearchError::Term(_)))
    }

    /// The counter beside the field: `3 of 41`, `41 matches` before the first is shown,
    /// `no matches`, or the error (`vl: a VL number, e.g. vl 17`, `VL 99 is not in the run;
    /// …`); empty for blank text.
    #[must_use]
    pub fn counter(&self) -> String {
        match &self.error {
            Some(SearchError::Term(e)) => return e.to_string(),
            Some(SearchError::Find(e)) => return e.to_string(),
            None => {}
        }
        let n = self.targets.len();
        match (n, self.current) {
            _ if self.text.trim().is_empty() => String::new(),
            (0, _) => "no matches".to_owned(),
            (_, Some(i)) => format!("{} of {n}", i + 1),
            (1, None) => "1 match".to_owned(),
            (_, None) => format!("{n} matches"),
        }
    }
}

#[cfg(test)]
mod tests;
