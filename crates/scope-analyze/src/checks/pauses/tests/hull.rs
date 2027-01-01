// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The hull of placed frames, their clock map and the rounding of its values.

use std::cmp::Ordering;

use super::super::hull::{ClockMap, Hull, Point, Slope, Spread};
use super::captures::one_of;
use super::{LAST_NS, LAST_US, Random, hull, oracle, points};
use crate::checks::tolerances::{RateBounds, Tolerances};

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

/// The bounds of the rates with a clock of the stamps off by at most `t_ppb`.
fn bounds(t_ppb: i64) -> RateBounds {
    let tolerances = Tolerances {
        j_ns: 0,
        ls_ns: 0,
        acc_ns: 0,
        t_ppb,
    };
    tolerances.rate_bounds()
}

/// The spread of `frames` rounded up, ns, and their rate in hundredths of ppb, of the rates a clock
/// of the stamps off by at most `t_ppb` allows.
fn printed_within(frames: &[(i64, i64)], t_ppb: i64) -> (i128, i128) {
    let map = ClockMap::within(points(frames), &bounds(t_ppb)).expect("a map of the frames");
    (map.spread.ceil_ns(), map.rate_hundredths())
}

/// Verifies TOR-TXCAP-148: one frame, and frames that all lie on one entry, have the rate 0 and the
/// spread of their stamps.
#[test]
fn tor_txcap_148_frames_on_one_entry_have_the_rate_0() {
    assert_eq!(printed_within(&[(5000, -7)], 0), (0, 0));
    assert_eq!(
        printed_within(&[(5000, 5), (5000, -7), (5000, 3)], 0),
        (12, 0)
    );
}

/// Verifies TOR-TXCAP-148: 1 + r from (10^9 - t) / (10^9 + 10^5) to (10^9 + t) / (10^9 - 10^5). The
/// frames lie 1 s apart, where 1 ns is 1 ppb.
#[test]
fn tor_txcap_148_the_rate_stays_within_its_bounds() {
    let apart = |off_ns: i64| [(0, 0), (1_000_000, 1_000_000_000 + off_ns)];
    // Up to 10^14 / 999 900 000 = 100 010.001 ppb, down to -10^14 / 1 000 100 000 = -99 990.000999.
    assert_eq!(printed_within(&apart(100_010), 0), (0, 10_001_000));
    assert_eq!(printed_within(&apart(100_011), 0), (1, 10_001_000));
    assert_eq!(printed_within(&apart(300_000), 0), (199_990, 10_001_000));
    assert_eq!(printed_within(&apart(-99_990), 0), (0, -9_999_000));
    assert_eq!(printed_within(&apart(-99_991), 0), (1, -9_999_000));
    assert_eq!(printed_within(&apart(-300_000), 0), (200_010, -9_999_000));
    // With t 100 000: 2 x 10^14 / 999 900 000 = 200 020.002, -2 x 10^14 / 1 000 100 000 =
    // -199 980.002.
    assert_eq!(
        printed_within(&apart(300_000), 100_000),
        (99_980, 20_002_000)
    );
    assert_eq!(
        printed_within(&apart(-300_000), 100_000),
        (100_020, -19_998_000)
    );
}

/// Verifies TOR-TXCAP-148: with two frames 1000 ns apart on the first entry and one 1 s later,
/// 500 + d ns late, all rates from d - 500 to d + 500 ppb give the spread 1000: the one nearest to
/// 0 is taken.
#[test]
fn tor_txcap_148_of_the_rates_of_the_smallest_spread_the_nearest_to_0_is_taken() {
    let frames = |d: i64| [(0, 0), (0, 1000), (1_000_000, 1_000_000_500 + d)];
    assert_eq!(printed_within(&frames(0), 0), (1000, 0));
    assert_eq!(printed_within(&frames(500), 0), (1000, 0));
    assert_eq!(printed_within(&frames(501), 0), (1000, 100));
    assert_eq!(printed_within(&frames(2000), 0), (1000, 150_000));
    assert_eq!(printed_within(&frames(-2000), 0), (1000, -150_000));
    // The range begins below the largest rate, then above it.
    assert_eq!(printed_within(&frames(100_300), 0), (1000, 9_980_000));
    assert_eq!(printed_within(&frames(100_600), 0), (1090, 10_001_000));
    assert_eq!(printed_within(&frames(-100_300), 0), (1000, -9_980_000));
    assert_eq!(printed_within(&frames(-100_600), 0), (1110, -9_999_000));
    // The two on the later entry, their stamps in either order.
    let late = [
        (0, 500),
        (1_000_000, 1_000_003_000),
        (1_000_000, 1_000_002_000),
    ];
    assert_eq!(printed_within(&late, 0), (1000, 150_000));
}

/// Under a clock 1 ppm fast a stamp 1 s later lies 999 999 us later in the schedule, rounded down,
/// also before the other frame.
#[test]
fn the_entry_time_of_a_stamp_is_rounded_down() {
    let map = ClockMap::within(points(&[(0, 0), (1_000_000, 1_000_001_000)]), &bounds(0)).unwrap();
    let other = Point {
        e_us: 5000,
        s_ns: 300,
    };
    let after = |step_ns: i64| map.entry_us(other, 300 + step_ns).unwrap() - 5000;
    assert_eq!(after(0), 0);
    assert_eq!((after(1000), after(1001)), (0, 1));
    assert_eq!(
        (after(1_000_000_000), after(1_000_001_000)),
        (999_999, 1_000_000)
    );
    assert_eq!((after(-1), after(-1_000_001_000)), (-1, -1_000_000));
    assert_eq!(after(-1_000_001_001), -1_000_001);
}

#[test]
fn no_frame_and_an_entry_that_goes_back_have_no_map_within_bounds() {
    assert!(ClockMap::within([], &bounds(0)).is_none());
    let back = points(&[(0, 0), (2000, 2_000_000), (1000, 1_000_000)]);
    assert!(ClockMap::within(back, &bounds(0)).is_none());
}

/// Random frames, 1 to 10, up to four of them on one entry, on a clock of a rate within the bounds,
/// near them or beyond; and the limit of the clock of the stamps, ppb.
fn random_shared_frames(random: &mut Random) -> (Vec<(i64, i64)>, i64) {
    let t_ppb = one_of(random, &[0, 10, 100_000]);
    let apart_ms = one_of(random, &[1, 100, 10_000]);
    let jitter = one_of(random, &[1, 100, 50_000]);
    let off_ppm = one_of(random, &[0, 1, 99, 100, 101, 200, 201, 1000]);
    let off_ppm = off_ppm * one_of(random, &[-1, 1]);
    let mut e_ms = 0;
    let frames = (0..=random.below(10)).map(|i| {
        if i > 0 && random.below(3) > 0 {
            e_ms += (1 + i64::from(random.below(4))) * apart_ms;
        }
        // 1 ppm of 1 ms is 1 ns.
        let s_ns = e_ms * (1_000_000 + off_ppm) + i64::from(random.below(jitter));
        (1000 * e_ms, s_ns)
    });
    (frames.collect(), t_ppb)
}

/// Verifies TOR-TXCAP-148 against its text: the smallest spread of the two bounds, the rate 0 and
/// the chords within the bounds, and of those that give it the one nearest to 0. The spread is made
/// of straight pieces between the chords, so its smallest value and the ends of the rates that give
/// it are among these.
#[test]
fn tor_txcap_148_random_frames_have_the_best_of_all_chords_and_bounds() {
    let (mut at_bound, mut nominal, mut chord, mut level) = (0, 0, 0, 0);
    for seed in 0..5000 {
        let (frames, t_ppb) = random_shared_frames(&mut Random(seed));
        let least = (1000 * i128::from(1_000_000_000 - t_ppb), 1_000_100_000);
        let most = (1000 * i128::from(1_000_000_000 + t_ppb), 999_900_000);
        let mut slopes = vec![(1000, 1), least, most];
        for (i, a) in frames.iter().enumerate() {
            let later = frames[i + 1..].iter().filter(|b| b.0 > a.0);
            slopes.extend(later.map(|b| (i128::from(b.1 - a.1), b.0 - a.0)));
        }
        slopes.retain(|&a| oracle::order(a, least).is_ge() && oracle::order(a, most).is_le());
        let spread = |&a: &(i128, i64)| oracle::spread_under(&frames, a);
        let smallest = slopes
            .iter()
            .map(spread)
            .min_by(|&a, &b| oracle::order(a, b));
        let smallest = smallest.unwrap();
        slopes.retain(|a| oracle::order(spread(a), smallest).is_eq());
        // How far 1000 (1 + r) lies from 1000.
        let off = |&(p, q): &(i128, i64)| ((p - 1000 * i128::from(q)).abs(), q);
        let best = slopes.iter().min_by(|a, b| oracle::order(off(a), off(b)));
        let (p, q) = *best.unwrap();

        let map = ClockMap::within(points(&frames), &bounds(t_ppb)).unwrap();
        assert!(
            has_slope(map, p, q),
            "{seed}: {p} / {q}, {map:?} of {frames:?}"
        );
        let width = (map.spread.width, map.spread.q);
        assert!(oracle::order(width, smallest).is_eq(), "{seed}: {frames:?}");

        let is = |a| oracle::order((p, q), a).is_eq();
        level += u32::from(slopes.iter().any(|&a| !is(a)));
        if is(least) || is(most) {
            at_bound += 1;
        } else if is((1000, 1)) {
            nominal += 1;
        } else {
            chord += 1;
        }
    }
    let seen = [at_bound, nominal, chord, level];
    assert!(seen.iter().all(|&times| times > 400), "{seen:?}");
}

/// The largest stamps and times of a run are in range within the bounds too.
#[test]
fn tor_txcap_148_the_largest_stamps_and_times_are_in_range() {
    let step_back = -2 * i64::from(u32::MAX);
    let frames = [
        (0, 0),
        (0, step_back),
        (1, LAST_NS),
        (LAST_US, LAST_NS),
        (LAST_US, 0),
    ];
    for t_ppb in [0, 100_000] {
        assert!(ClockMap::within(points(&frames), &bounds(t_ppb)).is_some());
    }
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
