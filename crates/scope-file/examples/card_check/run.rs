// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The check of a recording.

use std::fs;

use crate::args::Options;
use crate::clocks;
use crate::figure;
use crate::matching::{Is, Matching};
use crate::recording::{Got, Recording, Totals};
use crate::report::Report;
use crate::sent::{AllSent, Sent};

/// First word of the recorder's set-up line.
const SET_UP_MARKER: &str = "softes664-capture/1 ";

/// Checks the recording that `o` names. The error is one of its inputs.
pub fn check(o: &Options) -> Result<Report, String> {
    let sent = AllSent::read(&o.sent)?;
    let config = match &o.config {
        Some(path) => {
            Some(fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?)
        }
        None => None,
    };
    let clocks = match &o.clocks {
        Some(c) => Some((clocks::read(&c.file)?, c)),
        None => None,
    };
    let recording = Recording::read(&o.recording)?;
    let mut report = Report::default();
    set_up(&mut report, &recording, config.as_deref());
    end(&mut report, &recording, o);
    let matching = Matching::new(&sent.frames, &recording.frames);
    frames(&mut report, &sent.frames, &recording.frames, &matching, o);
    stamps_rise(&mut report, &recording.frames);
    marks(&mut report, &recording, &matching, &sent, o);
    if let Some((readings, names)) = clocks {
        let pairs: Vec<figure::Pair> = matching
            .recorded
            .iter()
            .zip(&recording.frames)
            .filter_map(|(is, got)| match is {
                Is::Sent(s) => Some((&sent.frames[*s], got.stamp_ns)),
                _ => None,
            })
            .collect();
        figure::add(&mut report, &pairs, &readings, names)?;
    }
    Ok(report)
}

/// The set-up line: of mode adapter, of the card of the file and one of the lines of `config`.
fn set_up(report: &mut Report, recording: &Recording, config: Option<&str>) {
    report.figure_or_dash("card", recording.card.as_ref());
    report.figure_or_dash("set_up", recording.set_up.as_ref());
    // `softes664-capture/1 LINE agent=VERSION config_sha256=DIGEST`
    let line = recording
        .set_up
        .as_deref()
        .and_then(|s| s.strip_prefix(SET_UP_MARKER))
        .and_then(|s| s.split_once(" agent="))
        .map(|(line, _)| line);
    let Some(line) = line else {
        report.fail("the file has no set-up line of the recorder");
        return;
    };
    let mut words = line.split(' ');
    let card = words.next().and_then(|w| w.strip_prefix("card="));
    if card != recording.card.as_deref() {
        report.fail("the set-up line names another card than the file");
    }
    if words.next() != Some("mode=adapter") {
        report.fail("the set-up line does not name mode adapter");
    }
    if config.is_some_and(|c| !c.lines().any(|l| l == line)) {
        report.fail("the set-up line holds no line of the configuration file");
    }
}

/// How the recorder ended: its exit status, the end of the file and its totals.
fn end(report: &mut Report, recording: &Recording, o: &Options) {
    let totals = recording.totals;
    let of = |f: fn(&Totals) -> Option<u64>| totals.as_ref().and_then(f);
    let counts = [
        ("card_drops", of(|t| t.ifdrop), Some(0)),
        ("socket_drops", of(|t| t.osdrop), Some(0)),
        ("link_losses", of(|t| t.losses), Some(o.losses)),
        // Frames can be damaged at a loss of the link, and only then.
        (
            "damaged_frames",
            of(|t| t.damaged),
            (o.losses == 0).then_some(0),
        ),
    ];
    for (key, count, _) in counts {
        report.figure_or_dash(key, count);
    }
    if o.status != o.want_status {
        report.fail(format!(
            "the recorder ended with exit status {}, not {}",
            o.status, o.want_status
        ));
    }
    if let Some(e) = &recording.error {
        report.fail(format!("the file is damaged: {e}"));
    }
    if o.want_status != 0 {
        if totals.is_some() {
            report.fail("the file has a statistics block, though the recorder gave up");
        }
        return;
    }
    if !recording.whole {
        report.fail("the file is not whole: it does not end with its statistics block");
    }
    if totals.is_some() {
        for (key, count, want) in counts {
            let good = count.is_some() && (want.is_none() || count == want);
            if !good {
                let count = count.map_or("unknown".into(), |n| n.to_string());
                let want = want.map_or("a number".into(), |n| n.to_string());
                report.fail(format!("{key}: {count}, not {want}"));
            }
        }
    }
}

/// Every frame sent is there once and in order, and nothing else is.
fn frames(report: &mut Report, sent: &[Sent], got: &[Got], matching: &Matching, o: &Options) {
    let numbers = |of: fn(&Is) -> bool| -> Vec<usize> {
        let which = matching.recorded.iter().enumerate();
        which.filter(|(_, is)| of(is)).map(|(r, _)| r).collect()
    };
    let (outside, missing) = not_found(sent, matching, o);
    report.figure("frames_sent", sent.len());
    report.figure("frames_recorded", got.len());
    let matched = numbers(|is| matches!(is, Is::Sent(_))).len();
    report.figure("frames_matched", matched);
    report.figure("frames_outside", outside);
    report.figure("frames_missing", missing.len());
    if let Some(&first) = missing.first() {
        report.fail(format!(
            "{} frames sent are missing, the first with the launch time {}",
            missing.len(),
            sent[first].launch_ns
        ));
    }
    for (key, what, found) in [
        (
            "frames_twice",
            "are there twice",
            numbers(|is| *is == Is::Twice),
        ),
        (
            "frames_changed",
            "have other bytes than sent",
            numbers(|is| matches!(is, Is::Changed(_))),
        ),
        (
            "frames_foreign",
            "were not sent",
            numbers(|is| *is == Is::Foreign),
        ),
        (
            "frames_out_of_order",
            "are out of order",
            numbers(|is| matches!(is, Is::OutOfOrder(_))),
        ),
    ] {
        report.figure(key, found.len());
        if let Some(first) = found.first() {
            report.fail(format!(
                "{} frames of the file {what}, the first is its frame {}",
                found.len(),
                first + 1
            ));
        }
    }
}

/// The frames sent that are not in the file: how many of them `--from` and `--until` allow, and the
/// others. Allowed are, with no frame before them in the file, those launched before `--from`, and,
/// with none after them, those launched after `--until`.
fn not_found(sent: &[Sent], matching: &Matching, o: &Options) -> (usize, Vec<usize>) {
    let found = &matching.found;
    let first = found.iter().position(|&f| f).unwrap_or(found.len());
    let last = found.iter().rposition(|&f| f);
    let allowed = |i: usize| {
        let launch = sent[i].launch_ns;
        (i < first && o.from.is_some_and(|t| launch < t))
            || (last.is_none_or(|l| i > l) && o.until.is_some_and(|t| launch > t))
    };
    let all: Vec<usize> = (0..sent.len()).filter(|&i| !found[i]).collect();
    let missing: Vec<usize> = all.iter().copied().filter(|&i| !allowed(i)).collect();
    (all.len() - missing.len(), missing)
}

fn stamps_rise(report: &mut Report, got: &[Got]) {
    let falls = |w: &[Got]| w[1].stamp_ns <= w[0].stamp_ns;
    let n = got.windows(2).filter(|w| falls(w)).count();
    if let Some(first) = got.windows(2).position(falls) {
        report.fail(format!(
            "{n} stamps do not rise, the first is that of frame {} of the file",
            first + 2
        ));
    }
}

/// The marks after a loss of the link.
fn marks(
    report: &mut Report,
    recording: &Recording,
    matching: &Matching,
    sent: &AllSent,
    o: &Options,
) {
    for (r, losses) in &recording.marks {
        report.figure("mark", format!("{} {losses}", r + 1));
    }
    let marked: u64 = recording.marks.iter().map(|m| m.1).sum();
    if marked > o.losses {
        report.fail(format!(
            "the marks tell of {marked} losses of the link, not of {}",
            o.losses
        ));
    }
    let Some(k) = o.mark else { return };
    let place = match recording.marks[..] {
        [(r, losses)] if losses == o.losses => Some(matching.recorded[r]),
        _ => None,
    };
    if place != Some(Is::Sent(sent.starts[k - 1])) {
        report.fail(format!(
            "no single mark of {} losses at the first frame of sending {k}",
            o.losses
        ));
    }
}
