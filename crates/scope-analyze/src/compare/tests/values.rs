// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The values of a comparison (126) and the length of a gap (133), as their lines.

use super::*;
use crate::compare::gaps::{Edge, Gap};
use crate::compare::values::length_ns;

/// A ms, ns.
const MS: i64 = 1_000_000;

/// The value lines of the comparison of `pair`, which gives a verdict.
fn values(pair: &Pair) -> Vec<String> {
    let results = pair.with(compare).unwrap();
    results.values.iter().map(ToString::to_string).collect()
}

/// Those of [`values`] that begin with `value ` and `kind`.
fn values_of(kind: &str, pair: &Pair) -> Vec<String> {
    let mut lines = values(pair);
    lines.retain(|l| l.split(' ').nth(1) == Some(kind));
    lines
}

/// A frame of VL record `vl` with the number `number`, `ns` after [`MIDDLE_NS`], on the recording
/// `to` of network `net`.
fn add(to: Recording, net: Net, ns: i64, (vl, number): (usize, u8)) -> Recording {
    to.with(MIDDLE_NS + ns, &numbered(net, vl, number))
}

/// Two recordings with the link lost at the start, in the middle and at the end of A and at two
/// places of B, a frame of B missing on A in the middle and one of A on B at the start.
fn with_gaps() -> Pair {
    let [mut a, mut b] = around();
    for (ns, frame) in [(-8 * MS, (1, 1)), (-5 * MS, (0, 1))] {
        a = add(a, Net::A, ns, frame);
    }
    // A record of another sender, with a loss.
    a = add(a, Net::B, -4 * MS, (0, 1));
    for (ns, frame) in [(-2 * MS, (0, 2)), (5 * MS, (1, 2))] {
        a = add(a, Net::A, ns, frame);
    }
    a.marks = vec![(0, 2), (2, 1), (3, 3)];
    (a.losses_behind, a.damaged) = (5, 9);
    for (ns, frame) in [
        (-5 * MS + 1000, (0, 1)),
        (-3 * MS, (0, 3)),
        (-2 * MS - 2000, (0, 2)),
        (5 * MS + 30_000, (1, 2)),
    ] {
        b = add(b, Net::B, ns, frame);
    }
    b.marks = vec![(3, 1)];
    (b.down, b.damaged) = (vec![0], 3);
    Pair::of(a, b)
}

/// Verifies TOR-TXCAP-126, 132, 133: every kind of line in its order.
#[test]
fn tor_txcap_126_the_values_of_a_comparison() {
    let pair = with_gaps();
    assert_eq!(failures(&pair), Ok(vec![]));
    let lines = values(&pair);
    let fields = "mode=adapter stamp_acc_ns=0 timebase_ppb=20000 ";
    for (line, net) in lines.iter().zip(["A", "B"]) {
        assert!(line.starts_with(&format!("value setup net={net} card=")));
        assert!(line.contains(fields), "{line}");
    }
    assert_eq!(
        lines[2..],
        [
            "value file net=A skipped=1 frames=4 judged=4 readings=7 losses=11 damaged=9",
            "value file net=B skipped=0 frames=4 judged=4 readings=6 losses=1 damaged=3",
            "value common_ns=20000000",
            "value gap net=A before=start after=1 losses=2 length_ns=2000000 no_copy=0",
            "value gap net=A before=2 after=4 losses=4 length_ns=3000000 no_copy=1",
            "value gap net=A before=5 after=end losses=5 length_ns=5000000 no_copy=0",
            "value gap net=B before=start after=1 losses=0 length_ns=5001000 no_copy=1",
            "value gap net=B before=3 after=4 losses=1 length_ns=7032000 no_copy=0",
            "value copy vl_id=0x0011 pairs=2 skew_min_ns=-2000 skew_max_ns=1000",
            "value copy vl_id=0x0012 pairs=1 skew_min_ns=30000 skew_max_ns=30000",
        ]
    );
}

/// Verifies TOR-TXCAP-126, 132: a frame beside two gaps counts in the first one alone, and one that
/// is not judged in none.
#[test]
fn tor_txcap_126_132_each_excused_frame_counts_in_one_gap() {
    let mut pair = with_gaps();
    // Beside the gap in front of the last frame of A and the one behind it.
    pair.a.marks.push((4, 1));
    pair.b = add(pair.b, Net::B, 5 * MS + 60_000, (0, 4));
    // Behind the last frame of A too, but outside the common time.
    pair.b = add(pair.b, Net::B, HALF_NS - 1000, (0, 5));
    let ends = |pair: &Pair| -> Vec<String> {
        let gaps = values_of("gap", pair);
        let on_a = gaps.iter().filter(|l| l.contains(" net=A "));
        let ends = on_a.map(|l| l.rsplit(' ').next().unwrap().to_owned());
        ends.collect()
    };
    let want = ["no_copy=0", "no_copy=1", "no_copy=1", "no_copy=0"];
    assert_eq!(ends(&pair), want);
}

/// Verifies TOR-TXCAP-119, 126: the pairs with a judged frame count, each once, and the ends of the
/// skew are the outermost over them.
#[test]
fn tor_txcap_126_the_pairs_and_the_outermost_ends_of_their_skew() {
    let first = MIDDLE_NS - HALF_NS + APART_NS;
    let [mut a, mut b] = around_a_pair(1);
    for (number, on_a, on_b) in [
        // Not judged, though with the widest skew; judged on A alone; on B alone; on both.
        (
            1,
            (first - 90_000, first - 90_000),
            (first - 5000, first - 5000),
        ),
        (2, (first, first), (first - 700, first - 700)),
        (3, (first - 1, first - 1), (first + 299, first + 299)),
        (
            4,
            (MIDDLE_NS, MIDDLE_NS + 20),
            (MIDDLE_NS + 700, MIDDLE_NS + 750),
        ),
        (
            5,
            (MIDDLE_NS + MS, MIDDLE_NS + MS + 9),
            (MIDDLE_NS + MS - 800, MIDDLE_NS + MS - 760),
        ),
    ] {
        a = a.within(on_a, &numbered(Net::A, 0, number));
        b = b.within(on_b, &numbered(Net::B, 0, number));
    }
    let pair = Pair::of(a, b);
    assert_eq!(failures(&pair), Ok(vec![]));
    assert_eq!(
        values_of("copy", &pair),
        [
            "value copy vl_id=0x0011 pairs=4 skew_min_ns=-809 skew_max_ns=750",
            "value copy vl_id=0x0012 pairs=1 skew_min_ns=0 skew_max_ns=0",
        ]
    );
    let files = values_of("file", &pair);
    let counts = [
        "net=A skipped=0 frames=6 judged=4",
        "net=B skipped=0 frames=6 judged=4",
    ];
    for (line, counts) in files.iter().zip(counts) {
        assert!(line.contains(&format!(" {counts} readings=8 ")), "{line}");
    }
    assert_eq!(files.len(), 2);
}

/// Verifies TOR-TXCAP-010, 126: a run that fails has its values too, `none` for a VL without a
/// pair, and a pair that fails counts.
#[test]
fn tor_txcap_126_the_values_of_a_comparison_that_fails() {
    let [a, b] = around();
    let a = add(a, Net::A, 0, (0, 1));
    let b = add(b, Net::B, 600_000, (0, 1));
    let late = Pair::of(a.clone(), b);
    assert_eq!(failures(&late).unwrap().len(), 2);
    let none = "value copy vl_id=0x0012 pairs=0 skew_min_ns=none skew_max_ns=none";
    let pair = "value copy vl_id=0x0011 pairs=1 skew_min_ns=600000 skew_max_ns=600000";
    assert_eq!(values_of("copy", &late), [pair, none]);
    let [_, b] = around();
    let missing = Pair::of(a, b);
    let lines = values(&missing);
    assert_eq!(
        lines[3..],
        [
            "value file net=B skipped=0 frames=0 judged=0 readings=2 losses=0 damaged=0",
            "value common_ns=20000000",
            &none.replace("0x0012", "0x0011"),
            none,
        ]
    );
}

/// Verifies TOR-TXCAP-133: half the difference of the sums of the two ends, towards zero.
#[test]
fn tor_txcap_133_the_length_of_a_gap() {
    let common = CommonTime {
        from_ns: 1000,
        to_ns: 9000,
    };
    let edge = |interval| Edge {
        record: 1,
        interval: to_compare(0, 1, interval).interval,
    };
    for (before, after, want) in [
        (Some((2000, 2000)), Some((5000, 5000)), 3000),
        // Half a ns left over: on either side, and gone with two of them.
        (Some((2000, 2001)), Some((5000, 5000)), 2999),
        (Some((2000, 2000)), Some((5000, 5001)), 3000),
        (Some((2000, 2001)), Some((5000, 5001)), 3000),
        (Some((1990, 2010)), Some((4000, 5000)), 2500),
        // Stamps that step back.
        (Some((5000, 5000)), Some((5000, 5000)), 0),
        (Some((5000, 5001)), Some((5000, 5000)), 0),
        (Some((5000, 5000)), Some((4000, 4000)), 0),
        // From the start and to the end of the common time, and outside it.
        (None, Some((4000, 4003)), 3001),
        (None, Some((900, 1000)), 0),
        (Some((4000, 4003)), None, 4998),
        (Some((9000, 9001)), None, 0),
        (None, None, 8000),
        (Some((100, 100)), Some((900, 900)), 800),
    ] {
        let gap = Gap {
            before: before.map(edge),
            after: after.map(edge),
            losses: 1,
        };
        assert_eq!(length_ns(&gap, &common), want, "{before:?} {after:?}");
    }
}
