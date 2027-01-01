// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! One run of the analyzer, from its arguments to its report (TOR-TXCAP-006, 008, 011).
//!
//! [`run`] reads every argument and every input file given, so the identification is complete, then
//! refuses a run on one capture on the first input error in this order: the command line, an
//! unreadable table, an unreadable capture, the table (its form, then the rules between its
//! records), the capture, the limits they give, the placement of its frames. The last is no input
//! error when frames come closer than the BAG allows (TOR-TXCAP-114). Otherwise it runs the checks
//! of [`checks::judged`] and gives the values of the run record; when none failed, a step that
//! could hide a missing frame is the last input error (TOR-TXCAP-109).
//!
//! Those of a comparison are, in this order: the command line, an unreadable table, capture of A
//! or capture of B, the table, each capture by itself, A first, and what [`compare`] refuses
//! (TOR-TXCAP-115, 129).
//!
//! With `--result` the result file is made once the command line holds and every input file was
//! read, and is whole on the disk before the report is returned: what the caller prints of the
//! judgement always has its file (TOR-TXCAP-134 to 137). The files come from the caller, so the
//! library does no I/O of its own.

use std::ffi::{OsStr, OsString};
use std::fmt;
use std::io;
use std::path::Path;

use crate::checks::{
    self, Check, HidingStep, Inputs, Placement, PlacementError, REGISTRY, Refusal,
};
use crate::cli::{self, Options, Role, Run};
use crate::compare::{self, CompareError};
use crate::inputs::{self, InputError};
use crate::limits;
use crate::out::{Identification, Input, Report, Results};
use crate::result::codes::{Code, When};
use crate::result::file::{self, FileError, Files};
use crate::result::lines::Places;
use crate::result::reasons::{Place, Reasons};
use crate::result::{self, Detail, defects};

/// Runs the analyzer on the arguments `args` (without the program's name), reading each input
/// file given from `files` once and writing the result file there, when one is asked for; the
/// report holds the whole output and the exit status. A function that reads a file is enough for
/// runs without a result file.
///
/// Implements: TOR-TXCAP-006, TOR-TXCAP-007, TOR-TXCAP-008, TOR-TXCAP-011
pub fn run(args: &[OsString], files: impl Files) -> Report {
    run_on(REGISTRY, args, files)
}

/// [`run`] with the checks of `registry`.
///
/// Implements: TOR-TXCAP-134, TOR-TXCAP-135, TOR-TXCAP-136
fn run_on(registry: &[Check], args: &[OsString], mut files: impl Files) -> Report {
    let parsed = cli::parse(args);
    let given = read_files(&parsed, &mut |path| files.read(path));
    let identification = Identification {
        options: parsed
            .options_given()
            .into_iter()
            .map(|(name, value)| (name, value.to_owned()))
            .collect(),
        inputs: given
            .iter()
            .map(|f| Input {
                role: f.role,
                path: f.path.to_owned(),
                readable: f.contents.is_some(),
            })
            .collect(),
    };
    let run = match parsed.check() {
        Ok(run) => run,
        Err(refused) => return Report::error(identification, refused.to_string()),
    };
    let mut made = None;
    if let Some(path) = parsed.result_file().map(Path::new) {
        match files.create(path) {
            Ok(new) => made = Some((path, new)),
            Err(_) => return Report::error(identification, FileError::NotMade.to_string()),
        }
    }
    let mut detail = Detail {
        wanted: made.is_some(),
        reasons: Reasons::new(made.is_some()),
        ..Detail::default()
    };
    let report = match judge(run, &given, registry, &mut detail) {
        Ok(mut results) => {
            detail.reasons.append(std::mem::take(&mut results.reasons));
            Report::checked(identification, results)
        }
        Err(cause) => {
            detail.reasons.append(cause.reasons(&given, detail.wanted));
            Report::error(identification, cause.to_string())
        }
    };
    let Some((path, new)) = made else {
        return report;
    };
    let inputs = given.iter().map(|f| (f.role, f.contents.as_deref()));
    let body = |out: &mut _| result::write(out, inputs, &report, detail);
    match file::write(&mut files, path, new, body, &report.last_line()) {
        Ok(()) => report,
        Err(error) => report.ended_by(error.to_string()),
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

/// The first input error of a run whose command line holds, shown as its cause.
enum Cause {
    /// An input file is refused.
    Files(InputError),
    /// The capture has no placement to judge.
    Placement(PlacementError),
    /// No check failed, but the jitter could hide a missing frame in a step.
    HidingStep(HidingStep),
    /// The two captures give no verdict.
    Comparison(CompareError),
}

impl Cause {
    /// The reasons of the input error, when `wanted`: of a defect of one of `files` its code. Those
    /// of another one come from where it was found.
    ///
    /// Implements: TOR-TXCAP-158
    fn reasons(&self, files: &[File<'_>], wanted: bool) -> Reasons {
        let mut reasons = Reasons::new(wanted);
        if let Cause::Files(error) = self {
            let table = contents(files, Role::Table).unwrap_or_default();
            if let Some((role, code)) = defects::code(error, table) {
                reasons.add(code, Place::File(role), &[]);
            }
        }
        reasons
    }
}

impl fmt::Display for Cause {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Cause::Files(error) => error.fmt(f),
            Cause::Placement(error) => error.fmt(f),
            Cause::HidingStep(step) => step.fmt(f),
            Cause::Comparison(error) => error.fmt(f),
        }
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

impl From<CompareError> for Cause {
    fn from(error: CompareError) -> Cause {
        Cause::Comparison(error)
    }
}

/// The results of `run` on `files`, one for each of its roles, or its first input error; a run on
/// one capture has the checks of `registry`. What it finds for the result file beside the reasons
/// goes into `detail`, where it is wanted.
fn judge<'f>(
    run: Run,
    files: &'f [File<'_>],
    registry: &[Check],
    detail: &mut Detail<'f>,
) -> Result<Results, Cause> {
    match run {
        Run::One(options) => judge_one(options, files, registry, detail),
        Run::Comparison => judge_both(files, detail),
    }
}

/// The results of a comparison of `files`, or its first input error.
///
/// Implements: TOR-TXCAP-002, TOR-TXCAP-008, TOR-TXCAP-011, TOR-TXCAP-115, TOR-TXCAP-129
fn judge_both<'f>(files: &'f [File<'_>], detail: &mut Detail<'f>) -> Result<Results, Cause> {
    let table = contents(files, Role::Table)?;
    let a = contents(files, Role::CaptureA)?;
    let b = contents(files, Role::CaptureB)?;
    let table = inputs::table(table)?;
    let a = inputs::capture(a, Role::CaptureA, &table)?;
    let b = inputs::capture(b, Role::CaptureB, &table)?;
    Ok(compare::compare_into(&table, &a, &b, detail)?)
}

/// The results of the checks of `registry` on `files`, the files of a run on one capture, or its
/// first input error.
fn judge_one<'f>(
    options: Options,
    files: &'f [File<'_>],
    registry: &[Check],
    detail: &mut Detail<'f>,
) -> Result<Results, Cause> {
    let table = contents(files, Role::Table)?;
    let capture = contents(files, Role::Capture)?;
    let table = inputs::table(table)?;
    let capture = inputs::capture(capture, Role::Capture, &table)?;
    let board = checks::select(&table, &capture, options.net);
    let limits = match inputs::limits(&table, options.net, &capture.setup) {
        Ok(limits) => limits,
        Err(error) => {
            if let (true, InputError::Limits { net, cause }) = (detail.wanted, error) {
                detail.reasons = limits::reasons(&table, net.bit(), cause, true);
                detail.places = Some(Places::refused(board, None));
            }
            return Err(error.into());
        }
    };
    let mut refusal = Refusal {
        reasons: Reasons::new(detail.wanted),
        certain: None,
    };
    let placement =
        checks::placement_of(&table, options.net, &capture, &limits, &board, &mut refusal);
    let placement = match placement {
        Ok(placement) => placement,
        Err(error) => {
            if detail.wanted {
                detail.reasons = refusal.reasons;
                detail.places = Some(Places::refused(board, refusal.certain));
            }
            return Err(error.into());
        }
    };
    let mut inputs = Inputs::new(options, table, capture, limits, board, placement);
    inputs.detailed = detail.wanted;
    let results = checks::run_with(checks::judged(&inputs), registry, &inputs);
    let mut reasons = inputs.reasons();
    let ended = conclude(results, &inputs, &mut reasons);
    let told = match &ended {
        Ok(results) => checks::unfit(&inputs, results, &mut reasons),
        Err(_) => None,
    };
    detail.reasons.append(reasons);
    if detail.wanted {
        detail.places = Some(Places::of(inputs, told));
    }
    ended
}

/// The end of a run on `inputs` whose checks gave `results`: the results, or the input error of a
/// step that could hide a missing frame, judged only when there is no failure line. A run without a
/// placement never passes: without a failure line it gets one of 091, for which none was taken.
///
/// Into `reasons`, when they are wanted, go those steps, also of a run with a failure line, or what
/// a run without a placement leaves out.
///
/// Implements: TOR-TXCAP-008, TOR-TXCAP-109, TOR-TXCAP-114, TOR-TXCAP-143
fn conclude(
    mut results: Results,
    inputs: &Inputs<'_>,
    reasons: &mut Reasons,
) -> Result<Results, Cause> {
    let passed = results.passed();
    if let Placement::NotTaken(_) = inputs.placement {
        if passed {
            // Only a registry without the check of 091 gets here.
            results.failures.push(checks::unnamed_early_frames());
        }
        let codes = Code::ALL.iter().copied();
        for code in codes.filter(|code| code.facts().when == [When::Unplaced]) {
            reasons.add(code, Place::Run, &[]);
        }
        return Ok(results);
    }
    if !passed && !reasons.wanted() {
        return Ok(results);
    }
    match checks::hiding_step(inputs, reasons) {
        Some(step) if passed => Err(Cause::HidingStep(step)),
        _ => Ok(results),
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
