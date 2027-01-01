// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The schedules, tolerances and captures several tests of the placement take, and the search on
//! them.

use super::super::doubt::Doubt;
use super::super::schedule::Schedule;
use super::super::search::{REMEMBERED_BYTES, Remembered, fitting};
use super::super::segments::{Chosen, Segment, long_enough, pauses_in_range, segments};
use super::super::{PlacementError, Seen, Tolerances};
use super::oracle::Text;
use super::{PERIOD_NS, Random, entries_of};

/// Tolerances of the spread limit `ls_ns`, 2 x `acc_ns` of it the error of the stamps.
pub(super) fn limit(ls_ns: i64, acc_ns: i64) -> Tolerances {
    Tolerances {
        j_ns: ls_ns - 2 * acc_ns,
        ls_ns,
        acc_ns,
        t_ppb: 0,
    }
}

/// The tolerances of a bench run.
pub(super) fn bench() -> Tolerances {
    limit(44_000, 2000)
}

/// The frames sent on `runs` of positions, each from a first one to before an end, a loss between
/// two runs, each stamped 7 ns after its entry.
pub(super) fn sent(schedule: &Schedule, runs: &[(u64, u64)]) -> Vec<Seen> {
    let seen = |(start, q): (u64, u64)| Seen {
        vl: Some(schedule.entry(q).unwrap().vl),
        stamp_ns: 1000 * schedule.e_us(q).unwrap() + 7,
        losses_before: u64::from(q == start),
    };
    let positions = runs
        .iter()
        .flat_map(|&(first, end)| (first..end).map(move |q| (first, q)));
    positions.map(seen).collect()
}

/// Frames of VL 0 with the stamps of `segments`, a loss between two of them.
pub(super) fn stamped(segments: &[Vec<i64>]) -> Vec<Seen> {
    let seen = |s: &Vec<i64>| -> Vec<Seen> {
        let frame = |(i, &stamp_ns)| Seen {
            vl: Some(0),
            stamp_ns,
            losses_before: u64::from(i == 0),
        };
        s.iter().enumerate().map(frame).collect()
    };
    segments.iter().flat_map(seen).collect()
}

/// Frames of VL 0, each stamped so many hundredths of a period after the first and `true` with a
/// loss before it.
pub(super) fn hundredths(frames: &[(i64, bool)]) -> Vec<Seen> {
    let seen = |&(at, marked): &(i64, bool)| Seen {
        vl: Some(0),
        stamp_ns: at * PERIOD_NS / 100,
        losses_before: u64::from(marked),
    };
    frames.iter().map(seen).collect()
}

/// A schedule of 7 entries that does not repeat within the period: VL 0 on every other one from
/// the first on, VL 1 on two and VL 2 on one.
pub(super) fn seven() -> Schedule {
    let vls = [(32_000, 1000), (64_000, 9000), (128_000, 50_000)];
    let schedule = Schedule::new(entries_of(&vls).unwrap());
    assert_eq!((schedule.len(), schedule.repeat_len()), (7, 7));
    schedule
}

/// A schedule of one entry per period.
pub(super) fn single() -> Schedule {
    Schedule::new(entries_of(&[(128_000, 500)]).unwrap())
}

/// A schedule of 128 entries of one VL, the first at 500 us.
pub(super) fn every_ms() -> Schedule {
    Schedule::new(entries_of(&[(1000, 500)]).unwrap())
}

/// Three frames of [`single`] 0.9 periods apart and one `step_ns` after them, with a loss between,
/// and Ls 0.2 periods.
pub(super) fn step_of(step_ns: i64) -> (Vec<Seen>, Tolerances) {
    let mut frames = hundredths(&[(0, false), (90, false), (180, false), (180, true)]);
    frames[3].stamp_ns += step_ns;
    (frames, limit(PERIOD_NS / 5, 10_000_000))
}

/// The least step in [`step_of`] at which the second entry after the pause is a candidate: two
/// periods less 100 ppm are 255 974 402.56 ns, 25 600 000 of them Ls.
pub(super) const BOUND_NS: i64 = 230_374_403;

/// A capture in which two sizes of every pause fit one clock map and no placement fits at the end:
/// 257 frames 7781 ns apart, then segments of 128 frames of one stamp, 999900 ns apart, the last
/// 500000 ns late; Ls 20 ns below the distance of two entries.
pub(super) fn equal_stamps(pauses: i64) -> (Vec<Seen>, Tolerances) {
    let mut segments = vec![(0..257).map(|i| 7781 * i).collect()];
    for j in 1..=pauses {
        let late = if j == pauses { 500_000 } else { 0 };
        segments.push(vec![7781 * 256 + j * 999_900 + late; 128]);
    }
    (stamped(&segments), limit(999_980, 249_990))
}

/// Such a capture whose frames are never closer than a clock 100 ppm fast sends them: 257 frames,
/// then segments of 128, 3 entries lost in every pause, a jitter of up to `jitter_ns`, in the last
/// three segments both halves late by what no clock map takes up; Ls 1 ns below the distance of
/// two entries.
pub(super) fn fast_clock(pauses: usize, jitter_ns: u32) -> (Vec<Seen>, Tolerances) {
    const LATE: [(i64, i64); 3] = [(120_000, 640_000), (20_000, 540_000), (400_000, 1_340_000)];
    let mut random = Random(1);
    let mut entry = 0;
    let mut segments = Vec::new();
    for j in 0..=pauses {
        let frames = if j == 0 { 257 } else { 128 };
        let (early, late) = match (j + 2).checked_sub(pauses) {
            Some(i) if j > 0 => LATE[i],
            _ => (0, 0),
        };
        let stamp = |i: i64| {
            let half = if i < frames / 2 { early } else { late };
            (entry + i) * 999_900 + half + i64::from(random.below(jitter_ns + 1))
        };
        segments.push((0..frames).map(stamp).collect());
        entry += frames + 3;
    }
    (stamped(&segments), limit(999_999, 250_000))
}

/// The search for the placement of `frames` with what is in `remembered`.
pub(super) fn search_with(
    schedule: &Schedule,
    frames: &[Seen],
    tolerances: &Tolerances,
    remembered: &mut Remembered,
) -> Result<Option<Chosen>, PlacementError> {
    let cut = segments(frames);
    let segments: Vec<Segment> = Segment::all(&cut, schedule).unwrap();
    fitting(schedule, &segments, tolerances, remembered, None)
}

/// The doubt about the placement of `frames`, which several fit, found with room for `most_bytes`,
/// and what was searched for it.
pub(super) fn doubt_of(
    schedule: &Schedule,
    frames: &[Seen],
    tolerances: &Tolerances,
    most_bytes: u64,
) -> (Doubt, Remembered) {
    let cut = segments(frames);
    let segments: Vec<Segment> = Segment::all(&cut, schedule).unwrap();
    let (mut remembered, mut doubt) = (Remembered::new(most_bytes), Doubt::default());
    let doubt_too = Some(&mut doubt);
    let found = fitting(schedule, &segments, tolerances, &mut remembered, doubt_too);
    assert_eq!(found, Err(PlacementError::NotUnique));
    assert!(remembered.bytes <= most_bytes);
    (doubt, remembered)
}

/// Asserts that the doubt about the placement of `frames`, the segments of `text`, is that of the
/// text, whatever there is room to remember; gives the pauses in doubt.
#[track_caller]
pub(super) fn assert_doubt(text: &Text<'_>, frames: &[Seen]) -> Vec<usize> {
    let (pauses, places, openings) = text.doubt();
    for most_bytes in [REMEMBERED_BYTES, 0, 160, 400] {
        let (doubt, _) = doubt_of(text.schedule, frames, text.tolerances, most_bytes);
        assert_eq!(doubt.pauses, pauses, "{most_bytes}: {frames:?}");
        let certain = (doubt.certain.places, doubt.certain.openings);
        assert_eq!(
            certain,
            (places.clone(), openings),
            "{most_bytes}: {frames:?}"
        );
    }
    pauses
}

/// The placement of a capture that can be judged, with room for `most_bytes`, and what was searched
/// for it.
pub(super) fn counted(
    schedule: &Schedule,
    (frames, tolerances): &(Vec<Seen>, Tolerances),
    most_bytes: u64,
) -> (Option<Chosen>, Remembered) {
    let cut = segments(frames);
    long_enough(&cut, schedule.len()).unwrap();
    pauses_in_range(&cut).unwrap();
    let mut remembered = Remembered::new(most_bytes);
    let found = search_with(schedule, frames, tolerances, &mut remembered).unwrap();
    (found, remembered)
}
