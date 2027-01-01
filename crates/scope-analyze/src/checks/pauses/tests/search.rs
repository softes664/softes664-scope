// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The search for the fitting placement: hand-made captures, the text of the requirements tried on
//! random ones, what is remembered, and the number of regions searched.

use std::ops::Range;

use super::super::region::{Extent, Region};
use super::super::search::{REMEMBERED_BYTES, Remembered};
use super::super::segments::{Chosen, long_enough, pauses_in_range, segments};
use super::super::{PlacementError, Seen, Tolerances};
use super::captures::{Draw, judged_lengths, one_of};
use super::kit::{
    BOUND_NS, assert_doubt, bench, counted, equal_stamps, every_ms, fast_clock, hundredths, limit,
    search_with, sent, seven, single, step_of,
};
use super::oracle::{self, Text};
use super::*;

/// The placement of `frames` as a run searches for it.
fn search(
    schedule: &Schedule,
    frames: &[Seen],
    tolerances: &Tolerances,
) -> Result<Option<Chosen>, PlacementError> {
    let mut remembered = Remembered::new(REMEMBERED_BYTES);
    search_with(schedule, frames, tolerances, &mut remembered)
}

/// What a search gives for a capture that fits.
type Found = Result<Option<Chosen>, PlacementError>;

/// A fitting placement.
#[expect(
    clippy::unnecessary_wraps,
    reason = "compared with what a search gives, which may be an error"
)]
fn fit(opening: usize, sizes: &[u64]) -> Found {
    let sizes = sizes.to_vec();
    Ok(Some(Chosen { opening, sizes }))
}

/// Verifies TOR-TXCAP-050, 093: frames without a pause lie on the entries they were sent on.
#[test]
fn a_capture_without_a_pause_has_its_opening() {
    let s = seven();
    for opening in 0..7 {
        let first = u64::try_from(opening).unwrap();
        let frames = sent(&s, &[(first, first + 15)]);
        assert_eq!(search(&s, &frames, &bench()), fit(opening, &[]));
    }
}

/// Verifies TOR-TXCAP-050, 093: the sizes of the pauses are the entries that went by, 0 at a mark
/// where none did.
#[test]
fn the_pauses_have_the_sizes_that_went_by() {
    let s = seven();
    let found = |runs: &[(u64, u64)]| search(&s, &sent(&s, runs), &bench());
    assert_eq!(found(&[(3, 10), (40, 55)]), fit(3, &[30]));
    assert_eq!(found(&[(3, 18), (18, 25)]), fit(3, &[0]));
    assert_eq!(found(&[(3, 18), (19, 26)]), fit(3, &[1]));
    assert_eq!(
        found(&[(5, 12), (13, 20), (20, 35), (7000, 7007)]),
        fit(5, &[1, 0, 6965])
    );
}

/// Verifies TOR-TXCAP-050: in a schedule that repeats within the period the earliest opening is
/// taken, however far into the period the capture began.
#[test]
fn tor_txcap_050_of_openings_that_repeat_the_earliest_is_taken() {
    let s = Schedule::new(entries_of(&[(32_000, 0), (64_000, 10)]).unwrap());
    assert_eq!((s.len(), s.repeat_len()), (6, 3));
    for first in [1, 4] {
        let frames = sent(&s, &[(first, first + 13), (first + 20, first + 26)]);
        assert_eq!(search(&s, &frames, &bench()), fit(1, &[7]));
    }
}

/// Verifies TOR-TXCAP-093: no placement fits when a frame can lie on no entry of its VL or the
/// spread is above Ls; one of exactly Ls fits.
#[test]
fn tor_txcap_093_nothing_fits_with_a_frame_off_its_vl_or_a_spread_above_the_limit() {
    let s = seven();
    let frames = sent(&s, &[(3, 18), (30, 38)]);
    let changed = |i: usize, change: fn(&mut Seen)| {
        let mut frames = frames.clone();
        change(&mut frames[i]);
        search(&s, &frames, &bench())
    };
    assert_eq!(changed(0, |_| ()), fit(3, &[12]));
    for i in [0, 9, 14, 15, 20, 22] {
        assert_eq!(changed(i, |f| f.vl = None), Ok(None), "{i}");
        assert_eq!(changed(i, |f| f.vl = Some(9)), Ok(None), "{i}");
        let other = |f: &mut Seen| f.vl = f.vl.map(|vl| (vl + 1) % 3);
        assert_eq!(changed(i, other), Ok(None), "{i}");
    }
    // Late frames in the middle of each segment: no slope takes any of it up.
    let late = changed(7, |f| f.stamp_ns += 44_000);
    assert_eq!(late, fit(3, &[12]));
    let later = changed(7, |f| f.stamp_ns += 44_001);
    assert_eq!(later, Ok(None));
    let later = changed(19, |f| f.stamp_ns += 60_000);
    assert_eq!(later, Ok(None));
}

/// The first three frames of a capture, on time.
const ON_TIME: [(i64, bool); 3] = [(0, false), (100, false), (200, false)];

/// Verifies TOR-TXCAP-099, 093: a frame 1.75 periods after the pause fits on the second entry with
/// a spread of 0.125 periods and on the first one with exactly 0.5; below that only one size fits.
#[test]
fn a_second_size_with_a_spread_of_exactly_the_limit_is_an_error() {
    let frames = hundredths(&[&ON_TIME[..], &[(375, true)]].concat());
    let half = PERIOD_NS / 2;
    let found = |ls_ns| search(&single(), &frames, &limit(ls_ns, 31_000_000));
    assert_eq!(found(half), Err(PlacementError::NotUnique));
    assert_eq!(found(half - 1), fit(0, &[1]));
}

/// Verifies TOR-TXCAP-093: a size fits when its entry is a candidate by the step of the stamps, and
/// one ns less makes it none, whatever the clock maps allow.
#[test]
fn tor_txcap_093_a_step_at_the_bound_of_a_size_and_below() {
    let found = |step_ns| {
        let (frames, tolerances) = step_of(step_ns);
        search(&single(), &frames, &tolerances)
    };
    assert_eq!(found(BOUND_NS), fit(0, &[1]));
    assert_eq!(found(BOUND_NS - 1), Ok(None));
}

/// Verifies TOR-TXCAP-099: the size of any pause may be the one that cannot be told.
#[test]
fn tor_txcap_099_a_second_size_of_the_second_pause_is_an_error() {
    // On the entries 0 to 3, then 1.8 periods on: a spread of 0.12 periods or of 0.6.
    let frames = hundredths(&[&ON_TIME[..], &[(300, true), (480, true)]].concat());
    let found = |ls_ns| search(&single(), &frames, &limit(ls_ns, 38_000_000));
    assert_eq!(found(PERIOD_NS / 5 * 3), Err(PlacementError::NotUnique));
    assert_eq!(found(PERIOD_NS / 5 * 3 - 1), fit(0, &[0, 1]));
}

/// Verifies TOR-TXCAP-099, 093: every fitting placement counts, not one chosen pause by pause: a
/// later segment may leave one of two sizes.
#[test]
fn a_later_segment_that_leaves_one_size_makes_the_placement_unique() {
    let two = [&ON_TIME[..], &[(375, true)]].concat();
    let later = [(800, true), (900, false), (1000, false)];
    let tolerances = limit(PERIOD_NS / 2, 31_000_000);
    let found = |frames: &[(i64, bool)]| search(&single(), &hundredths(frames), &tolerances);
    assert_eq!(found(&two), Err(PlacementError::NotUnique));
    assert_eq!(found(&[&two[..], &later].concat()), fit(0, &[1, 3]));
}

/// Verifies TOR-TXCAP-099: two sizes that lead to the same entries further on are two placements,
/// also when the one clock map of the second is that of the first.
#[test]
fn tor_txcap_099_a_second_way_to_the_same_entries_is_an_error() {
    // A clock of 0.95 periods per period, which is Ls. The entries 8 to 10 leave one clock map: the
    // middle one has a frame early by exactly Ls. The frame after the first pause is on time on
    // entry 3 and early by Ls on entry 4, a candidate since the frame before it is early too.
    let frames = [
        &[(0, false), (95, false), (175, false), (285, true)][..],
        &[(760, true), (760, false), (950, false)],
        &[(1045, true), (1140, true)],
    ];
    let frames = hundredths(&frames.concat());
    let found = |ls_ns| search(&single(), &frames, &limit(ls_ns, 60_000_000));
    let ls_ns = PERIOD_NS / 100 * 95;
    assert_eq!(found(ls_ns), Err(PlacementError::NotUnique));
    assert_eq!(found(ls_ns - 1), Ok(None));
}

/// A number out of range is an error of its own, no verdict.
#[test]
fn a_stamp_out_of_range_is_no_verdict() {
    let mut frames = hundredths(&ON_TIME);
    frames[0].stamp_ns = i64::MIN;
    let found = search(&single(), &frames, &bench());
    assert_eq!(found, Err(PlacementError::OutOfRange));
}

#[test]
fn what_is_remembered_is_not_searched_again() {
    let strip = |s_ns| region(&[(0, s_ns)], 100, 500);
    let mut remembered = Remembered::new(1000);
    let left = |remembered: &Remembered, at, region: &Region| {
        remembered.left(at, region.clone()).unwrap().len()
    };
    remembered.keep((1, 7), strip(0));
    assert_eq!(left(&remembered, (1, 7), &strip(0)), 0);
    let inside = strip(0).met(&strip(30), 0).unwrap();
    assert_eq!(left(&remembered, (1, 7), &inside), 0);
    // Partly inside: the part outside is left, of another place all of it.
    let rest = remembered.left((1, 7), strip(30)).unwrap();
    assert_eq!(rest.len(), 1);
    assert_eq!(rest[0].above(), strip(30).above());
    assert_eq!(rest[0].below(), strip(0).above());
    for at in [(1, 8), (2, 7)] {
        assert_eq!(left(&remembered, at, &strip(0)), 1);
    }
    // Two regions remembered at one place cover a third together.
    remembered.keep((1, 7), strip(100));
    assert_eq!(left(&remembered, (1, 7), &strip(30)), 0);
}

#[test]
fn no_more_is_remembered_than_there_is_room_for() {
    let strip = |s_ns| region(&[(0, s_ns)], 100, 500);
    // Two lines of 16 bytes and 128 for each region.
    let mut remembered = Remembered::new(2 * 160 + 159);
    for s_ns in [0, 1000, 2000] {
        remembered.keep((1, 7), strip(s_ns));
    }
    assert_eq!(remembered.bytes, 320);
    let left = |s_ns| remembered.left((1, 7), strip(s_ns)).unwrap().len();
    assert_eq!([left(0), left(1000), left(2000)], [0, 0, 1]);
}

/// A region there is no room for is remembered at no place at all.
#[test]
fn a_region_without_room_is_filed_nowhere() {
    let strip = |s_ns| region(&[(0, s_ns)], 100, 500);
    // Room for the regions of three places, then for none.
    let mut remembered = Remembered::new(3 * 160 + 159);
    for at in [(1, 7), (2, 5), (2, 9)] {
        remembered.keep(at, strip(0));
    }
    for at in [(1, 7), (1, 8), (2, 5), (2, 7), (2, 9), (3, 7)] {
        remembered.keep(at, strip(1000));
    }
    assert_eq!(remembered.bytes, 480);
    for segment in 0..6 {
        for last in 0..16 {
            let left = remembered.left((segment, last), strip(1000)).unwrap();
            assert_eq!(left.len(), 1, "{segment} {last}");
        }
    }
}

/// Verifies TOR-TXCAP-099: the second size is found too with no room to remember anything.
#[test]
fn tor_txcap_099_a_second_size_is_found_without_room_to_remember() {
    // Stamps in halves of Ls, which is 2 ns below the period: spreads of exactly Ls.
    let ls_ns = PERIOD_NS - 2;
    let halves = [(0, 0), (4, 0), (6, 0), (12, 1), (20, 1), (20, 1)];
    let seen = |(at, losses_before)| Seen {
        vl: Some(0),
        stamp_ns: at * ls_ns / 2,
        losses_before,
    };
    let frames = halves.map(seen);
    let tolerances = limit(ls_ns, ls_ns / 2);
    let mut no_room = Remembered::new(0);
    let found = search_with(&single(), &frames, &tolerances, &mut no_room);
    assert_eq!(found, Err(PlacementError::NotUnique));
}

/// Searches `frames` with a part of the clock maps of the first three, which are [`ON_TIME`],
/// remembered as searched, once for each of many such parts that fit no region of `later`; asserts
/// that each search gives `want`, some of them with pieces of a region left to search. Gives per
/// search the pieces outside of that part.
fn searched_beside_a_part(
    frames: &[Seen],
    tolerances: &Tolerances,
    later: &[&Region],
    want: &Found,
) -> Vec<Vec<Region>> {
    let s = single();
    assert_eq!(&search(&s, frames, tolerances), want);
    let e_us = |q| s.e_us(q).unwrap();
    let on_time = |q| 1000 * (e_us(q) - 500);
    let of = |frames: &[(i64, i64)]| region(frames, tolerances.ls_ns, STEEPEST);
    let first = of(&[0, 1, 2].map(|q| (e_us(q), on_time(q))));
    let (mut searched, mut in_pieces) = (Vec::new(), 0);
    for seed in 0..4000 {
        // Clock maps of the first segment that fit two frames of other captures too.
        let mut random = Random(seed);
        let mut part = first.clone();
        for _ in 0..2 {
            let q = u64::from(random.below(8));
            let late_ns = (i64::from(random.below(201)) - 100) * PERIOD_NS / 100;
            part = part
                .met(&of(&[(e_us(q), on_time(q) + late_ns)]), 0)
                .unwrap();
        }
        if part.extent() != Extent::Area || later.iter().any(|later| meet(&part, later)) {
            continue;
        }
        let mut remembered = Remembered::new(REMEMBERED_BYTES);
        remembered.keep((1, 2), part.clone());
        let found = search_with(&s, frames, tolerances, &mut remembered);
        assert_eq!(&found, want, "{seed}");
        in_pieces += remembered.counts.found_in_pieces;
        searched.push(first.outside(&part).unwrap());
    }
    assert!(in_pieces > 20, "{in_pieces} of {}", searched.len());
    searched
}

/// A slope no clock map of these captures reaches, ns per us.
const STEEPEST: i128 = 1 << 40;

/// Whether a clock map fits the frames of both regions.
fn meet(one: &Region, other: &Region) -> bool {
    one.met(other, 0).unwrap().extent() != Extent::Empty
}

/// The region of frames of [`single`], each by its position and its hundredths of a period.
fn region_at(frames: &[(u64, i64)], ls_ns: i64) -> Region {
    let s = single();
    let frame = |&(q, at): &(u64, i64)| (s.e_us(q).unwrap(), at * PERIOD_NS / 100);
    region(
        &frames.iter().map(frame).collect::<Vec<_>>(),
        ls_ns,
        STEEPEST,
    )
}

/// A search that has seen a part of the clock maps without a fit finds the placement by the others,
/// also when it finds the same sizes in two pieces of a region.
#[test]
fn the_fit_is_found_outside_of_what_is_remembered() {
    let frames = hundredths(&[&ON_TIME[..], &[(420, true)]].concat());
    let tolerances = limit(PERIOD_NS / 5, 10_000_000);
    let last = region_at(&[(4, 420)], tolerances.ls_ns);
    let searched = searched_beside_a_part(&frames, &tolerances, &[&last], &fit(0, &[1]));
    let in_two = |pieces: &&Vec<Region>| pieces.iter().filter(|p| meet(p, &last)).count() > 1;
    let twice = searched.iter().filter(in_two).count();
    assert!(
        searched.len() > 50 && twice > 10,
        "{} {twice}",
        searched.len()
    );
}

/// Verifies TOR-TXCAP-099: a search that finds one size in a piece of a region finds the second in
/// another piece.
#[test]
fn tor_txcap_099_a_second_size_in_another_piece_of_a_region_is_an_error() {
    let frames = hundredths(&[&ON_TIME[..], &[(350, true)]].concat());
    let tolerances = limit(PERIOD_NS / 5 * 3, 38_000_000);
    let lasts = [3, 4].map(|q| region_at(&[(q, 350)], tolerances.ls_ns));
    let [one, other] = &lasts;
    let want = Err(PlacementError::NotUnique);
    let searched = searched_beside_a_part(&frames, &tolerances, &[one, other], &want);
    let in_none = |pieces: &&Vec<Region>| !pieces.iter().any(|p| meet(p, one) && meet(p, other));
    let apart = searched.iter().filter(in_none).count();
    assert!(apart > 20, "{apart} of {}", searched.len());
}

/// The search goes on past a pause from the piece of the region it tries, not from another one.
#[test]
fn the_fit_over_two_pauses_is_found_outside_of_what_is_remembered() {
    let frames = hundredths(&[&ON_TIME[..], &[(420, true), (520, true)]].concat());
    let tolerances = limit(PERIOD_NS / 5, 10_000_000);
    let last = region_at(&[(4, 420), (5, 520)], tolerances.ls_ns);
    let searched = searched_beside_a_part(&frames, &tolerances, &[&last], &fit(0, &[1, 0]));
    let in_one = |pieces: &&Vec<Region>| !pieces.iter().all(|p| meet(p, &last));
    let missed = searched.iter().filter(in_one).count();
    assert!(missed > 50, "{missed} of {}", searched.len());
}

/// What the captures of an oracle came to.
#[derive(Debug, Default)]
struct Outcomes {
    fit: u32,
    none: u32,
    not_unique: u32,
    /// Of these the captures with a pause of one size only.
    certain: u32,
    /// Captures without a fit whose frames all lie on entries of their VLs.
    spread: u32,
    /// Captures with a pause of 3 to 40 repeated parts and Ls within 1 % of the smallest BAG.
    far: u32,
    /// Captures in which a part of a region was not searched again.
    cut: u32,
}

/// Compares the search on random captures of `draw` with the text of the requirements.
fn compare(draw: &Draw, seeds: Range<u64>, drops: bool) -> Outcomes {
    let mut outcomes = Outcomes::default();
    for seed in seeds {
        let mut random = Random(seed);
        let drawn = draw.capture(&mut random);
        let mut frames = drawn.seen();
        let i = usize::try_from(random.next() % u64::try_from(frames.len()).unwrap()).unwrap();
        let wrong = match random.below(16) {
            0 => {
                frames[i].vl = None;
                true
            }
            1 => {
                frames[i].vl = Some(0);
                true
            }
            2 if frames[i].losses_before == 0 => {
                frames.remove(i);
                true
            }
            _ => false,
        };
        let (schedule, tolerances) = (&drawn.schedule, &drawn.tolerances);
        let part = u64::try_from(schedule.repeat_len()).unwrap();
        let sizes = drawn.segments.windows(2).map(|w| {
            let sent = u64::try_from(w[0].stamps.len()).unwrap();
            w[1].position - w[0].position - sent
        });
        let near = i128::from(tolerances.ls_ns) * 100 >= i128::from(drawn.bag_ns) * 99;
        outcomes.far += u32::from(near && sizes.max() >= Some(3 * part));
        let segments = segments(&frames);
        if long_enough(&segments, schedule.len()).is_err() {
            continue;
        }
        pauses_in_range(&segments).unwrap();
        let text = Text {
            schedule,
            segments: &segments,
            tolerances,
            drops,
            left_out: &[],
        };
        let want = match text.placement() {
            Ok(Some((opening, sizes))) => {
                outcomes.fit += 1;
                fit(opening, &sizes)
            }
            Ok(None) => {
                outcomes.none += 1;
                outcomes.spread += u32::from(!wrong);
                Ok(None)
            }
            Err(()) => {
                outcomes.not_unique += 1;
                outcomes.certain +=
                    u32::from(assert_doubt(&text, &frames).len() + 1 < segments.len());
                Err(PlacementError::NotUnique)
            }
        };
        // The last two hold some regions and have no room for others.
        let searched = [REMEMBERED_BYTES, 0, 160, 400].map(|most| {
            let mut remembered = Remembered::new(most);
            let found = search_with(schedule, &frames, tolerances, &mut remembered);
            assert_eq!(found, want, "{seed} {most}: {tolerances:?} {segments:?}");
            assert!(remembered.bytes <= most);
            remembered.counts.searched
        });
        outcomes.cut += u32::from(searched[0] != searched[1]);
    }
    outcomes
}

/// The slopes of the oracle are those of the smallest spread by the text of TOR-TXCAP-052.
#[test]
fn a_spread_within_a_limit_is_one_of_every_pair() {
    let mut within = 0;
    for seed in 0..2000 {
        let mut random = Random(seed);
        let mut e_us = 0;
        let count = 1 + random.below(6);
        let frame = |_| {
            e_us += 1 + i64::from(random.below(4));
            (e_us, i64::from(random.below(30)))
        };
        let frames: Vec<(i64, i64)> = (0..count).map(frame).collect();
        for ls_ns in [0, 3, 7, 12] {
            let spread = oracle::smallest(&frames).spread;
            let want = oracle::order(spread, (i128::from(ls_ns), 1)).is_le();
            assert_eq!(oracle::within(&frames, ls_ns), want, "{frames:?} {ls_ns}");
            within += u32::from(want);
        }
    }
    assert!((2000..6000).contains(&within), "{within}");
}

/// Verifies TOR-TXCAP-050, 093 and 099 against their text: every opening of the period and every
/// size of every pause, with up to three pauses.
#[test]
fn random_captures_have_the_placement_of_the_text() {
    let draw = Draw {
        least_bag: 5,
        most_vls: 5,
        lengths: |random, entries| {
            let segments = one_of(random, &[1, 2, 2, 2, 3, 3, 3, 4]);
            judged_lengths(random, entries, segments)
        },
        longest: |random, part, pauses| match pauses {
            1 => 40 * part,
            2 => one_of(random, &[1, 5, 40]) * part,
            _ => one_of(random, &[0, 1, part, 3 * part]),
        },
    };
    let outcomes = compare(&draw, 0..5000, false);
    assert!(outcomes.far > 5000 / 3, "{outcomes:?}");
    assert!(outcomes.fit > 1000, "{outcomes:?}");
    assert!(outcomes.spread > 500, "{outcomes:?}");
    assert!(outcomes.not_unique > 300, "{outcomes:?}");
}

/// The same with 5 to 8 pauses of few periods, a combination dropped with its first frames.
#[test]
fn random_captures_with_many_pauses_have_the_placement_of_the_text() {
    let draw = Draw {
        least_bag: 5,
        most_vls: 2,
        lengths: |random, entries| {
            let segments = 6 + random.below(4);
            judged_lengths(random, entries, segments)
        },
        longest: |random, part, _| one_of(random, &[0, 1, part, 2 * part]),
    };
    let outcomes = compare(&draw, 0..2000, true);
    assert!(outcomes.fit > 400, "{outcomes:?}");
    assert!(outcomes.spread > 200, "{outcomes:?}");
    assert!(
        outcomes.not_unique > 100 && outcomes.certain > 10,
        "{outcomes:?}"
    );
    assert!(outcomes.cut > 50, "{outcomes:?}");
}

/// A capture that fits is searched along its placement, not over the sizes of all pauses together.
#[test]
fn a_capture_with_many_pauses_is_searched_pause_by_pause() {
    let s = seven();
    let mut runs = vec![(2, 17)];
    let mut sizes = Vec::new();
    for j in 0..40 {
        let size = j * 37 % 101;
        let first = runs.last().unwrap().1 + size;
        runs.push((first, first + 7));
        sizes.push(size);
    }
    let capture = (sent(&s, &runs), bench());
    let (found, remembered) = counted(&s, &capture, REMEMBERED_BYTES);
    assert_eq!(Ok(found), fit(2, &sizes));
    let searched = remembered.counts.searched;
    assert!((40..=80).contains(&searched), "{searched}");
}

/// Where the combinations of sizes double at every pause, the regions searched grow with a power
/// of the pauses only: at most twice the numbers given here, which are those of this search.
#[test]
fn the_regions_searched_do_not_double_with_every_pause() {
    let s = every_ms();
    let within = |capture: &(Vec<Seen>, Tolerances), counted_once: u64, context: &str| {
        let (found, remembered) = counted(&s, capture, REMEMBERED_BYTES);
        assert_eq!(found, None, "{context}");
        let searched = remembered.counts.searched;
        assert!(searched <= 2 * counted_once, "{context}: {searched}");
    };
    for (pauses, regions) in [(8, 200), (12, 1094), (16, 3616)] {
        let context = format!("equal stamps, {pauses} pauses");
        within(&equal_stamps(pauses), regions, &context);
    }
    for (pauses, jitter_ns, regions) in [(8, 0, 116), (12, 0, 364), (16, 0, 828), (12, 20, 789)] {
        let context = format!("fast clock, {pauses} pauses, {jitter_ns} ns");
        within(&fast_clock(pauses, jitter_ns), regions, &context);
    }
    // Without remembering they do.
    let (found, remembered) = counted(&s, &equal_stamps(12), 0);
    assert_eq!(found, None);
    assert!(
        remembered.counts.searched > 2 * 1094,
        "{}",
        remembered.counts.searched
    );
}

/// A capture without a fit leaves nothing to search the next time.
#[test]
fn a_search_without_a_fit_is_remembered_whole() {
    let s = every_ms();
    let (frames, tolerances) = equal_stamps(6);
    let mut remembered = Remembered::new(REMEMBERED_BYTES);
    for again in [false, true] {
        let before = remembered.counts.searched;
        let found = search_with(&s, &frames, &tolerances, &mut remembered);
        assert_eq!(found, Ok(None));
        assert_eq!(remembered.counts.searched == before, again);
    }
}
