// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The bench check: the recordings of a bench run of a scenario against what the scenario expects. They
//! must hold the planned frames at the planned times ([`Lined::open`]), and the analyzer must find in them
//! what it finds in the recordings made of the scenario ([`analyzer::check`]).
//!
//! The traffic is judged first ([`traffic_was_right`]): when it was not that of the scenario, nothing is
//! said of the recordings.
//!
//! A frame planned with a wrong FCS is in no recording: it is in the file that was sent, the card
//! counted as many frames as that file has, and the port that got it must have counted a drop
//! ([`drops::check`]). The analyzer refuses a recording with drops, so for such a scenario it has to do
//! that in the run on this recording and in the comparison.
//!
//! The ignored test [`bench_captures_show_the_faults`] reads the folders
//! `SCOPE_BENCH_CAPTURES` names, as `tools/scenario-bench.sh` writes them:
//! the recordings `ID/ID.bench-A.pcapng` and `ID/ID.bench-B.pcapng` with the files beside them, which
//! open as one capture, `ID/version`, and for each of the ports A and B that sent the traffic file
//! `ID/port-A.traffic.pcapng` and the sender's record of it `ID/port-A.sent.txt`. The paths are absolute:
//! cargo runs the test in the folder of this crate. It runs the analyzer that `SCOPE_REAL_ANALYZER` names.

use std::ffi::OsStr;
use std::fs;

use super::*;
use analyzer::Judge;
use sent::traffic_was_right;

mod drops;
mod sent;

/// The variable naming the folders of bench captures.
const VAR: &str = "SCOPE_BENCH_CAPTURES";

/// The folders `value` of [`VAR`] names, separated as `PATH` is.
///
/// # Errors
/// [`VAR`] unset or without a folder, or a folder whose path is not absolute.
fn folders(value: Option<&OsStr>) -> Result<Vec<PathBuf>, String> {
    let folders: Vec<PathBuf> = std::env::split_paths(value.unwrap_or_default())
        .filter(|p| !p.as_os_str().is_empty())
        .collect();
    if folders.is_empty() {
        return Err(format!(
            "{VAR} names no folder: give the folders of bench captures"
        ));
    }
    match folders.iter().find(|p| !p.is_absolute()) {
        Some(p) => Err(format!(
            "{VAR}: {} is not absolute (cargo runs the test in the folder of its crate)",
            p.display()
        )),
        None => Ok(folders),
    }
}

/// What the name of a bench capture has after `ID.bench`, the first one there counts: either recording
/// opens the other too.
const ENDINGS: [&str; 2] = ["-A.pcapng", "-B.pcapng"];

/// The path of the bench capture ([`ENDINGS`]) of each scenario played in `folders`, by ID: in the last
/// folder where `ID/` has a capture or a `version`. A run that failed may have only the `version`, so
/// its path names no file: an earlier folder's capture does not stand in for it.
///
/// # Errors
/// A folder that cannot be read, named.
fn played(folders: &[PathBuf]) -> Result<BTreeMap<String, PathBuf>, String> {
    let mut out = BTreeMap::new();
    for dir in folders {
        let entries = fs::read_dir(dir).map_err(|err| format!("{}: {err}", dir.display()))?;
        for entry in entries {
            let entry = entry.map_err(|err| format!("{}: {err}", dir.display()))?;
            let id = entry.file_name().to_string_lossy().into_owned();
            let paths = ENDINGS.map(|end| entry.path().join(format!("{id}.bench{end}")));
            if let Some(capture) = paths.iter().find(|p| p.is_file()) {
                out.insert(id, capture.clone());
            } else if entry.path().join("version").is_file() {
                out.insert(id, paths[0].clone());
            }
        }
    }
    Ok(out)
}

/// Checks that scenario `e` was played as its version (the file `version` beside its bench capture
/// `capture`), that its traffic was right ([`traffic_was_right`]), then that the capture is there, and the
/// capture itself ([`check_capture`]).
fn check_played(e: &Entry, capture: &Path, judge: Judge<'_>) -> Result<(), String> {
    let path = capture.with_file_name("version");
    let version = fs::read_to_string(&path).map_err(|err| format!("{}: {err}", path.display()))?;
    if version.trim() != e.version.to_string() {
        return Err(format!(
            "{}: played as version {} ({}), the catalogue has version {}",
            e.id,
            version.trim(),
            path.display(),
            e.version
        ));
    }
    let at = format!("{} v{}", e.id, e.version);
    let f = e.scenario.frames().map_err(|err| format!("{at}: {err}"))?;
    traffic_was_right(e, &f, capture.parent().unwrap_or(Path::new("")))?;
    if !capture.is_file() {
        return Err(format!(
            "{}: no bench capture {}: the last run of it failed",
            e.id,
            capture.display()
        ));
    }
    check_capture(e, capture, judge)
}

/// Checks that the capture `capture` holds the frames of `e` as planned, that its ports counted the drops
/// that they have to, and what `judge` finds in it.
fn check_capture(e: &Entry, capture: &Path, judge: Judge<'_>) -> Result<(), String> {
    let at = format!("{} v{}", e.id, e.version);
    let f = e.scenario.frames().map_err(|err| format!("{at}: {err}"))?;
    let lined = Lined::open(capture, &f).map_err(|err| format!("{at}: {err}"))?;
    drops::check(&lined).map_err(|err| format!("{at}: {err}"))?;
    analyzer::check(e, &lined, judge, |net| drops::damaged(&lined, net))
}

/// The bench check's report over a catalogue.
#[derive(Default)]
struct BenchReport {
    /// IDs whose bench run shows what the scenario expects.
    passed: Vec<String>,
    /// Failure messages: a run of no scenario, one without a capture, or one that does not match.
    failed: Vec<String>,
    /// What was found for the scenarios waiting for a bench fact: reported, never failed.
    pending: Vec<String>,
    /// `ID: reason` of the scenarios the bench cannot play (`bench`): listed, never checked.
    synthetic_only: Vec<String>,
    /// IDs of the catalogue without a bench capture.
    missing: Vec<String>,
}

impl BenchReport {
    /// Whether the bench check passes.
    ///
    /// # Errors
    /// The report when a capture failed, and when none was compared: a wrong folder, or a run
    /// that captured nothing, proves nothing.
    fn verdict(&self) -> Result<(), String> {
        if !self.failed.is_empty() {
            return Err(self.text());
        }
        if self.passed.is_empty() && self.pending.is_empty() {
            return Err(format!("no bench capture was compared: {}", self.text()));
        }
        Ok(())
    }

    /// The report as text, one line per failure, pending and synthetic only scenario.
    fn text(&self) -> String {
        let mut s = format!(
            "{} passed, {} failed, {} pending bench, {} synthetic only, {} without a bench capture",
            self.passed.len(),
            self.failed.len(),
            self.pending.len(),
            self.synthetic_only.len(),
            self.missing.len()
        );
        for f in &self.failed {
            let _ = write!(s, "\nfailed {f}");
        }
        for p in &self.pending {
            let _ = write!(s, "\npending {p}");
        }
        for o in &self.synthetic_only {
            let _ = write!(s, "\nsynthetic only {o}");
        }
        if !self.missing.is_empty() {
            let _ = write!(s, "\nwithout a bench capture: {}", self.missing.join(", "));
        }
        s
    }
}

/// Checks the bench captures in the folders `value` of [`VAR`] names against `entries`, by what `judge`
/// finds in them; a scenario in a later folder replaces it from an earlier one. A scenario with `bench` is listed
/// as synthetic only, whatever the folders hold for it.
///
/// # Errors
/// As [`folders`] and [`played`].
fn bench_check(
    value: Option<&OsStr>,
    entries: &[Entry],
    judge: Judge<'_>,
) -> Result<BenchReport, String> {
    let played = played(&folders(value)?)?;
    let mut r = BenchReport::default();
    for id in played
        .keys()
        .filter(|id| entries.iter().all(|e| &e.id != *id))
    {
        r.failed
            .push(format!("{id}: no such scenario in the catalogue"));
    }
    for e in entries {
        if let Some(why) = &e.bench {
            r.synthetic_only.push(format!("{}: {why}", e.id));
            continue;
        }
        let Some(capture) = played.get(&e.id) else {
            r.missing.push(e.id.clone());
            continue;
        };
        let result = check_played(e, capture, judge);
        match (&e.pending_bench, result) {
            (None, Ok(())) => r.passed.push(e.id.clone()),
            (None, Err(m)) => r.failed.push(m),
            (Some(why), result) => {
                let what = result.err().unwrap_or_else(|| "passed".to_owned());
                r.pending
                    .push(format!("{} (pending bench: {why}): {what}", e.id));
            }
        }
    }
    Ok(r)
}

#[test]
#[ignore = "reads bench captures: SCOPE_BENCH_CAPTURES=/ABS/DIR[:/ABS/DIR...] SCOPE_REAL_ANALYZER=/ABS/scope-analyze cargo test -p scope-file --test scenarios -- --ignored --nocapture bench"]
fn bench_captures_show_the_faults() {
    let program = analyzer::program().unwrap_or_else(|err| panic!("{err}"));
    let judge = |_: &Entry, lined: &Lined<'_>, slot| analyzer::run_program(&program, lined, slot);
    let value = std::env::var_os(VAR);
    let r = bench_check(value.as_deref(), &catalogue(), &judge);
    let r = r.unwrap_or_else(|err| panic!("{err}"));
    println!("{}", r.text());
    r.verdict().unwrap_or_else(|err| panic!("{err}"));
}

#[cfg(test)]
mod tests;
