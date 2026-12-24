// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The per-scenario run: each scenario's capture checked against its `scope` and traced to its
//! own faults, and the report over the catalogue.

use super::*;
use trace::{Outcome, trace};

/// Checks that each fault of `e` changes the frames or the table the faults before it left.
fn every_fault_acts(e: &Entry) -> Result<(), String> {
    let mut s = e.scenario.clone();
    let faults = std::mem::take(&mut s.faults);
    let mut before = s.frames().map_err(|err| err.to_string())?;
    for (i, f) in faults.iter().enumerate() {
        s.faults.push(*f);
        let after = s.frames().map_err(|err| err.to_string())?;
        let touches = after.touched.iter().any(|t| t.fault == i);
        let vl_networks = matches!(f, Fault::VlNetworks { .. });
        if (&after.planned, &after.table) == (&before.planned, &before.table)
            || !(touches || vl_networks)
        {
            return Err(format!("faults[{i}] does nothing: {f:?}"));
        }
        before = after;
    }
    Ok(())
}

/// Runs scope on the synthetic capture of `e` with frames `f` and traces its warnings to the
/// frames `touched` names.
fn outcome(dir: &Path, e: &Entry, f: &scenario::Frames, touched: &[Touched]) -> Outcome {
    trace(&open_capture(dir, e, f), f, touched)
}

/// Checks scenario `e` with the frames a fault touched taken from `touched_by`: `Err` names the
/// ID, version, expected and actual counts and every warning.
pub(super) fn check_with(e: &Entry, touched_by: &Entry) -> Result<(), String> {
    let dir = tempfile::tempdir().unwrap();
    let f = e
        .scenario
        .frames()
        .map_err(|err| format!("{} v{}: {err}", e.id, e.version))?;
    every_fault_acts(e).map_err(|err| format!("{} v{}: {err}", e.id, e.version))?;
    let touched = touched_by.scenario.frames().unwrap().touched;
    let o = outcome(dir.path(), e, &f, &touched);
    let expected = e.scope.clone().unwrap_or_default();
    if o.counts == expected && o.stray == 0 {
        return Ok(());
    }
    let mut msg = format!(
        "{} v{}: expected {expected:?}, actual {:?}",
        e.id, e.version, o.counts
    );
    if o.stray > 0 {
        let _ = write!(msg, "; not explained by the fault: {}", o.stray);
    }
    for l in &o.lines {
        let _ = write!(msg, "\n    {l}");
    }
    Err(msg)
}

/// Checks scenario `e` against its own faults.
pub(super) fn check(e: &Entry) -> Result<(), String> {
    check_with(e, e)
}

/// The oracle's report over a catalogue.
#[derive(Default)]
struct Report {
    /// IDs that passed.
    passed: Vec<String>,
    /// `(ID, reason)` of the scenarios waiting for a bench fact or without a `scope`; one with a
    /// `scope` is still checked on its synthetic capture, its failure among `failed`.
    skipped: Vec<(String, String)>,
    /// Failure messages ([`check`]).
    failed: Vec<String>,
}

impl Report {
    /// The report as text, one line per skipped and failed scenario.
    fn text(&self) -> String {
        let mut s = format!(
            "{} passed, {} skipped, {} failed",
            self.passed.len(),
            self.skipped.len(),
            self.failed.len()
        );
        for (id, why) in &self.skipped {
            let _ = write!(s, "\nskipped {id}: {why}");
        }
        for f in &self.failed {
            let _ = write!(s, "\nfailed {f}");
        }
        s
    }
}

/// Why the oracle skips `e`: it waits for a bench fact, or it has no `scope` (synthetic only,
/// with no expectation yet); `None` when it is checked.
fn skip_reason(e: &Entry) -> Option<String> {
    if let Some(why) = &e.pending_bench {
        return Some(format!("pending bench: {why}"));
    }
    // The loader takes a scenario without a `scope` only with one of the two keys.
    let why = e.bench.as_deref().unwrap_or_default();
    e.scope
        .is_none()
        .then(|| format!("no scope; synthetic only: {why}"))
}

/// Runs the oracle over `entries`; a scenario with `pending_bench` or without a `scope` is listed
/// as skipped, its synthetic capture still checked when it has a `scope`. A scenario with `bench`
/// and a `scope` is checked as any other.
fn oracle(entries: &[Entry]) -> Report {
    let mut r = Report::default();
    for e in entries {
        if let Some(why) = skip_reason(e) {
            r.skipped.push((e.id.clone(), why));
            if e.scope.is_some()
                && let Err(m) = check(e)
            {
                r.failed.push(m);
            }
            continue;
        }
        match check(e) {
            Ok(()) => r.passed.push(e.id.clone()),
            Err(m) => r.failed.push(m),
        }
    }
    r
}

#[test]
fn every_scenario_shows_its_warnings() {
    let entries = catalogue();
    let r = oracle(&entries);
    println!("{}", r.text());
    assert!(r.failed.is_empty(), "{}", r.text());
    assert_eq!(r.passed.len() + r.skipped.len(), entries.len());
    let unchecked: Vec<&str> = entries
        .iter()
        .filter(|e| e.pending_bench.is_some() || e.scope.is_none())
        .map(|e| e.id.as_str())
        .collect();
    let skipped: Vec<&str> = r.skipped.iter().map(|(id, _)| id.as_str()).collect();
    assert_eq!(skipped, unchecked);
}

#[test]
fn pending_and_unscoped_scenarios_are_reported_as_skipped() {
    let mut pending = by_id("FS-26");
    pending.pending_bench = Some("a bench fact".to_owned());
    let mut scoped = by_id("FS-02");
    scoped.bench = Some("the card cannot send it".to_owned());
    let mut unscoped = by_id("FS-25");
    unscoped.scope = None;
    let entries = [by_id("FS-01"), unscoped, pending, scoped];
    let r = oracle(&entries);
    assert_eq!(r.passed, vec!["FS-01", "FS-02"]);
    let skipped: Vec<&str> = r.skipped.iter().map(|(id, _)| id.as_str()).collect();
    assert_eq!(skipped, vec!["FS-25", "FS-26"]);
    let text = r.text();
    assert!(
        text.contains("skipped FS-25: no scope; synthetic only: "),
        "{text}"
    );
    assert!(
        text.contains("skipped FS-26: pending bench: a bench fact"),
        "{text}"
    );
}

#[test]
fn a_wrong_expectation_fails() {
    let mut e = by_id("FS-02");
    e.scope = Some(BTreeMap::new());
    let err = check(&e).unwrap_err();
    assert!(err.starts_with("FS-02 v1: expected {}"), "{err}");
    assert!(err.contains("\"copy_missing\": 1"), "{err}");
}

#[test]
fn a_fault_that_does_nothing_fails() {
    // FS-30's destination set to the one the frame already has
    let e = with_faults(
        "FS-30",
        vec![Fault::IpDst {
            net: Nets::A,
            vl: 17,
            nth: 20,
            value: [224, 224, 0, 17],
        }],
    );
    let err = check(&e).unwrap_err();
    assert!(err.contains("faults[0] does nothing"), "{err}");
}

#[test]
fn a_pending_scenario_with_a_scope_is_checked() {
    let mut e = by_id("FS-26");
    e.pending_bench = Some("a bench fact".to_owned());
    e.scope = Some(BTreeMap::new());
    let r = oracle(&[e]);
    assert_eq!(r.skipped.len(), 1);
    assert_eq!(r.failed.len(), 1, "{}", r.text());
}
