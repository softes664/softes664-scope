// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! One run of the analyzer, from its arguments to its report (TOR-TXCAP-006, 008, 011).
//!
//! [`run`] reads every argument and every input file given, so the identification is complete,
//! then refuses the run on the first input error in this order: the command line, an unreadable
//! table, an unreadable capture, the table (its form, then the rules between its records), the
//! capture, the limits they give, the placement of its frames. The last is no input error when
//! frames come closer than the BAG allows (TOR-TXCAP-114). Otherwise it runs the checks of
//! [`checks::judged`] and gives the values of the run record; when none failed, a step that could
//! hide a missing frame is the last input error (TOR-TXCAP-109). The files come from the caller's
//! `read`, so the library does no I/O of its own.

use std::ffi::{OsStr, OsString};
use std::fmt;
use std::io;
use std::path::Path;

use crate::checks::{self, Check, HidingStep, Inputs, Placement, PlacementError, REGISTRY};
use crate::cli::{self, Refused, Role};
use crate::inputs::{self, InputError};
use crate::out::{Identification, Input, Report, Results};

/// Runs the analyzer on the arguments `args` (without the program's name), reading each input
/// file given by `read` once; the report holds the whole output and the exit status.
///
/// Implements: TOR-TXCAP-006, TOR-TXCAP-007, TOR-TXCAP-008, TOR-TXCAP-011
pub fn run(args: &[OsString], read: impl FnMut(&Path) -> io::Result<Vec<u8>>) -> Report {
    run_on(REGISTRY, args, read)
}

/// [`run`] with the checks of `registry`.
fn run_on(
    registry: &[Check],
    args: &[OsString],
    mut read: impl FnMut(&Path) -> io::Result<Vec<u8>>,
) -> Report {
    let parsed = cli::parse(args);
    let files = read_files(&parsed, &mut read);
    let identification = Identification {
        options: parsed
            .options_given()
            .into_iter()
            .map(|(name, value)| (name, value.to_owned()))
            .collect(),
        inputs: files
            .iter()
            .map(|f| Input {
                role: f.role,
                path: f.path.to_owned(),
                readable: f.contents.is_some(),
            })
            .collect(),
    };
    match judge(&parsed, &files, registry) {
        Ok(results) => Report::checked(identification, results),
        Err(cause) => Report::error(identification, cause.to_string()),
    }
}

/// An input file given.
struct File<'a> {
    /// Its role.
    role: Role,
    /// Its path as given.
    path: &'a OsStr,
    /// Its bytes, empty when the command line is refused; `None` when it could not be read.
    contents: Option<Vec<u8>>,
}

/// The input files of `parsed`, each read by `read` once. Of a refused command line, which may
/// name any number of files, no bytes are kept (TOR-TXCAP-012).
fn read_files<'a>(
    parsed: &'a cli::Parsed,
    read: &mut impl FnMut(&Path) -> io::Result<Vec<u8>>,
) -> Vec<File<'a>> {
    let refused = parsed.check().is_err();
    let mut file = |(role, path)| {
        let bytes = read(Path::new(path)).ok();
        File {
            role,
            path,
            contents: bytes.map(|b| if refused { Vec::new() } else { b }),
        }
    };
    parsed.files_given().into_iter().map(&mut file).collect()
}

/// The first input error of a run, shown as its cause.
enum Cause {
    /// The command line is refused.
    CommandLine(Refused),
    /// The input files are.
    Files(InputError),
    /// The capture has no placement to judge.
    Placement(PlacementError),
    /// No check failed, but the jitter could hide a missing frame in a step.
    HidingStep(HidingStep),
}

impl fmt::Display for Cause {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Cause::CommandLine(refused) => refused.fmt(f),
            Cause::Files(error) => error.fmt(f),
            Cause::Placement(error) => error.fmt(f),
            Cause::HidingStep(step) => step.fmt(f),
        }
    }
}

impl From<Refused> for Cause {
    fn from(refused: Refused) -> Cause {
        Cause::CommandLine(refused)
    }
}

impl From<InputError> for Cause {
    fn from(error: InputError) -> Cause {
        Cause::Files(error)
    }
}

impl From<PlacementError> for Cause {
    fn from(error: PlacementError) -> Cause {
        Cause::Placement(error)
    }
}

/// The results of the checks of `registry` on `files`, the files of `parsed`, or the first input
/// error.
fn judge(parsed: &cli::Parsed, files: &[File<'_>], registry: &[Check]) -> Result<Results, Cause> {
    let options = parsed.check()?;
    // The command line holds: each role has one file.
    let table = contents(files, Role::Table)?;
    let capture = contents(files, Role::Capture)?;
    let table = inputs::table(table)?;
    let capture = inputs::capture(capture, &table)?;
    let limits = inputs::limits(&table, options.net, &capture.setup)?;
    let inputs = Inputs::new(options, table, capture, limits)?;
    let results = checks::run_with(checks::judged(&inputs), registry, &inputs);
    conclude(results, &inputs)
}

/// The end of a run on `inputs` whose checks gave `results`: the results, or the input error of a
/// step that could hide a missing frame, judged only when there is no failure line. A run without a
/// placement never passes: without a failure line it gets one of 091, for which none was taken.
///
/// Implements: TOR-TXCAP-008, TOR-TXCAP-109, TOR-TXCAP-114
fn conclude(mut results: Results, inputs: &Inputs<'_>) -> Result<Results, Cause> {
    if !results.passed() {
        return Ok(results);
    }
    if let Placement::NotTaken(_) = inputs.placement {
        // Only a registry without the check of 091 gets here.
        results.failures.push(checks::unnamed_early_frames());
        return Ok(results);
    }
    match checks::hiding_step(inputs) {
        Some(step) => Err(Cause::HidingStep(step)),
        None => Ok(results),
    }
}

/// The bytes of the file of `role`, or the input error: it cannot be read.
fn contents<'f>(files: &'f [File<'_>], role: Role) -> Result<&'f [u8], InputError> {
    files
        .iter()
        .find(|f| f.role == role)
        .and_then(|f| f.contents.as_deref())
        .ok_or(InputError::Unreadable(role))
}

#[cfg(test)]
#[expect(
    clippy::arithmetic_side_effects,
    reason = "test arithmetic on the lengths of the test outputs"
)]
mod tests;
