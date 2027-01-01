// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The placement of a run: the pauses from the losses marked on the records, the order of its input
//! errors, the place of every frame, and what is counted and measured on it.

use super::super::hull::Spread;
use super::super::segments::{Chosen, Segment, pauses_between, segments};
use super::super::{Pause, Pauses, Placement, PlacementError, Seen, Tolerances, place};
use super::captures::{Draw, judged_lengths};
use super::kit::{bench, sent, seven};
use super::oracle::Text;
use super::*;
use crate::checks::testkit::{self, HOUR_NS, Rec, marked_file, recs, run, sample};

/// The placement of `frames` with the tolerances of a bench run, which must have a frame.
fn placed(schedule: &Schedule, frames: &[Seen]) -> Pauses {
    match place(schedule.clone(), frames, &bench(), None).unwrap() {
        Placement::Placed(pauses) => pauses,
        _ => panic!("no placement of {} frames", frames.len()),
    }
}

/// The input error of `frames`.
fn error(schedule: &Schedule, frames: &[Seen]) -> Option<PlacementError> {
    place(schedule.clone(), frames, &bench(), None).err()
}

/// A pause of a capture: the ES frames before and after it, its losses and its size.
type Found = (usize, usize, u64, u64);

/// The pauses of a run on the kit's table and `recs`, losses marked on some of them.
fn pauses_of(recs: &[Rec], marks: &[(usize, u32)]) -> Vec<Found> {
    testkit::with_placed(&sample(), &marked_file(recs, marks), |i| {
        let Placement::Placed(placed) = &i.placement else {
            return Vec::new();
        };
        let found = |p: &Pause| (p.before, p.after, p.losses, p.size.unwrap());
        placed.pauses.iter().map(found).collect()
    })
}

/// Verifies TOR-TXCAP-093: the losses of a pause are those marked on the records after the one
/// frame up to the other, skipped records too; losses before the first and after the last frame
/// make none.
#[test]
fn tor_txcap_093_the_pauses_come_from_the_losses_between_two_frames() {
    let all = recs(&run(&sample(), 8));
    let other = |after: &Rec| {
        let mut rec = after.clone();
        rec.data[6] = 0;
        rec
    };
    // Records 0 and 1 of another station, frames 0 to 8, two of another station, frames 12 to 16,
    // one of another station, frames 17 on, one of another station.
    let recs = [
        &[other(&all[0]), other(&all[0])][..],
        &all[..9],
        &[other(&all[8]), other(&all[8])],
        &all[12..17],
        &[other(&all[16])],
        &all[17..],
        &[other(&all[31])],
    ]
    .concat();
    let last = recs.len() - 1;
    assert_eq!(pauses_of(&recs[..11], &[]), []);
    // On a skipped record alone, on the frame alone, on several records.
    let first = |losses| (8, 9, losses, 3);
    assert_eq!(pauses_of(&recs, &[(11, 4)]), [first(4)]);
    assert_eq!(pauses_of(&recs, &[(12, 4)]), [first(4)]);
    assert_eq!(pauses_of(&recs, &[(13, 4)]), [first(4)]);
    let marks = [(11, 4), (12, 5), (13, u32::MAX - 9)];
    assert_eq!(pauses_of(&recs, &marks), [first(u64::from(u32::MAX))]);
    // A loss where no entry went by; losses before the first frame and after the last.
    let marks = [(0, 1), (2, 2), (12, 3), (18, 7), (19, 1), (last, 9)];
    assert_eq!(pauses_of(&recs, &marks), [first(3), (13, 14, 8, 0)]);
    assert_eq!(pauses_of(&recs[..11], &[(0, 1), (1, 1), (2, 2)]), []);
}

#[test]
fn a_capture_without_a_frame_has_no_placement_and_no_error() {
    for schedule in [seven(), Schedule::new(Vec::new())] {
        let of_none = place(schedule, &[], &bench(), None);
        assert!(matches!(of_none, Ok(Placement::NoFrame)));
    }
}

/// Verifies TOR-TXCAP-050, 093: opening, entries, times and stamps of the frames, and the pauses.
#[test]
fn every_frame_has_its_entry_its_time_and_its_stamp() {
    let s = seven();
    let mut frames = sent(&s, &[(3, 18), (30, 37)]);
    frames[15].losses_before = 6;
    let placed = placed(&s, &frames);
    assert_eq!(placed.schedule, s);
    assert_eq!(placed.opening, s.entry(3).unwrap());
    assert_eq!(placed.frames.len(), 22);
    let start_us = s.e_us(3).unwrap();
    for (frame, position) in placed.frames.iter().zip((3..18).chain(30..37)) {
        let e_us = s.e_us(position).unwrap() - start_us;
        assert_eq!(frame.position, position);
        assert_eq!(frame.entry, s.entry(position).unwrap());
        assert_eq!((frame.e_us, frame.s_ns), (e_us, 1000 * e_us));
    }
    let step_us = s.e_us(30).unwrap() - s.e_us(17).unwrap();
    let pause = Pause {
        before: 14,
        after: 15,
        losses: 6,
        step_ns: 1000 * step_us,
        size: Some(12),
    };
    assert_eq!(placed.pauses, [pause]);
    assert_eq!(placed.map.rate_hundredths(), 0);
    assert_eq!(placed.delays.network.spread.ceil_ns(), 0);
}

/// Verifies TOR-TXCAP-110, 112, 099: each input error by itself, and of several the first in this
/// order.
#[test]
fn the_input_errors_have_their_order() {
    let s = seven();
    // So long after 15 frames that the size of the pause can be one period more or less.
    let far = 7 * 20_000;
    let unclear = sent(&s, &[(0, 15), (far, far + 7)]);
    assert_eq!(error(&s, &unclear), Some(PlacementError::NotUnique));
    // 28125 periods are an hour.
    let hour = 7 * 28_125;
    let within = sent(&s, &[(0, 15), (hour + 14, hour + 21)]);
    assert_eq!(within[15].stamp_ns - within[14].stamp_ns, HOUR_NS);
    assert_eq!(error(&s, &within), Some(PlacementError::NotUnique));
    let mut long = within.clone();
    for frame in &mut long[15..] {
        frame.stamp_ns += 1;
    }
    let step_ns = HOUR_NS + 1;
    let too_long = PlacementError::PauseTooLong { pause: 1, step_ns };
    assert_eq!(error(&s, &long), Some(too_long));
    let too_short = PlacementError::SegmentTooShort {
        segment: 2,
        frames: 6,
        needed: 7,
    };
    assert_eq!(error(&s, &long[..21]), Some(too_short));
    assert_eq!(error(&s, &unclear[..21]), Some(too_short));
    let none_long = PlacementError::NoLongSegment {
        longest: 14,
        needed: 15,
    };
    assert_eq!(error(&s, &long[1..]), Some(none_long));
    // The same with frames of no VL, which 050 fails.
    for frame in &mut long {
        frame.vl = None;
    }
    assert_eq!(error(&s, &long), Some(too_long));
    assert_eq!(error(&s, &long[1..]), Some(none_long));
}

/// Verifies TOR-TXCAP-110: the entries of the whole period count, also where the schedule repeats
/// within it.
#[test]
fn tor_txcap_110_a_segment_is_as_long_as_a_period_not_as_its_repeated_part() {
    let s = Schedule::new(entries_of(&[(32_000, 0), (64_000, 10)]).unwrap());
    assert_eq!((s.len(), s.repeat_len()), (6, 3));
    let too_short = PlacementError::SegmentTooShort {
        segment: 2,
        frames: 5,
        needed: 6,
    };
    let frames = sent(&s, &[(0, 13), (20, 25)]);
    assert_eq!(error(&s, &frames), Some(too_short));
    let none_long = PlacementError::NoLongSegment {
        longest: 12,
        needed: 13,
    };
    assert_eq!(error(&s, &sent(&s, &[(0, 12)])), Some(none_long));
    assert_eq!(error(&s, &sent(&s, &[(0, 13), (20, 26)])), None);
}

/// Verifies TOR-TXCAP-093: J, Ls and the clock data of the set-up line reach the placement of a
/// run.
#[test]
fn tor_txcap_093_the_tolerances_of_a_run_are_its_limits_and_the_clock_data_of_its_capture() {
    // The set-up line of the kit: an accuracy of 2000 ns and a rate error of 5000 ppb.
    let of = testkit::with_inputs(&sample(), &marked_file(&[], &[]), |i| {
        Tolerances::of(&i.limits, &i.capture.setup)
    });
    let Tolerances {
        j_ns,
        ls_ns,
        acc_ns,
        t_ppb,
    } = of;
    assert_eq!((j_ns, ls_ns, acc_ns, t_ppb), (76_160, 80_161, 2000, 5000));
}

/// Verifies TOR-TXCAP-099, 111: no input error where no placement fits; the nearest one is taken.
#[test]
fn a_capture_that_no_placement_fits_has_the_nearest() {
    let s = seven();
    let far = 7 * 20_000;
    let mut frames = sent(&s, &[(2, 17), (far, far + 7)]);
    frames[4].vl = None;
    let found = placed(&s, &frames);
    assert_eq!(found.opening, s.entry(2).unwrap());
    let off = |i: &usize| frames[*i].vl != Some(found.frames[*i].entry.vl);
    assert_eq!((0..22).filter(off).collect::<Vec<_>>(), [4]);
    // Every frame on its VL, one too late: 109 us are above Ls.
    let mut frames = sent(&s, &[(2, 17), (20, 27)]);
    frames[7].stamp_ns += 109_000;
    let found = placed(&s, &frames);
    assert_eq!(
        (sizes(&found), found.delays.network.spread.ceil_ns()),
        (vec![3], 109_000)
    );
}

/// A number out of range ends the run with an input error, never a verdict.
#[test]
fn a_number_out_of_range_is_an_input_error() {
    let s = seven();
    let mut frames = sent(&s, &[(0, 15)]);
    frames[0].stamp_ns = i64::MIN;
    assert_eq!(error(&s, &frames), Some(PlacementError::OutOfRange));
    // The step over a pause, and frames for a schedule without entries.
    let mut frames = sent(&s, &[(0, 15), (20, 27)]);
    frames[14].stamp_ns = i64::MIN;
    assert_eq!(error(&s, &frames), Some(PlacementError::OutOfRange));
    let none = Schedule::new(Vec::new());
    assert_eq!(
        error(&none, &frames[..15]),
        Some(PlacementError::OutOfRange)
    );
    assert_ne!(PlacementError::OutOfRange.to_string(), "");
}

/// Verifies TOR-TXCAP-050: a placement without a size for each pause leaves no frame out, there is
/// none.
#[test]
fn tor_txcap_050_a_placement_has_a_size_for_each_pause() {
    let s = seven();
    let frames = sent(&s, &[(0, 15), (20, 27), (30, 37)]);
    let cut = segments(&frames);
    let of_sizes = |sizes: &[u64]| {
        let segments = Segment::all(&cut, &s).unwrap();
        let (opening, sizes) = (0, sizes.to_vec());
        let pauses = pauses_between(&cut);
        let chosen = Chosen { opening, sizes };
        Pauses::new(s.clone(), &segments, pauses, chosen, true)
    };
    assert_eq!(of_sizes(&[5, 3]).unwrap().frames.len(), frames.len());
    for sizes in [&[][..], &[5], &[5, 3, 0]] {
        assert!(of_sizes(sizes).is_none(), "{sizes:?}");
    }
}

/// Whether `spread` is the fraction `want`.
fn is_spread(spread: Spread, (width, q): (i128, i64)) -> bool {
    let whole = width / i128::from(q) + i128::from(width % i128::from(q) != 0);
    spread.ceil_ns() == whole
}

/// Verifies TOR-TXCAP-010, 050, 099, 111 against their text on random captures: the placement or
/// the input error, the entries of each VL from the first to the last placed one, and the spread of
/// the frames on them.
#[test]
fn random_captures_have_the_placement_of_the_text() {
    let draw = Draw {
        least_bag: 5,
        most_vls: 3,
        lengths: |random, entries| {
            let segments = 1 + random.below(3);
            judged_lengths(random, entries, segments)
        },
        longest: |_, part, _| 6 * part,
    };
    let mut seen_kinds = [0; 3];
    for seed in 0..1000 {
        let mut random = Random(seed);
        let drawn = draw.capture(&mut random);
        let mut frames = drawn.seen();
        if random.below(3) == 0 {
            let at = usize::try_from(random.below(u32::try_from(frames.len()).unwrap())).unwrap();
            frames[at].vl = None;
        }
        let (schedule, tolerances) = (&drawn.schedule, &drawn.tolerances);
        let cut = segments(&frames);
        let text = Text {
            schedule,
            segments: &cut,
            tolerances,
            drops: false,
            left_out: &[],
        };
        let found = place(schedule.clone(), &frames, tolerances, None);
        let Ok(fitting) = text.placement() else {
            seen_kinds[0] += 1;
            assert_eq!(found.err(), Some(PlacementError::NotUnique), "{seed}");
            continue;
        };
        seen_kinds[if fitting.is_some() { 1 } else { 2 }] += 1;
        let (opening, want) = fitting.unwrap_or_else(|| text.nearest());
        let Ok(Placement::Placed(found)) = found else {
            panic!("{seed}: {found:?}");
        };
        let first = found.frames[0].position;
        assert_eq!(first, u64::try_from(opening).unwrap(), "{seed}");
        assert_eq!(sizes(&found), want, "{seed}");
        let (off, spread) = text.judged(&(opening, want));
        assert!(is_spread(found.delays.network.spread, spread), "{seed}");
        let differ = |i: &usize| frames[*i].vl != Some(found.frames[*i].entry.vl);
        assert_eq!((0..frames.len()).filter(differ).collect::<Vec<_>>(), off);
        assert_counted(&found, seed);
    }
    assert!(seen_kinds.iter().all(|&kind| kind > 50), "{seen_kinds:?}");
}

/// Asserts the entries and the spread `found` gives of each VL: those counted one by one, and the
/// largest less the smallest delay of the frames on its entries.
fn assert_counted(found: &Pauses, seed: u64) {
    let (first, last) = (&found.frames[0], found.frames.last().unwrap());
    let slope = found.map.slope;
    for vl in 0..4 {
        let of_vl = |q: &u64| found.schedule.entry(*q).unwrap().vl == vl;
        let count = (first.position..=last.position).filter(of_vl).count();
        let count = u64::try_from(count).unwrap();
        assert_eq!(found.entries_placed(vl), Some(count), "{seed}");
        let on_vl = found.frames.iter().filter(|f| f.entry.vl == vl);
        let q = i128::from(slope.q);
        let delays = on_vl.map(|f| i128::from(f.s_ns) * q - i128::from(f.e_us) * slope.p);
        let delays: Vec<i128> = delays.collect();
        let want = delays.iter().max().zip(delays.iter().min());
        let spread = found.delays.vls.get(&vl).map(|of_vl| of_vl.spread);
        assert_eq!(spread.is_some(), want.is_some(), "{seed}: {vl}");
        if let (Some(spread), Some((most, least))) = (spread, want) {
            assert!(is_spread(spread, (most - least, slope.q)), "{seed}: {vl}");
        }
    }
}
