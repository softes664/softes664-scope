// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The bench check: scope's warnings on a bench capture of a scenario against its warnings on the
//! scenario's synthetic capture, each warning named by the planned frame or slot it names. The
//! oracle traces the synthetic run, so equal warnings carry that trace over to the bench run. A
//! frame planned with a wrong FCS is in neither capture: the sender's log must show it was sent, and
//! the port that got it must have counted a drop, the one difference to the synthetic run.
//!
//! The ignored test [`bench_captures_match_the_synthetic_runs`] reads the folders
//! `SCOPE_BENCH_CAPTURES` names, as `tools/scenario-bench.sh` writes them:
//! `ID/ID.bench.scope.pcapng`, `ID/version` and the sender's logs `ID/ID.A.txs.log` and
//! `ID/ID.B.txs.log` per scenario played. The paths are absolute: cargo
//! runs the test in the folder of this crate.

use std::ffi::OsStr;
use std::fs;

use scope_core::model::RawChannel;

use super::*;
use line_up::line_up_bench;
use sender_log::bad_fcs_frames_sent;
use trace::{Target, describe, line_up, sent_on, target};

mod drops;
mod line_up;
mod sender_log;

/// The variable naming the folders of bench captures.
const VAR: &str = "SCOPE_BENCH_CAPTURES";

/// The first bytes of the destination MAC of every frame a scenario sends: the constant field of the
/// catalogue's table.
const VL_DESTINATION: [u8; 4] = [3, 0, 0, 0];

/// A planned frame as the bench check names it: network, VL, SN and planned time.
type FrameId = (Net, u16, u8, i64);

/// The [`FrameId`] of `p`.
fn frame_id(p: &Planned) -> FrameId {
    (p.net, p.vl, p.sn(), p.t_ns)
}

/// What a warning names, as two runs of one scenario are compared.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
enum Named {
    /// A frame.
    Frame(FrameId),
    /// The two copies a `copy_skew` or `copy_sn_differs` names, the only frame warnings that name
    /// another copy, in either order (the lesser first): scope puts it on the later copy, and on
    /// A when they tie, so a real run's jitter may move it to the other copy with nothing else
    /// changed.
    Pair(FrameId, FrameId),
    /// An empty slot: network, VL, planned time, and the copy a `copy_missing` names.
    Slot(Net, u16, i64, Option<FrameId>),
    /// No frame or slot.
    Nothing,
}

/// A warning's identity: its key and what it names.
type Identity = (&'static str, Named);

/// What a warning whose target is `t` names.
fn named(t: Target<'_>) -> Named {
    match t {
        Target::Frame { p, other: None, .. } => Named::Frame(frame_id(p)),
        Target::Frame {
            p, other: Some(o), ..
        } => {
            let (p, o) = (frame_id(p), frame_id(o));
            Named::Pair(p.min(o), p.max(o))
        }
        Target::Slot {
            net, vl, at, other, ..
        } => Named::Slot(net, vl, at, other.map(|(o, _)| frame_id(o))),
        Target::None | Target::Unnamed => Named::Nothing,
    }
}

/// The identity of each warning of `run`, whose channels carry the frames `planned`, with its
/// line ([`describe`]).
fn identities(run: &Run, planned: &[Vec<&Planned>]) -> Vec<(Identity, String)> {
    let sent: Vec<&Planned> = planned.iter().flatten().copied().collect();
    let starts = trace::Starts::new(planned, run.table.as_ref());
    run.warnings
        .iter()
        .map(|w| {
            let t = target(run, planned, &sent, &starts, w);
            ((w.kind.key(), named(t)), describe(w, t, None))
        })
        .collect()
}

/// The warnings found on one side only, as multisets of identities: `bench only: LINE` and
/// `synthetic only: LINE`.
fn differences(bench: Vec<(Identity, String)>, synth: Vec<(Identity, String)>) -> Vec<String> {
    let mut sides: BTreeMap<Identity, [Vec<String>; 2]> = BTreeMap::new();
    for (side, list) in [bench, synth].into_iter().enumerate() {
        for (id, line) in list {
            sides.entry(id).or_default()[side].push(line);
        }
    }
    let mut out = Vec::new();
    for [b, s] in sides.into_values() {
        let n = b.len().min(s.len());
        out.extend(b[n..].iter().map(|l| format!("bench only: {l}")));
        out.extend(s[n..].iter().map(|l| format!("synthetic only: {l}")));
    }
    out
}

/// Compares bench run `bench` of scenario `e` with the run of its synthetic capture. The drops that
/// its damaged frames give are expected ([`drops::take_planned`]).
///
/// # Errors
/// Names the scenario and the line-up's failure, or each warning found on one side only and each
/// port without an expected drop.
fn compare(e: &Entry, bench: &Run) -> Result<(), String> {
    let at = format!("{} v{}", e.id, e.version);
    let f = e.scenario.frames().map_err(|err| format!("{at}: {err}"))?;
    let lined = line_up_bench(bench, &f.planned).map_err(|err| format!("{at}: {err}"))?;
    let dir = tempfile::tempdir().unwrap();
    let synth = open_capture(dir.path(), e, &f);
    let mut found = identities(bench, &lined);
    let none =
        drops::take_planned(bench, &f.planned, &mut found).map_err(|err| format!("{at}: {err}"))?;
    let mut diff = differences(
        found,
        identities(&synth, &line_up(&synth, &f.planned).planned),
    );
    diff.extend(none);
    if diff.is_empty() {
        return Ok(());
    }
    let mut msg = format!("{at}: warnings differ");
    for l in &diff {
        let _ = write!(msg, "\n    {l}");
    }
    Err(msg)
}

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

/// The path of the bench capture of each scenario played in `folders`, by ID:
/// `ID/ID.bench.scope.pcapng` of the last folder where `ID/` has a capture or a `version`. A run
/// that failed has only the `version`, so its path names no file: an earlier folder's capture
/// does not stand in for it.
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
            let capture = entry.path().join(format!("{id}.bench.scope.pcapng"));
            if capture.is_file() || capture.with_file_name("version").is_file() {
                out.insert(id, capture);
            }
        }
    }
    Ok(out)
}

/// Checks that the bench capture `capture` of scenario `e` is there, was played as its version
/// (the file `version` beside it), that the sender sent the frames no capture shows
/// ([`bad_fcs_frames_sent`]) and that its run equals the synthetic one ([`compare`]).
fn check_played(e: &Entry, capture: &Path) -> Result<(), String> {
    if !capture.is_file() {
        return Err(format!(
            "{}: no bench capture {}: the last run of it failed",
            e.id,
            capture.display()
        ));
    }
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
    bad_fcs_frames_sent(e, capture)?;
    let mut source =
        scope_file::open::read(capture).map_err(|err| format!("{}: {err}", capture.display()))?;
    source.channels.iter_mut().for_each(leave_out_others);
    compare(e, &source.into_run())
}

/// Takes the frames out of `channel` whose destination does not begin with [`VL_DESTINATION`]: the
/// agent records whatever reaches the port, and no schedule holds them.
fn leave_out_others(channel: &mut RawChannel) {
    let mut kept = RawChannel {
        mac: channel.mac,
        clock: channel.clock,
        ..RawChannel::new(&channel.iface, channel.net)
    };
    for (&stamp, range) in channel.stamps.iter().zip(&channel.ranges) {
        let frame = &channel.data[range.clone()];
        if frame.starts_with(&VL_DESTINATION) {
            kept.push(stamp, frame);
        }
    }
    *channel = kept;
}

/// The bench check's report over a catalogue.
#[derive(Default)]
struct BenchReport {
    /// IDs whose bench run equals the synthetic one.
    equal: Vec<String>,
    /// Failure messages: a run of no scenario, one without a capture, or one that does not match.
    failed: Vec<String>,
    /// Results of the scenarios waiting for a bench fact: reported, never failed.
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
        if self.equal.is_empty() && self.pending.is_empty() {
            return Err(format!("no bench capture was compared: {}", self.text()));
        }
        Ok(())
    }

    /// The report as text, one line per failure, pending and synthetic only scenario.
    fn text(&self) -> String {
        let mut s = format!(
            "{} equal, {} failed, {} pending bench, {} synthetic only, {} without a bench capture",
            self.equal.len(),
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

/// Checks the bench captures in the folders `value` of [`VAR`] names against `entries`; a
/// scenario in a later folder replaces it from an earlier one. A scenario with `bench` is listed
/// as synthetic only, whatever the folders hold for it.
///
/// # Errors
/// As [`folders`] and [`played`].
fn bench_check(value: Option<&OsStr>, entries: &[Entry]) -> Result<BenchReport, String> {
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
        let result = check_played(e, capture);
        match (&e.pending_bench, result) {
            (None, Ok(())) => r.equal.push(e.id.clone()),
            (None, Err(m)) => r.failed.push(m),
            (Some(why), result) => {
                let what = result.err().unwrap_or_else(|| "equal".to_owned());
                r.pending
                    .push(format!("{} (pending bench: {why}): {what}", e.id));
            }
        }
    }
    Ok(r)
}

#[test]
#[ignore = "reads bench captures: SCOPE_BENCH_CAPTURES=/ABS/DIR[:/ABS/DIR...] cargo test -p scope-file --test scenarios -- --ignored --nocapture bench"]
fn bench_captures_match_the_synthetic_runs() {
    let value = std::env::var_os(VAR);
    let r = bench_check(value.as_deref(), &catalogue()).unwrap_or_else(|err| panic!("{err}"));
    println!("{}", r.text());
    r.verdict().unwrap_or_else(|err| panic!("{err}"));
}

#[cfg(test)]
mod tests;
