// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The bounds of a count by hand.

use super::*;

const MS: i64 = 1_000_000;
/// The raw time 0 of the files.
const BEGIN: i64 = 7_000 * MS;

/// Frames at `times`, in ns.
fn frames(times: &[u64]) -> Vec<Frame> {
    let frame = |t_ns: &u64| Frame {
        t_ns: *t_ns,
        bytes: vec![0; 60],
        bad_fcs: false,
    };
    times.iter().map(frame).collect()
}

/// A reading that took from `before` to `after`, from the time 0 of the files on.
fn reading(before: i64, after: i64) -> Reading {
    Reading {
        before_ns: BEGIN + before,
        after_ns: BEGIN + after,
        ..Reading::default()
    }
}

#[test]
fn a_part_counts_from_its_first_reading() {
    let at = |sent| Reading {
        sent,
        ..Reading::default()
    };
    let mut part = Part::new(at(40));
    assert_eq!((part.sent(), part.loss), (0, None));
    part.last = at(47);
    assert_eq!(part.sent(), 7);
    part.last = at(39);
    assert_eq!(part.sent(), 0);
}

/// 2 ms after its time a frame has to be counted; up to 20 us before it, it may be.
#[test]
fn the_bounds_go_by_the_two_times_of_a_reading() {
    let frames = frames(&[10_000_000]);
    let bounds = |before, after| {
        let mut tally = Tally::from(0);
        tally.bounds(&reading(before, after), BEGIN, &frames, |_| true, |_| true)
    };
    let early = 10 * MS - 20_000;
    assert_eq!(bounds(0, early - 1), 0..=0);
    assert_eq!(bounds(0, early), 0..=1);
    assert_eq!(bounds(12 * MS - 1, 12 * MS), 0..=1);
    assert_eq!(bounds(12 * MS, 12 * MS), 1..=1);
    // Held up for 48 ms before the card is read.
    assert_eq!(bounds(0, 48 * MS), 0..=1);
}

/// One that was handed over too late may be counted, one that was not handed over is not.
#[test]
fn the_bounds_go_by_what_became_of_a_frame() {
    let frames = frames(&[0, 1_000, 2_000, 3_000]);
    let mut tally = Tally::from(0);
    let late = |place| place != 1 && place != 2;
    let handed = |place| place != 2;
    let bounds = tally.bounds(&reading(5 * MS, 5 * MS), BEGIN, &frames, late, handed);
    assert_eq!(bounds, 2..=3);
}

/// Each reading goes on where the one before has ended, and not beyond the frames that are dealt with. A part begins
/// with its first frame.
#[test]
fn the_bounds_grow_with_the_readings() {
    let times: Vec<u64> = (0..100).map(|n| n * 1_000_000).collect();
    let frames = frames(&times);
    let mut tally = Tally::from(10);
    for (ms, dealt_with, bounds) in [
        (0, 0, 0..=0),
        (5, 50, 0..=0),
        (12, 50, 1..=3),
        (30, 25, 15..=15),
        (30, 50, 19..=21),
        (31, 50, 20..=22),
        (200, 100, 90..=90),
    ] {
        let at = reading(ms * MS, ms * MS);
        let frames = &frames[..dealt_with];
        let found = tally.bounds(&at, BEGIN, frames, |_| true, |_| true);
        assert_eq!(found, bounds, "{ms} ms, {dealt_with}");
    }
}
