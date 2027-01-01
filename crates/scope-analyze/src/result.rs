// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The result file of a run (TOR-TXCAP-137): what the run found, in a form for a program.
//!
//! Its first line gives the form and the version of the dictionary, then a line per input file
//! binds it to the bytes judged; the output of the run follows, and before the last line of it the
//! detail lines.

use std::io::{self, Write};

use crate::cli::Role;
use crate::compare::Compared;
use crate::out::Report;
use crate::sha256;
use lines::Places;
use reasons::Reasons;

pub mod codes;
pub(crate) mod defects;
pub mod file;
pub(crate) mod lines;
pub mod reasons;

/// What a run found beside its output: the detail lines of its result file.
#[derive(Debug, Default)]
pub(crate) struct Detail<'a> {
    /// Whether the run has a result file; without one nothing is kept here.
    pub wanted: bool,
    /// Where the ES frames of a run on one capture lie in the schedule.
    pub places: Option<Places<'a>>,
    /// The frames of a comparison and what it made of them.
    pub compared: Option<Compared<'a>>,
    /// Why something failed or could not be judged.
    pub reasons: Reasons,
}

/// Writes the result file of the run that ended in `report` with `detail`, but its last line;
/// `inputs` are its files, table first, with their bytes, `None` for one that cannot be read.
///
/// # Errors
/// Those of `out`.
///
/// Implements: TOR-TXCAP-137
pub(crate) fn write<'a>(
    out: &mut impl Write,
    inputs: impl IntoIterator<Item = (Role, Option<&'a [u8]>)>,
    report: &Report,
    mut detail: Detail<'_>,
) -> io::Result<()> {
    writeln!(out, "softes664-result/1 reasons={}", codes::VERSION)?;
    for (role, contents) in inputs {
        write!(out, "sha256 {} ", role.name())?;
        match contents {
            Some(bytes) => writeln!(out, "{}", sha256::digest(bytes))?,
            None => writeln!(out, "none")?,
        }
    }
    report.write_body(out)?;
    if let Some(places) = &detail.places {
        places.write(out)?;
    }
    if let Some(compared) = &detail.compared {
        compared.write(out)?;
    }
    detail.reasons.write(out)
}

#[cfg(test)]
#[expect(
    clippy::arithmetic_side_effects,
    reason = "test arithmetic on the times of the captures it builds"
)]
mod tests;
