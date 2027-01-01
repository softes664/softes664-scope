// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! What the runs of the analyzer on the open capture do, as long as they have given no result.

use std::time::Instant;

use scope_file::results::Slot;

use super::slot_name;

/// What the run of a slot does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Stage {
    /// It comes after another one.
    Waits,
    /// It goes on since then.
    Running(Instant),
    /// It gave no result, for this reason.
    NoResult(String),
}

/// The stage of every run. A slot without one has what its file says.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Stages {
    of: [Option<Stage>; 3],
    /// Why the result of a slot does not lie beside the capture.
    unsaved: [Option<String>; 3],
    /// There is no analyzer: what to do.
    pub missing: Option<String>,
}

impl Stages {
    /// No run can begin: there is no analyzer. `what_to_do` says how to get one.
    #[must_use]
    pub fn without_program(what_to_do: String) -> Self {
        Self {
            missing: Some(what_to_do),
            ..Self::default()
        }
    }

    /// The stage of `slot`.
    #[must_use]
    pub fn of(&self, slot: Slot) -> Option<&Stage> {
        self.of[slot as usize].as_ref()
    }

    /// Why the result of `slot` does not lie beside the capture.
    #[must_use]
    pub fn unsaved(&self, slot: Slot) -> Option<&str> {
        self.unsaved[slot as usize].as_deref()
    }

    /// The run of `slot` is at `stage`.
    pub fn set(&mut self, slot: Slot, stage: Stage) {
        self.of[slot as usize] = Some(stage);
    }

    /// The run of `slot` gave its result.
    pub fn done(&mut self, slot: Slot) {
        self.of[slot as usize] = None;
    }

    /// The result of `slot` was not saved, for the reason `why`.
    pub fn not_saved(&mut self, slot: Slot, why: String) {
        self.unsaved[slot as usize] = Some(why);
    }

    /// Why no result of the analyzer is on the screen, in a word and in full; `None` when nothing kept it
    /// from giving one.
    #[must_use]
    pub fn why_none(&self) -> Option<(&'static str, String)> {
        if let Some(what_to_do) = &self.missing {
            return Some((NOT_INSTALLED, what_to_do.clone()));
        }
        let causes: Vec<String> = Slot::ALL
            .into_iter()
            .filter_map(|slot| match self.of(slot) {
                Some(Stage::NoResult(why)) => Some(format!("{}: {why}", slot_name(slot))),
                _ => None,
            })
            .collect();
        (!causes.is_empty()).then(|| ("Analyzer gave no result", causes.join("\n")))
    }
}

/// There is no analyzer that can be run.
pub const NOT_INSTALLED: &str = "Analyzer not installed";
