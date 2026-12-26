// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The regions of clock maps: what they hold, how they meet, what is left outside of one, and the
//! sizes of a pause they allow.

use std::cmp::Ordering;
use std::ops::Range;

use super::super::hull::{Hull, Point};
use super::super::region::{Extent, Region};
use super::captures::{Drawn, FEW_FRAMES, one_of};
use super::{LAST_NS, LAST_US, Random, extreme_frames, oracle, region};

/// A clock map: the slope p / q and the offset m / q, q above 0.
type Map = (i128, i128, i128);

/// How the offset of `map` compares with that of the border `line` at its slope.
fn against(map: Map, line: Point) -> Ordering {
    let (p, m, q) = map;
    m.cmp(&(i128::from(line.s_ns) * q - p * i128::from(line.e_us)))
}

/// Whether `region` holds `map`.
fn holds(region: &Region, map: Map) -> bool {
    region.extent() != Extent::Empty
        && (0..=region.steepest * map.2).contains(&map.0)
        && region.above().iter().all(|&l| against(map, l).is_le())
        && region.below().iter().all(|&l| against(map, l).is_ge())
}

/// Whether `map` lies in `region` off all its lines.
fn holds_inside(region: &Region, map: Map) -> bool {
    holds(region, map)
        && region.above().iter().all(|&l| against(map, l).is_lt())
        && region.below().iter().all(|&l| against(map, l).is_gt())
}

/// Whether `map` gives every frame a delay from its offset to `ls_ns` above it.
fn fits(frames: &[(i64, i64)], ls_ns: i64, map: Map) -> bool {
    let (p, m, q) = map;
    frames.iter().all(|&(e, s)| {
        let late = i128::from(s) * q - p * i128::from(e) - m;
        (0..=i128::from(ls_ns) * q).contains(&late)
    })
}

/// The lines of `regions`.
fn lines(regions: &[&Region]) -> Vec<Point> {
    let all = |r: &&Region| [r.above(), r.below()].concat();
    regions.iter().flat_map(all).collect()
}

/// The values of `sorted` in order without repeats, and one between each two; each a fraction.
fn with_middles(mut values: Vec<(i128, i128)>) -> Vec<(i128, i128)> {
    values.sort_by(|a, b| (a.0 * b.1).cmp(&(b.0 * a.1)));
    values.dedup_by(|a, b| a.0 * b.1 == b.0 * a.1);
    let middle = |w: &[(i128, i128)]| (w[0].0 * w[1].1 + w[1].0 * w[0].1, 2 * w[0].1 * w[1].1);
    let middles: Vec<_> = values.windows(2).map(middle).collect();
    values.extend(middles);
    values
}

/// Maps on every corner, every edge and every face the lines make of the slopes from 0 to
/// `steepest`.
fn maps(lines: &[Point], steepest: i128) -> Vec<Map> {
    let mut slopes = vec![(0, 1), (steepest, 1)];
    for (i, a) in lines.iter().enumerate() {
        for b in &lines[i + 1..] {
            let (run, rise) = (i128::from(b.e_us - a.e_us), i128::from(b.s_ns - a.s_ns));
            let (p, q) = (rise * run.signum(), run.abs());
            if q > 0 && (0..=steepest * q).contains(&p) {
                slopes.push((p, q));
            }
        }
    }
    let mut maps = Vec::new();
    for (p, q) in with_middles(slopes) {
        let at = |l: &Point| i128::from(l.s_ns) * q - p * i128::from(l.e_us);
        let mut offsets: Vec<_> = lines.iter().map(|l| (at(l), 1)).collect();
        let ends = (
            offsets.iter().min().unwrap().0,
            offsets.iter().max().unwrap().0,
        );
        offsets.extend([(ends.0 - 1, 1), (ends.1 + 1, 1)]);
        maps.extend(
            with_middles(offsets)
                .iter()
                .map(|&(m, d)| (p * d, m, q * d)),
        );
    }
    maps
}

/// Asserts that `region` holds the clock maps that fit `frames` and no other.
fn assert_fits(region: &Region, frames: &[(i64, i64)], ls_ns: i64, context: &str) {
    let frame_lines = |&(e_us, s): &(i64, i64)| [s, s - ls_ns].map(|s_ns| Point { e_us, s_ns });
    let mut all: Vec<Point> = frames.iter().flat_map(frame_lines).collect();
    all.extend(lines(&[region]));
    for map in maps(&all, region.steepest) {
        let want = fits(frames, ls_ns, map);
        assert_eq!(holds(region, map), want, "{context}: {map:?} {region:?}");
    }
}

/// Verifies TOR-TXCAP-052: one frame fits under every slope, at the offsets of a strip.
#[test]
fn tor_txcap_052_the_region_of_one_frame_is_a_strip() {
    let frame = [(10, 500)];
    let region = region(&frame, 100, 2000);
    assert_eq!((region.extent(), region.steepest), (Extent::Area, 2000));
    assert_eq!(
        region.above(),
        [Point {
            e_us: 10,
            s_ns: 500
        }]
    );
    assert_eq!(
        region.below(),
        [Point {
            e_us: 10,
            s_ns: 400
        }]
    );
    assert_fits(&region, &frame, 100, "one frame");
}

/// Verifies TOR-TXCAP-052: frames whose spread is exactly Ls fit at one clock map, those of 1 ns
/// more at none.
#[test]
fn tor_txcap_052_a_spread_of_exactly_the_limit_leaves_one_map() {
    // Under the slope 1000 of the outer frames the middle one is late by 400.
    let frames = [(0, 0), (1000, 1_000_400), (2000, 2_000_000)];
    let at_limit = region(&frames, 400, 3_000_000);
    assert_eq!(at_limit.extent(), Extent::Point);
    assert!(holds(&at_limit, (1000, 0, 1)));
    assert_fits(&at_limit, &frames, 400, "at the limit");
    let above = region(&frames, 399, 3_000_000);
    assert_eq!(above.extent(), Extent::Empty);
    assert_fits(&above, &frames, 399, "above the limit");
    let below = region(&frames, 401, 3_000_000);
    assert_eq!(below.extent(), Extent::Area);
    assert_fits(&below, &frames, 401, "below the limit");
}

/// Verifies TOR-TXCAP-052: equal stamps fit under the slope 0.
#[test]
fn tor_txcap_052_equal_stamps_fit_under_the_slope_0() {
    let frames = [(0, 7), (1000, 7), (4000, 7)];
    let region = region(&frames, 100, 107);
    assert_eq!(region.extent(), Extent::Area);
    assert!(holds(&region, (0, 7, 1)) && holds(&region, (0, -93, 1)));
    assert_fits(&region, &frames, 100, "equal stamps");
}

/// Verifies TOR-TXCAP-052: stamps that step back fit under the slope 0 up to a step of Ls.
#[test]
fn tor_txcap_052_stamps_that_step_back_fit_up_to_the_limit() {
    let back = |by_ns: i64| region(&[(0, 0), (1000, -by_ns)], 100, 200);
    let at_limit = back(100);
    assert_eq!(at_limit.extent(), Extent::Point);
    assert!(holds(&at_limit, (0, -100, 1)));
    assert_eq!(back(99).extent(), Extent::Area);
    assert_eq!(back(101).extent(), Extent::Empty);
}

/// Two strips of one entry that touch along a line, and a third that touches that line in a point.
#[test]
fn regions_meet_in_a_segment_and_in_a_point() {
    let strip = |e_us, s_ns| region(&[(e_us, s_ns)], 100, 500);
    // Offsets from -100 to 0 and from 0 to 100: the segment of the offset 0.
    let segment = strip(0, 0).met(&strip(0, 100), 0).unwrap();
    assert_eq!(segment.extent(), Extent::Segment);
    assert!(holds(&segment, (0, 0, 1)) && holds(&segment, (500, 0, 1)));
    assert!(!holds(&segment, (250, 1, 1)) && !holds(&segment, (250, -1, 1)));
    // The offset 0 is at most 0 - a: only at the slope 0.
    let point = segment.met(&strip(1, 0), 0).unwrap();
    assert_eq!(point.extent(), Extent::Point);
    assert!(holds(&point, (0, 0, 1)) && !holds(&point, (1, 0, 500)));
    // A part of the segment, its ends defined by the lines across it.
    let shorter = segment.met(&strip(1, 300), 0).unwrap();
    assert_eq!(shorter.extent(), Extent::Segment);
    assert!(holds(&shorter, (200, 0, 1)) && holds(&shorter, (300, 0, 1)));
    assert!(!holds(&shorter, (199, 0, 1)) && !holds(&shorter, (301, 0, 1)));
    // Met with a strip apart from it nothing is left, and nothing comes back.
    let empty = point.met(&strip(0, 101), 0).unwrap();
    assert_eq!(empty.extent(), Extent::Empty);
    assert_eq!(empty.met(&segment, 0).unwrap().extent(), Extent::Empty);
    assert_eq!(segment.met(&empty, 0).unwrap().extent(), Extent::Empty);
}

#[test]
fn a_region_met_by_a_later_segment_is_that_of_all_frames() {
    let (first, later) = ([(0, 0), (3, 40)], [(1, 5), (4, 25)]);
    let met = region(&first, 30, 90).met(&region(&later, 30, 90), 6);
    let all = [(0, 0), (3, 40), (7, 5), (10, 25)];
    assert_eq!(met.as_ref().unwrap().steepest, 90);
    assert_fits(&met.unwrap(), &all, 30, "moved by 6");
}

#[test]
fn a_line_that_touches_an_area_in_a_corner_is_not_kept() {
    // Slopes from 300 to 400: the upper line of the first frame reaches the corner at 300, that of
    // the last one the corner at 400.
    let frames = [(0, 0), (1, 300), (2, 700)];
    let region = region(&frames, 100, 500);
    let line = |e_us, s_ns| Point { e_us, s_ns };
    assert_eq!(region.above(), [line(1, 300)]);
    assert_eq!(region.below(), [line(0, -100), line(2, 600)]);
    assert_fits(&region, &frames, 100, "corners");
}

/// A region keeps no line it does not need, 16 bytes each, and little beside them.
#[test]
fn a_region_is_small() {
    // 1000 frames on a curve, all on the lower hull, half of them within the limit of a line.
    let curve: Vec<(i64, i64)> = (0..1000).map(|e| (e, e * e)).collect();
    let own = region(&curve, 300_000, 1_300_000);
    let count = own.above().len() + own.below().len();
    assert!((4..1002).contains(&count), "{count}");
    let strip = region(&[(500, 250_000)], 10, 1_300_000);
    let met = own.met(&strip, 0).unwrap();
    assert!(met.above().len() + met.below().len() <= count + 2);
    assert_eq!(size_of::<Point>(), 16);
    assert!(size_of::<Region>() <= 64);
}

/// Asserts what [`Region::outside`] promises: the pieces lie in `from`, hold all of it that is not
/// in `cut`, and share only borders with `cut` and with each other. Gives the pieces.
fn assert_cut(from: &Region, cut: &Region, context: &str) -> Vec<Region> {
    let pieces = from.outside(cut).unwrap();
    let mut all = vec![from, cut];
    all.extend(&pieces);
    for map in maps(&lines(&all), from.steepest) {
        let holding = pieces.iter().filter(|p| holds(p, map)).count();
        let context = || format!("{context}: {map:?} {from:?} {cut:?} {pieces:?}");
        if holds(from, map) {
            assert!(holding > 0 || holds(cut, map), "lost, {}", context());
        } else {
            assert_eq!(holding, 0, "added, {}", context());
        }
        let inside = pieces.iter().filter(|p| holds_inside(p, map)).count();
        assert!(inside <= 1, "twice, {}", context());
        assert!(
            holding == 0 || !holds_inside(cut, map),
            "kept, {}",
            context()
        );
    }
    for piece in &pieces {
        assert_eq!(piece.extent(), from.extent(), "{context}: {piece:?}");
    }
    pieces
}

#[test]
fn a_region_apart_from_another_or_touching_it_stays_whole() {
    let strip = |e_us, s_ns| region(&[(e_us, s_ns)], 100, 500);
    let a = strip(0, 0);
    // Apart, touching along a line, touching in a point.
    let point = strip(0, 100).met(&strip(1, 0), 0).unwrap();
    assert_eq!(point.extent(), Extent::Point);
    for other in [strip(0, 201), strip(0, 100), point] {
        let pieces = assert_cut(&a, &other, "apart");
        assert_eq!(pieces.len(), 1);
        assert_eq!(
            (pieces[0].above(), pieces[0].below()),
            (a.above(), a.below())
        );
        assert_cut(&other, &a, "the other way");
    }
}

#[test]
fn a_region_inside_another_leaves_nothing() {
    let outer = region(&[(5, 100)], 100, 500);
    let inner = region(&[(5, 100), (8, 150)], 100, 500);
    assert!(assert_cut(&inner, &outer, "inside").is_empty());
    assert!(assert_cut(&outer, &outer, "itself").is_empty());
    assert!(!assert_cut(&outer, &inner, "around").is_empty());
}

#[test]
fn crossing_regions_leave_the_pieces_outside() {
    let a = region(&[(0, 0)], 100, 500);
    let b = region(&[(2, 100)], 100, 500);
    // The strip of the one is cut by that of the other into the slopes before and after it.
    assert_eq!(assert_cut(&a, &b, "crossing").len(), 2);
    assert_eq!(assert_cut(&b, &a, "crossing").len(), 2);
}

#[test]
fn points_and_segments_are_cut_out() {
    let strip = |e_us, s_ns| region(&[(e_us, s_ns)], 100, 500);
    // The offset 0 at the slopes from 0 to 500, and from 200 to 300.
    let segment = strip(0, 0).met(&strip(0, 100), 0).unwrap();
    let shorter = segment.met(&strip(1, 300), 0).unwrap();
    let point = segment.met(&strip(1, 0), 0).unwrap();
    let area = strip(1, 300);
    // A segment across an area, and one along its border.
    assert_eq!(assert_cut(&segment, &area, "across").len(), 2);
    assert!(assert_cut(&segment, &strip(0, 0), "along the border").is_empty());
    assert_eq!(assert_cut(&segment, &shorter, "of a segment").len(), 2);
    assert!(assert_cut(&shorter, &segment, "in a segment").is_empty());
    // A point goes when it is held, on a border too.
    assert!(assert_cut(&point, &segment, "point in a segment").is_empty());
    assert!(assert_cut(&point, &strip(0, 50), "point in an area").is_empty());
    assert!(assert_cut(&point, &point, "point in itself").is_empty());
    assert_eq!(assert_cut(&point, &shorter, "point apart").len(), 1);
    // What is smaller takes nothing away.
    assert_eq!(
        assert_cut(&area, &segment, "segment out of an area").len(),
        1
    );
    assert_eq!(
        assert_cut(&segment, &point, "point out of a segment").len(),
        1
    );
}

/// A random region of small numbers and its frames, two of which may have one entry, so that
/// regions that meet in lines and points are drawn too.
fn small(random: &mut Random, ls_ns: i64) -> (Region, Vec<(i64, i64)>) {
    let mut small = region(&[(0, 0)], 1000, 40);
    let mut frames = Vec::new();
    for _ in 0..=random.below(3) {
        let frame = (i64::from(random.below(4)), i64::from(random.below(12)));
        let met = small.met(&region(&[frame], ls_ns, 40), 0).unwrap();
        if met.extent() == Extent::Empty {
            break;
        }
        small = met;
        frames.push(frame);
    }
    (small, frames)
}

/// Verifies TOR-TXCAP-052: random regions hold the maps that fit their frames, and what is left of
/// one outside another is all that is not in it.
#[test]
fn tor_txcap_052_random_regions_are_cut_without_a_loss() {
    let mut extents = [0; 4];
    let (mut whole, mut gone, mut several) = (0, 0, 0);
    for seed in 0..3000 {
        let mut random = Random(seed);
        let ls_ns = i64::from(one_of(&mut random, &[2, 4, 10]));
        let (a, frames) = small(&mut random, ls_ns);
        let (b, _) = small(&mut random, ls_ns);
        for map in maps(&lines(&[&a]), 40) {
            let want = fits(&frames, ls_ns, map) && fits(&[(0, 0)], 1000, map);
            assert_eq!(holds(&a, map), want, "{seed}: {map:?} {frames:?} {a:?}");
        }
        for (from, cut) in [(&a, &b), (&b, &a)] {
            let index = [Extent::Empty, Extent::Point, Extent::Segment, Extent::Area];
            extents[index.iter().position(|&e| e == from.extent()).unwrap()] += 1;
            let pieces = assert_cut(from, cut, &seed.to_string());
            whole += u32::from(pieces.len() == 1);
            gone += u32::from(pieces.is_empty());
            several += u32::from(pieces.len() > 1);
        }
    }
    assert_eq!(extents[0], 0);
    assert!(extents[1..].iter().all(|&n| n > 50), "{extents:?}");
    assert!(
        whole > 100 && gone > 100 && several > 100,
        "{whole} {gone} {several}"
    );
}

/// What is left outside several regions is what each leaves of the rest of the ones before it.
#[test]
fn random_regions_are_cut_one_after_another() {
    let mut whole = 0;
    for seed in 0..3000 {
        let mut random = Random(seed);
        let mut draw = || small(&mut random, 4).0;
        let from = draw();
        let others = [draw(), draw(), draw()];
        let mut want = vec![from.clone()];
        for other in &others {
            let outside = |r: &Region| r.outside(other).unwrap();
            want = want.iter().flat_map(outside).collect();
        }
        let sides = |r: &Region| [r.above(), r.below()].map(<[Point]>::to_vec);
        let left = from.clone().outside_all(&others).unwrap();
        let found: Vec<_> = left.iter().map(sides).collect();
        let want: Vec<_> = want.iter().map(sides).collect();
        assert_eq!(found, want, "{seed}: {from:?} {others:?}");
        whole += u32::from(found == [sides(&from)]);
    }
    assert!((300..2700).contains(&whole), "{whole}");
}

/// The sizes among 0 to 49 parts of 1000 us at which a frame stamped `s_ns` fits after `frames`
/// under a slope from 0 up; Ls 100.
fn sizes_after(frames: &[(i64, i64)], s_ns: i64) -> Range<u64> {
    let later = region(&[(0, s_ns)], 100, 1 << 40);
    let before = region(frames, 100, 1 << 40);
    before.sizes(&later, 1000, &(0..50)).unwrap()
}

/// Verifies TOR-TXCAP-093: the stamps leave no size, one or some.
#[test]
fn tor_txcap_093_the_first_and_the_last_size_that_fit() {
    let frames = [(0, 0), (1000, 1_000_000)];
    assert_eq!(sizes_after(&frames, 5_000_000), 5..6);
    // Slopes from 999.9 to 1000.1 fit the first two, so 5 parts end by 5000500 ns.
    assert_eq!(sizes_after(&frames, 5_000_500), 5..6);
    assert!(sizes_after(&frames, 5_000_501).is_empty());
    let before = region(&frames, 100, 1 << 50);
    let after = |s_ns| {
        let later = region(&[(0, s_ns)], 100, 1 << 50);
        before.sizes(&later, 1000, &(0..1_000_000)).unwrap()
    };
    // 10001 parts under 999.9 give exactly Ls; 9999 under 1000.1 give 100 ns too little.
    assert_eq!(after(10_000_000_000), 10_000..10_002);
    assert_eq!(after(100_000_000_000), 99_991..100_011);
    // Clipped to the sizes asked for.
    let later = region(&[(0, 100_000_000_000)], 100, 1 << 50);
    let among = |k: Range<u64>| before.sizes(&later, 1000, &k).unwrap();
    assert_eq!(among(100_000..100_002), 100_000..100_002);
    assert!(among(0..99_991).is_empty() && among(100_011..200_000).is_empty());
    assert!(among(100_000..100_000).is_empty());
}

/// Verifies TOR-TXCAP-093: under the slope 0 every size fits or none, and near it all from one on.
#[test]
fn tor_txcap_093_the_sizes_of_a_region_that_touches_the_slope_0() {
    let equal = [(0, 0), (1000, 0)];
    assert_eq!(sizes_after(&equal, 50), 0..50);
    assert_eq!(sizes_after(&equal, 100), 0..50);
    // 1 ns more: from the second part on a slope above 0 brings the frame within the limit.
    assert_eq!(sizes_after(&equal, 101), 2..50);
    assert_eq!(sizes_after(&equal, -100), 0..50);
    assert!(sizes_after(&equal, -101).is_empty());
    // Only the slope 0 itself: the point of a spread of exactly Ls.
    let point = [(0, 0), (1000, 100), (2000, 0)];
    assert_eq!(region(&point, 100, 1000).extent(), Extent::Point);
    assert_eq!(sizes_after(&point, 100), 0..50);
    assert!(sizes_after(&point, 101).is_empty());
}

/// Whether the spread of `frames` is at most `ls_ns`, by every pair of frames.
fn fit_by_pairs(frames: &[(i64, i64)], ls_ns: i64) -> bool {
    oracle::order(oracle::smallest(frames).spread, (i128::from(ls_ns), 1)).is_le()
}

#[test]
fn the_largest_stamps_and_times_of_a_region_are_in_range() {
    let acc_ns = i64::from(u32::MAX);
    let (step_back, ls_ns) = (-2 * acc_ns, 500_000 + 2 * acc_ns);
    let steepest = i128::from(LAST_NS) - i128::from(step_back) + i128::from(ls_ns);
    let part_us = 128_000;
    let (prefixes, segments) = extreme_frames(LAST_US - 2 * part_us, step_back);
    let parts = u64::try_from(LAST_US / part_us).unwrap();
    let mut fitting = 0;
    for prefix in &prefixes {
        let before = region(prefix, ls_ns, steepest);
        assert_eq!(
            before.extent() != Extent::Empty,
            fit_by_pairs(prefix, ls_ns)
        );
        for segment in &segments {
            let later = region(segment, ls_ns, steepest);
            let sizes = before.sizes(&later, part_us, &(parts - 1..parts)).unwrap();
            let by_us = i64::try_from(parts - 1).unwrap() * part_us;
            let met = before.met(&later, by_us).unwrap();
            assert_eq!(met.extent() == Extent::Empty, sizes.is_empty());
            if !sizes.is_empty() {
                fitting += 1;
                let mut all = prefix.clone();
                all.extend(segment.iter().map(|&(e, s)| (e + by_us, s)));
                assert!(fit_by_pairs(&all, ls_ns), "{all:?}");
                assert!(before.outside(&met).is_some() && met.outside(&before).is_some());
            }
        }
    }
    assert!(fitting > 3, "{fitting}");
}

#[test]
fn a_step_of_a_region_out_of_range_gives_none() {
    let region = region(&[(i64::MAX, 0)], 100, 1000);
    assert!(region.met(&region, 1).is_none());
    let mut hull = Hull::new();
    hull.push(Point {
        e_us: 0,
        s_ns: i64::MIN,
    })
    .unwrap();
    assert!(Region::of_hull(&hull, 1, 1000).is_none());
}

/// What the captures of the test below came to.
#[derive(Debug, Default)]
struct Outcomes {
    /// Prefixes that fit no clock map.
    unfit: u32,
    /// Captures of which every candidate, some or none fit.
    all: u32,
    some: u32,
    none: u32,
}

/// Compares the sizes at the last pause of `drawn`, its earlier segments where they were sent, with
/// the spread of all frames, under every real slope, at every candidate.
fn compare(drawn: &Drawn, outcomes: &mut Outcomes, context: &str) {
    let (schedule, ls_ns) = (&drawn.schedule, drawn.tolerances.ls_ns);
    let stamps = || drawn.segments.iter().flat_map(|s| &s.stamps).copied();
    let range = i128::from(stamps().max().unwrap()) - i128::from(stamps().min().unwrap());
    let steepest = range + i128::from(ls_ns);
    let last = drawn.segments.len() - 1;
    let sent = |j: usize| drawn.placed(j, drawn.segments[j].position);
    let prefix: Vec<(i64, i64)> = (0..last).flat_map(sent).collect();
    let mut before = region(&sent(0), ls_ns, steepest);
    for j in 1..last {
        before = before.met(&region(&sent(j), ls_ns, steepest), 0).unwrap();
    }
    let fits = fit_by_pairs(&prefix, ls_ns);
    assert_eq!(before.extent() != Extent::Empty, fits, "{context}");
    outcomes.unfit += u32::from(!fits);
    let residue = drawn.residue(last);
    let own = drawn.placed(last, u64::try_from(residue).unwrap());
    let later = region(&own, ls_ns, steepest);
    let among = drawn.last_parts(residue);
    let sizes = before.sizes(&later, schedule.repeat_us(), &among).unwrap();
    let mut fitting = 0;
    for k in among.clone() {
        let by_us = i64::try_from(k).unwrap() * schedule.repeat_us();
        let mut all = prefix.clone();
        all.extend(own.iter().map(|&(e, s)| (e + by_us, s)));
        let fits = fit_by_pairs(&all, ls_ns);
        let found = sizes.contains(&k);
        assert_eq!(found, fits, "{context}: {k} of {among:?}, {all:?}, {ls_ns}");
        let met = before.met(&later, by_us).unwrap();
        assert_eq!(
            met.extent() != Extent::Empty,
            fits,
            "{context}: {k}, {met:?}"
        );
        fitting += u64::from(fits);
    }
    match fitting {
        0 => outcomes.none += 1,
        n if n == among.end - among.start => outcomes.all += 1,
        _ => outcomes.some += 1,
    }
}

/// Verifies TOR-TXCAP-093 and 052: the sizes a region allows are the candidates whose spread over
/// all frames is at most Ls, tried one by one.
#[test]
fn random_sizes_are_those_of_the_spread_of_all_frames() {
    let mut outcomes = Outcomes::default();
    for seed in 0..5000 {
        let drawn = FEW_FRAMES.capture(&mut Random(seed));
        compare(&drawn, &mut outcomes, &seed.to_string());
    }
    let counts = [outcomes.unfit, outcomes.all, outcomes.some, outcomes.none];
    assert!(counts.iter().all(|&n| n > 200), "{outcomes:?}");
}
