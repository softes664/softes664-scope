// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The segments of a capture, the gates on their length and on the pauses, and the residues they
//! fit at.

use super::super::segments::{
    LONGEST_PAUSE_NS, Segment, long_enough, pauses_between, pauses_in_range, segments, step_ns,
};
use super::super::{Pause, PlacementError, Seen};
use super::captures::one_of;
use super::*;
use crate::checks::testkit::HOUR_NS;

/// Segments of `lengths` frames of no VL, 1 us apart, a loss marked between two of them.
fn frames(lengths: &[usize]) -> Vec<Seen> {
    let mut frames: Vec<Seen> = Vec::new();
    for &length in lengths {
        for i in 0..length {
            frames.push(Seen {
                vl: None,
                stamp_ns: i64::try_from(frames.len()).unwrap() * 1000,
                losses_before: u64::from(i == 0),
            });
        }
    }
    frames
}

/// The gate on the length of the segments of `lengths` frames, for `entries` TX entries.
fn length_gate(lengths: &[usize], entries: usize) -> Result<(), PlacementError> {
    long_enough(&segments(&frames(lengths)), entries)
}

/// The gate on the pauses for one frame per stamp of `stamps_ns`, with a loss before the frames
/// `marked`.
fn pause_gate(stamps_ns: &[i64], marked: &[usize]) -> Result<(), PlacementError> {
    let seen = |(i, &stamp_ns)| Seen {
        vl: Some(0),
        stamp_ns,
        losses_before: u64::from(marked.contains(&i)),
    };
    let frames: Vec<Seen> = stamps_ns.iter().enumerate().map(seen).collect();
    pauses_in_range(&segments(&frames))
}

/// Verifies TOR-TXCAP-093: a loss before a frame parts it from the one before; one before the first
/// frame parts nothing.
#[test]
fn tor_txcap_093_the_segments_lie_between_the_losses() {
    let all = frames(&[2, 1, 3]);
    let cut = segments(&all);
    assert_eq!(cut, [&all[0..2], &all[2..3], &all[3..6]]);
    assert_eq!(cut[0][0].losses_before, 1);
    assert_eq!(step_ns(cut[0], cut[1]), Some(1000));
    assert_eq!(segments(&frames(&[4])).len(), 1);
    assert_eq!(segments(&[]).len(), 0);
}

/// Verifies TOR-TXCAP-010, 093: the frames, the losses and the step of each pause, of no known
/// size; a step out of the range of a stamp ends at the largest number.
#[test]
fn tor_txcap_010_093_the_pauses_between_the_segments() {
    let mut all = frames(&[2, 1, 3]);
    (all[2].losses_before, all[3].losses_before) = (7, u64::MAX);
    all[3].stamp_ns = 500;
    let pause = |before, losses, step_ns| Pause {
        before,
        after: before + 1,
        losses,
        step_ns,
        size: None,
    };
    let want = [pause(1, 7, 1000), pause(2, u64::MAX, -1500)];
    assert_eq!(pauses_between(&segments(&all)), want);
    assert_eq!(pauses_between(&segments(&frames(&[4]))), []);
    assert_eq!(pauses_between(&segments(&[])), []);
    all[2].stamp_ns = i64::MIN;
    let steps: Vec<i64> = pauses_between(&segments(&all))
        .iter()
        .map(|pause| pause.step_ns)
        .collect();
    assert_eq!(steps, [i64::MIN, i64::MAX]);
}

/// Verifies TOR-TXCAP-110: a segment of fewer frames than the period has entries is refused
/// wherever it lies, the first one is named, and one of exactly as many is taken.
#[test]
fn tor_txcap_110_a_segment_shorter_than_a_period_is_refused() {
    for (lengths, segment) in [
        ([4, 20, 5], 1),
        ([20, 4, 5], 2),
        ([20, 5, 4], 3),
        ([5, 4, 4], 2),
    ] {
        let refused = PlacementError::SegmentTooShort {
            segment,
            frames: 4,
            needed: 5,
        };
        assert_eq!(length_gate(&lengths, 5), Err(refused), "{lengths:?}");
    }
    for lengths in [[5, 20, 5], [20, 5, 5], [5, 5, 20]] {
        assert_eq!(length_gate(&lengths, 5), Ok(()), "{lengths:?}");
    }
}

/// Verifies TOR-TXCAP-110: one segment has two periods of frames and one more.
#[test]
fn tor_txcap_110_a_capture_without_a_long_segment_is_refused() {
    let refused = |longest, needed| Err(PlacementError::NoLongSegment { longest, needed });
    assert_eq!(length_gate(&[10], 5), refused(10, 11));
    assert_eq!(length_gate(&[11], 5), Ok(()));
    assert_eq!(length_gate(&[5, 10, 6], 5), refused(10, 11));
    assert_eq!(length_gate(&[5, 11, 6], 5), Ok(()));
    // One entry per period: a single frame after a pause is a segment long enough.
    assert_eq!(length_gate(&[3, 1], 1), Ok(()));
    assert_eq!(length_gate(&[2, 1], 1), refused(2, 3));
}

/// Verifies TOR-TXCAP-110: the period counts, not the shorter part the schedule repeats.
#[test]
fn tor_txcap_110_a_schedule_that_repeats_within_the_period_asks_for_the_whole_period() {
    let schedule = Schedule::new(entries_of(&[(32_000, 0), (64_000, 10)]).unwrap());
    assert_eq!((schedule.len(), schedule.repeat_len()), (6, 3));
    let gate = |lengths: &[usize]| length_gate(lengths, schedule.len());
    let refused = |segment, frames| PlacementError::SegmentTooShort {
        segment,
        frames,
        needed: 6,
    };
    assert_eq!(gate(&[13, 5]), Err(refused(2, 5)));
    assert_eq!(gate(&[13, 6]), Ok(()));
}

/// Verifies TOR-TXCAP-112: a step of an hour over a pause is judged, one of 1 ns more is not; a
/// step without a loss has no bound.
#[test]
fn tor_txcap_112_a_pause_of_more_than_an_hour_is_refused() {
    let refused = |pause, step_ns| Err(PlacementError::PauseTooLong { pause, step_ns });
    let hour = LONGEST_PAUSE_NS;
    assert_eq!(hour, 3600 * 1_000_000_000);
    assert_eq!(pause_gate(&[7, 7 + hour], &[1]), Ok(()));
    assert_eq!(pause_gate(&[7, 8 + hour], &[1]), refused(1, hour + 1));
    assert_eq!(
        pause_gate(&[0, 9, 10, 11 + hour], &[1, 3]),
        refused(2, hour + 1)
    );
    assert_eq!(pause_gate(&[0, 2 * hour], &[]), Ok(()));
    assert_eq!(pause_gate(&[0, 2 * hour, 2 * hour + 1], &[0, 2]), Ok(()));
    assert_eq!(pause_gate(&[4000, 0], &[1]), Ok(()));
    assert_eq!(pause_gate(&[0, i64::MAX], &[1]), refused(1, i64::MAX));
    let least = PlacementError::OutOfRange;
    assert_eq!(pause_gate(&[i64::MIN, 1], &[1]), Err(least));
}

/// Verifies TOR-TXCAP-110 and 112: the cause names the segment or the pause and both numbers.
#[test]
fn the_cause_of_a_refused_capture_names_its_place_and_its_numbers() {
    let short = PlacementError::SegmentTooShort {
        segment: 2,
        frames: 41,
        needed: 57,
    };
    let none_long = PlacementError::NoLongSegment {
        longest: 98,
        needed: 115,
    };
    let long = PlacementError::PauseTooLong {
        pause: 3,
        step_ns: HOUR_NS + 1,
    };
    for (error, words) in [
        (short, &["segment 2", "41", "57"][..]),
        (none_long, &["segment", "98", "115"][..]),
        (long, &["pause 3", "3600000000001", "3600000000000"][..]),
        (PlacementError::NotUnique, &["placements", "pause"][..]),
        (PlacementError::OutOfRange, &["range"][..]),
    ] {
        let cause = error.to_string();
        assert!(words.iter().all(|w| cause.contains(w)), "{cause}");
    }
}

/// Verifies TOR-TXCAP-050: the frames on an entry of another VL, by the text for every position; a
/// segment of a period of frames fits at one position at most.
#[test]
fn tor_txcap_050_the_mismatches_of_a_segment_at_every_position() {
    let mut fitting = 0;
    for seed in 0..500 {
        let mut random = Random(seed);
        let schedule = Schedule::new(entries_of(&random_vls_from(&mut random, 4, 5)).unwrap());
        let first = u64::from(random.below(200));
        let length = u64::try_from(schedule.len()).unwrap() + u64::from(random.below(4));
        let vl = |q| Some(schedule.entry(q).unwrap().vl);
        let mut segment: Vec<Seen> = (first..first + length)
            .map(|q| Seen {
                vl: vl(q),
                stamp_ns: 0,
                losses_before: 0,
            })
            .collect();
        for _ in 0..random.below(3) {
            let i = usize::try_from(random.next() % length).unwrap();
            segment[i].vl = one_of(&mut random, &[None, Some(0), Some(77)]);
        }
        let segment = Segment::all(&[&segment[..]], &schedule).unwrap().remove(0);
        let found = &segment.mismatches;
        assert_eq!(found.len(), schedule.repeat_len(), "{seed}");
        for (r, &count) in (0..).zip(found) {
            let wrong = |(q, frame): &(u64, &Seen)| frame.vl != vl(*q);
            let want = (r..).zip(segment.frames).filter(wrong).count();
            assert_eq!(count, want, "{seed}: {r}");
        }
        let none = found.iter().filter(|&&count| count == 0).count();
        assert!(none <= 1, "{seed}: {found:?}");
        assert_eq!(
            segment.residue(),
            found.iter().position(|&count| count == 0)
        );
        fitting += none;
    }
    assert!((100..400).contains(&fitting), "{fitting}");
}

/// Verifies TOR-TXCAP-050: a frame of no VL lies on no entry of its VL.
#[test]
fn tor_txcap_050_a_segment_of_frames_of_no_vl_fits_nowhere() {
    let schedule = Schedule::new(entries_of(&[(32_000, 0), (64_000, 10)]).unwrap());
    let frames = frames(&[7]);
    let segment = Segment::all(&[&frames[..]], &schedule).unwrap().remove(0);
    assert_eq!(segment.mismatches, [7, 7, 7]);
    assert_eq!(segment.residue(), None);
}
