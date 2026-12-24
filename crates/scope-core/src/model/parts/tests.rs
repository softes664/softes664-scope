// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
use super::*;
use crate::test_util::{MS, sn};

/// BAGs of VL rows 0, 1 and 2; they are due at 2, 3 and 0 ms.
const BAGS: [i64; 3] = [8 * MS, 16 * MS, 4 * MS];
const FIRST: [i64; 3] = [2 * MS, 3 * MS, 0];
/// The allowed jitter.
const JITTER: i64 = 197_000;

/// A period of VLs with `bags`, due first at `first`.
fn template(bags: &[i64], first: &[i64]) -> Vec<TemplateEntry> {
    let of_vl = |(row, (&bag, &first)): (u16, (&i64, &i64))| {
        let due = (0..fit::PERIOD_NS / bag).map(move |k| first + k * bag);
        due.map(move |e_ns| (e_ns, row))
    };
    let vls = (0u16..).zip(bags.iter().zip(first));
    let mut due: Vec<(i64, u16)> = vls.flat_map(of_vl).collect();
    due.sort_unstable();
    let entry = |(entry, (e_ns, row))| TemplateEntry { e_ns, entry, row };
    (0u16..).zip(due).map(entry).collect()
}

/// Frames as `(time, row, SN)`, in time order.
type Frames = Vec<(i64, u16, u8)>;

/// The frames of the End System that starts at `start`, up to `until`.
fn run_of(bags: &[i64], first: &[i64], start: i64, until: i64) -> Frames {
    let of_vl = |(row, (&bag, &first)): (u16, (&i64, &i64))| {
        let times = (0..).map(move |n| (start + first + n * bag, n));
        let times = times.take_while(move |&(t, _)| t < until);
        times.map(move |(t, n)| (t, row, sn(n)))
    };
    let mut out: Frames = (0u16..)
        .zip(bags.iter().zip(first))
        .flat_map(of_vl)
        .collect();
    out.sort_unstable();
    out
}

/// The three VLs from `start` up to `until`.
fn three(start: i64, until: i64) -> Frames {
    run_of(&BAGS, &FIRST, start, until)
}

/// The End System stops at `at` and starts again `gap` later; up to 2 s after that.
fn restarted(at: i64, gap: i64) -> Frames {
    let mut out = three(0, at);
    out.extend(three(at + gap, at + gap + 2_000 * MS));
    out
}

/// What a channel with `frames` of VLs with `bags`, due first at `first`, received.
fn received(frames: &Frames, bags: &[i64], first: &[i64]) -> Received {
    let input = |&(y, row, sn): &(i64, u16, u8)| FrameIn {
        y,
        at: y,
        row: Some(row),
        sn,
    };
    let inputs: Vec<FrameIn> = frames.iter().map(input).collect();
    let rows: Vec<(u16, i64)> = (0..).zip(bags.iter().copied()).collect();
    Received::new(&inputs, &template(bags, first), &rows, JITTER)
}

/// The restarts found in `frames` of VLs with `bags`, due first at `first`.
fn found_in(frames: &Frames, bags: &[i64], first: &[i64]) -> Vec<Restart> {
    restarts(&[&received(frames, bags, first)], 0).remove(0)
}

/// The first frame of each part after the first one, on each of two channels with the frames `a`
/// and `b` on one time base, of VLs with `bags` due first at `first`; copies are at most half the
/// shortest BAG apart.
fn places_on_both(a: &Frames, b: &Frames, bags: &[i64], first: &[i64]) -> [Vec<usize>; 2] {
    let near = bags.iter().min().unwrap() / 2;
    let [a, b] = [a, b].map(|frames| received(frames, bags, first));
    let found = restarts(&[&a, &b], near);
    let places = |of: &Vec<Restart>| of.iter().map(|r| r.frame).collect();
    [places(&found[0]), places(&found[1])]
}

/// `frames` `by` ns later.
fn later(frames: &Frames, by: i64) -> Frames {
    frames
        .iter()
        .map(|&(t, row, sn)| (t + by, row, sn))
        .collect()
}

/// The starts found in `frames` of VLs with `bags`, due first at `first`, ns.
fn starts_of(frames: &Frames, bags: &[i64], first: &[i64]) -> Vec<i64> {
    let found = found_in(frames, bags, first);
    for r in &found {
        // a part begins with its first frame
        assert!(frames[r.frame].0 >= r.at && frames[r.frame - 1].0 < r.at);
    }
    found.iter().map(|r| r.at).collect()
}

fn starts(frames: &Frames) -> Vec<i64> {
    starts_of(frames, &BAGS, &FIRST)
}

/// The first frame of each part after the first one that `frames` show.
fn places(frames: &Frames) -> Vec<usize> {
    let found = found_in(frames, &BAGS, &FIRST);
    found.iter().map(|r| r.frame).collect()
}

/// `frames` without those that `lost(time, row, SN)` names.
fn without(mut frames: Frames, lost: impl Fn(i64, u16, u8) -> bool) -> Frames {
    frames.retain(|&(t, row, sn)| !lost(t, row, sn));
    frames
}

#[test]
fn restarts_after_any_time_without_frames() {
    for at in [40 * MS, 254 * MS, 5_000 * MS] {
        for gap in [MS, 107_300_000, 3_000 * MS] {
            let what = format!("at {at}, gap {gap}");
            assert_eq!(starts(&restarted(at, gap)), [at + gap], "{what}");
        }
    }
}

#[test]
fn restarts_whose_first_frames_were_lost() {
    let (at, gap) = (5_000 * MS, 107_300_000);
    let start = at + gap;
    for row in 0..3 {
        let first = |t, r, sn| t >= start && r == row && sn == 0;
        let found = starts(&without(restarted(at, gap), first));
        assert_eq!(found, [start], "SN 0 of row {row}");
    }
    let first = |t, _, _| (start..start + 480 * MS).contains(&t);
    assert_eq!(starts(&without(restarted(at, gap), first)), [start]);
}

#[test]
fn restarts_with_jitter_count_once() {
    let mut frames = restarted(300 * MS, 50 * MS);
    for (k, f) in (0i64..).zip(&mut frames) {
        f.0 += k * 7_919 % 150 * 1_000;
    }
    let found = starts(&frames);
    assert_eq!(found.len(), 1, "{found:?}");
    assert!((350 * MS..350 * MS + JITTER).contains(&found[0]));
}

#[test]
fn restarts_beside_a_vl_that_never_sends() {
    for silent in 0..3 {
        let frames = without(restarted(700 * MS, 30 * MS), |_, row, _| row == silent);
        assert_eq!(starts(&frames), [730 * MS], "row {silent}");
    }
}

#[test]
fn restarts_twice() {
    let mut frames = three(0, 3_000 * MS);
    frames.extend(three(3_050 * MS, 3_090 * MS));
    frames.extend(three(3_090_500_000, 4_000 * MS));
    assert_eq!(starts(&frames), [3_050 * MS, 3_090_500_000]);
}

#[test]
fn restarts_of_a_table_with_one_vl() {
    let (bags, first) = ([4 * MS], [0]);
    let jitter = |mut frames: Frames| {
        for (k, f) in (0i64..).zip(&mut frames) {
            f.0 += k * 7_919 % 150 * 1_000;
        }
        frames
    };
    let frames = jitter(run_of(&bags, &first, 0, 4_800 * MS));
    assert_eq!(starts_of(&frames, &bags, &first), []);
    let mut frames = run_of(&bags, &first, 0, 2_800 * MS);
    frames.extend(run_of(&bags, &first, 2_801 * MS, 6_000 * MS));
    assert_eq!(starts_of(&frames, &bags, &first), [2_801 * MS]);
}

#[test]
fn restarts_where_the_first_frame_is_due_as_if_none_was_missing() {
    // SN 254 is the last one, and SN 0 comes one BAG after it, as SN 255 would
    let (bags, first) = ([4 * MS], [0]);
    let start = 255 * 4 * MS;
    let mut frames = run_of(&bags, &first, 0, start);
    assert_eq!(frames.last().unwrap().2, 254);
    frames.extend(run_of(&bags, &first, start, 2 * start));
    assert_eq!(starts_of(&frames, &bags, &first), [start]);
}

#[test]
fn no_restart_by_one_vl_at_the_end_of_the_capture() {
    let mut frames = three(0, 500 * MS);
    // one frame with SN 0, then another VL tells the same
    let after = three(600 * MS, 610 * MS);
    frames.push(after[0]);
    assert_eq!(starts(&frames), []);
    frames.push(after[1]);
    assert_eq!(starts(&frames), [600 * MS]);
}

#[test]
fn restarts_on_an_uneven_table() {
    // row 0 due at 0, 1 and 30 ms, row 1 at 2 and 100 ms
    let due = [(0, 0), (1, 0), (2, 1), (30, 0), (100, 1)];
    let template: Vec<TemplateEntry> = (0u16..)
        .zip(due)
        .map(|(entry, (ms, row))| TemplateEntry {
            e_ns: ms * MS,
            entry,
            row,
        })
        .collect();
    let run = |start: i64, periods: i64| {
        let mut n = [0; 2];
        let mut out = Vec::new();
        for p in 0..periods {
            for e in &template {
                let n = &mut n[usize::from(e.row)];
                let y = start + p * fit::PERIOD_NS + e.e_ns;
                out.push(FrameIn {
                    y,
                    at: y,
                    row: Some(e.row),
                    sn: sn(*n),
                });
                *n += 1;
            }
        }
        out
    };
    let found = |frames: &[FrameIn]| {
        let received = Received::new(frames, &template, &[(0, MS), (1, 64 * MS)], JITTER);
        restarts(&[&received], 0)[0]
            .iter()
            .map(|r| r.at)
            .collect::<Vec<_>>()
    };
    let start = 10 * fit::PERIOD_NS + 5 * MS;
    let frames = [run(0, 10), run(start, 10)].concat();
    assert_eq!(found(&frames), [start]);
    // whole SN cycles of both VLs lost, at any place: 255 periods have 3 and 2 of them
    let whole = run(0, 520);
    for from in 0..5 {
        let lost = 20 * 5 + from..(20 + 255) * 5 + from;
        let mut frames = whole.clone();
        frames.drain(lost);
        assert_eq!(found(&frames), [], "from frame {from}");
    }
}

#[test]
fn no_restart_where_one_vl_starts_again() {
    let at = 1_000 * MS;
    for row in 0..3 {
        let again = |frames: Frames| {
            let mut n = 0;
            let frames = frames.into_iter().map(|(t, r, s)| {
                if r == row && t >= at {
                    n += 1;
                    return (t, r, sn(n - 1));
                }
                (t, r, s)
            });
            frames.collect::<Frames>()
        };
        let frames = again(three(0, 4_000 * MS));
        assert_eq!(starts(&frames), [], "row {row}");
        let lost = |t, r, _| r != row && (at..at + 100 * MS).contains(&t);
        let frames = without(frames, lost);
        assert_eq!(starts(&frames), [], "row {row}, the others lost for 100 ms");
    }
}

#[test]
fn no_restart_in_a_capture_that_starts_anywhere() {
    let frames = three(0, 6_000 * MS);
    for from in [1, 2, 3, 50, 900, 1_500] {
        assert_eq!(starts(&frames[from..].to_vec()), [], "frame {from}");
    }
}

#[test]
fn no_restart_where_the_first_frame_of_the_capture_is_out_of_time() {
    for row in 0..3 {
        for by in [-MS, 2_200_000] {
            let mut frames = three(0, 1_000 * MS);
            let first = frames.iter().position(|f| f.1 == row).unwrap();
            frames[first].0 += by;
            frames.sort_unstable();
            assert_eq!(starts(&frames), [], "row {row} by {by} ns");
        }
    }
}

#[test]
fn no_restart_after_a_loss_on_all_vls() {
    let frames = three(0, 12_000 * MS);
    for lost in [12, 100, 1_020, 2_040, 4_080, 8_160].map(|ms| ms * MS) {
        for from in (0..300).map(|k| k * 5 * MS) {
            let gone = |t, _, _| (from..from + lost).contains(&t);
            let frames = without(frames.clone(), gone);
            assert_eq!(starts(&frames), [], "{lost} ns from {from}");
        }
    }
    for ppm in [100, -100] {
        let gone = |t, _, _| (500 * MS..8_660 * MS).contains(&t);
        let mut frames = without(frames.clone(), gone);
        for f in &mut frames {
            f.0 += f.0 / 1_000_000 * ppm;
        }
        assert_eq!(starts(&frames), [], "{ppm} ppm");
    }
}

/// `frames` after the End System left out the slots that `left_out(row, place in the VL)` names:
/// their SNs count on.
fn left_out(frames: &Frames, left_out: impl Fn(u16, i64) -> bool) -> Frames {
    let (mut place, mut sent) = ([0; 3], [0; 3]);
    let mut out = Frames::new();
    for &(t, row, _) in frames {
        let vl = usize::from(row);
        if !left_out(row, place[vl]) {
            out.push((t, row, sn(sent[vl])));
            sent[vl] += 1;
        }
        place[vl] += 1;
    }
    out
}

#[test]
fn no_restart_where_slots_are_left_out() {
    let frames = three(0, 6_000 * MS);
    // a place of the VL in ms
    let at = |row: u16, n: i64| n * BAGS[usize::from(row)] / MS;
    for row in 0..3 {
        let one = left_out(&frames, |r, n| r == row && n % 7 == 3);
        assert_eq!(starts(&one), [], "every seventh of row {row}");
        let long = left_out(&frames, |r, n| r == row && (500..3_500).contains(&at(r, n)));
        assert_eq!(starts(&long), [], "3 s of row {row}");
    }
    // each VL another number of them, at other times
    let some = left_out(&frames, |r, n| n % (5 + 2 * i64::from(r)) == 1);
    assert_eq!(starts(&some), [], "on all VLs over time");
    let pause = left_out(&frames, |r, n| (1_000..1_300).contains(&at(r, n)));
    assert_eq!(starts(&pause), [], "all VLs for 300 ms");
}

#[test]
fn restarts_after_slots_left_out() {
    for gap in [MS, 107_300_000, 3_000 * MS] {
        let before = three(0, 2_500 * MS);
        let mut frames = left_out(&before, |r, n| n % (5 + 2 * i64::from(r)) == 1);
        let start = 2_500 * MS + gap;
        frames.extend(three(start, start + 1_000 * MS));
        assert_eq!(starts(&frames), [start], "gap {gap}");
    }
}

/// Tables with one, two and three VLs: the BAGs and the first slot of each.
fn tables() -> [(&'static [i64], &'static [i64]); 4] {
    [
        (&[4 * MS], &[0]),
        (&[4 * MS, 4 * MS], &[0, MS]),
        (&[8 * MS, 4 * MS], &[MS, 0]),
        (&BAGS, &FIRST),
    ]
}

#[test]
fn no_restart_after_a_pause_longer_than_the_run() {
    // every VL sends nothing for longer than it has run, at any place in its SN cycle
    for (bags, first) in tables() {
        for at in (0..40).map(|k| 100 + 13 * k) {
            for ms in [300, 600, 1_500, 3_000] {
                let frames = run_of(bags, first, 0, (at + ms + 1_000) * MS);
                let due = |row: u16, n: i64| n * bags[usize::from(row)] / MS;
                let pause = left_out(&frames, |r, n| (at..at + ms).contains(&due(r, n)));
                let what = format!("{} VLs, {ms} ms from {at}", bags.len());
                assert_eq!(starts_of(&pause, bags, first), [], "{what}");
            }
        }
    }
}

#[test]
fn no_restart_where_many_slots_are_left_out() {
    for (bags, first) in tables() {
        let frames = run_of(bags, first, 0, 12_000 * MS);
        for percent in [2, 10, 50, 90] {
            for seed in 0..10 {
                let some = left_out(&frames, |r, n| {
                    let k = u64::try_from(n * 3 + i64::from(r)).unwrap() + seed * 100_003;
                    let mixed = (k + 1).wrapping_mul(0x9E37_79B9_7F4A_7C15);
                    (mixed ^ (mixed >> 29)).wrapping_mul(0xBF58_476D_1CE4_E5B9) >> 33
                        < percent * (1 << 31) / 100
                });
                assert!(some.len() < frames.len());
                let what = format!("{} VLs, {percent} %, seed {seed}", bags.len());
                assert_eq!(starts_of(&some, bags, first), [], "{what}");
            }
        }
    }
}

#[test]
fn restarts_where_each_vl_begins_at_a_slot_of_its_own() {
    for later in [[0, 5, 300], [5, 300, 0], [300, 0, 5], [3, 2, 9]] {
        for gap in [MS, 107_300_000, 3_000 * MS] {
            let before = three(0, 2_500 * MS);
            let start = 2_500 * MS + gap;
            let after = three(start, start + 7_000 * MS);
            let after = left_out(&after, |row, n| n < later[usize::from(row)]);
            let place = before.len();
            let frames = [before, after].concat();
            assert_eq!(frames[place].2, 0);
            assert_eq!(places(&frames), [place], "{later:?} slots later, gap {gap}");
        }
    }
}

#[test]
fn restarts_of_one_vl_alone_need_its_sn_0() {
    let (bags, first) = ([4 * MS], [0]);
    for gap in [MS, 107_300_000, 3_000 * MS] {
        let mut frames = run_of(&bags, &first, 0, 2_500 * MS);
        let (place, start) = (frames.len(), 2_500 * MS + gap);
        frames.extend(run_of(&bags, &first, start, start + 2_000 * MS));
        assert_eq!(starts_of(&frames, &bags, &first), [start], "gap {gap}");
        frames.remove(place);
        assert_eq!(
            starts_of(&frames, &bags, &first),
            [],
            "gap {gap}, SN 0 lost"
        );
    }
}

#[test]
fn restarts_right_after_the_sns_of_a_vl_begin_again_divide_once() {
    // SN 1 after 255 tells a start of its own, and the frames after it have SN 0
    let stop = 256 * 4 * MS + MS;
    let mut frames = three(0, stop);
    let last = frames.last_mut().unwrap();
    assert_eq!(last.2, 1);
    last.0 += 20_000;
    let place = frames.len();
    frames.extend(three(stop + 50 * MS, stop + 1_000 * MS));
    assert_eq!(places(&frames), [place]);
}

#[test]
fn restarts_whose_first_frame_comes_late() {
    for by in [-900_000, 300_000, 1_900_000, 2_200_000, 5_000_000] {
        let mut frames = restarted(5_000 * MS, 107 * MS);
        let place = frames.iter().position(|f| f.0 >= 5_107 * MS).unwrap();
        frames[place].0 += by;
        frames.sort_unstable();
        assert_eq!(places(&frames), [place], "{by} ns");
    }
}

#[test]
fn no_restart_where_a_vl_begins_beside_a_frame_out_of_time() {
    // row 1 begins one slot late; the frame of row 0 before that is out of time
    for later in [1, 5, 40] {
        for by in [-1_900_000, -400_000, 400_000, 2_200_000] {
            let mut frames = left_out(&three(0, 2_000 * MS), |r, n| r == 1 && n < later);
            let begins = frames.iter().position(|f| f.1 == 1).unwrap();
            let before = frames[..begins].iter().rposition(|f| f.1 == 0).unwrap();
            frames[before].0 += by;
            frames.sort_unstable();
            assert_eq!(starts(&frames), [], "{later} slots later, {by} ns");
        }
    }
}

#[test]
fn no_restart_after_a_lost_link_beside_slots_left_out() {
    for (bags, first) in tables() {
        let frames = run_of(bags, first, 0, 20_000 * MS);
        for seed in 0..40 {
            let some = left_out(&frames, |r, n| {
                let k = u64::try_from(n * 8 + i64::from(r)).unwrap() + seed * 1_000_003;
                let mixed = (k + 1).wrapping_mul(0x9E37_79B9_7F4A_7C15);
                (mixed ^ (mixed >> 29)).wrapping_mul(0xBF58_476D_1CE4_E5B9) >> 33 < (1 << 31) / 10
            });
            for ms in [1_000, 3_000, 10_000] {
                let gone = |t, _, _| (2_500 * MS..(2_500 + ms) * MS).contains(&t);
                let what = format!("{} VLs, {ms} ms lost, seed {seed}", bags.len());
                assert_eq!(
                    starts_of(&without(some.clone(), gone), bags, first),
                    [],
                    "{what}"
                );
            }
        }
    }
}

#[test]
fn restarts_on_the_slots_of_the_part_before_whose_first_frames_were_lost() {
    // the table begins again at a slot of every VL, and no VL has its SN 0
    for k in 1..30 {
        let (stop, start) = (2_500 * MS, (2_512 + 16 * k) * MS);
        let mut frames = three(0, stop);
        let place = frames.len();
        let after = three(start, start + 2_000 * MS);
        frames.extend(without(after, |t, _, _| t < start + 480 * MS));
        assert_eq!(places(&frames), [place], "{k}");
    }
}

#[test]
fn no_restart_where_the_first_frame_of_two_vls_is_early() {
    let (bags, first) = ([4 * MS, 4 * MS], [0, MS]);
    for (row, by) in [(0, -400_000), (0, -3 * MS), (1, -1_500_000), (1, -3 * MS)] {
        let mut frames = run_of(&bags, &first, 0, 1_000 * MS);
        let early = frames.iter().position(|f| f.1 == row).unwrap();
        frames[early].0 += by;
        frames.sort_unstable();
        assert_eq!(starts_of(&frames, &bags, &first), [], "row {row}, {by} ns");
    }
}

#[test]
fn no_restart_after_a_lost_link_with_a_clock_far_off() {
    // after 30 s the clock is 3 ms off: a slot and a half for a BAG of 2 ms, so not by the nearest
    // slot
    for ppm in [50, 100] {
        for at in [1_000, 2_716, 3_440] {
            let mut frames = three(0, (at + 33_000) * MS);
            frames.retain(|f| !(at * MS..(at + 30_000) * MS).contains(&f.0));
            for f in &mut frames {
                f.0 += f.0 / 1_000_000 * ppm;
            }
            assert_eq!(starts(&frames), [], "{ppm} ppm, lost from {at} ms");
        }
    }
}

#[test]
fn no_restart_after_a_lost_link_with_frames_at_the_allowed_jitter() {
    // each distance from a slot holds the jitter of two frames
    let (bags, first) = ([4 * MS, 4 * MS], [0, MS]);
    for (stop, ms) in [(3_370, 1_000), (3_370, 3_000), (2_100, 1_000)] {
        let mut frames = run_of(&bags, &first, 0, (stop + ms + 500) * MS);
        frames.retain(|f| !(stop * MS..(stop + ms) * MS).contains(&f.0));
        let after = frames.partition_point(|f| f.0 < stop * MS);
        // the last frame of row 0 before the loss and the first one of row 1 after it are late
        let last = frames[..after].iter().rposition(|f| f.1 == 0).unwrap();
        let next = after + frames[after..].iter().position(|f| f.1 == 1).unwrap();
        frames[last].0 += 190_000;
        frames[next].0 += 190_000;
        let what = format!("lost from {stop} ms for {ms} ms");
        assert_eq!(starts_of(&frames, &bags, &first), [], "{what}");
    }
}

#[test]
fn no_restart_where_one_channel_has_a_wrong_sn_0_and_the_other_goes_on() {
    // one VL alone: its SN 0 is a restart on the channel that has it, but the copy on the other one
    // goes on
    let (bags, first) = ([4 * MS], [0]);
    let a = run_of(&bags, &first, 0, 3_000 * MS);
    for (place, by) in [(100, 20_000), (300, -20_000), (700, 900_000)] {
        let mut b = later(&a, by);
        b[place].2 = 0;
        let what = format!("SN 0 on frame {place}, B {by} ns later");
        assert_eq!(found_in(&b, &bags, &first).len(), 1, "{what}, B alone");
        let found = places_on_both(&a, &b, &bags, &first);
        assert_eq!(found, [vec![], vec![]], "{what}");
    }
}

/// The frames of VL row `row` of [`three`] at its slots from the one at or before `from_ms` ms up
/// to `until`, ns, with SNs from `sn` on.
fn going_on(row: u16, from_ms: i64, until: i64, sn: u8) -> Frames {
    let (bag, first) = (BAGS[usize::from(row)], FIRST[usize::from(row)]);
    let times = (0..).map(|k| first + (from_ms * MS - first).div_euclid(bag) * bag + k * bag);
    let numbered = times.take_while(|&t| t < until).zip(0u32..);
    let sn = |k: u32| u8::try_from((u32::from(sn) - 1 + k) % 255 + 1).unwrap();
    numbered.map(|(t, k)| (t, row, sn(k))).collect()
}

#[test]
fn no_restart_where_all_tell_a_start_but_the_frame_that_asks_goes_on_exactly() {
    // after 1.4 s without frames all three tell the start at 2400 ms: VL row 2 goes on with its
    // next SN at a later slot, rows 0 and 1 after slots left out as well as lost
    let mut frames = three(0, 2_000 * MS);
    let last = |row: u16| frames.iter().rfind(|f| f.1 == row).copied().unwrap();
    assert_eq!([last(0).2, last(1).2, last(2).2], [249, 124, 244]);
    frames.extend(going_on(2, 3_380, 6_000 * MS, 245));
    frames.extend(going_on(0, 3_442, 6_000 * MS, 130));
    frames.extend(going_on(1, 4_803, 6_000 * MS, 150));
    frames.sort_unstable();
    assert_eq!(starts(&frames), []);
}

#[test]
fn no_restart_by_an_sn_0_and_one_other_vl_against_two_that_go_on() {
    // rows 0 and 1 start again at 2014 ms, row 0 without its SN 0; rows 2 and 3 go on and have no
    // frame from then up to the first one of row 0
    let (bags, first) = (
        [4 * MS, 8 * MS, 16 * MS, 16 * MS],
        [0, 6 * MS, 9 * MS, 13 * MS],
    );
    let (stop, start, end) = (1_950 * MS, 2_014 * MS, 3_000 * MS);
    let mut frames = run_of(&bags, &first, 0, end);
    frames.retain(|f| f.1 >= 2 || f.0 < stop);
    let again = run_of(&bags[..2], &first[..2], start, end);
    frames.extend(again.into_iter().filter(|f| f.0 > start));
    frames.sort_unstable();
    assert_eq!(starts_of(&frames, &bags, &first), []);
}

#[test]
fn no_restart_by_the_sn_0_of_a_vl_that_begins_after_the_only_other_one_stopped() {
    // row 0 sends up to 1 s, row 1 begins at 1.5 s: only one VL has sent, but not the one with SN 0
    let (bags, first) = ([4 * MS, 4 * MS], [0, MS]);
    let mut frames = run_of(&bags, &first, 0, 1_000 * MS);
    frames.retain(|f| f.1 == 0);
    let later = run_of(&bags, &first, 1_500 * MS, 3_000 * MS);
    frames.extend(later.into_iter().filter(|f| f.1 == 1));
    assert_eq!(starts_of(&frames, &bags, &first), []);
}
