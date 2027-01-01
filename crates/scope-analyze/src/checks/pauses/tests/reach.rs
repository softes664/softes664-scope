// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! How far a capture fits that no placement fits as a whole (150): by hand, against the text of the
//! requirement on random captures with a fault put in, and the regions searched for it.

use super::super::reach::{LeftOut, Reach, over_pauses, reach};
use super::super::schedule::Schedule;
use super::super::search::{REMEMBERED_BYTES, Remembered};
use super::super::segments::{long_enough, pauses_in_range, segments};
use super::super::{Seen, Tolerances};
use super::captures::{Draw, FEW_FRAMES, judged_lengths, one_of};
use super::kit::{
    bench, counted, equal_stamps, every_ms, fast_clock, limit, search_with, sent, seven,
};
use super::oracle::{first_without_a_fit, parted};
use super::*;

/// How far `frames` fit on [`seven`] when a placement was taken of them, or none.
fn on_seven(frames: &[Seen], is_taken: bool, left_out: &LeftOut) -> Reach {
    reach(&seven(), frames, &bench(), is_taken, left_out).unwrap()
}

/// The frames `named`, and the two of which one is out of its time.
fn without(named: &[usize], either: Option<[usize; 2]>) -> LeftOut {
    let named = named.to_vec();
    LeftOut { named, either }
}

/// Nothing left out.
fn nothing() -> LeftOut {
    LeftOut::default()
}

/// Fifteen frames of [`seven`] without a pause, `late` of them, by index, late by 44 001 ns, 1 ns
/// more than the spread limit.
fn fifteen(late: &[usize]) -> Vec<Seen> {
    let mut frames = sent(&seven(), &[(3, 18)]);
    for &i in late {
        frames[i].stamp_ns += 44_001;
    }
    frames
}

/// Verifies TOR-TXCAP-150: the first frame with which no placement fits is named. A late frame
/// fits as the last one, on a clock that is slower; the frame after it, in time, does not.
#[test]
fn tor_txcap_150_the_first_frame_that_no_placement_fits_is_found() {
    assert_eq!(on_seven(&fifteen(&[]), true, &nothing()), Reach::All);
    let late = fifteen(&[7]);
    assert_eq!(on_seven(&late, true, &nothing()), Reach::Below(8));
    let mut just = late.clone();
    just[7].stamp_ns -= 1;
    assert_eq!(on_seven(&just, true, &nothing()), Reach::All);
    // One missing: the next frame lies on its entry, which is of another VL.
    let mut missing = fifteen(&[]);
    missing.remove(9);
    assert_eq!(on_seven(&missing, true, &nothing()), Reach::Below(9));
}

/// Verifies TOR-TXCAP-150: a frame of no VL and one of a VL without an entry lie on no entry.
#[test]
fn tor_txcap_150_no_placement_fits_a_frame_without_an_entry() {
    for vl in [None, Some(9)] {
        for i in [0, 1, 14] {
            let mut frames = fifteen(&[]);
            frames[i].vl = vl;
            let named = without(&[i], Some([i, 5]));
            for left_out in [nothing(), named] {
                assert_eq!(on_seven(&frames, true, &left_out), Reach::Below(i), "{i}");
            }
        }
    }
}

/// Verifies TOR-TXCAP-150: the stamps of the frames named by 152 do not count, their entries do.
#[test]
fn tor_txcap_150_a_frame_left_out_keeps_its_entry() {
    let late = fifteen(&[7]);
    assert_eq!(on_seven(&late, true, &without(&[7], None)), Reach::All);
    assert_eq!(
        on_seven(&late, true, &without(&[6, 8], None)),
        Reach::Below(9)
    );
    // Two late: with one of them left out the other is what does not fit.
    let two = fifteen(&[4, 11]);
    assert_eq!(on_seven(&two, true, &without(&[4], None)), Reach::Below(12));
    assert_eq!(on_seven(&two, true, &without(&[4, 11], None)), Reach::All);
    // Without the late frame at all the next one lies on its entry.
    let mut missing = late;
    missing.remove(7);
    assert_eq!(
        on_seven(&missing, true, &without(&[7], None)),
        Reach::Below(7)
    );
}

/// Verifies TOR-TXCAP-150: with no stamp left the spread is 0, and the entries alone count.
#[test]
fn tor_txcap_150_with_every_stamp_left_out_the_entries_count() {
    let all: Vec<usize> = (0..15).collect();
    let mut frames = fifteen(&[2, 7, 12]);
    assert_eq!(on_seven(&frames, true, &without(&all, None)), Reach::All);
    frames[13].vl = None;
    let found = on_seven(&frames, true, &without(&all, None));
    assert_eq!(found, Reach::Below(13));
}

/// Verifies TOR-TXCAP-150: with one of the two frames of the only reason of 153 left out all may
/// fit, whichever it is; never with both, and then the frame named is that by 152 alone.
#[test]
fn tor_txcap_150_one_of_the_two_frames_of_153_is_left_out_by_itself() {
    let one = fifteen(&[7]);
    for either in [[7, 3], [3, 7]] {
        assert_eq!(
            on_seven(&one, true, &without(&[], Some(either))),
            Reach::All
        );
    }
    let two = fifteen(&[7, 10]);
    let both = without(&[], Some([10, 7]));
    assert_eq!(on_seven(&two, true, &both), Reach::Below(8));
    // The one named by 152 is left out all the time.
    let with_named = without(&[7], Some([10, 3]));
    assert_eq!(on_seven(&two, true, &with_named), Reach::All);
    let neither = without(&[7], Some([4, 3]));
    assert_eq!(on_seven(&two, true, &neither), Reach::Below(11));
}

/// Verifies TOR-TXCAP-150: where no placement was taken the frames before the first pause alone are
/// looked at, all when there is no pause.
#[test]
fn tor_txcap_150_without_a_placement_only_the_frames_before_a_pause_are_looked_at() {
    // A wrong frame behind the pause, one before it.
    let paused = |wrong: &[usize]| {
        let mut frames = sent(&seven(), &[(3, 9), (12, 20)]);
        for &i in wrong {
            frames[i].stamp_ns += 44_001;
        }
        frames
    };
    let found = |wrong, left_out| on_seven(&paused(wrong), false, &left_out);
    assert_eq!(found(&[], nothing()), Reach::ToPause);
    assert_eq!(found(&[7], nothing()), Reach::ToPause);
    assert_eq!(found(&[3], nothing()), Reach::Below(4));
    assert_eq!(found(&[3, 7], without(&[3], None)), Reach::ToPause);
    assert_eq!(found(&[3], without(&[], Some([7, 3]))), Reach::ToPause);
    assert_eq!(found(&[3], without(&[], Some([7, 8]))), Reach::Below(4));
    let few = &fifteen(&[2])[..6];
    assert_eq!(on_seven(few, false, &nothing()), Reach::Below(3));
    assert_eq!(on_seven(few, false, &without(&[2], None)), Reach::All);
}

/// Verifies TOR-TXCAP-150: over pauses the first frame that does not fit is looked for in every
/// segment.
#[test]
fn tor_txcap_150_over_pauses_the_first_frame_that_does_not_fit_is_found() {
    let whole = sent(&seven(), &[(3, 18), (30, 38), (45, 60)]);
    assert_eq!(on_seven(&whole, true, &nothing()), Reach::All);
    let missing = |i: usize| {
        let mut frames = whole.clone();
        frames.remove(i);
        on_seven(&frames, true, &nothing())
    };
    // Each frame after them is of another VL than the one missing.
    assert_eq!(missing(9), Reach::Below(9));
    assert_eq!(missing(18), Reach::Below(18));
    assert_eq!(missing(30), Reach::Below(30));
    // The last frame before a pause: the pause is one entry longer.
    assert_eq!(missing(14), Reach::All);
    let of_no_vl = |i: usize| {
        let mut frames = whole.clone();
        frames[i].vl = None;
        on_seven(&frames, true, &nothing())
    };
    for i in [0, 14, 15, 22, 23, 37] {
        assert_eq!(of_no_vl(i), Reach::Below(i), "{i}");
    }
}

/// Verifies TOR-TXCAP-150: the beginning of a segment is tried on every entry of the VL of its
/// first frame, also when the segment as a whole lies on none.
#[test]
fn tor_txcap_150_a_beginning_lies_on_any_entry_of_its_vl() {
    // The positions 0, 2, 4 and 6 of a period are of VL 0.
    for first in [21, 23, 25, 27] {
        let mut frames = sent(&seven(), &[(3, 18), (first, first + 7)]);
        for i in 16..22 {
            let mut frames = frames.clone();
            frames[i].vl = None;
            assert_eq!(on_seven(&frames, true, &nothing()), Reach::Below(i));
        }
        // 1 ms late on each of them: the first frame itself does not fit.
        for frame in &mut frames[15..] {
            frame.stamp_ns += 1_000_000;
        }
        assert_eq!(on_seven(&frames, true, &nothing()), Reach::Below(15));
    }
}

/// What the captures of a comparison came to.
#[derive(Debug, Default)]
struct Outcomes {
    /// Captures that fit as a whole.
    all: u32,
    /// Captures of which the first frame that does not fit is in the first segment.
    first: u32,
    /// Those in which it is one of the first behind a pause, fewer than a repeated part.
    behind: u32,
    /// Those in which it is farther behind one.
    later: u32,
    /// Those in which it is in the last segment.
    last: u32,
    /// Captures in which a part of a region was not searched again.
    cut: u32,
}

/// Puts a fault at the frame `i` of `frames`: another VL or none, a frame missing or twice, one
/// frame late or all from it on. No stamp steps back by more than twice the error (106).
fn put_fault(random: &mut Random, frames: &mut Vec<Seen>, i: usize, tolerances: &Tolerances) {
    let late_ns = one_of(random, &[1, 2, 3, 4]) * tolerances.ls_ns / 2 + 1;
    match random.below(8) {
        0 => frames[i].vl = None,
        1 => frames[i].vl = Some(usize::try_from(random.below(3)).unwrap()),
        2 | 3 if frames.len() > 1 => {
            let gone = frames.remove(i);
            if let Some(next) = frames.get_mut(i) {
                next.losses_before += gone.losses_before;
            }
        }
        4 => {
            let again = Seen {
                losses_before: 0,
                ..frames[i]
            };
            frames.insert(i + 1, again);
        }
        5 => frames[i].stamp_ns += late_ns,
        _ => {
            for frame in &mut frames[i..] {
                frame.stamp_ns += late_ns;
            }
        }
    }
    let mut latest = i64::MIN;
    for frame in frames {
        let least = latest.saturating_sub(2 * tolerances.acc_ns);
        frame.stamp_ns = frame.stamp_ns.max(least);
        latest = latest.max(frame.stamp_ns);
    }
}

/// The index of a frame for a fault: in the first segment, just before a pause, just behind one, in
/// the last segment or anywhere. `part` is the number of entries of the repeated part.
fn place_of_fault(random: &mut Random, frames: &[Seen], part: usize) -> usize {
    let mut begins: Vec<usize> = (0..frames.len())
        .filter(|&i| i == 0 || frames[i].losses_before > 0)
        .collect();
    begins.push(frames.len());
    let up_to = |random: &mut Random, n: usize| -> usize {
        usize::try_from(random.below(u32::try_from(n.max(1)).unwrap())).unwrap()
    };
    let segments = begins.len() - 1;
    let i = match random.below(5) {
        0 => up_to(random, begins[1]),
        1 => (begins[1 + up_to(random, segments)] - 1).saturating_sub(up_to(random, 2)),
        2 => begins[up_to(random, segments)] + up_to(random, part),
        3 => begins[segments - 1] + up_to(random, begins[segments] - begins[segments - 1]),
        _ => up_to(random, frames.len()),
    };
    i.min(frames.len() - 1)
}

/// Compares how far `frames`, of two segments at least, fit with the text, with room for all
/// regions, for none and for some. A capture that cannot be judged is passed over.
fn compare(
    outcomes: &mut Outcomes,
    schedule: &Schedule,
    tolerances: &Tolerances,
    frames: &[Seen],
    context: &str,
) {
    let cut = segments(frames);
    if cut.len() < 2 || long_enough(&cut, schedule.len()).is_err() {
        return;
    }
    pauses_in_range(&cut).unwrap();
    let text = first_without_a_fit(schedule, frames, tolerances, &[]);
    let want = text.map_or(Reach::All, Reach::Below);
    let searched = [REMEMBERED_BYTES, 0, 160, 400].map(|most| {
        let mut remembered = Remembered::new(most);
        let found = over_pauses(schedule, &cut, tolerances, &mut remembered);
        assert_eq!(
            found,
            Some(want),
            "{context} {most}: {tolerances:?} {frames:?}"
        );
        remembered.counts.searched
    });
    outcomes.cut += u32::from(searched[0] != searched[1]);
    let Some(first) = text else {
        outcomes.all += 1;
        return;
    };
    let (mut begin, mut segment) = (0, 0);
    while begin + cut[segment].len() <= first {
        begin += cut[segment].len();
        segment += 1;
    }
    if segment == 0 {
        outcomes.first += 1;
    } else if first - begin < schedule.repeat_len() {
        outcomes.behind += 1;
    } else {
        outcomes.later += 1;
    }
    outcomes.last += u32::from(segment == cut.len() - 1);
}

/// Compares random captures of `draw` with one or two faults, in some with none.
fn compare_drawn(draw: &Draw, seeds: std::ops::Range<u64>) -> Outcomes {
    let mut outcomes = Outcomes::default();
    for seed in seeds {
        let mut random = Random(seed);
        let drawn = draw.capture(&mut random);
        let mut frames = drawn.seen();
        for _ in 0..one_of(&mut random, &[0, 1, 1, 1, 2]) {
            let i = place_of_fault(&mut random, &frames, drawn.schedule.repeat_len());
            put_fault(&mut random, &mut frames, i, &drawn.tolerances);
        }
        compare(
            &mut outcomes,
            &drawn.schedule,
            &drawn.tolerances,
            &frames,
            &seed.to_string(),
        );
    }
    outcomes
}

/// Verifies TOR-TXCAP-150 against its text with up to three pauses of up to 40 repeated parts.
#[test]
fn tor_txcap_150_random_captures_fit_as_far_as_by_the_text() {
    let draw = Draw {
        least_bag: 5,
        most_vls: 5,
        lengths: |random, entries| {
            let segments = one_of(random, &[2, 2, 3, 3, 4]);
            judged_lengths(random, entries, segments)
        },
        longest: |random, part, pauses| match pauses {
            1 => 40 * part,
            2 => one_of(random, &[1, 5, 20]) * part,
            _ => one_of(random, &[0, 1, part, 3 * part]),
        },
    };
    let outcomes = compare_drawn(&draw, 0..1500);
    let Outcomes {
        all,
        first,
        behind,
        later,
        last,
        ..
    } = outcomes;
    assert!(all > 50 && first > 150, "{outcomes:?}");
    assert!(behind > 100 && later > 50 && last > 50, "{outcomes:?}");
}

/// The same with 5 to 8 pauses of few periods, where parts of regions are met again.
#[test]
fn tor_txcap_150_random_captures_with_many_pauses_fit_as_far_as_by_the_text() {
    let draw = Draw {
        least_bag: 5,
        most_vls: 2,
        lengths: |random, entries| {
            let segments = 6 + random.below(4);
            judged_lengths(random, entries, segments)
        },
        longest: |random, part, _| one_of(random, &[0, 1, part, 2 * part]),
    };
    let outcomes = compare_drawn(&draw, 0..1000);
    let Outcomes {
        first,
        behind,
        later,
        last,
        cut,
        ..
    } = outcomes;
    assert!(first > 50 && behind > 50 && later > 50, "{outcomes:?}");
    assert!(last > 30 && cut > 20, "{outcomes:?}");
}

/// The same where spreads are often exactly the limit and regions shrink to a segment or a point.
#[test]
fn tor_txcap_150_captures_on_a_grid_fit_as_far_as_by_the_text() {
    let mut outcomes = Outcomes::default();
    for seed in 0..3000 {
        let mut random = Random(seed);
        let grid::Capture {
            schedule,
            tolerances,
            mut frames,
        } = grid::capture(&mut random, 6);
        for _ in 0..one_of(&mut random, &[0, 1, 1, 1, 2]) {
            let i = place_of_fault(&mut random, &frames, schedule.repeat_len());
            put_fault(&mut random, &mut frames, i, &tolerances);
        }
        let context = seed.to_string();
        compare(&mut outcomes, &schedule, &tolerances, &frames, &context);
    }
    let Outcomes {
        all,
        first,
        behind,
        later,
        last,
        ..
    } = outcomes;
    assert!(all > 100 && first > 100 && behind > 100, "{outcomes:?}");
    assert!(later > 100 && last > 100, "{outcomes:?}");
}

/// Verifies TOR-TXCAP-150 against its text without a placement or without a pause: stamps left out
/// at random, in half of the captures two frames of which one is.
#[test]
fn tor_txcap_150_random_captures_without_some_stamps_fit_as_far_as_by_the_text() {
    let (mut all, mut to_pause, mut below, mut by_either) = (0, 0, 0, 0);
    for seed in 0..4000 {
        let mut random = Random(seed);
        let drawn = FEW_FRAMES.capture(&mut random);
        let (schedule, tolerances) = (&drawn.schedule, &drawn.tolerances);
        let mut frames = drawn.seen();
        if random.below(2) == 0 {
            frames = (0..18).map(|_| frames[0]).collect();
            let first = usize::try_from(random.below(8)).unwrap();
            for (q, frame) in (first..).zip(&mut frames) {
                let entry = schedule.entry(u64::try_from(q).unwrap()).unwrap();
                let e_ns = 1000 * schedule.e_us(u64::try_from(q).unwrap()).unwrap();
                *frame = Seen {
                    vl: Some(entry.vl),
                    stamp_ns: e_ns,
                    losses_before: 0,
                };
            }
        }
        // The last fault is one of the two frames, where there are two.
        let mut faulty = 0;
        for _ in 0..random.below(4) {
            faulty = place_of_fault(&mut random, &frames, schedule.repeat_len());
            put_fault(&mut random, &mut frames, faulty, tolerances);
        }
        let count = u32::try_from(frames.len()).unwrap();
        let any = |random: &mut Random| usize::try_from(random.below(count)).unwrap();
        let named: Vec<usize> = (0..one_of(&mut random, &[0, 1, 2, count]))
            .map(|_| any(&mut random))
            .collect();
        let either = (random.below(2) == 0).then(|| [any(&mut random), faulty]);
        let looked_at = parted(&frames)[0];
        let first_with = |more: Option<usize>| {
            let out: Vec<usize> = named.iter().copied().chain(more).collect();
            first_without_a_fit(schedule, looked_at, tolerances, &out)
        };
        let by_named = first_with(None);
        let is_by_either = || {
            either
                .iter()
                .flatten()
                .any(|&i| first_with(Some(i)).is_none())
        };
        let want = match by_named {
            Some(first) if !is_by_either() => Reach::Below(first),
            _ if looked_at.len() < frames.len() => Reach::ToPause,
            _ => Reach::All,
        };
        let left_out = without(&named, either);
        let found = reach(schedule, &frames, tolerances, false, &left_out);
        assert_eq!(found, Some(want), "{seed}: {left_out:?} {frames:?}");
        by_either += u32::from(by_named.is_some() && !matches!(want, Reach::Below(_)));
        match want {
            Reach::All => all += 1,
            Reach::ToPause => to_pause += 1,
            Reach::Below(_) => below += 1,
        }
    }
    let ends = [all, to_pause, below, by_either];
    assert!(ends.iter().all(|&end| end > 50), "{ends:?}");
}

/// The last frame of `frames` of no VL: its segment lies nowhere.
fn with_a_wrong_end((mut frames, tolerances): (Vec<Seen>, Tolerances)) -> (Vec<Seen>, Tolerances) {
    frames.last_mut().unwrap().vl = None;
    (frames, tolerances)
}

/// The search goes over the regions of one in which nothing fits, where the search of the run ends
/// before the first.
#[test]
fn as_many_regions_are_searched_as_where_nothing_fits() {
    let s = every_ms();
    for capture in [
        equal_stamps(8),
        equal_stamps(12),
        fast_clock(8, 0),
        fast_clock(12, 20),
    ] {
        let (found, plain) = counted(&s, &capture, REMEMBERED_BYTES);
        assert_eq!(found, None);
        let (frames, tolerances) = with_a_wrong_end(capture);
        let ended = counted(&s, &(frames.clone(), tolerances), REMEMBERED_BYTES);
        assert_eq!((ended.0, ended.1.counts.searched), (None, 0));
        let mut remembered = Remembered::new(REMEMBERED_BYTES);
        let found = over_pauses(&s, &segments(&frames), &tolerances, &mut remembered);
        assert_eq!(remembered.counts.searched, plain.counts.searched);
        // The schedule repeats after one entry, so the search of a run takes every beginning too.
        let Some(Reach::Below(first)) = found else {
            panic!("{found:?}");
        };
        let search = |frames: &[Seen]| {
            let mut remembered = Remembered::new(REMEMBERED_BYTES);
            search_with(&s, frames, &tolerances, &mut remembered)
        };
        assert_ne!(search(&frames[..first]), Ok(None), "{first}");
        assert_eq!(search(&frames[..=first]), Ok(None), "{first}");
    }
}

/// The search ends as soon as the frames up to one that lies nowhere fit. Here two sizes of every
/// pause do, so there are 1792 regions to go over.
#[test]
fn a_frame_that_lies_nowhere_ends_the_search_at_the_first_fit_up_to_it() {
    let (mut frames, tolerances) = fast_clock(23, 0);
    // Without the last three segments, which no clock map fits.
    frames.truncate(frames.len() - 3 * 128);
    assert_eq!(segments(&frames).len(), 21);
    for from_end in [1, 64, 128] {
        let nowhere = frames.len() - from_end;
        let mut frames = frames.clone();
        frames[nowhere].vl = None;
        let mut remembered = Remembered::new(REMEMBERED_BYTES);
        let cut = segments(&frames);
        let found = over_pauses(&every_ms(), &cut, &tolerances, &mut remembered);
        assert_eq!(found, Some(Reach::Below(nowhere)));
        assert_eq!(remembered.counts.searched, 20, "{from_end}");
    }
}

/// A period of 128 entries of one VL and one of another: a frame of the first may open anywhere.
#[test]
fn tor_txcap_150_each_of_128_openings_is_tried() {
    let s = Schedule::new(entries_of(&[(1000, 500), (128_000, 100)]).unwrap());
    assert_eq!((s.len(), s.repeat_len()), (129, 129));
    for first in [1, 60, 128] {
        let mut frames = sent(&s, &[(first, first + 300)]);
        let tolerances = limit(44_000, 2000);
        let found = |frames: &[Seen]| reach(&s, frames, &tolerances, true, &nothing());
        assert_eq!(found(&frames), Some(Reach::All), "{first}");
        frames.remove(290);
        assert_eq!(found(&frames), Some(Reach::Below(290)), "{first}");
    }
}
