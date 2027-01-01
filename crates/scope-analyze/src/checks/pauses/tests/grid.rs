// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! Random captures with stamps on a coarse grid, tried against the text of the requirements: the
//! spread limit is a whole number of cells of the grid too. So spreads of exactly the limit, equal
//! spreads and regions shrunk to a segment or a point are common, which free stamps hardly give.

use std::ops::Range;

use super::super::nearest::{Held, nearest};
use super::super::search::{REMEMBERED_BYTES, Remembered, fitting};
use super::super::segments::{Segment, long_enough, segments};
use super::super::{PlacementError, Seen, Tolerances};
use super::captures::one_of;
use super::kit::assert_doubt;
use super::oracle::{self, Text};
use super::*;

/// The schedules tried, each by the BAG and the time of the first entry of its VLs, us: 1 to 8
/// entries a period, a repeated part of 1 to 3.
const SCHEDULES: [&[(u32, u32)]; 5] = [
    &[(128_000, 500)],
    &[(64_000, 0), (128_000, 32_000)],
    &[(128_000, 0), (128_000, 64_000)],
    &[(32_000, 0), (32_000, 16_000)],
    &[(64_000, 0)],
];

/// The number of captures tried in every run of the tests.
const SEEDS: Range<u64> = 0..3000;
/// The number tried in release on demand.
const MANY_SEEDS: Range<u64> = 0..1_000_000;

/// A capture and what it is judged by.
pub(super) struct Capture {
    pub schedule: Schedule,
    pub tolerances: Tolerances,
    pub frames: Vec<Seen>,
}

/// A number from 0 to `most`.
fn up_to(random: &mut Random, most: i64) -> i64 {
    i64::from(random.below(u32::try_from(most + 1).unwrap()))
}

/// A random capture of 2 to `most_segments` segments, 3 at most for a schedule of many entries:
/// delays of 0 to Ls on a clock from standing still to faster than the schedule.
pub(super) fn capture(random: &mut Random, most_segments: u32) -> Capture {
    let vls = one_of(random, &SCHEDULES);
    let schedule = Schedule::new(entries_of(vls).unwrap());
    let bag_ns = 1000 * i64::from(vls.iter().map(|vl| vl.0).min().unwrap());
    let cells = 4 + up_to(random, 8);
    let cell_ns = bag_ns / cells;
    // Ls in cells, in half of the captures the most below a BAG; the error of two stamps in it.
    let any = 1 + up_to(random, cells - 2);
    let ls = one_of(random, &[cells - 1, any]);
    let acc2 = up_to(random, ls);
    let acc_ns = acc2 * cell_ns / 2;
    let tolerances = Tolerances {
        j_ns: ls * cell_ns - 2 * acc_ns,
        ls_ns: ls * cell_ns,
        acc_ns,
        t_ppb: 0,
    };
    let entries = schedule.len();
    let most_segments = if entries > 3 { 3 } else { most_segments };
    let segments = 2 + random.below(most_segments - 1);
    let long = random.below(segments);
    // Cells the clock goes on in a BAG.
    let rate = up_to(random, cells + 2);
    let mut position = u64::from(random.below(u32::try_from(schedule.repeat_len()).unwrap()));
    let start_us = schedule.e_us(position).unwrap();
    let mut latest = i64::MIN;
    let mut frames = Vec::new();
    for j in 0..segments {
        if j > 0 {
            position += u64::from(random.below(3));
        }
        let least = if j == long { 2 * entries + 1 } else { entries };
        for i in 0..least + usize::try_from(random.below(2)).unwrap() {
            let e_ns = 1000 * (schedule.e_us(position).unwrap() - start_us);
            let cell = e_ns / cell_ns * rate / cells + up_to(random, ls);
            // No stamp steps back by more than twice the error.
            let stamp_ns = (cell * cell_ns).max(latest.saturating_sub(acc2 * cell_ns));
            latest = latest.max(stamp_ns);
            frames.push(Seen {
                vl: Some(schedule.entry(position).unwrap().vl),
                stamp_ns,
                losses_before: u64::from(i == 0 && j > 0),
            });
            position += 1;
        }
    }
    Capture {
        schedule,
        tolerances,
        frames,
    }
}

/// What the searches came to.
#[derive(Debug, Default)]
struct Outcomes {
    fit: u64,
    /// Of those that fit the captures with a spread of exactly Ls: the clock maps that fit are a
    /// segment or a point.
    exact: u64,
    none: u64,
    not_unique: u64,
    /// Of these the captures with a pause of one size only.
    certain: u64,
    /// Placements found with other pieces of a region left to search: a few in a million captures.
    in_pieces: u64,
}

/// Compares the search on the captures of `seeds` with the text, with room for all regions, for
/// none and for some.
fn compare_search(seeds: Range<u64>) -> Outcomes {
    let mut outcomes = Outcomes::default();
    for seed in seeds {
        let mut random = Random(seed);
        let Capture {
            schedule,
            tolerances,
            frames,
        } = &capture(&mut random, 6);
        let cut = segments(frames);
        long_enough(&cut, schedule.len()).unwrap();
        let text = Text {
            schedule,
            segments: &cut,
            tolerances,
            drops: true,
            left_out: &[],
        };
        let want = text.placement();
        match &want {
            Ok(Some(placed)) => {
                outcomes.fit += 1;
                let spread = text.judged(placed).1;
                let limit = (i128::from(tolerances.ls_ns), 1);
                outcomes.exact += u64::from(oracle::order(spread, limit).is_eq());
            }
            Ok(None) => outcomes.none += 1,
            Err(()) => {
                outcomes.not_unique += 1;
                let in_doubt = assert_doubt(&text, frames).len();
                outcomes.certain += u64::from(in_doubt + 1 < cut.len());
            }
        }
        let want = want.map_err(|()| PlacementError::NotUnique);
        let ready: Vec<Segment> = Segment::all(&cut, schedule).unwrap();
        for most in [REMEMBERED_BYTES, 0, 160, 400] {
            let mut remembered = Remembered::new(most);
            let found = fitting(schedule, &ready, tolerances, &mut remembered, None);
            let found = found.map(|found| found.map(|f| (f.opening, f.sizes)));
            assert_eq!(found, want, "{seed} {most}: {tolerances:?} {frames:?}");
            outcomes.in_pieces += remembered.counts.found_in_pieces;
        }
    }
    outcomes
}

/// Compares the placement of TOR-TXCAP-111 of the captures of `seeds`, some with frames of no VL or
/// of another one, with the text, with room for all points, for none and for few.
fn compare_nearest(seeds: Range<u64>) {
    for seed in seeds {
        let mut random = Random(seed);
        let Capture {
            schedule,
            tolerances,
            mut frames,
        } = capture(&mut random, 4);
        let (kind, vls) = (random.below(3), [Some(0), Some(1)]);
        for frame in &mut frames {
            match kind {
                0 => frame.vl = None,
                1 if random.below(4) == 0 => frame.vl = one_of(&mut random, &vls),
                _ => {}
            }
        }
        let cut = segments(&frames);
        let text = Text {
            schedule: &schedule,
            segments: &cut,
            tolerances: &tolerances,
            drops: false,
            left_out: &[],
        };
        let want = text.nearest();
        let ready: Vec<Segment> = Segment::all(&cut, &schedule).unwrap();
        for most in [usize::MAX, 0, 20] {
            let mut held = Held::new(most);
            let found = nearest(&schedule, &ready, &tolerances, &mut held).unwrap();
            let found = (found.opening, found.sizes);
            assert_eq!(found, want, "{seed} {most}: {tolerances:?} {frames:?}");
        }
    }
}

/// Verifies TOR-TXCAP-050, 093, 099 and 159 against their text where a spread is often exactly Ls.
#[test]
fn captures_on_a_grid_have_the_placement_of_the_text() {
    let outcomes = compare_search(SEEDS);
    assert!(outcomes.fit > 300 && outcomes.exact > 100, "{outcomes:?}");
    assert!(
        outcomes.none > 300 && outcomes.not_unique > 300 && outcomes.certain > 100,
        "{outcomes:?}"
    );
}

/// Verifies TOR-TXCAP-111 against its text where many placements have the same spread.
#[test]
fn tor_txcap_111_captures_on_a_grid_have_the_nearest_placement_of_the_text() {
    compare_nearest(SEEDS);
}

/// The same two comparisons on many more captures.
#[test]
#[ignore = "a minute in release"]
fn many_captures_on_a_grid_have_the_placements_of_the_text() {
    let outcomes = compare_search(MANY_SEEDS);
    eprintln!("{outcomes:?}");
    assert!(outcomes.in_pieces > 0, "{outcomes:?}");
    compare_nearest(MANY_SEEDS);
}
