// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The copy of a frame on the other network (120).

use super::*;
use crate::compare::copies::copies;

/// 127 BAG of VL record 0, which has one of 16 ms, and of VL record 1 with 32 ms, twice, ns.
const TWICE_127_BAG_NS: [i64; 2] = [4_064_000_000, 8_128_000_000];

/// The pairs that the frames `a` and `b` make, as their indices. `beside` holds the frames of A
/// and of B that lie beside a gap.
fn pairs_beside(a: &[Frame<'_>], b: &[Frame<'_>], beside: [&[usize]; 2]) -> Vec<(usize, usize)> {
    let flags = |frames: &[Frame<'_>], at: &[usize]| -> Vec<Option<usize>> {
        let gap = |i| at.contains(&i).then_some(0);
        (0..frames.len()).map(gap).collect()
    };
    let beside = [flags(a, beside[0]), flags(b, beside[1])];
    let beside = [beside[0].as_slice(), &beside[1]];
    let [of_a, of_b] = copies(&kit::table(), [a, b], beside, false).of;
    assert_eq!((of_a.len(), of_b.len()), (a.len(), b.len()));
    let pairs: Vec<_> = (0..)
        .zip(&of_a)
        .filter_map(|(x, y)| Some((x, (*y)?)))
        .collect();
    // B says the same.
    let of_b = (0..).zip(of_b).filter_map(|(y, x)| Some((x?, y)));
    let mut of_b: Vec<_> = of_b.collect();
    of_b.sort_unstable();
    assert_eq!(pairs, of_b);
    pairs
}

/// [`pairs_beside`] without a gap.
fn pairs(a: &[Frame<'_>], b: &[Frame<'_>]) -> Vec<(usize, usize)> {
    pairs_beside(a, b, [&[], &[]])
}

/// Frames of VL record 0 with the number 9 at the host times `times`, ns.
fn at(times: &[i64]) -> Vec<Frame<'static>> {
    times.iter().map(|&ns| to_compare(0, 9, (ns, ns))).collect()
}

#[test]
fn tor_txcap_120_every_frame_of_a_right_pair_has_its_copy() {
    let found = Pair::right(2).with(|table, a, b| {
        let (_, [a, b]) = sides(table, a, b).unwrap();
        pairs(&a.frames, &b.frames)
    });
    let all: Vec<_> = (0..24).map(|i| (i, i)).collect();
    assert_eq!(found, all);
}

#[test]
fn tor_txcap_120_only_frames_of_one_vl_and_number_are_copies() {
    let frame = |vl, number| [to_compare(vl, number, (100, 100))];
    assert_eq!(pairs(&frame(0, 1), &frame(0, 1)), [(0, 0)]);
    assert_eq!(pairs(&frame(0, 1), &frame(0, 2)), []);
    assert_eq!(pairs(&frame(0, 1), &frame(1, 1)), []);
    let without = [Frame {
        number: None,
        ..frame(0, 1)[0]
    }];
    assert_eq!(pairs(&without, &frame(0, 1)), []);
    assert_eq!(pairs(&without, &without), []);
}

/// Verifies TOR-TXCAP-120: numbers that wrap from 255 to 1 and numbers that begin at 0 again.
#[test]
fn tor_txcap_120_a_number_that_comes_again_has_the_copy_of_its_time() {
    const BAG_NS: i64 = 16_000_000;
    let sent = |numbers: &[u8], late_ns: i64| -> Vec<Frame<'static>> {
        let times = (0..).map(|n| n * BAG_NS + late_ns);
        let frames = numbers.iter().zip(times);
        frames.map(|(&n, ns)| to_compare(0, n, (ns, ns))).collect()
    };
    let wrap: Vec<u8> = (1..=255).cycle().take(600).collect();
    let reset = [253, 254, 255, 1, 2, 0, 1, 2, 3];
    for numbers in [&wrap[..], &reset] {
        let (a, b) = (sent(numbers, 0), sent(numbers, 30_000));
        let all: Vec<_> = (0..numbers.len()).map(|i| (i, i)).collect();
        assert_eq!(pairs(&a, &b), all);
        // Without the first frames on B theirs on A have no copy, not one of a later round.
        let kept: Vec<_> = (5..numbers.len()).map(|i| (i, i - 5)).collect();
        assert_eq!(pairs(&a, &b[5..]), kept);
    }
}

#[test]
fn tor_txcap_120_the_nearest_of_several_frames_is_the_copy() {
    let x = at(&[1000]);
    assert_eq!(pairs(&x, &at(&[0, 995, 1010])), [(0, 1)]);
    assert_eq!(pairs(&x, &at(&[0, 990, 1005])), [(0, 2)]);
    assert_eq!(pairs(&x, &at(&[1004, 1005, 2000])), [(0, 0)]);
    assert_eq!(pairs(&x, &at(&[0, 10, 20])), [(0, 2)]);
    // Of equally near ones the first of the file, whichever is the earlier in time.
    assert_eq!(pairs(&x, &at(&[990, 1010])), [(0, 0)]);
    assert_eq!(pairs(&x, &at(&[1010, 990])), [(0, 0)]);
    assert_eq!(pairs(&x, &at(&[990, 990])), [(0, 0)]);
    assert_eq!(pairs(&x, &at(&[1010, 1010])), [(0, 0)]);
    assert_eq!(pairs(&x, &at(&[1000, 1000])), [(0, 0)]);
    // Half a ns nearer.
    for (first, second) in [((990, 990), (1009, 1010)), ((1010, 1010), (990, 991))] {
        let y = [first, second].map(|i| to_compare(0, 9, i));
        assert_eq!(pairs(&x, &y), [(0, 1)]);
    }
}

#[test]
fn tor_txcap_120_a_frame_is_the_copy_of_the_one_nearest_to_it() {
    // Sent twice on one network: the nearer one has the copy, whichever is the first.
    assert_eq!(pairs(&at(&[1000, 2000]), &at(&[1030])), [(0, 0)]);
    assert_eq!(pairs(&at(&[1000, 2000]), &at(&[1970])), [(1, 0)]);
    assert_eq!(pairs(&at(&[1030]), &at(&[1000, 2000])), [(0, 0)]);
    assert_eq!(pairs(&at(&[1970]), &at(&[1000, 2000])), [(0, 1)]);
    // No second choice: the nearest one of the first frame is nearer to the second.
    assert_eq!(pairs(&at(&[1000, 1500]), &at(&[1400, 9000])), [(1, 0)]);
}

#[test]
fn tor_txcap_120_a_frame_127_bag_away_is_no_copy() {
    const FROM_NS: i64 = 1_000_000_000;
    for (vl, twice) in TWICE_127_BAG_NS.into_iter().enumerate() {
        let to = FROM_NS + twice / 2;
        // Two points twice the distance apart, then one of them half a ns nearer.
        for (near, is_copy) in [((to, to), false), ((to - 1, to), true)] {
            let (x, y) = (
                [to_compare(vl, 9, (FROM_NS, FROM_NS))],
                [to_compare(vl, 9, near)],
            );
            let want = if is_copy { &[(0, 0)][..] } else { &[] };
            assert_eq!(pairs(&x, &y), want, "{vl}");
            assert_eq!(pairs(&y, &x), want, "{vl}");
        }
    }
}

/// Verifies TOR-TXCAP-120: frames farther apart than copies may lie are none beside a gap of either
/// capture, and they are without one.
#[test]
fn tor_txcap_120_frames_too_far_apart_are_no_copies_beside_a_gap() {
    let x = [to_compare(0, 9, (1000, 1100))];
    for (beyond_ns, is_copy) in [(0, true), (1, false)] {
        let later = 1100 + APART_NS + beyond_ns;
        let earlier = 1000 - APART_NS - beyond_ns;
        for y in [(later, later + 70), (earlier - 70, earlier)] {
            let y = [to_compare(0, 9, y)];
            assert_eq!(pairs(&x, &y), [(0, 0)]);
            let want = if is_copy { &[(0, 0)][..] } else { &[] };
            assert_eq!(pairs_beside(&x, &y, [&[0], &[]]), want);
            assert_eq!(pairs_beside(&x, &y, [&[], &[0]]), want);
            assert_eq!(pairs_beside(&x, &y, [&[0], &[0]]), want);
        }
    }
}
