// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! Captures with marks changed at random (TOR-TXCAP-012) on the kit's table of the largest J, on
//! which a step without a failure can be long enough to hide a frame (TOR-TXCAP-109), so a run may
//! end in any way.

use std::collections::BTreeMap;
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use scope_decode::table::Table;

use super::*;
use crate::checks::testkit::Random;

/// How long one run may take.
const DEADLINE: Duration = Duration::from_secs(10);

/// The records of six periods of 131 frames that are lost, a mark on the record after each.
const LOST: [Range<usize>; 2] = [270..275, 420..480];

/// The kit's table of the largest J, the records of a capture of it and the losses marked on them,
/// each by the index of its record. The records of [`LOST`] are gone and the capture is changed 1
/// to 3 times as `seed` gives: some frames late by about J, all from one on, a frame gone without a
/// mark, a mark more, a mark gone, another sequence number, a frame of no VL, or a frame too early.
pub(super) fn changed(seed: u64) -> (Table, Vec<Rec>, Vec<(usize, u32)>) {
    let t = testkit::sample_most_jitter();
    let mut random = Random(seed);
    let all = testkit::recs(&testkit::run(&t, 6));
    // Each record with the losses marked on it.
    let mut recs: Vec<(Rec, u32)> = all.into_iter().map(|rec| (rec, 0)).collect();
    for lost in LOST.iter().rev() {
        recs[lost.end].1 = u32::try_from(lost.len()).unwrap();
        recs.drain(lost.clone());
    }
    for _ in 0..=random.below(3) {
        let at = usize::try_from(random.below(u32::try_from(recs.len()).unwrap())).unwrap();
        let end = recs
            .len()
            .min(at + 1 + usize::try_from(random.below(40)).unwrap());
        // Up to a little above Ls, 504 003 ns, often close enough to it for 109.
        let late_ns = 485_000 + i64::from(random.below(20_001));
        match random.below(10) {
            0 | 1 => recs[at..end]
                .iter_mut()
                .for_each(|r| r.0.stamp_ns += late_ns),
            2 | 3 => recs[at..].iter_mut().for_each(|r| r.0.stamp_ns += late_ns),
            4 => {
                recs.remove(at);
            }
            5 => recs[at].1 += 1,
            6 => {
                if let Some(marked) = recs.iter_mut().find(|r| r.1 > 0) {
                    marked.1 = 0;
                }
            }
            7 => *recs[at].0.data.last_mut().unwrap() ^= 1,
            8 => recs[at].0.data[5] = 0x99,
            _ => recs[at].0.stamp_ns -= 2 * late_ns,
        }
    }
    let marks: Vec<(usize, u32)> = recs.iter().map(|r| r.1).enumerate().collect();
    let marks: Vec<(usize, u32)> = marks.into_iter().filter(|mark| mark.1 > 0).collect();
    (t, recs.into_iter().map(|r| r.0).collect(), marks)
}

/// The output lines and the status of the run on `setup`, which must end within [`DEADLINE`]; a
/// panic of it is one of the test, which names its `seed`.
pub(super) fn run_in_time(seed: u64, setup: Setup) -> (Vec<String>, u8) {
    let (send, receive) = mpsc::channel();
    thread::spawn(move || {
        let _ = send.send(setup.run());
    });
    let ran = receive.recv_timeout(DEADLINE);
    ran.unwrap_or_else(|e| panic!("seed {seed}: {e}"))
}

/// How the run of `seed` with the output `lines` ended, its form checked against `status`: one
/// `ERROR` line after the identification, or `PASS` without and `FAIL` with failure lines.
fn end_of(seed: u64, lines: &[String], status: u8) -> &'static str {
    assert_eq!(lines[1..=N_IDENT.len()], N_IDENT, "seed {seed}: {lines:?}");
    let count = |start: &str| lines.iter().filter(|l| l.starts_with(start)).count();
    let last = lines.last().unwrap().as_str();
    match last {
        "PASS" => {
            let found = (status, count("FAIL"), count("ERROR"));
            assert_eq!(found, (0, 0, 0), "seed {seed}: {lines:?}");
            "PASS"
        }
        "FAIL" => {
            assert_eq!((status, count("ERROR")), (1, 0), "seed {seed}: {lines:?}");
            assert!(count("FAIL ") > 0, "seed {seed}: {lines:?}");
            if lines.iter().any(|l| l.ends_with(" entries=none")) {
                "not placed"
            } else if count("FAIL TOR-TXCAP-050 ") > 0 {
                "no placement fits"
            } else if ["077", "094", "095"]
                .iter()
                .any(|uid| count(&format!("FAIL TOR-TXCAP-{uid} ")) > 0)
            {
                "077, 094 or 095 without 050"
            } else {
                "another check alone"
            }
        }
        _ => {
            let found = (status, lines.len());
            assert_eq!(found, (2, 2 + N_IDENT.len()), "seed {seed}: {lines:?}");
            let hidden = "ERROR the step from frame ";
            assert!(last.starts_with("ERROR "), "seed {seed}: {lines:?}");
            if last.starts_with(hidden) {
                "109"
            } else {
                "input error"
            }
        }
    }
}

/// The ends of [`end_of`], each with the least number of the seeds that must reach it.
const ENDS: [(&str, u32); 7] = [
    ("109", 6),
    ("PASS", 7),
    ("input error", 13),
    ("not placed", 18),
    ("no placement fits", 40),
    ("077, 094 or 095 without 050", 4),
    ("another check alone", 10),
];

/// Verifies TOR-TXCAP-012, 109: every run on a changed capture with marks ends in form, and each of
/// [`ENDS`] is reached as often as it says.
#[test]
fn tor_txcap_012_109_changed_captures_with_marks_reach_each_end() {
    let mut counts: BTreeMap<&str, u32> = BTreeMap::new();
    for seed in 1..=200 {
        let (t, recs, marks) = changed(seed);
        let file = testkit::marked_file(&recs, &marks);
        let setup = Setup::n().table(&testkit::encode(&t)).capture(&file);
        let (lines, status) = run_in_time(seed, setup);
        *counts.entry(end_of(seed, &lines, status)).or_default() += 1;
    }
    for (end, least) in ENDS {
        let count = counts.get(end).copied().unwrap_or_default();
        assert!(
            count >= least,
            "{end}: {count} of at least {least}, {counts:?}"
        );
    }
}
