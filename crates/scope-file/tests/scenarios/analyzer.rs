// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! What the analyzer finds in the recordings of a scenario against what the scenario expects: the number
//! of reasons per code in each of the three runs, the verdict that goes with them, and the place of every
//! reason ([`trace`]).

use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use scope_core::judgement::{Dictionary, Reason, Reasons, Role};
use scope_file::results::{self, Bound, Inputs, Outcome};
use scope_file::scenario::Codes;

use super::*;
use trace::{Target, describe, explained, target};

/// The variable that names the program of the analyzer.
const PROGRAM: &str = "SCOPE_REAL_ANALYZER";
/// The longest that one run may take.
const LIMIT: Duration = Duration::from_secs(60);
/// The codes of a recording that is refused because frames were lost in it.
pub(super) const REFUSED: [&str; 2] = ["CAP-044", "CAP-045"];

/// Gives the text of the result of a run on the capture of a scenario.
pub(super) type Judge<'a> = &'a dyn Fn(&Entry, &Lined<'_>, Slot) -> Result<Vec<u8>, String>;

/// The analyzer that [`PROGRAM`] names.
///
/// # Errors
/// [`PROGRAM`] unset, or a file that is not there.
pub(super) fn program() -> Result<PathBuf, String> {
    let program = std::env::var_os(PROGRAM).filter(|p| !p.is_empty());
    let program = program.ok_or(format!("{PROGRAM} names no analyzer"))?;
    std::fs::canonicalize(&program).map_err(|err| format!("{PROGRAM}: {err}"))
}

/// The result that the analyzer `program` writes of the run `slot` on `lined`, outside the folder of the
/// capture.
///
/// # Errors
/// The program does not start, is not done within [`LIMIT`] (it is ended then), leaves no file, or ends
/// otherwise than its file says ([`ended_as_told`]).
pub(super) fn run_program(
    program: &Path,
    lined: &Lined<'_>,
    slot: Slot,
) -> Result<Vec<u8>, String> {
    let options = Inputs::of(&lined.run).and_then(|inputs| inputs.options(slot));
    let options = options.ok_or("the capture lacks a file for this run")?;
    let dir = tempfile::tempdir().map_err(|err| err.to_string())?;
    let result = dir.path().join("result.txt");
    let mut command = Command::new(program);
    for (option, value) in options {
        command.arg(option).arg(value);
    }
    command.arg("--result").arg(&result);
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|err| format!("{}: {err}", program.display()))?;
    let end = Instant::now() + LIMIT;
    let status = loop {
        if let Some(status) = child.try_wait().map_err(|err| err.to_string())? {
            break status;
        }
        if Instant::now() > end {
            child.kill().map_err(|err| err.to_string())?;
            child.wait().map_err(|err| err.to_string())?;
            return Err(format!("not done after {LIMIT:?}"));
        }
        std::thread::sleep(Duration::from_millis(5));
    };
    let text = std::fs::read(&result).map_err(|err| format!("no result file: {err}"))?;
    ended_as_told(&text, status.code())?;
    Ok(text)
}

/// Checks that the exit status `code` of a run (`None`: a signal ended it) is that of the verdict in the
/// last line of its result file `text`: 0 PASS, 1 FAIL, 2 ERROR.
///
/// # Errors
/// Another status, or a file without a verdict.
fn ended_as_told(text: &[u8], code: Option<i32>) -> Result<(), String> {
    let text = String::from_utf8_lossy(text);
    let verdict = text.lines().last().unwrap_or_default();
    let due = match verdict.split(' ').next() {
        Some("PASS") => 0,
        Some("FAIL") => 1,
        Some("ERROR") => 2,
        _ => {
            return Err(format!(
                "no verdict in the result file, exit status {code:?}"
            ));
        }
    };
    if code == Some(due) {
        return Ok(());
    }
    Err(format!(
        "exit status {code:?}, but the result file says {verdict}"
    ))
}

/// The recordings that the run `slot` reads, each with its role in it.
pub(super) fn recordings(slot: Slot) -> &'static [(Net, Role)] {
    match slot {
        Slot::A => &[(Net::A, Role::Capture)],
        Slot::B => &[(Net::B, Role::Capture)],
        Slot::Ab => &[(Net::A, Role::CaptureA), (Net::B, Role::CaptureB)],
    }
}

/// The name of the run `slot` in a message.
fn name(slot: Slot) -> &'static str {
    match slot {
        Slot::A => "A",
        Slot::B => "B",
        Slot::Ab => "AB",
    }
}

/// Checks what `judge` finds in the capture `lined` of `e` in the three runs. A run that reads a recording
/// with `drops` has to refuse it for its lost frames, any other to find what `e` expects.
///
/// # Errors
/// ID, version and, per run that differs, the counts and every reason with its place; or why there is no
/// result to compare. For a scenario that expects nothing yet, what all three runs find.
pub(super) fn check(
    e: &Entry,
    lined: &Lined<'_>,
    judge: Judge<'_>,
    drops: impl Fn(Net) -> bool,
) -> Result<(), String> {
    let at = format!("{} v{}", e.id, e.version);
    let results = judged(e, lined, judge).map_err(|err| format!("{at}: {err}"))?;
    let Some(expected) = &e.result else {
        let mut found = String::new();
        for (slot, bound) in results.shown() {
            let _ = write!(found, "\n    {}: {}", name(slot), verdict(bound));
            let reasons = bound.reasons().map(|r| listed(e, lined, &results, slot, r));
            for (_, line) in reasons.into_iter().flatten() {
                let _ = write!(found, "\n    {line}");
            }
        }
        return Err(format!("{at}: no result to compare with, found{found}"));
    };
    let mut faults = Vec::new();
    for (slot, bound) in results.shown() {
        let lossy = recordings(slot).iter().filter(|(net, _)| drops(*net));
        let lossy: Vec<Role> = lossy.map(|&(_, role)| role).collect();
        if lossy.is_empty() {
            faults.extend(differences(e, lined, &results, slot, expected.of(slot)));
        } else {
            faults.extend(not_refused(slot, bound, &lossy));
        }
    }
    if faults.is_empty() {
        return Ok(());
    }
    Err(format!("{at}:\n    {}", faults.join("\n    ")))
}

/// The results of the three runs, each one of the files of `lined`.
fn judged(e: &Entry, lined: &Lined<'_>, judge: Judge<'_>) -> Result<Results, String> {
    let inputs = Inputs::of(&lined.run).ok_or("no recordings")?;
    let mut results = results::find(&lined.run);
    for slot in Slot::ALL {
        let text = judge(e, lined, slot).map_err(|err| format!("{}: {err}", name(slot)))?;
        let outcome = inputs.bind(slot, &text);
        if !matches!(outcome, Outcome::Shown(_)) {
            return Err(format!("{}: {outcome:?}", name(slot)));
        }
        results.set(&lined.run, slot, Some(outcome));
    }
    Ok(results)
}

/// How many reasons of each code `bound` has.
fn counts(bound: &Bound) -> Codes {
    let mut out = Codes::new();
    if let Some(reasons) = bound.reasons() {
        for reason in reasons.list() {
            *out.entry(reasons.code(reason).to_owned()).or_insert(0) += 1;
        }
    }
    out
}

/// The verdict of a run that finds `codes`.
fn verdict_of(codes: &Codes) -> &'static str {
    let mut kinds = codes.keys().filter_map(|c| Dictionary::embedded().code(c));
    if codes.is_empty() {
        "PASS"
    } else if kinds.any(|c| c.kind == Kind::Failure) {
        "FAIL"
    } else {
        "ERROR"
    }
}

/// The verdict of `bound`.
fn verdict(bound: &Bound) -> &'static str {
    match bound.judgement.verdict {
        Verdict::Pass => "PASS",
        Verdict::Fail => "FAIL",
        Verdict::Error(_) => "ERROR",
    }
}

/// Each of the `reasons` of the result `slot` of `e` among `results`, with its code, its place and what is
/// there, and whether a fault explains it or `e` allows it elsewhere.
fn listed(
    e: &Entry,
    lined: &Lined<'_>,
    results: &Results,
    slot: Slot,
    reasons: &Reasons,
) -> Vec<(bool, String)> {
    let line = |reason: &Reason| {
        let named = target(lined, results, slot, reason.place);
        let right = explained(lined, &e.scenario.faults, named)
            || (e.elsewhere.is_some() && !matches!(named, Target::Nothing));
        let mark = if right { "" } else { "  <- no fault is there" };
        let (code, place) = (reasons.code(reason), reason.place);
        let named = describe(named);
        (
            right,
            format!("{} {code} at {place:?}: {named}{mark}", name(slot)),
        )
    };
    reasons.list().iter().map(line).collect()
}

/// What is wrong with the result `slot` of `e` among `results`: other counts than `expected`, a verdict
/// that does not go with them, and each reason that no fault explains, unless `e` allows it elsewhere.
/// With other counts every reason is listed.
fn differences(
    e: &Entry,
    lined: &Lined<'_>,
    results: &Results,
    slot: Slot,
    expected: &Codes,
) -> Vec<String> {
    let mut shown = results.shown().filter(|(s, _)| *s == slot);
    let Some((bound, reasons)) = shown.find_map(|(_, b)| Some((b, b.reasons()?))) else {
        return vec![format!("{}: no reasons that can be read", name(slot))];
    };
    let mut out = Vec::new();
    let found = counts(bound);
    let same = found == *expected;
    if !same {
        out.push(format!(
            "{}: expected {expected:?}, found {found:?}",
            name(slot)
        ));
    }
    let (verdict, due) = (verdict(bound), verdict_of(expected));
    if same && verdict != due {
        out.push(format!("{}: {verdict}, not {due}", name(slot)));
    }
    let listed = listed(e, lined, results, slot, reasons).into_iter();
    out.extend(listed.filter_map(|(right, line)| (!same || !right).then_some(line)));
    out
}

/// What `bound` says in place of refusing one of the recordings `lossy` for its lost frames.
fn not_refused(slot: Slot, bound: &Bound, lossy: &[Role]) -> Option<String> {
    let reasons = bound.reasons().into_iter();
    let found = reasons.flat_map(|r| r.list().iter().map(|reason| (r.code(reason), reason.place)));
    let found: Vec<(&str, Place)> = found.collect();
    let right = |(code, place): &(&str, Place)| {
        REFUSED.contains(code) && matches!(place, Place::File(role) if lossy.contains(role))
    };
    let refused = !found.is_empty() && found.iter().all(right);
    (!refused).then(|| {
        let codes = REFUSED.join(" or ");
        format!(
            "{}: a frame was lost, so {codes} is expected of {lossy:?}, found {found:?}",
            name(slot)
        )
    })
}

#[test]
#[ignore = "runs the analyzer that SCOPE_REAL_ANALYZER names; run by tools/verify.sh"]
fn the_analyzer_finds_the_faults() {
    let program = program().unwrap_or_else(|err| panic!("{err}"));
    let judge = |_: &Entry, lined: &Lined<'_>, slot| run_program(&program, lined, slot);
    let mut failed = Vec::new();
    let mut n = 0;
    for e in catalogue().iter().filter(|e| e.result.is_some()) {
        let dir = tempfile::tempdir().unwrap();
        let f = e.scenario.frames().unwrap();
        let lined = recorded(dir.path(), e, &f).unwrap_or_else(|err| panic!("{}: {err}", e.id));
        failed.extend(check(e, &lined, &judge, |_| false).err());
        n += 1;
    }
    println!("{n} scenarios, {} failed", failed.len());
    assert!(n > 0 && failed.is_empty(), "{}", failed.join("\n"));
}

mod tests;
