// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The gaps of a capture with its link lost (122) and which frames lie beside one (132).

use super::kit::A_ONLY;
use super::*;
use crate::checks::testkit::Random;
use crate::compare::gaps::{Edge, Gap, first_beside};

/// The time from one record of [`recording`] to the next, ns.
const STEP_NS: i64 = 1_000_000;

/// A recording of network A with a record for each word of `records`: `e` a frame to compare, `o`
/// one of the ES on a VL of network A only, `x` one of another sender, each with the number of
/// losses marked on it, if any.
fn recording(records: &str) -> Recording {
    let [mut r, _] = around();
    for (at, word) in (0..).zip(records.split_whitespace()) {
        let (sender, losses) = word.split_at(1);
        let data = match sender {
            "e" => frame(Net::A, 0),
            "o" => frame(Net::A, A_ONLY),
            _ => frame(Net::B, 0),
        };
        if !losses.is_empty() {
            r.marks.push((r.frames.len(), losses.parse().unwrap()));
        }
        r = r.with(MIDDLE_NS + at * STEP_NS, &data);
    }
    r
}

/// The gaps of the recording `a`, each as the places in it of the records before and after it.
fn gaps_of(a: Recording) -> Vec<(Option<i128>, Option<i128>)> {
    let [_, b] = around();
    let gaps = Pair::of(a, b).with(|table, a, b| {
        let (_, [side, other]) = sides(table, a, b).unwrap();
        assert_eq!(other.gaps, []);
        side.gaps
    });
    let place = |e: Edge| {
        let Interval { low_ns, high_ns } = e.interval;
        assert_eq!(low_ns, high_ns);
        let place = (low_ns - i128::from(MIDDLE_NS)) / i128::from(STEP_NS);
        assert_eq!(i128::from(e.record), place + 1);
        place
    };
    let gaps = gaps.iter();
    gaps.map(|g| (g.before.map(place), g.after.map(place)))
        .collect()
}

#[test]
fn tor_txcap_122_losses_make_a_gap_between_the_frames_of_the_es_around_them() {
    let between = |g, h| vec![(Some(g), Some(h))];
    let first = |h| vec![(None, Some(h))];
    let last = |g| vec![(Some(g), None)];
    for (records, losses_behind, want) in [
        ("e e e", 0, vec![]),
        // On the frame behind the gap, on another record in it, on both.
        ("e e2 e", 0, between(0, 1)),
        ("e x1 e e", 0, between(0, 2)),
        ("e x1 x e3 e", 0, between(0, 3)),
        // On the record before the frame of the ES in front.
        ("x1 e e", 0, first(1)),
        ("e e x1 e e", 0, between(1, 3)),
        // Before the first frame and after the last one.
        ("e1 e", 0, first(0)),
        ("e", 1, last(0)),
        ("e e x", 1, last(1)),
        ("e e x1", 0, last(1)),
        ("e e x1", 4, last(1)),
        // A frame of a VL of one network ends a gap.
        ("e o1 e", 0, between(0, 1)),
        ("e1 o1 e", 0, vec![(None, Some(0)), (Some(0), Some(1))]),
        // Every place at once.
        (
            "x1 e e1 e e1 x1",
            0,
            vec![
                (None, Some(1)),
                (Some(1), Some(2)),
                (Some(3), Some(4)),
                (Some(4), None),
            ],
        ),
        // No frame of the ES.
        ("", 0, vec![]),
        ("x x", 0, vec![]),
        ("", 1, vec![(None, None)]),
        ("x x1", 0, vec![(None, None)]),
    ] {
        let mut a = recording(records);
        a.losses_behind = losses_behind;
        assert_eq!(gaps_of(a), want, "{records:?} {losses_behind}");
    }
}

#[test]
fn tor_txcap_122_a_link_down_at_the_first_reading_makes_the_first_gap_only() {
    // The readings of a recording are one before its records, one with each and one behind them.
    for (records, down, want) in [
        ("e e", 0, vec![(None, Some(0))]),
        ("x e e", 0, vec![(None, Some(1))]),
        ("e2 e", 0, vec![(None, Some(0))]),
        ("e e1", 0, vec![(None, Some(0)), (Some(0), Some(1))]),
        ("", 0, vec![(None, None)]),
        ("x", 0, vec![(None, None)]),
        ("e e", 1, vec![]),
        ("e e", 2, vec![]),
        ("e e", 3, vec![]),
        ("x", 1, vec![]),
    ] {
        let mut a = recording(records);
        a.down = vec![down];
        assert_eq!(gaps_of(a), want, "{records:?} {down}");
    }
}

/// Verifies TOR-TXCAP-121, 122, 132: a capture without a frame of the ES excuses all of the other
/// one when its link was lost, and none when it was not.
#[test]
fn tor_txcap_122_132_a_capture_without_a_frame_is_one_gap() {
    let [_, b] = around();
    let pair = Pair::of(recording("e x e e"), b);
    let start = |record| format!("FAIL TOR-TXCAP-121 frame A {record} ");
    let lines = [1, 3, 4].map(start);
    fail_at(&pair, &lines.each_ref().map(String::as_str));
    let mut lost = pair.clone();
    lost.b.losses_behind = 1;
    fail_at(&lost, &[]);
    let mut down = pair;
    down.b.down = vec![0];
    fail_at(&down, &[]);
}

/// Verifies TOR-TXCAP-132: the ends of the host times count that leave the frame beside the gap the
/// longest.
#[test]
fn tor_txcap_132_a_frame_lies_beside_a_gap_up_to_the_limits_at_both_ends() {
    let on_time = (MIDDLE_NS, MIDDLE_NS + 100);
    let [a, b] = around();
    let a = a.within(on_time, &frame(Net::A, 0));
    let line = "FAIL TOR-TXCAP-121 frame A 1 ";
    for (beyond_ns, want) in [(0, &[][..]), (1, &[line])] {
        // The gap behind the last frame of B, then the one before its first.
        let from = on_time.1 + APART_NS + beyond_ns;
        let mut behind = b.clone().within((from, from + 50), &frame(Net::B, B_ONLY));
        behind.losses_behind = 1;
        fail_at(&Pair::of(a.clone(), behind), want);
        let to = on_time.0 - APART_NS - beyond_ns;
        let mut before = b.clone().within((to - 50, to), &frame(Net::B, B_ONLY));
        before.marks = vec![(0, 1)];
        fail_at(&Pair::of(a.clone(), before), want);
    }
}

/// A gap between two frames at the host times `before` and `after`, ns.
fn gap(before: Option<i64>, after: Option<i64>) -> Gap {
    let at = |ns: i64| Edge {
        record: 1,
        interval: to_compare(0, 1, (ns, ns)).interval,
    };
    Gap {
        before: before.map(at),
        after: after.map(at),
        losses: 1,
    }
}

#[test]
fn tor_txcap_132_a_frame_beside_two_gaps_gets_the_first_of_the_file() {
    let frame = to_compare(0, 1, (0, 0));
    for (first, second) in [
        ((-5, 5), (10, 20)),
        // The second one is the earlier in time.
        ((10, 20), (-5, 5)),
        // They begin or end at one time, or are the same.
        ((-5, 5), (-5, 20)),
        ((-5, 20), (-5, 5)),
        ((-5, 20), (10, 20)),
        ((10, 20), (-5, 20)),
        ((-5, 5), (-5, 5)),
    ] {
        let [first, second] = [first, second].map(|(g, h)| gap(Some(g), Some(h)));
        let beside = first_beside(&[frame, frame], &[first, second]);
        assert_eq!(beside, [Some(0), Some(0)], "{first:?} {second:?}");
    }
    // Beside the second one alone, on either side of the first.
    let gaps = [gap(Some(0), Some(5)), gap(Some(-9), Some(9))];
    let frames = [-APART_NS - 1, -APART_NS, 5 + APART_NS, 6 + APART_NS];
    let frames = frames.map(|ns| to_compare(0, 1, (ns, ns)));
    let want = [Some(1), Some(0), Some(0), Some(1)];
    assert_eq!(first_beside(&frames, &gaps), want);
}

/// Verifies TOR-TXCAP-132: gaps and frames in any order of time, their limits on few values, get
/// what a look at every gap for every frame gives.
#[test]
fn tor_txcap_132_random_gaps_and_frames_are_judged_as_every_two_of_them() {
    let apart = i128::from(APART_NS);
    let is_beside = |f: &Frame<'_>, g: &Gap| {
        g.before
            .is_none_or(|g| f.interval.high_ns >= g.interval.low_ns - apart)
            && g.after
                .is_none_or(|h| f.interval.low_ns <= h.interval.high_ns + apart)
    };
    let (mut beside_none, mut later_in_time) = (0, 0);
    for seed in 0..5000 {
        let mut random = Random(seed);
        // Limits on a grid of a fifth of the most two copies lie apart, and 1 ns beside it.
        let time = |random: &mut Random| {
            i64::from(random.below(40)) * (APART_NS / 5) + i64::from(random.below(3)) - 1
        };
        let end = |random: &mut Random| (random.below(20) > 0).then(|| time(random));
        let count = random.below(9);
        let gaps: Vec<Gap> = (0..count)
            .map(|_| (end(&mut random), end(&mut random)))
            .map(|(g, h)| gap(g, h))
            .collect();
        let frames: Vec<Frame<'_>> = (0..8)
            .map(|_| {
                let low = time(&mut random);
                to_compare(0, 1, (low, low + i64::from(random.below(3))))
            })
            .collect();
        let plain = |f: &Frame<'_>| gaps.iter().position(|g| is_beside(f, g));
        let want: Vec<_> = frames.iter().map(plain).collect();
        assert_eq!(first_beside(&frames, &gaps), want, "seed {seed}");
        beside_none += want.iter().filter(|w| w.is_none()).count();
        let low = |g: &Gap| g.before.map_or(i128::MIN, |i| i.interval.low_ns);
        let has_earlier = |f: &Frame<'_>, first: usize| {
            let mut behind = gaps[first..].iter();
            behind.any(|g| is_beside(f, g) && low(g) < low(&gaps[first]))
        };
        let firsts = frames.iter().zip(&want);
        let firsts = firsts.filter(|(f, w)| w.is_some_and(|w| has_earlier(f, w)));
        later_in_time += firsts.count();
    }
    assert!(
        beside_none > 1000 && later_in_time > 1000,
        "{beside_none} {later_in_time}"
    );
}
