// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! What a check found: its figures and what is wrong.

use std::fmt::{self, Display};

/// The lines a check prints. It has passed as long as nothing failed.
#[derive(Debug, Default)]
pub struct Report {
    figures: Vec<String>,
    fails: Vec<String>,
}

impl Report {
    /// Adds the line `key value`.
    pub fn figure(&mut self, key: &str, value: impl Display) {
        self.figures.push(format!("{key} {value}"));
    }

    /// Adds the line `key value`, with `-` for a value there is not.
    pub fn figure_or_dash(&mut self, key: &str, value: Option<impl Display>) {
        match value {
            Some(value) => self.figure(key, value),
            None => self.figure(key, "-"),
        }
    }

    /// Adds a reason why the check failed.
    pub fn fail(&mut self, reason: impl Into<String>) {
        self.fails.push(reason.into());
    }

    /// Whether nothing failed.
    pub fn passed(&self) -> bool {
        self.fails.is_empty()
    }
}

impl Display for Report {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for line in &self.figures {
            writeln!(f, "{line}")?;
        }
        for reason in &self.fails {
            writeln!(f, "fail {reason}")?;
        }
        let result = if self.passed() { "PASS" } else { "FAIL" };
        writeln!(f, "result {result}")
    }
}
