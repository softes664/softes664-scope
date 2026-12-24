// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
use super::*;
use crate::fit::PERIOD_NS;
use crate::test_util::{J, MS, Random, US, near_whole_bags, sn};

/// BAG of [`one_vl`].
const BAG: i64 = 4 * MS;
/// Frames of [`series`]; its faults begin at frame [`N`], more than an SN cycle from both ends.
const COUNT: usize = 1000;
const N: usize = 500;
/// The line of a clock that runs as the table and starts with it.
const TABLE: Line = Line { a: 0.0, b: 1.0 };

/// A frame of a made-up capture.
#[derive(Debug, Clone, Copy)]
struct Sent {
    row: u16,
    /// The slot it is sent for; `None` for an added frame.
    slot: Option<i64>,
    sn: u8,
    at: i64,
}

/// The template of the rows `(BAG, first slot)`, ns, with BAG/2 of each.
fn rows(vls: &[(i64, i64)]) -> (Vec<TemplateEntry>, Vec<i64>) {
    let mut t = Vec::new();
    for (&(bag, first), row) in vls.iter().zip(0u16..) {
        let slots = (0..PERIOD_NS / bag).map(|k| (first + k * bag, row));
        t.extend(slots.map(|(e_ns, row)| TemplateEntry {
            e_ns,
            entry: 0,
            row,
        }));
    }
    (numbered(t), vls.iter().map(|v| v.0 / 2).collect())
}

/// `t` in the order of time, its entries numbered.
fn numbered(mut t: Vec<TemplateEntry>) -> Vec<TemplateEntry> {
    t.sort_by_key(|e| e.e_ns);
    for (e, i) in t.iter_mut().zip(0..) {
        e.entry = i;
    }
    t
}

/// One VL whose slots are 4 to 43 ms apart.
fn uneven() -> Vec<TemplateEntry> {
    let slots = [0, 5, 9, 20, 24, 40, 47, 90].map(|ms| TemplateEntry {
        e_ns: ms * MS,
        entry: 0,
        row: 0,
    });
    numbered(slots.to_vec())
}

/// One VL of 4 ms.
fn one_vl() -> (Vec<TemplateEntry>, Vec<i64>) {
    rows(&[(BAG, 0)])
}

/// `count` frames of each row of `template`, at their slots.
fn sent(template: &[TemplateEntry], rows: u16, count: usize) -> Vec<Sent> {
    let mut out = Vec::new();
    for row in 0..rows {
        let vl = VlSlots::new(template, row);
        out.extend((0..count).zip(0i64..).map(|(n, k)| Sent {
            row,
            slot: Some(k),
            sn: sn(n),
            at: vl.place(k).e_ns,
        }));
    }
    out
}

/// [`COUNT`] frames of [`one_vl`], frame `n` moved by `by(n)` ns.
fn series(by: impl Fn(usize) -> i64) -> Vec<Sent> {
    let mut out = sent(&one_vl().0, 1, COUNT);
    for (n, fr) in out.iter_mut().enumerate() {
        fr.at += by(n);
    }
    out
}

/// The slot numbers that [`walk`] gives the frames of `frames` on `line`, in their order there.
fn slots_on(
    table: &(Vec<TemplateEntry>, Vec<i64>),
    line: Line,
    frames: &[Sent],
) -> Vec<Option<i64>> {
    let mut order: Vec<usize> = (0..frames.len()).collect();
    order.sort_by_key(|&i| frames[i].at);
    let arrivals: Vec<FrameIn> = order
        .iter()
        .map(|&i| FrameIn {
            y: frames[i].at,
            at: frames[i].at,
            row: Some(frames[i].row),
            sn: frames[i].sn,
        })
        .collect();
    let mut out = vec![None; frames.len()];
    for (&i, place) in order
        .iter()
        .zip(walk(&arrivals, &table.0, &table.1, line, J))
    {
        let vl = VlSlots::new(&table.0, frames[i].row);
        out[i] = place.map(|p| {
            let k = p.period * vl.per_period() + vl.number(p.entry).unwrap();
            assert_eq!(vl.place(k), p);
            k
        });
    }
    out
}

/// Every frame of `frames` has the slot it was sent for, an added one none.
#[track_caller]
fn assert_own_slots(
    table: &(Vec<TemplateEntry>, Vec<i64>),
    line: Line,
    frames: &[Sent],
    what: &str,
) {
    for (fr, k) in frames.iter().zip(slots_on(table, line, frames)) {
        assert_eq!(k, fr.slot, "{what}: {fr:?}");
    }
}

/// [`assert_own_slots`] for frames of [`one_vl`].
#[track_caller]
fn assert_own(frames: &[Sent], what: &str) {
    assert_own_slots(&one_vl(), TABLE, frames, what);
}

/// The slots of frames of [`one_vl`] as `(arrival in ms, SN)`, the first slot at 1 ms.
fn arrivals(frames: &[(i64, u8)]) -> Vec<Option<i64>> {
    let frames = frames.iter().map(|&(ms, sn)| Sent {
        row: 0,
        slot: None,
        sn,
        at: ms * MS,
    });
    let line = Line { a: f(MS), b: 1.0 };
    slots_on(&one_vl(), line, &frames.collect::<Vec<_>>())
}

#[test]
fn one_frame_held_up() {
    let got = arrivals(&[(1, 0), (5, 1), (11, 2), (13, 3), (17, 4)]);
    assert_eq!(got, [0, 1, 2, 3, 4].map(Some));
}

#[test]
fn all_frames_moved() {
    let got = arrivals(&[(1, 0), (5, 1), (11, 2), (15, 3), (19, 4)]);
    assert_eq!(got, [0, 1, 2, 3, 4].map(Some));
}

#[test]
fn a_frame_lost() {
    let got = arrivals(&[(1, 0), (5, 1), (13, 3), (17, 4)]);
    assert_eq!(got, [0, 1, 3, 4].map(Some));
}

#[test]
fn the_channel_moved_and_one_vl_alone_moved() {
    let table = rows(&[(BAG, 0), (BAG, MS)]);
    let line = Line { a: f(MS), b: 1.0 };
    let vl_17 = [1, 5, 11, 15, 19];
    let vl_18 = [2, 6, 12, 16, 20];
    for (a, b, what) in [
        (vl_17, vl_18, "the channel"),
        ([1, 5, 9, 13, 17], vl_18, "VL 18 alone"),
    ] {
        let mut frames = sent(&table.0, 2, 5);
        for (fr, ms) in frames.iter_mut().zip(a.into_iter().chain(b)) {
            fr.at = ms * MS;
        }
        assert_own_slots(&table, line, &frames, what);
    }
}

/// Delays of frames held up: under and over BAG/2, a BAG, and long enough to be overtaken.
const HELD_UP: [i64; 5] = [1_500 * US, 2_200 * US, BAG, 6 * MS, 50 * MS];

#[test]
fn one_frame_late_keeps_its_slot() {
    for ns in HELD_UP {
        // the last frames too: nothing comes after them
        for at in [0, 1, N, COUNT - 2, COUNT - 1] {
            let mut frames = series(|n| if n == at { ns } else { 0 });
            if at == COUNT - 1 && ns == BAG {
                // no later frame tells that it was held up: a slot was left out
                frames[at].slot = Some(1000);
            }
            assert_own(&frames, &format!("frame {at} {ns} ns late"));
        }
    }
}

#[test]
fn frames_late_for_a_while_and_for_good() {
    // by a whole BAG they read as sent after slots left out
    for ns in HELD_UP.into_iter().filter(|&ns| ns != BAG) {
        for count in [2, 10, 100, COUNT] {
            let frames = series(|n| if (N..N + count).contains(&n) { ns } else { 0 });
            assert_own(&frames, &format!("{count} frames {ns} ns late"));
        }
    }
}

#[test]
fn a_vl_that_moves_by_whole_bags_reads_as_slots_left_out() {
    for bags in [1, 2, 10] {
        for off in [-100 * US, 0, 100 * US] {
            let mut frames = series(|n| if n < N { 0 } else { bags * BAG + off });
            for (k, fr) in (500i64..).zip(&mut frames[N..]) {
                fr.slot = Some(k + bags);
            }
            assert_own(&frames, &format!("{bags} BAGs and {off} ns later"));
        }
    }
}

#[test]
fn frames_early_by_less_than_half_a_bag() {
    for count in [1, 2, 10, COUNT] {
        let frames = series(|n| {
            if (N..N + count).contains(&n) {
                -1_500 * US
            } else {
                0
            }
        });
        assert_own(&frames, &format!("{count} frames"));
    }
}

#[test]
fn a_frame_more_than_half_a_bag_early_has_no_slot() {
    let mut frames = series(|n| if n == N { -3 * MS } else { 0 });
    frames[N].slot = None;
    assert_own(&frames, "3 ms early");
}

#[test]
fn a_frame_before_the_one_ahead_of_it_takes_no_slot() {
    for at in [3, N, COUNT - 1] {
        for ns in [BAG + 50 * US, 5 * MS, 6 * MS, 11 * MS] {
            let mut frames = series(|n| if n == at { -ns } else { 0 });
            frames[at].slot = None;
            assert_own(&frames, &format!("frame {at} {ns} ns early"));
        }
    }
}

#[test]
fn two_moves_one_after_the_other() {
    for (one, two) in [
        (2_200 * US, 4_400 * US),
        (6 * MS, 12 * MS),
        (50 * MS, 3 * MS),
    ] {
        let frames = series(|n| match n {
            _ if n < N => 0,
            _ if n < N + 50 => one,
            _ => two,
        });
        assert_own(&frames, &format!("{one} ns, then {two} ns"));
    }
}

#[test]
fn a_move_back_to_an_earlier_reference() {
    let frames = series(|n| match n / 100 {
        3 | 7 => 6 * MS,
        5 => 11 * MS,
        _ => 0,
    });
    assert_own(&frames, "0, 6, 0, 11, 0, 6, 0 ms");
}

#[test]
fn back_and_forth_between_two_places_and_back_to_the_first() {
    // more moves than references are kept: one that the VL came back to is not kept twice
    let places = [0, 6_300 * US, 11_100 * US];
    let frames = series(|n| match n / 20 {
        k @ 1..10 => places[2 - k % 2],
        _ => 0,
    });
    assert_own(&frames, "0, then 6.3 and 11.1 ms nine times, then 0 again");
}

/// Frame counts a loss is tried with: a few, and around a whole SN cycle.
const LOST: [usize; 5] = [1, 3, 254, 255, 300];

#[test]
fn lost_frames() {
    for lost in LOST {
        let mut frames = series(|_| 0);
        frames.drain(N..N + lost);
        assert_own(&frames, &format!("{lost} lost"));
        frames[N].at += 2_200 * US;
        assert_own(&frames, &format!("{lost} lost and the next one late"));
    }
}

#[test]
fn lost_frames_after_the_first_one() {
    for lost in LOST {
        let mut frames = series(|_| 0);
        frames.drain(1..=lost);
        assert_own(&frames, &format!("{lost} lost"));
    }
}

/// [`COUNT`] frames of `table`'s VL without those that `left_out(n)` names, which the SNs do not
/// count: the End System sent nothing in their slots.
fn without(table: &[TemplateEntry], left_out: impl Fn(usize) -> bool) -> Vec<Sent> {
    let sent = sent(table, 1, COUNT).into_iter().enumerate();
    let mut out: Vec<Sent> = sent.filter(|&(n, _)| !left_out(n)).map(|s| s.1).collect();
    for (n, fr) in out.iter_mut().enumerate() {
        fr.sn = sn(n);
    }
    out
}

#[test]
fn slots_left_out() {
    let uneven = (uneven(), vec![BAG / 2]);
    for (table, what) in [(one_vl(), "even"), (uneven, "uneven")] {
        // after the first frame, after a few, in the middle and before the last one
        for from in [1, 2, N, N + 3] {
            for count in [1, 2, 5, 126, 127, 128, 254, 255, 256, 400] {
                let frames = without(&table.0, |n| (from..from + count).contains(&n));
                assert_own_slots(
                    &table,
                    TABLE,
                    &frames,
                    &format!("{what}, {count} from {from}"),
                );
            }
        }
        for count in [1, 2, 5, 300] {
            let frames = without(&table.0, |n| (COUNT - 1 - count..COUNT - 1).contains(&n));
            assert_own_slots(
                &table,
                TABLE,
                &frames,
                &format!("{what}, {count} at the end"),
            );
        }
    }
}

#[test]
fn a_vl_that_sends_now_and_then() {
    // the runs of one seed, not every possible one
    let mut random = Random(0x1ef7_0664);
    let (table, _) = one_vl();
    for percent in [10, 50, 90] {
        let out: Vec<bool> = (0..COUNT)
            .map(|_| random.within(0, 100) < percent)
            .collect();
        assert_own(
            &without(&table, |n| out[n]),
            &format!("{percent} % left out"),
        );
    }
}

#[test]
fn a_frame_held_up_beside_slots_left_out_at_the_start() {
    // the first frame is followed past the slot left out after it, so the walk starts there and the
    // frame held up keeps the slot of its SN; from a later start it would take the slot left out
    for by in [4_300, 4_825, 5_500] {
        let mut frames = without(&one_vl().0, |n| n == 1 || n == 4);
        frames[2].at += by * US;
        assert_own(&frames, &format!("the frame of slot 3 {by} us late"));
    }
}

#[test]
fn a_frame_with_another_sn_near_an_empty_slot_is_not_its_own() {
    // the frame after one with a changed SN comes more than half a BAG early, near the slot of that
    // one
    for early in [2_600, 3_000, 3_500, 3_900] {
        let mut frames = series(|_| 0);
        frames[N].sn = frames[N].sn.wrapping_add(100);
        frames[N + 1].at -= early * US;
        frames[N + 1].slot = None;
        assert_own(&frames, &format!("the next one {early} us early"));
    }
}

#[test]
fn a_slot_left_out_and_the_next_frame_late() {
    let mut frames = without(&one_vl().0, |n| n == N);
    frames[N].at += 2_200 * US;
    // it comes in time at no later slot, so it keeps the one of its SN
    frames[N].slot = Some(500);
    assert_own(&frames, "2.2 ms late");
}

#[test]
fn frames_held_up_by_whole_bags_are_no_slots_left_out() {
    for bags in [1, 2, 3, 10] {
        for jitter in [-100 * US, 0, 100 * US] {
            let frames = series(|n| if n == N { bags * BAG + jitter } else { 0 });
            assert_own(&frames, &format!("{bags} BAGs and {jitter} ns late"));
        }
    }
    // four frames sent together just before, at and after the slot of the next one
    for before in [-150 * US, 0, 100 * US, 180 * US] {
        let mut frames = series(|_| 0);
        for (k, fr) in (0i64..).zip(&mut frames[N..N + 4]) {
            fr.at += (4 - k) * BAG - before + k * 20 * US;
        }
        assert_own(&frames, &format!("four frames {before} ns before the next"));
    }
}

#[test]
fn one_sn_changed() {
    for value in [0, 77, sn(N - 1), sn(N + 3), sn(N - 3)] {
        let mut frames = series(|_| 0);
        frames[N].sn = value;
        assert_own(&frames, &format!("SN {value}"));
    }
}

#[test]
fn sns_go_on_from_another_value() {
    for value in [100, 5, 0] {
        let mut frames = series(|_| 0);
        let mut next = value;
        for fr in &mut frames[N..] {
            fr.sn = next;
            next = next % 255 + 1;
        }
        assert_own(&frames, &format!("from {value}"));
    }
}

#[test]
fn two_sns_swapped() {
    let mut frames = series(|_| 0);
    (frames[N].sn, frames[N + 1].sn) = (frames[N + 1].sn, frames[N].sn);
    assert_own(&frames, "swapped");
}

#[test]
fn a_frame_sent_twice() {
    let mut frames = series(|_| 0);
    let twice = frames[N];
    frames.push(Sent {
        slot: None,
        at: twice.at + 50 * US,
        ..twice
    });
    assert_own(&frames, "twice");
}

#[test]
fn frames_added() {
    let mut frames = series(|_| 0);
    for (n, fr) in frames.iter_mut().enumerate().skip(N + 1) {
        fr.sn = sn(n + 16);
    }
    let burst = (1..=16).zip(1i64..).map(|(q, k)| Sent {
        row: 0,
        slot: None,
        sn: sn(N + q),
        at: frames[N].at + k * 10 * US,
    });
    let burst: Vec<Sent> = burst.collect();
    frames.extend(burst);
    assert_own(&frames, "16 added");
}

#[test]
fn a_long_burst_after_the_first_frames() {
    // 150 frames added after frame 17 of 64: from the 128th on, their SNs are those of frames
    // sent before the capture less than half an SN cycle ago
    let table = rows(&[(8 * MS, 0)]);
    let mut frames = sent(&table.0, 1, 64);
    for (n, fr) in frames.iter_mut().enumerate().skip(18) {
        fr.sn = sn(n + 150);
    }
    let after = frames[17].at;
    frames.extend((1..=150).zip(1i64..).map(|(q, k)| Sent {
        row: 0,
        slot: None,
        sn: sn(17 + q),
        at: after + k * 13 * US,
    }));
    assert_own_slots(&table, TABLE, &frames, "150 added");
}

#[test]
fn sns_start_at_0_again_soon_after_the_start_of_the_capture() {
    let mut frames = series(|_| 0);
    for (n, fr) in frames.iter_mut().enumerate() {
        fr.sn = if n < 20 { sn(100 + n) } else { sn(n - 20) };
    }
    assert_own(&frames, "SN 100, then 0 from frame 20 on");
}

#[test]
fn one_sn_changed_soon_after_the_start_of_the_capture() {
    for value in [0, 50, 100, 150, 200, 250] {
        let mut frames = series(|_| 0);
        frames[5].sn = value;
        assert_own(&frames, &format!("SN {value}"));
    }
}

#[test]
fn one_sn_changed_at_the_start_of_the_capture() {
    // the first frames have no slots behind them that other frames hold
    for first in [0, 100] {
        for at in 0..4 {
            for value in (0..=255).filter(|&v| v != sn(first + at)) {
                let mut frames = series(|_| 0);
                for (n, fr) in frames.iter_mut().enumerate() {
                    fr.sn = sn(first + n);
                }
                frames[at].sn = value;
                assert_own(&frames, &format!("from SN {first}, frame {at} SN {value}"));
            }
        }
    }
}

#[test]
fn one_sn_changed_soon_after_a_loss() {
    for value in [0, 50, 100, 150, 200, 250] {
        let mut frames = series(|_| 0);
        frames.drain(N..N + 100);
        frames[N + 20].sn = value;
        assert_own(&frames, &format!("SN {value}"));
    }
}

#[test]
fn a_clock_that_drifts() {
    // 25 000 periods: at 100 ppm the clock is 10 BAGs off at the end
    let table = rows(&[(32 * MS, 0)]);
    for ppm in [50, -100] {
        let mut frames = sent(&table.0, 1, 100_000);
        for fr in &mut frames {
            fr.at += fr.at / MS * ppm;
        }
        // away for a time in which the clock drifts by more than a BAG, then back
        for fr in &mut frames[20_000..60_000] {
            fr.at += 40 * MS;
        }
        frames[80_000].at += 40 * MS;
        assert_own_slots(&table, TABLE, &frames, &format!("{ppm} ppm"));
    }
}

#[test]
fn an_uneven_table() {
    let table = (uneven(), vec![BAG / 2]);
    for at in N..N + 8 {
        for ns in HELD_UP {
            let mut frames = sent(&table.0, 1, COUNT);
            frames[at].at += ns;
            assert_own_slots(&table, TABLE, &frames, &format!("frame {at} {ns} ns late"));
        }
        for lost in LOST {
            let mut frames = sent(&table.0, 1, COUNT);
            frames.drain(at..at + lost);
            assert_own_slots(&table, TABLE, &frames, &format!("{lost} lost from {at} on"));
        }
        let mut frames = sent(&table.0, 1, COUNT);
        for fr in &mut frames[at..] {
            fr.at += 6 * MS;
        }
        assert_own_slots(&table, TABLE, &frames, &format!("moved from {at} on"));
    }
}

#[test]
fn a_capture_that_starts_in_the_middle() {
    // from slot 5 on, the SNs from 203
    let mut frames = series(|_| 0);
    frames.drain(..5);
    for (n, fr) in frames.iter_mut().enumerate() {
        fr.sn = sn(n + 203);
    }
    assert_own(&frames, "from slot 5");
    // the frame before the start of the capture comes late
    frames[0].at += 9 * MS;
    assert_own(&frames, "the first frame late");
}

#[test]
fn frames_before_the_start_of_the_run() {
    // the first of them comes after the one that follows it: its slot is before period 0
    let late = [(5, 2), (6, 1), (9, 3), (13, 4)];
    assert_eq!(arrivals(&late), [1, 0, 2, 3].map(Some));
    // the first one comes at a slot that no other frame has the SN of: it is that slot's
    let changed = [(2, 1), (5, 3), (9, 4)];
    assert_eq!(arrivals(&changed), [0, 1, 2].map(Some));
}

#[test]
fn few_frames() {
    assert_eq!(arrivals(&[]), []);
    assert_eq!(arrivals(&[(1, 7)]), [Some(0)]);
    assert_eq!(arrivals(&[(1, 7), (5, 8)]), [Some(0), Some(1)]);
}

#[test]
fn a_frame_without_a_row_or_a_row_without_slots() {
    let (template, _) = one_vl();
    let frames = [None, Some(0), Some(1), Some(9)].map(|row| FrameIn {
        y: 0,
        at: 0,
        row,
        sn: 1,
    });
    let got = walk(&frames, &template, &[BAG / 2; 2], TABLE, J);
    let at_0 = Place {
        e_ns: 0,
        entry: 0,
        period: 0,
    };
    assert_eq!(got, [None, Some(at_0), None, None]);
}

#[test]
fn a_corrupt_stamp_takes_no_slot_of_another_frame() {
    for at in [i64::MIN, i64::MAX] {
        let mut frames = series(|_| 0);
        frames[N].at = at;
        let got = slots_on(&one_vl(), TABLE, &frames);
        for (n, (fr, k)) in frames.iter().zip(got).enumerate() {
            assert!(n == N || k == fr.slot, "{at}: {fr:?} {k:?}");
        }
    }
}

#[test]
fn one_frame_out_of_time_at_the_ends_of_a_capture() {
    for first_sn in [0, 100] {
        for (bag, count) in [(4 * MS, 256), (8 * MS, 128), (16 * MS, 64), (4 * MS, 4)] {
            let table = rows(&[(bag, 0)]);
            for at in (0..count).filter(|&n| n < 4 || n + 4 >= count) {
                // from two BAGs early to half an SN cycle late, in steps of BAG/8 at first
                for eighths in (-16..32).chain((32..127 * 8).step_by(12)) {
                    let mut frames = sent(&table.0, 1, count);
                    for (n, fr) in frames.iter_mut().enumerate() {
                        fr.sn = sn(first_sn + n);
                    }
                    frames[at].at += eighths * bag / 8;
                    let got = slots_on(&table, TABLE, &frames);
                    for (n, (fr, k)) in frames.iter().zip(got).enumerate() {
                        let early = n == at && eighths < -4;
                        // the last one whole BAGs late reads as sent after slots left out
                        let last = n == at && at == count - 1 && eighths % 8 == 0;
                        assert!(
                            early || last || k == fr.slot,
                            "{count} frames of {bag} ns, frame {at} by {eighths}/8: {fr:?} {k:?}"
                        );
                    }
                }
            }
        }
    }
}

/// A channel with VLs of 4, 8 and 16 ms for 8 periods, each frame up to `jitter` ns late.
fn channel(random: &mut Random, jitter: i64) -> ((Vec<TemplateEntry>, Vec<i64>), Vec<Sent>) {
    let table = rows(&[(4 * MS, 0), (8 * MS, 2 * MS), (16 * MS, 3 * MS)]);
    let mut frames = sent(&table.0, 3, 256);
    frames.retain(|fr| fr.at < 8 * PERIOD_NS);
    for fr in &mut frames {
        fr.at += random.within(0, jitter + 1);
    }
    (table, frames)
}

#[test]
fn whatever_one_frame_does_every_other_keeps_its_slot() {
    // the runs of one seed, not every possible one
    let mut random = Random(0x5eed_0664);
    for run in 0..600 {
        let (table, mut frames) = channel(&mut random, [0, 60, 150][run % 3] * US);
        let at = usize::try_from(random.within(0, 448)).unwrap();
        let half = table.1[usize::from(frames[at].row)];
        // before it meets the frame before it, or less than half an SN cycle late
        let by = match run % 4 {
            0 => random.within(-2 * half + 200 * US, 0),
            1 => random.within(0, 2 * half),
            _ => random.within(0, 254 * half - MS),
        };
        frames[at].at += by;
        let got = slots_on(&table, TABLE, &frames);
        for (i, (fr, k)) in frames.iter().zip(got).enumerate() {
            let moved_early = i == at && by < 200 * US - half;
            // the last one of its VL about whole BAGs late reads as sent after slots left out
            let last = frames.iter().rposition(|other| other.row == fr.row) == Some(i);
            let last = i == at && last && near_whole_bags(by, 2 * half);
            assert!(moved_early || last || k == fr.slot, "{by} ns: {fr:?} {k:?}");
        }
    }
}

#[test]
fn a_move_of_a_vl_anywhere_keeps_every_slot() {
    // the runs of one seed, not every possible one
    let mut random = Random(0x0664_5eed);
    for run in 0..300 {
        let (table, mut frames) = channel(&mut random, [0, 60, 150][run % 3] * US);
        let vl = u16::try_from(run % 3).unwrap();
        let of_vl = frames.iter().filter(|fr| fr.row == vl).count();
        let of_vl = i64::try_from(of_vl).unwrap();
        // the line is that of the first frames: two of them come before the move
        let from = random.within(2, of_vl);
        let to = random.within(from + 1, of_vl + 1);
        let mut by = random.within(-1_700 * US, 50 * MS);
        if near_whole_bags(by, 2 * table.1[usize::from(vl)]) {
            // the VL would read as one that left out slots
            by += MS;
        }
        let moved = |fr: &Sent| fr.row == vl && fr.slot.is_some_and(|k| (from..to).contains(&k));
        let end = frames.iter().filter(|fr| fr.row == vl && !moved(fr));
        let end = end.map(|fr| fr.at).max().unwrap();
        for fr in frames.iter_mut().filter(|fr| moved(fr)) {
            fr.at += by;
        }
        // frames held up past the last one that is not: nothing tells that the VL went on
        // without them
        let held_up = frames.iter().filter(|fr| moved(fr) && fr.at > end);
        let across = to < of_vl && held_up.count() > 1;
        let got = slots_on(&table, TABLE, &frames);
        for (fr, k) in frames.iter().zip(got) {
            let excused = across && moved(fr) && fr.slot >= Some(of_vl - 127);
            assert!(
                excused || k == fr.slot,
                "VL {vl}, slots {from} to {to}, {by} ns: {fr:?} {k:?}"
            );
        }
    }
}
