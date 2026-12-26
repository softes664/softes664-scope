// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The hull of placed frames, their clock map and the rounding of its values.

use std::cmp::Ordering;

use super::super::hull::{ClockMap, Hull, Point, Slope, Spread};
use super::captures::one_of;
use super::{LAST_NS, LAST_US, Random, hull, oracle, points};

/// The clock map of `frames`, each (e, s) in us and ns.
fn map(frames: &[(i64, i64)]) -> ClockMap {
    hull(frames).clock_map().expect("a map of the frames")
}

/// Whether the slope of `map` is `p` / `q` ns per us.
fn has_slope(map: ClockMap, p: i128, q: i64) -> bool {
    oracle::order((map.slope.p, map.slope.q), (p, q)).is_eq()
}

/// The spread of `frames` rounded up, ns, and their rate in hundredths of ppb.
fn printed(frames: &[(i64, i64)]) -> (i128, i128) {
    let map = map(frames);
    (map.spread.ceil_ns(), map.rate_hundredths())
}

/// Verifies TOR-TXCAP-052: one frame has the rate 0.
#[test]
fn tor_txcap_052_one_frame_has_spread_0_and_rate_0() {
    for frame in [(0, 0), (5, -7), (128_000, 1 << 40)] {
        assert_eq!(printed(&[frame]), (0, 0), "{frame:?}");
        assert!(has_slope(map(&[frame]), 1000, 1), "{frame:?}");
    }
}

#[test]
fn no_frame_has_no_map() {
    assert!(Hull::new().clock_map().is_none());
}

/// Verifies TOR-TXCAP-052: the chord of two frames.
#[test]
fn tor_txcap_052_two_frames_lie_on_their_chord() {
    assert_eq!(printed(&[(0, 0), (2000, 2_000_000)]), (0, 0));
    // 3000 ns more in 2000 us: 1.5 x 10^6 ppb.
    let slow = [(1000, 50), (3000, 2_003_050)];
    assert_eq!(printed(&slow), (0, 150_000_000));
    assert!(has_slope(map(&slow), 2003, 2));
}

/// Verifies TOR-TXCAP-052: under the slope 2000 / 3 of the outer frames the middle one lies
/// 1000 / 3 ns above.
#[test]
fn tor_txcap_052_three_frames_with_a_fractional_spread() {
    let frames = [(0, 0), (1, 1000), (3, 2000)];
    assert!(has_slope(map(&frames), 2000, 3));
    assert_eq!(printed(&frames), (334, -33_333_333_333));
}

/// Verifies TOR-TXCAP-052: the edge that ends the fall of the spread lies between others.
#[test]
fn tor_txcap_052_the_best_slope_is_that_of_an_edge_between_two_others() {
    // Upper hull 0, 1, 4 (slopes 1100, 966 2/3), lower hull 0, 3, 4 (900, 1300): under 966 2/3 the
    // second frame lies 133 1/3 above the first and the fourth 200 below it.
    let frames = [(0, 0), (1, 1100), (2, 1900), (3, 2700), (4, 4000)];
    let map = map(&frames);
    assert!(has_slope(map, 2900, 3));
    assert_eq!(map.spread.ceil_ns(), 334);
}

/// Verifies TOR-TXCAP-052: equal stamps give 1 + r = 0.
#[test]
fn tor_txcap_052_equal_stamps_have_the_slope_0() {
    let frames = [(0, 5), (1000, 5), (4000, 5)];
    assert!(has_slope(map(&frames), 0, 1));
    assert_eq!(printed(&frames), (0, -100_000_000_000));
}

/// Verifies TOR-TXCAP-052: r is any real number, below -1 too.
#[test]
fn tor_txcap_052_stamps_that_step_back_have_a_slope_below_0() {
    let frames = [(0, 0), (1000, -10)];
    assert!(has_slope(map(&frames), -1, 100));
    assert_eq!(printed(&frames), (0, -100_001_000_000));
}

/// Verifies TOR-TXCAP-107: a spread is rounded up, and one of whole ns stays.
#[test]
fn tor_txcap_107_a_spread_is_rounded_up() {
    // Under the slope 1000 of the outer frames the middle one is late by s - 1000 e.
    let late = |e, s| map(&[(0, 0), (e, s), (2 * e, 2000 * e)]).spread;
    let exact = late(1000, 1_000_400);
    assert_eq!(exact.ceil_ns(), 400);
    // Outer frames of the slope 1 / 1000: the middle one is late by 400 and 1 / 1000 ns.
    let over = map(&[(0, 0), (999, 401), (1000, 1)]).spread;
    assert_eq!(over.ceil_ns(), 401);
    assert_eq!(over.order(exact), Some(Ordering::Greater));
    assert_eq!(exact.order(over), Some(Ordering::Less));
    assert_eq!(exact.order(late(500, 500_400)), Some(Ordering::Equal));
}

/// Verifies TOR-TXCAP-107: hundredths of ppb, half away from zero.
#[test]
fn tor_txcap_107_the_rate_is_rounded_to_hundredths_half_away_from_zero() {
    // q us in which the stamps rise by 1000 q + d ns: d / q x 10^6 ppb.
    let rate = |q: i64, d: i64| map(&[(0, 0), (q, 1000 * q + d)]).rate_hundredths();
    assert_eq!(rate(64_000, 1), 1563, "15.625");
    assert_eq!(rate(64_000, -1), -1563, "-15.625");
    assert_eq!(rate(256_000, 1), 391, "3.90625");
    assert_eq!(rate(256_000, -1), -391, "-3.90625");
    assert_eq!(rate(256_000_000, -1), 0, "-0.0039");
    assert_eq!(rate(200_000_000, 1), 1, "0.005");
    assert_eq!(rate(200_000_000, -1), -1, "-0.005");
    assert_eq!(rate(200_000_001, 1), 0, "just below 0.005");
}

/// The order of spreads is that of the fractions of any size, wherever their products lie.
#[test]
fn spreads_are_in_the_order_of_their_values() {
    const WIDTHS: [i128; 7] = [0, 1, 999, 1 << 64, (1 << 100) + 7, i128::MAX - 1, i128::MAX];
    const QS: [i64; 6] = [1, 2, 999, 1 << 32, i64::MAX - 1, i64::MAX];
    let all = || {
        WIDTHS
            .iter()
            .flat_map(|&width| QS.map(|q| Spread { width, q }))
    };
    for a in all() {
        for b in all() {
            let want = oracle::order((a.width, a.q), (b.width, b.q));
            assert_eq!(a.order(b), Some(want), "{a:?} {b:?}");
        }
    }
    // Fractions of one size, some of them equal.
    let mut equal = 0;
    for seed in 0..5000 {
        let mut random = Random(seed);
        let q = 1 + i64::from(random.below(1 << 20));
        let by = 1 + i64::from(random.below(1 << 20));
        let width = i128::from(random.next()) << random.below(40);
        let less = i128::from(random.below(3)) - 1;
        let (a, b) = ((width, q), (width * i128::from(by) + less, q * by));
        let of = |(width, q)| Spread { width, q };
        assert_eq!(of(a).order(of(b)), Some(oracle::order(a, b)), "{a:?} {b:?}");
        assert_eq!(oracle::order(a, b).is_eq(), less == 0, "{a:?} {b:?}");
        equal += u32::from(less == 0);
    }
    assert!(equal > 1000, "{equal}");
}

/// Verifies TOR-TXCAP-094, 095: a spread of exactly the limit is not above it, the next fraction
/// is.
#[test]
fn a_spread_is_above_a_limit_from_the_next_fraction_on() {
    for limit_ns in [0, 1, 80_161, i64::MAX] {
        for q in [1, 2, 999, 128_000_000, i64::MAX] {
            let exact = i128::from(limit_ns) * i128::from(q);
            let above = |width| Spread { width, q }.above(limit_ns);
            assert!(above(exact + 1), "{limit_ns} {q}");
            assert!(!above(exact), "{limit_ns} {q}");
            assert!(!above(exact - 1), "{limit_ns} {q}");
        }
    }
    let widest = Spread {
        width: i128::MAX,
        q: 1,
    };
    assert!(widest.above(i64::MAX));
}

/// The products the oracle compares are those of `i128` where it holds them, and exact beyond.
#[test]
fn the_wide_products_of_the_oracle_are_exact() {
    const SMALL: [i64; 9] = [-70_000, -3, -1, 0, 1, 2, 7, 65_536, 1 << 40];
    for a in SMALL {
        for b in SMALL.into_iter().filter(|&b| b >= 0) {
            let (high, low) = oracle::wide(i128::from(a) << 20, b);
            assert!((0..1 << 64).contains(&low));
            assert_eq!((high << 64) + low, (i128::from(a) << 20) * i128::from(b));
        }
    }
    // (2^127 - 1) (2^63 - 1) = (2^126 - 2^63) 2^64 + (2^64 - 2^63 + 1), and the same of -2^127.
    let half = 1_i128 << 63;
    let top = (1_i128 << 126) - half;
    assert_eq!(oracle::wide(i128::MAX, i64::MAX), (top - 1, half + 1));
    assert_eq!(oracle::wide(i128::MIN, i64::MAX), (-top, 0));
}

#[test]
fn an_entry_that_is_not_later_is_refused() {
    let mut one = hull(&[(10, 0)]);
    assert!(one.push(Point { e_us: 10, s_ns: 5 }).is_none());
    let mut two = hull(&[(10, 0), (20, 0)]);
    assert!(two.append(&hull(&[(10, 0)]), 9).is_none());
    assert!(two.append(&hull(&[(10, 0)]), i64::MAX).is_none());
}

#[test]
fn the_largest_stamps_and_times_are_in_range() {
    // The largest delays: a stamp 2 acc below the first one, the last stamp one entry later.
    let step_back = -2 * i64::from(u32::MAX);
    let sets: [&[(i64, i64)]; 4] = [
        &[(0, 0), (LAST_US, LAST_NS)],
        &[(0, 0), (1, LAST_NS), (LAST_US, LAST_NS)],
        &[(0, 0), (1, step_back), (2, LAST_NS), (LAST_US, LAST_NS - 1)],
        &[(0, 0), (LAST_US - 1, step_back), (LAST_US, LAST_NS)],
    ];
    for frames in sets {
        let map = map(frames);
        let want = oracle::smallest(frames);
        let (p, q) = want.slopes[0];
        assert!(has_slope(map, p, q), "{frames:?}");
        let (width, per) = want.spread;
        let ceil = (width + i128::from(per) - 1) / i128::from(per);
        assert_eq!(map.spread.ceil_ns(), ceil, "{frames:?}");
        assert_eq!(map.spread.order(map.spread), Some(Ordering::Equal));
        let (p, q) = (map.slope.p, i128::from(map.slope.q));
        // Exact here: the rate is the truncated one or the next away from zero.
        let truncated = (p - 1000 * q) * 100_000_000 / q;
        let off = map.rate_hundredths().abs() - truncated.abs();
        assert!((0..=1).contains(&off), "{frames:?}");
    }
}

#[test]
fn a_step_out_of_range_gives_none() {
    let steep = Slope { p: i128::MAX, q: 1 };
    let flat = Slope { p: 1, q: 2 };
    assert_eq!(steep.order(flat), None);
    let far = [(i64::MIN, 0), (i64::MAX, 0)].map(|(e_us, s_ns)| Point { e_us, s_ns });
    assert!(Slope::chord(far[0], far[1]).is_none());
}

/// Beyond the bounds of a run a value is exact or there is none: frames with stamps over the whole
/// range, moved to the last times there are, have the map of the same frames near 0, or no map.
#[test]
fn frames_at_the_ends_of_the_range_have_their_map_or_none() {
    let (mut kept, mut none) = (0, 0);
    for seed in 0..5000 {
        let mut random = Random(seed);
        let mut frames = random_frames(&mut random, 6);
        let apart = one_of(&mut random, &[1, 1 << 20, 1 << 38]);
        for frame in &mut frames {
            frame.0 *= apart;
            frame.1 = match random.below(4) {
                0 => i64::MIN + frame.1,
                1 => i64::MAX - frame.1,
                _ => frame.1,
            };
        }
        let near = map(&frames);
        let by_us = i64::MAX - frames.last().unwrap().0;
        let far = frames.iter().map(|&(e_us, s_ns)| Point {
            e_us: e_us + by_us,
            s_ns,
        });
        let mut hull = Hull::new();
        let pushed: Option<Vec<()>> = far.map(|point| hull.push(point)).collect();
        let Some(moved) = pushed.and_then(|_| hull.clock_map()) else {
            none += 1;
            continue;
        };
        kept += 1;
        assert!(has_slope(moved, near.slope.p, near.slope.q), "{seed}");
        assert_eq!(moved.spread.ceil_ns(), near.spread.ceil_ns(), "{seed}");
        assert_eq!(moved.rate_hundredths(), near.rate_hundredths(), "{seed}");
    }
    assert!(kept > 1000 && none >= 10, "{kept} {none}");
}

/// The steepest chord there is, of either direction, has its exact rate.
#[test]
fn the_rate_of_the_steepest_chord_is_exact() {
    let up = hull(&[(0, i64::MIN), (1, i64::MAX)]).clock_map().unwrap();
    let steps = i128::from(u64::MAX);
    assert_eq!(up.rate_hundredths(), (steps - 1000) * 100_000_000);
    let down = hull(&[(0, i64::MAX), (1, i64::MIN)]).clock_map().unwrap();
    assert_eq!(down.rate_hundredths(), (-steps - 1000) * 100_000_000);
    assert_eq!((up.spread.ceil_ns(), down.spread.ceil_ns()), (0, 0));
}

/// Random frames, 1 to `most`, the first at e = 0: on a clock of a rate from far below to far above
/// the nominal one with jitter, or with stamps near each other in any order.
pub(super) fn random_frames(random: &mut Random, most: u32) -> Vec<(i64, i64)> {
    let apart = one_of(random, &[3, 1000, 200_000]);
    let jitter = one_of(random, &[1, 5, 2000, 1_000_000]);
    let slope = one_of(random, &[0, 1, 900, 1000, 1000, 1001, 2500]);
    let mut e = 0;
    (0..=random.below(most))
        .map(|i| {
            if i > 0 {
                e += 1 + i64::from(random.below(apart));
            }
            (e, slope * e + i64::from(random.below(jitter)))
        })
        .collect()
}

/// Verifies TOR-TXCAP-052 against the oracle: spread, rate, and one best rate from two frames on.
#[test]
fn tor_txcap_052_random_frames_have_the_map_of_every_pair_tried() {
    let mut fractional = 0;
    for seed in 0..5000 {
        let frames = random_frames(&mut Random(seed), 12);
        let (map, want) = (map(&frames), oracle::smallest(&frames));
        for &(p, q) in &want.slopes {
            assert!(has_slope(map, p, q), "{seed}: {p} / {q} of {frames:?}");
            // At most half a hundredth of a ppb from the exact rate.
            let q = i128::from(q);
            let off = map.rate_hundredths() * q - (p - 1000 * q) * 100_000_000;
            assert!(2 * off.abs() <= q, "{seed}: {p} / {q}");
        }
        let (width, per) = want.spread;
        let per = i128::from(per);
        fractional += u32::from(width % per != 0);
        let ceil = width / per + i128::from(width % per != 0);
        assert_eq!(map.spread.ceil_ns(), ceil, "{seed}: {frames:?}");
    }
    assert!((1000..4900).contains(&fractional), "{fractional}");
}

/// The points of `frames` that lie above every chord of a frame before and one after them (`side`
/// 1), or below it (-1).
fn outer(frames: &[(i64, i64)], side: i128) -> Vec<Point> {
    let beyond = |a: (i64, i64), at: (i64, i64), b: (i64, i64)| {
        let run = |from: (i64, i64), to: (i64, i64)| i128::from(to.0 - from.0);
        let rise = |from: (i64, i64), to: (i64, i64)| i128::from(to.1 - from.1);
        side * (rise(a, at) * run(a, b) - rise(a, b) * run(a, at)) > 0
    };
    let kept = frames.iter().enumerate().filter(|&(i, &at)| {
        let (before, after) = (&frames[..i], &frames[i + 1..]);
        (before.iter()).all(|&a| after.iter().all(|&b| beyond(a, at, b)))
    });
    let kept: Vec<(i64, i64)> = kept.map(|(_, &f)| f).collect();
    points(&kept)
}

#[test]
fn the_points_of_a_hull_lie_beyond_every_chord() {
    for seed in 0..5000 {
        let frames = random_frames(&mut Random(seed), 12);
        let hull = hull(&frames);
        assert_eq!(hull.upper(), outer(&frames, 1), "{seed}: {frames:?}");
        assert_eq!(hull.lower(), outer(&frames, -1), "{seed}: {frames:?}");
    }
}

/// Asserts that `a` and `b` have the same points on both sides.
fn assert_same(a: &Hull, b: &Hull, context: &str) {
    assert_eq!(a.upper(), b.upper(), "{context}");
    assert_eq!(a.lower(), b.lower(), "{context}");
}

#[test]
fn a_hull_takes_later_ones_and_gives_them_back() {
    for seed in 0..5000 {
        let mut random = Random(seed);
        let first = random_frames(&mut random, 12);
        let mut both = hull(&first);
        // Two sizes tried one after the other, each with a second hull behind it.
        for _ in 0..2 {
            let mut frames = first.clone();
            let mut states = Vec::new();
            for _ in 0..2 {
                let later = random_frames(&mut random, 12);
                let by = frames.last().unwrap().0 + 1 + i64::from(random.below(5000));
                let before = hull(&frames);
                states.push((before, both.append(&hull(&later), by).unwrap()));
                frames.extend(later.iter().map(|&(e, s)| (e + by, s)));
                assert_same(&both, &hull(&frames), &format!("{seed}: {frames:?}"));
            }
            while let Some((before, undo)) = states.pop() {
                both.undo(undo);
                assert_same(&both, &before, &format!("{seed}: undone, {frames:?}"));
            }
        }
    }
}
