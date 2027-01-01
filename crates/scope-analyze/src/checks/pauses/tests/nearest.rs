// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The placement of a capture that no placement fits: the size of the smallest spread, hand-made
//! captures, the text of TOR-TXCAP-111 tried on random ones, and the points pushed and held.

use std::cmp::Ordering;
use std::ops::Range;

use super::super::nearest::{Held, Start, aligned, most_points, nearest, smallest};
use super::super::search::{REMEMBERED_BYTES, Remembered, fitting};
use super::super::segments::{Chosen, Segment, long_enough, pauses_in_range, segments};
use super::super::{Seen, Tolerances};
use super::captures::{Draw, Drawn, FEW_FRAMES, judged_lengths, one_of};
use super::kit::{BOUND_NS, bench, every_ms, sent, seven, single, stamped, step_of};
use super::oracle::{self, Text};
use super::*;

/// The smallest spread of `before` and `segment` over the numbers `among` of parts of `part_us`,
/// and the smallest number with it, by the search; asserts that the text gives the same number,
/// that the spread is exact, and that the hull of `before` is left as it was.
fn found(before: &[(i64, i64)], segment: &[(i64, i64)], among: Range<u64>, part_us: i64) -> u64 {
    let mut first = hull(before);
    let (spread, part) = smallest(&mut first, &hull(segment), &among, part_us).unwrap();
    assert_eq!(first.upper(), hull(before).upper());
    assert_eq!(first.lower(), hull(before).lower());
    let all = |k: u64| {
        let by_us = i64::try_from(k).unwrap() * part_us;
        let moved = segment.iter().map(|&(e, s)| (e + by_us, s));
        before.iter().copied().chain(moved).collect::<Vec<_>>()
    };
    let spreads = among.clone().map(|k| (oracle::least_spread(&all(k)), k));
    let least = spreads.min_by(|a, b| oracle::order(a.0, b.0)).unwrap();
    assert_eq!(part, least.1, "{before:?} {segment:?}");
    // Every number is tried only when the last of the largest stamps comes before the first of the
    // smallest, whatever the number.
    let frames = all(part);
    let stamps = || frames.iter().map(|f| f.1);
    let (most, fewest) = (stamps().max(), stamps().min());
    let last_most = frames.iter().rposition(|f| Some(f.1) == most);
    let back = last_most < stamps().position(|s| Some(s) == fewest);
    let start = aligned(&first, &hull(segment), &among, part_us).unwrap();
    assert_eq!(start == Start::Anywhere, back, "{before:?} {segment:?}");
    let exact = hull(&frames).clock_map().unwrap().spread;
    assert_eq!(spread.order(exact), Some(Ordering::Equal));
    part
}

/// The short way to the smallest spread gives that of every pair of frames.
#[test]
fn the_least_spread_of_the_oracle_is_that_of_every_pair() {
    for seed in 0..3000 {
        let mut random = Random(seed);
        let mut e_us = 0;
        let steep = one_of(&mut random, &[-1000, 0, 7, 1000]);
        let frame = |_| {
            e_us += 1 + i64::from(random.below(9));
            (e_us, steep * e_us + i64::from(random.below(3000)))
        };
        let frames: Vec<(i64, i64)> = (0..2 + seed % 9).map(frame).collect();
        let want = oracle::smallest(&frames).spread;
        let least = oracle::least_spread(&frames);
        assert_eq!(oracle::order(least, want), Ordering::Equal, "{frames:?}");
    }
}

/// Verifies TOR-TXCAP-111: stamps that do not rise are best under the slope 0. A segment later than
/// them then belongs as far away as it can; one that overlaps them has the same spread everywhere.
#[test]
fn tor_txcap_111_frames_best_under_the_slope_0() {
    let level = [(0, 0), (1000, 0)];
    let at = |s_ns| found(&level, &[(0, s_ns), (10, s_ns)], 2..50, 1000);
    assert_eq!(at(100), 49);
    assert_eq!(at(0), 2);
    assert_eq!(at(-100), 49);
    let wide = [(0, 0), (10, 50), (20, 0)];
    assert_eq!(found(&wide, &[(0, 10), (10, 10)], 2..50, 1000), 2);
    assert_eq!(found(&wide, &[(0, -5), (10, 50), (20, -5)], 2..50, 1000), 2);
}

/// Verifies TOR-TXCAP-111: two frames have the spread 0 at every size, so the smallest is taken.
#[test]
fn tor_txcap_111_one_frame_on_each_side() {
    for s_ns in [5_000_000, 0, -7] {
        assert_eq!(found(&[(3, 0)], &[(5, s_ns)], 4..90, 1000), 4);
    }
}

/// Verifies TOR-TXCAP-111, 052: when the stamps only run back the best slope is below 0.
#[test]
fn stamps_that_run_back() {
    let back = [(0, 0), (1000, -10), (2000, -20)];
    assert_eq!(found(&back, &[(0, -40), (1000, -50)], 3..9, 1000), 4);
    assert_eq!(found(&back, &[(0, -41), (1000, -51)], 3..9, 1000), 4);
    assert_eq!(found(&back, &[(0, -100)], 3..9, 1000), 8);
    // The largest and the smallest stamp both before the segment, then both in it.
    assert_eq!(found(&back, &[(0, -5), (1000, -6)], 3..9, 1000), 3);
    assert_eq!(found(&[(0, -20)], &[(0, 0), (1000, -50)], 3..9, 1000), 3);
}

/// Verifies TOR-TXCAP-111: of two sizes of the same spread the smaller.
#[test]
fn tor_txcap_111_the_smaller_of_two_equal_ones() {
    // Clock steps of 7 a, then 24 a: the third frame is 2 a late on part 3 and 2 a early on 4.
    let before = [(0, 0), (1000, 7_000_000), (2000, 14_000_000)];
    assert_eq!(found(&before, &[(0, 24_000_000)], 3..9, 1000), 3);
    assert_eq!(found(&before, &[(0, 24_000_001)], 3..9, 1000), 4);
    // Clipped at either end.
    assert_eq!(found(&before, &[(0, 24_000_000)], 5..9, 1000), 5);
    assert_eq!(found(&before, &[(0, 70_000_000)], 3..9, 1000), 8);
    assert_eq!(found(&before, &[(0, 70_000_000)], 3..4, 1000), 3);
}

/// Verifies TOR-TXCAP-111, 052: the smallest spread of random frames, every number of parts tried.
#[test]
fn random_segments_lie_at_the_smallest_spread() {
    let (mut inner, mut many) = (0, 0);
    for seed in 0..5000 {
        let mut random = Random(seed);
        let drawn = FEW_FRAMES.capture(&mut random);
        let schedule = &drawn.schedule;
        let last = drawn.segments.len() - 1;
        // A quarter of them with stamps that run back.
        let sign = if seed % 4 == 0 { -1 } else { 1 };
        let turned = |frames: Vec<(i64, i64)>| -> Vec<(i64, i64)> {
            frames.iter().map(|&(e, s)| (e, sign * s)).collect()
        };
        let sent = |j: usize| drawn.placed(j, drawn.segments[j].position);
        let before = turned((0..last).flat_map(sent).collect());
        // On its own entries, or on those from another one on.
        let residue = match random.below(2) {
            0 => drawn.residue(last),
            _ => usize::try_from(random.next() % u64::try_from(schedule.repeat_len()).unwrap())
                .unwrap(),
        };
        let segment = turned(drawn.placed(last, u64::try_from(residue).unwrap()));
        let mut among = drawn.last_parts(residue);
        if among.is_empty() {
            among.end = among.start + 1;
        }
        let part = found(&before, &segment, among.clone(), schedule.repeat_us());
        many += u32::from(among.end - among.start > 2);
        inner += u32::from(part > among.start && part + 1 < among.end);
    }
    assert!(many > 1000 && inner > 400, "{many} {inner}");
}

#[test]
fn the_largest_stamps_and_times_of_a_size_are_in_range() {
    let step_back = -2 * i64::from(u32::MAX);
    let part_us = 128_000;
    let parts = u64::try_from(LAST_US / part_us).unwrap();
    let (befores, segments) = extreme_frames(LAST_US - 3 * part_us, step_back);
    for before in &befores {
        for segment in &segments {
            found(before, segment, parts - 2..parts, part_us);
            let all = smallest(
                &mut hull(before),
                &hull(segment),
                &(parts - 2..parts),
                1 << 50,
            );
            assert!(all.is_none(), "{before:?} {segment:?}");
        }
    }
}

/// The placement by the search with room for `most` points, and what it pushed and held.
fn placed_with(
    schedule: &Schedule,
    frames: &[Seen],
    tolerances: &Tolerances,
    most: usize,
) -> (Chosen, Held) {
    let cut = segments(frames);
    let cut: Vec<Segment> = Segment::all(&cut, schedule).unwrap();
    let mut held = Held::new(most);
    let found = nearest(schedule, &cut, tolerances, &mut held).unwrap();
    (found, held)
}

/// The text of the requirement for a capture.
fn text<'a>(
    schedule: &'a Schedule,
    segments: &'a [&'a [Seen]],
    tolerances: &'a Tolerances,
) -> Text<'a> {
    Text {
        schedule,
        segments,
        tolerances,
        drops: false,
        left_out: &[],
    }
}

/// The opening, the sizes and the frames on an entry of another VL of the placement of `frames`, a
/// capture that can be judged; asserts that it is that of the text with room for no point too.
fn placed(
    schedule: &Schedule,
    frames: &[Seen],
    tolerances: &Tolerances,
) -> (usize, Vec<u64>, Vec<usize>) {
    let segments = segments(frames);
    long_enough(&segments, schedule.len()).unwrap();
    pauses_in_range(&segments).unwrap();
    let text = text(schedule, &segments, tolerances);
    let (opening, sizes) = text.nearest();
    let want = Chosen {
        opening,
        sizes: sizes.clone(),
    };
    for most in [most_points(frames.len(), schedule.repeat_len()), 0] {
        let found = placed_with(schedule, frames, tolerances, most).0;
        assert_eq!(found, want, "{most}: {tolerances:?} {segments:?}");
    }
    let off = text.judged(&(opening, sizes.clone())).0;
    (opening, sizes, off)
}

/// Verifies TOR-TXCAP-111, 050: a frame missing, one too many and two exchanged, no pause: the
/// opening is the one with the fewest frames on an entry of another VL.
#[test]
fn frames_that_differ_without_a_pause() {
    let s = seven();
    let right = sent(&s, &[(3, 24)]);
    let differ = |frames: &[Seen]| placed(&s, frames, &bench());
    assert_eq!(differ(&right), (3, vec![], vec![]));
    // The VLs from entry 3 on: 2 0 1 0 0 1 0 and again.
    let mut missing = right.clone();
    missing.remove(17);
    assert_eq!(differ(&missing), (3, vec![], vec![18, 19]));
    let mut extra = right.clone();
    extra.insert(16, right[16]);
    extra[17].stamp_ns += 1;
    assert_eq!(differ(&extra), (3, vec![], vec![17, 19, 20, 21]));
    let mut exchanged = right.clone();
    (exchanged[8].vl, exchanged[9].vl) = (right[9].vl, right[8].vl);
    assert_eq!(differ(&exchanged), (3, vec![], vec![8, 9]));
}

/// Two VLs by turns, 8 entries a period, all as far apart: 16 ms.
fn even() -> Schedule {
    let schedule = Schedule::new(entries_of(&[(32_000, 0), (32_000, 16_000)]).unwrap());
    assert_eq!((schedule.len(), schedule.repeat_len()), (8, 2));
    schedule
}

/// Verifies TOR-TXCAP-111: the VLs of the frames come first, also where the stamps point to the
/// entries of the other VL.
#[test]
fn tor_txcap_111_the_fewest_frames_off_their_vl_come_before_the_smallest_spread() {
    let (s, tolerances) = (even(), bench());
    let mut frames = sent(&s, &[(1, 18), (25, 40)]);
    for frame in &mut frames[17..] {
        frame.stamp_ns += 16_000_000;
    }
    let (opening, sizes, off) = placed(&s, &frames, &tolerances);
    assert_eq!((opening, sizes, off), (1, vec![7], vec![]));
    let cut = segments(&frames);
    let judged = |size| text(&s, &cut, &tolerances).judged(&(1, vec![size]));
    assert!(oracle::order(judged(7).1, (0, 1)).is_gt());
    assert!(oracle::order(judged(8).1, (0, 1)).is_eq());
}

/// Verifies TOR-TXCAP-111: of two sizes of the same spread the smaller.
#[test]
fn tor_txcap_111_of_sizes_of_the_same_spread_the_smaller_is_taken() {
    // 1.4 periods from frame to frame, so that both sizes are candidates.
    let clock = 7 * 26_000_000;
    let at = |i: i64, marked: bool| Seen {
        vl: Some(0),
        stamp_ns: clock / 7 * i,
        losses_before: u64::from(marked),
    };
    let frames = |last| [at(0, false), at(7, false), at(14, false), at(last, true)];
    assert_eq!(placed(&single(), &frames(24), &bench()).1, [0]);
    assert_eq!(placed(&single(), &frames(25), &bench()).1, [1]);
}

/// Verifies TOR-TXCAP-111: so of two sizes that differ by less than a repeated part of the
/// schedule.
#[test]
fn tor_txcap_111_the_smaller_of_two_sizes_of_one_spread_on_two_entries() {
    let s = Schedule::new(entries_of(&[(128_000, 0), (128_000, 64_000)]).unwrap());
    let stamps = [
        &[48, 144, 176][..],
        &[208, 336, 336],
        &[496, 528, 576, 576, 576],
    ];
    let in_ns = |stamps: &[i64]| stamps.iter().map(|ms| ms * 1_000_000).collect();
    let mut frames = stamped(&stamps.map(in_ns));
    off_all(&mut frames);
    let tolerances = Tolerances {
        j_ns: 112_000_000,
        ls_ns: 112_000_000,
        acc_ns: 0,
        t_ppb: 0,
    };
    let (opening, sizes, _) = placed(&s, &frames, &tolerances);
    assert_eq!((opening, sizes), (0, vec![0, 1]));
    let cut = segments(&frames);
    let spread = |size| {
        let text = text(&s, &cut, &tolerances);
        text.judged(&(0, vec![0, size])).1
    };
    assert!(oracle::order(spread(1), spread(2)).is_eq());
}

/// Verifies TOR-TXCAP-111, 093: a size is taken only when its entry is a candidate by the step of
/// the stamps, one ns less makes it none.
#[test]
fn a_nearest_size_at_the_bound_of_the_step_and_below() {
    let size = |step_ns| {
        let (frames, tolerances) = step_of(step_ns);
        placed(&single(), &frames, &tolerances).1
    };
    assert_eq!(size(BOUND_NS), [1]);
    assert_eq!(size(BOUND_NS - 1), [0]);
}

/// Verifies TOR-TXCAP-111: the first frame may lie on an entry of another VL.
#[test]
fn tor_txcap_111_an_opening_of_another_vl() {
    let s = seven();
    for vl in [None, Some(0)] {
        let mut frames = sent(&s, &[(3, 18), (30, 38)]);
        frames[0].vl = vl;
        assert_eq!(placed(&s, &frames, &bench()), (3, vec![12], vec![0]));
    }
}

/// Makes `frames` frames of no VL.
fn off_all(frames: &mut [Seen]) {
    for frame in frames {
        frame.vl = None;
    }
}

/// Verifies TOR-TXCAP-111, 050: openings of equally many frames off their VL: the smallest spread,
/// then the earliest.
#[test]
fn openings_of_equally_many_frames_off_their_vl() {
    let s = seven();
    let mut frames = sent(&s, &[(3, 18), (30, 38)]);
    off_all(&mut frames);
    let every: Vec<usize> = (0..23).collect();
    assert_eq!(placed(&s, &frames, &bench()), (3, vec![12], every));
    // All entries as far apart: both openings have the spread 0.
    let even = even();
    let mut frames = sent(&even, &[(1, 18), (25, 40)]);
    off_all(&mut frames);
    let (opening, sizes, _) = placed(&even, &frames, &bench());
    assert_eq!((opening, sizes), (0, vec![7]));
}

/// Verifies TOR-TXCAP-111, 093: a short pause has fewer candidates than the schedule entries: the
/// fewest frames off their VL among these, not the entries that would carry all of them.
#[test]
fn a_pause_of_fewer_candidates_than_entries() {
    let s = seven();
    let mut frames = sent(&s, &[(3, 18), (22, 30)]);
    // The second segment 1 ms after the last frame, on 50 ms: only the next entry, on 65 ms, and
    // a step of 20 ms the next two.
    let begin_ns = frames[14].stamp_ns;
    let sent_ns = frames[15].stamp_ns;
    for (step_ns, most) in [(1_000_000, 0), (23_500_000, 1)] {
        for frame in &mut frames[15..] {
            frame.stamp_ns += begin_ns + step_ns - sent_ns;
        }
        let (opening, sizes, off) = placed(&s, &frames, &bench());
        assert_eq!(opening, 3);
        assert!(sizes[0] <= most && !off.is_empty(), "{sizes:?} {off:?}");
        for frame in &mut frames[15..] {
            frame.stamp_ns -= begin_ns + step_ns - sent_ns;
        }
    }
}

/// Verifies TOR-TXCAP-111: frames lost without a mark bend the clock map, so the size of the
/// smallest spread is two periods below the true one.
#[test]
fn tor_txcap_111_a_loss_without_a_mark_bends_the_rate() {
    let schedule =
        Schedule::new(entries_of(&[(64_000, 2000), (128_000, 50_000), (16_000, 10_000)]).unwrap());
    assert_eq!((schedule.len(), schedule.repeat_len()), (11, 11));
    // From entry 4 on; the frames 100 to 149 are lost without a mark, 271 more with one.
    let mut frames = sent(&schedule, &[(4, 104), (154, 434), (705, 1731)]);
    frames[100].losses_before = 0;
    let tolerances = Tolerances {
        j_ns: 196_960,
        ls_ns: 200_964,
        acc_ns: 2000,
        t_ppb: 20_000,
    };
    let cut = segments(&frames);
    assert_eq!(cut[0].len(), 380);
    let text = text(&schedule, &cut, &tolerances);
    let judged = |size| text.judged(&(10, vec![size]));
    let off = judged(249).0.len();
    assert_eq!([260, 271].map(|size| judged(size).0.len()), [off; 2]);
    // The spread is at least the distance of a frame from the chord of one before and one after.
    let fraction = |size: u64, [i, k, j]: [usize; 3]| {
        let at = |i: usize| {
            let position = 10 + u64::try_from(i).unwrap() + if i < 380 { 0 } else { size };
            (schedule.e_us(position).unwrap(), frames[i].stamp_ns)
        };
        let (a, b, c) = (at(i), at(k), at(j));
        let run = i128::from(c.0 - a.0);
        let off = i128::from(c.1 - a.1) * i128::from(b.0 - a.0) - i128::from(b.1 - a.1) * run;
        (off.abs(), c.0 - a.0)
    };
    let bound = |size, middle| fraction(size, [92, middle, frames.len() - 1]);
    let spread = judged(249).1;
    assert!(oracle::order(bound(249, 100), spread).is_eq(), "{spread:?}");
    for (size, middle) in [(238, 380), (260, 100), (271, 100)] {
        assert!(oracle::order(bound(size, middle), spread).is_gt(), "{size}");
    }
    for most in [most_points(frames.len(), 11), 0] {
        let found = placed_with(&schedule, &frames, &tolerances, most).0;
        assert_eq!((found.opening, found.sizes), (10, vec![249]));
    }
}

/// Verifies TOR-TXCAP-111: an opening with too many frames off their VL is given up early, one with
/// as many as the best so far is not.
#[test]
fn tor_txcap_111_openings_are_given_up_by_their_frames_off_the_vl_only() {
    let s = seven();
    let mut frames = sent(&s, &[(3, 38), (50, 70)]);
    frames[5].vl = None;
    assert_eq!(placed(&s, &frames, &bench()), (3, vec![12], vec![5]));
    let counts = placed_with(&s, &frames, &bench(), 1000).1.counts;
    assert!(counts.pushed <= frames.len(), "{}", counts.pushed);
    // Every opening on VL 0 has 6 frames off in the first segment, the others 7, and a frame of no
    // VL in the second is one more for all: the others end before their hull is made.
    let mut frames = sent(&s, &[(4, 19), (30, 37)]);
    for frame in &mut frames[..15] {
        frame.vl = Some(0);
    }
    frames[17].vl = None;
    assert_eq!(placed(&s, &frames, &bench()).2.len(), 7);
    let counts = placed_with(&s, &frames, &bench(), 1000).1.counts;
    assert!(counts.pushed <= 4 * 15 + 2 * 7, "{}", counts.pushed);
    // Openings 0 and 4 have equally many here, and the later one the smaller spread.
    let mut frames = sent(&s, &[(4, 19)]);
    for frame in &mut frames {
        frame.vl = Some(0);
    }
    let (opening, _, off) = placed(&s, &frames, &bench());
    let off_from = |opening| {
        let cut = segments(&frames);
        let tolerances = bench();
        let text = text(&s, &cut, &tolerances);
        text.judged(&(opening, vec![])).0.len()
    };
    let first = (0..7).min_by_key(|&o| off_from(o)).unwrap();
    assert!(first < opening, "{first} {opening}");
    assert_eq!(off_from(first), off.len());
}

/// Frames of no VL on the entries `runs` of `schedule`, each late by up to `jitter_ns`.
fn of_no_vl(schedule: &Schedule, runs: &[(u64, u64)], jitter_ns: u32) -> Vec<Seen> {
    let mut random = Random(5);
    let mut frames = sent(schedule, runs);
    for frame in &mut frames {
        frame.vl = None;
        frame.stamp_ns += i64::from(random.below(jitter_ns + 1));
    }
    frames
}

/// The hull of a segment at a position of the schedule is made once for all openings, and from the
/// frames only that can lie on it.
#[test]
fn the_points_pushed_do_not_grow_with_the_openings_times_the_entries() {
    let s = seven();
    let runs = [(3, 24), (40, 50), (61, 69), (90, 104), (200, 207)];
    let frames = of_no_vl(&s, &runs, 40_000);
    placed(&s, &frames, &bench());
    let most = most_points(frames.len(), 7);
    let counts = placed_with(&s, &frames, &bench(), most).1.counts;
    assert!(counts.pushed <= 2 * 7 * frames.len(), "{}", counts.pushed);
    assert!(counts.pushed > 7 * frames.len(), "{}", counts.pushed);
    assert!(counts.peak < 1000, "{}", counts.peak);
    // Two long segments of 1000 and 2000 periods.
    let frames = of_no_vl(&s, &[(3, 7003), (7100, 21100)], 40_000);
    let most = most_points(frames.len(), 7);
    let counts = placed_with(&s, &frames, &bench(), most).1.counts;
    assert!(counts.pushed < 7 * frames.len() / 10, "{}", counts.pushed);
}

/// Stamps on a curve put every frame on the hull: the points held stay near the limit, and the
/// placement is the same at every limit.
#[test]
fn the_points_held_stay_at_the_limit_and_the_hulls_of_one_opening() {
    // 8 entries, all as far apart, so that the square of its number puts every frame on the hull.
    let vls: Vec<(u32, u32)> = (0..8).map(|i| (128_000, 16_000 * i)).collect();
    let s = Schedule::new(entries_of(&vls).unwrap());
    let curve = |lengths: &[i64]| {
        let (mut segments, mut from) = (Vec::new(), 0);
        for &length in lengths {
            segments.push((from..from + length).map(|i| i * i * 10_000_000).collect());
            from += length;
        }
        let mut frames = stamped(&segments);
        off_all(&mut frames);
        frames
    };
    let frames = curve(&[60, 40, 50]);
    assert_eq!(most_points(150, 8), 4 * 158 + (1 << 20));
    let whole = placed_with(&s, &frames, &bench(), usize::MAX);
    // The hull of all frames, that of a segment and the points of a size tried.
    let one = frames.len() + 2 * 60 + 6;
    for most in [0, 200, 400, 700, 1000] {
        let (found, Held { counts, .. }) = placed_with(&s, &frames, &bench(), most);
        assert_eq!(found, whole.0, "{most}");
        assert!(counts.peak <= most + one, "{most}: {}", counts.peak);
        assert!(counts.pushed >= whole.1.counts.pushed, "{most}");
    }
    assert!(whole.1.counts.peak > 1000 + one, "{}", whole.1.counts.peak);
    placed(&s, &curve(&[17, 8, 9]), &bench());
}

/// Changes some frames of a capture: of no VL, of another VL, lost without a mark, sent twice,
/// exchanged, or all of a segment of no VL.
fn spoil(frames: &mut Vec<Seen>, random: &mut Random) {
    let any = |random: &mut Random, count: usize| {
        usize::try_from(random.next() % u64::try_from(count).unwrap()).unwrap()
    };
    for _ in 0..random.below(5) {
        let i = any(random, frames.len());
        match random.below(6) {
            0 => frames[i].vl = None,
            1 => frames[i].vl = Some(any(random, 3)),
            2 if frames.len() > 1 => {
                let gone = frames.remove(i);
                if let Some(next) = frames.get_mut(i) {
                    next.losses_before += gone.losses_before;
                }
            }
            3 => {
                let again = Seen {
                    losses_before: 0,
                    ..frames[i]
                };
                frames.insert(i + 1, again);
            }
            4 if i > 0 => {
                (frames[i].vl, frames[i - 1].vl) = (frames[i - 1].vl, frames[i].vl);
            }
            _ => {
                let end = (i + any(random, 20)).min(frames.len());
                off_all(&mut frames[i..end]);
            }
        }
    }
    if random.below(12) == 0 {
        off_all(frames);
    }
}

/// Verifies TOR-TXCAP-111 against its text: every opening of the period, pause by pause every size,
/// also with room for no point and for few.
#[test]
fn tor_txcap_111_random_captures_have_the_placement_of_the_text() {
    let draw = Draw {
        least_bag: 5,
        most_vls: 4,
        lengths: |random, entries| {
            let segments = one_of(random, &[1, 2, 2, 3, 3, 4]);
            judged_lengths(random, entries, segments)
        },
        longest: |random, part, pauses| match pauses {
            1 => one_of(random, &[1, 5, 12]) * part,
            _ => one_of(random, &[0, 1, part, 4 * part]),
        },
    };
    let (mut unfit, mut off, mut apart, mut later) = (0, 0, 0, 0);
    let mut judge = |drawn: &Drawn, random: &mut Random, seed: u64| {
        let mut frames = drawn.seen();
        spoil(&mut frames, random);
        let (schedule, tolerances) = (&drawn.schedule, &drawn.tolerances);
        let cut = segments(&frames);
        if long_enough(&cut, schedule.len()).is_err() {
            return;
        }
        let text = text(schedule, &cut, tolerances);
        let want = text.nearest();
        for most in [usize::MAX, 0, 50, 150] {
            let found = placed_with(schedule, &frames, tolerances, most).0;
            assert_eq!(
                (found.opening, &found.sizes),
                (want.0, &want.1),
                "{seed} {most}"
            );
        }
        let ready: Vec<Segment> = Segment::all(&cut, schedule).unwrap();
        let mut remembered = Remembered::new(REMEMBERED_BYTES);
        let fits = fitting(schedule, &ready, tolerances, &mut remembered, None);
        if fits == Ok(None) {
            unfit += 1;
            let (frames_off, spread) = text.judged(&want);
            off += u32::from(!frames_off.is_empty());
            let limit = (i128::from(tolerances.ls_ns), 1);
            apart += u32::from(oracle::order(spread, limit).is_gt());
            let fewest = |o: usize| ready[0].mismatches[o];
            let first = (0..schedule.repeat_len())
                .min_by_key(|&o| fewest(o))
                .unwrap();
            later += u32::from(first != want.0);
        }
    };
    for seed in 0..5000 {
        let mut random = Random(seed);
        let drawn = draw.capture(&mut random);
        judge(&drawn, &mut random, seed);
    }
    let counts = [unfit, off, apart, later];
    assert!(
        unfit > 3000 && off > 2000 && apart > 1000 && later > 100,
        "{counts:?}"
    );
}

/// One entry in every ms: one opening, and many sizes of a long pause.
#[test]
fn a_long_pause_of_a_schedule_of_one_vl() {
    let s = every_ms();
    let late = |i: i64| if i % 128 < 64 { 0 } else { 700_000 };
    let segment = |from: i64, count: i64| -> Vec<i64> {
        (from..from + count)
            .map(|i| i * 1_000_000 + late(i))
            .collect()
    };
    let hour = 3_599_000;
    let frames = stamped(&[segment(0, 257), segment(hour, 128)]);
    let tolerances = bench();
    let most = most_points(frames.len(), 1);
    let found = placed_with(&s, &frames, &tolerances, most).0;
    assert_eq!(found.opening, 0);
    // By the text among the sizes around it: the others lie farther on either side.
    let cut = segments(&frames);
    let text = text(&s, &cut, &tolerances);
    let size = found.sizes[0];
    let spread = |size| text.judged(&(0, vec![size])).1;
    let near = (size - 300..size).map(spread);
    assert!(
        near.clone()
            .all(|other| oracle::order(other, spread(size)).is_gt())
    );
    let far = (size + 1..size + 300).map(spread);
    assert!(
        far.clone()
            .all(|other| oracle::order(other, spread(size)).is_ge())
    );
    assert!(size.abs_diff(u64::try_from(hour).unwrap()) < 5000, "{size}");
    assert_eq!(frames[256].stamp_ns / PERIOD_NS, 2);
}
