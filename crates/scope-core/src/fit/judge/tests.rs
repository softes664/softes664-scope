// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
use super::super::FrameIn;
use super::super::walk::walk;
use super::super::{Line, PERIOD_NS, TemplateEntry};
use super::*;
use crate::test_util::{J, MS, Random, US, near_whole_bags, sn};

/// BAG and first slot of the VLs of [`channel`], by row.
const VLS: [(i64, i64); 3] = [(4 * MS, 0), (8 * MS, 2 * MS), (16 * MS, 3 * MS)];

/// A frame sent for its slot.
#[derive(Debug, Clone, Copy)]
struct Sent {
    row: u16,
    /// Its number among the frames of its VL.
    n: usize,
    place: Place,
    /// How far from its slot it arrives, ns.
    off: i64,
}

impl Sent {
    fn id(&self) -> (u16, usize) {
        (self.row, self.n)
    }

    /// Its slot, ns.
    fn due(&self) -> i64 {
        self.place.e_ns
    }
}

/// The table with the VLs `(BAG, first slot)`, ns, by row.
fn table(vls: &[(i64, i64)]) -> Vec<TemplateEntry> {
    let mut out = Vec::new();
    for (&(bag, first), row) in vls.iter().zip(0u16..) {
        let slots = (0..PERIOD_NS / bag).map(|k| TemplateEntry {
            e_ns: first + k * bag,
            entry: 0,
            row,
        });
        out.extend(slots);
    }
    out.sort_by_key(|e| e.e_ns);
    for (e, i) in out.iter_mut().zip(0..) {
        e.entry = i;
    }
    out
}

/// The frames of `periods` periods of `vls`, in the order of the table, each `by` of it off its
/// slot.
fn sent(vls: &[(i64, i64)], periods: i64, by: impl Fn(&Sent) -> i64) -> Vec<Sent> {
    let table = table(vls);
    let mut count = vec![0; vls.len()];
    let mut out = Vec::new();
    for period in 0..periods {
        for e in &table {
            let n = &mut count[usize::from(e.row)];
            let mut frame = Sent {
                row: e.row,
                n: *n,
                place: Place {
                    e_ns: period * PERIOD_NS + e.e_ns,
                    entry: e.entry,
                    period,
                },
                off: 0,
            };
            frame.off = by(&frame);
            out.push(frame);
            *n += 1;
        }
    }
    out
}

/// Eight periods of [`VLS`]: 256, 128 and 64 frames.
fn channel(by: impl Fn(&Sent) -> i64) -> Vec<Sent> {
    sent(&VLS, 8, by)
}

/// Frames of one VL of 4 ms, off their slots by `off_us`, us.
fn one_vl(off_us: &[i64]) -> Vec<Sent> {
    let mut out = sent(&VLS[..1], 4, |_| 0);
    out.truncate(off_us.len());
    assert_eq!(out.len(), off_us.len());
    for (fr, us) in out.iter_mut().zip(off_us) {
        fr.off = us * US;
    }
    out
}

/// How a channel is judged.
struct Judged {
    references: Vec<Reference>,
    /// How late each frame is, ns; `None` for one without a slot.
    late_ns: Vec<Option<i64>>,
}

/// Judges `seats` and counts each frame's lateness from the reference in force at its slot.
fn judged(seats: &[Option<Seat>]) -> Judged {
    let references = judge(seats, J);
    let late_ns = seats.iter().map(|seat| {
        let seat = (*seat)?;
        let here = references.partition_point(|r| r.after.is_none_or(|after| after < seat.place));
        Some((seat.off - references[here - 1].zero) as i64)
    });
    let late_ns = late_ns.collect();
    Judged {
        references,
        late_ns,
    }
}

fn seats(frames: &[Sent]) -> Vec<Option<Seat>> {
    let seats = frames.iter().map(|fr| {
        Some(Seat {
            place: fr.place,
            row: fr.row,
            off: f(fr.off),
        })
    });
    seats.collect()
}

/// Row and number of the late ones of `frames`.
fn late(frames: &[Sent]) -> Vec<(u16, usize)> {
    let late_ns = judged(&seats(frames)).late_ns;
    let late = frames.iter().zip(late_ns);
    late.filter(|(_, ns)| ns.is_some_and(|ns| ns > J))
        .map(|(fr, _)| fr.id())
        .collect()
}

/// The numbers of the late frames of [`one_vl`].
fn late_of_one(off_us: &[i64]) -> Vec<usize> {
    late(&one_vl(off_us)).into_iter().map(|(_, n)| n).collect()
}

#[test]
fn one_vl_with_one_frame_out_of_time() {
    // 100 frames, one `us` off
    let one = |at: usize, us: i64| {
        let mut off = [0; 100];
        off[at] = us;
        late_of_one(&off)
    };
    assert_eq!(one(0, 2_000), [0]);
    assert_eq!(one(0, -1_000), []);
    assert_eq!(one(50, 2_200), [50]);
    assert_eq!(one(50, -400), []);
    assert_eq!(one(99, 2_000), [99]);
}

#[test]
fn a_frame_is_late_past_the_allowed_jitter_and_not_at_it() {
    for (off, want) in [(J, false), (J + 1, true)] {
        let mut frames = one_vl(&[0; 100]);
        frames[50].off = off;
        assert_eq!(!late(&frames).is_empty(), want, "{off} ns");
    }
}

#[test]
fn one_vl_that_moves_earlier_is_not_late() {
    let mut off = [0; 100];
    off[50..].fill(-1_500);
    let frames = one_vl(&off);
    let Judged {
        references,
        late_ns,
    } = judged(&seats(&frames));
    // the first frame at the new place still counts by the old reference
    let want = (0..100).map(|n| Some(if n == 50 { -1_500 * US } else { 0 }));
    assert_eq!(late_ns, want.collect::<Vec<_>>());
    let want = [
        Reference {
            after: None,
            zero: 0.0,
            followers: (0..50).collect(),
        },
        Reference {
            after: Some(frames[50].place),
            zero: -1_500_000.0,
            followers: (51..100).collect(),
        },
    ];
    assert_eq!(references, want);
}

#[test]
fn frames_held_up_and_sent_together() {
    let mut off = [0; 100];
    off[50..54].copy_from_slice(&[12_000, 8_010, 4_020, 30]);
    assert_eq!(late_of_one(&off), [50, 51, 52]);
}

#[test]
fn every_other_frame_late() {
    let off: Vec<i64> = (0..100).map(|n| n % 2 * 2_200).collect();
    let odd: Vec<usize> = (1..100).step_by(2).collect();
    assert_eq!(late_of_one(&off), odd);
}

#[test]
fn few_frames() {
    assert_eq!(judge(&[], J), []);
    assert_eq!(judge(&[None], J), []);
    assert_eq!(late_of_one(&[300]), []);
    assert_eq!(late_of_one(&[0, 2_200]), [1]);
    // nothing tells which of the two is out of time: the first is the reference
    assert_eq!(late_of_one(&[2_200, 0]), []);
    assert_eq!(late_of_one(&[2_200, 0, 0]), [0]);
    assert_eq!(late_of_one(&[0, 2_200, 0]), [1]);
    assert_eq!(late_of_one(&[0, 0, 2_200]), [2]);
    assert_eq!(late_of_one(&[0, 2_200, 2_200]), []);
}

#[test]
fn one_vl_that_drifts_away_in_small_steps_is_late_once() {
    let off: Vec<i64> = (0..80).map(|n| 50 * n).collect();
    assert_eq!(late_of_one(&off), [4]);
}

#[test]
fn followers_are_the_frames_from_the_zero_to_the_allowed_jitter_after_it() {
    // given in another order than that of the table, with a frame without a slot among them
    let frames = one_vl(&[0, 20, -400, 2_200, 150, 0]);
    let mut given = seats(&frames);
    given.insert(1, None);
    given.reverse();
    let Judged {
        references,
        late_ns,
    } = judged(&given);
    let want = Reference {
        after: None,
        zero: 0.0,
        followers: vec![6, 4, 1, 0],
    };
    assert_eq!(references, [want]);
    let us = late_ns.iter().map(|ns| ns.map(|ns| ns / US));
    let want = [Some(0), Some(150), Some(2_200), Some(-400), Some(20)];
    assert_eq!(
        us.collect::<Vec<_>>(),
        [&want[..], &[None, Some(0)]].concat()
    );
}

#[test]
fn the_frame_that_moves_the_reference_has_no_vote_for_the_one_it_leaves() {
    // with the fourth frame's vote the zero would be 100 us, and neither it nor the first late
    assert_eq!(late_of_one(&[210, 0, 100, 290, 290, 290]), [0, 3]);
}

#[test]
fn one_vl_of_the_channel_moves_alone() {
    for row in 0..3 {
        for by in [2_200 * US, 6 * MS, 50 * MS] {
            for (from, to) in [(20, usize::MAX), (20, 30), (2, usize::MAX)] {
                let moved = |fr: &Sent| fr.row == row && (from..to).contains(&fr.n);
                let frames = channel(|fr| if moved(fr) { by } else { 0 });
                let want = frames.iter().filter(|fr| moved(fr)).map(Sent::id);
                let want: Vec<_> = want.collect();
                assert_eq!(late(&frames), want, "VL {row}, {from}..{to}, {by} ns");
            }
        }
        let frames = channel(|fr| {
            if fr.row == row && fr.n >= 20 {
                -1_500 * US
            } else {
                0
            }
        });
        assert_eq!(late(&frames), [], "VL {row} earlier");
    }
}

#[test]
fn one_vl_is_always_out_of_time() {
    for row in 0..3 {
        let frames = channel(|fr| if fr.row == row { 300 * US } else { 0 });
        let all = frames.iter().map(Sent::id).filter(|id| id.0 == row);
        assert_eq!(late(&frames), all.collect::<Vec<_>>(), "VL {row} later");
        let frames = channel(|fr| if fr.row == row { -300 * US } else { 0 });
        assert_eq!(late(&frames), [], "VL {row} earlier");
    }
}

/// Slot times, ms, at which [`channel`] moves in the tests, and at which it moves back.
const MOVE: i64 = 512;
const BACK: i64 = 720;

#[test]
fn the_channel_moves() {
    // the first frames from then on
    let (moved, back) = ((0, 128), (0, 180));
    for by in [400 * US, 2 * MS, 6 * MS, 50 * MS, -1_500 * US] {
        let frames = channel(|fr| if fr.due() >= MOVE * MS { by } else { 0 });
        let first = if by > 0 { vec![moved] } else { vec![] };
        assert_eq!(late(&frames), first, "{by} ns for good");
        // the way back is a move too, after an earlier time to a later one
        let frames = channel(|fr| {
            let away = (MOVE * MS..BACK * MS).contains(&fr.due());
            if away { by } else { 0 }
        });
        let first = if by > 0 { moved } else { back };
        assert_eq!(late(&frames), [first], "{by} ns for a while");
    }
}

#[test]
fn a_move_of_the_channel_takes_the_slots_after_it_along() {
    // the two slots after the first frame at the new place have no frame
    let mut frames = channel(|fr| if fr.due() >= MOVE * MS { 2 * MS } else { 0 });
    let first = frames.iter().position(|fr| fr.due() >= MOVE * MS).unwrap();
    frames.drain(first + 1..first + 3);
    let references = judged(&seats(&frames)).references;
    let [old, new] = &references[..] else {
        panic!("{references:?}");
    };
    assert_eq!((old.after, old.zero), (None, 0.0));
    assert_eq!((new.after, new.zero), (Some(frames[first].place), 2e6));
    assert_eq!(old.followers, (0..first).collect::<Vec<_>>());
    assert_eq!(new.followers, (first + 1..frames.len()).collect::<Vec<_>>());
}

#[test]
fn a_move_of_the_channel_anywhere_and_its_ends() {
    let slots = channel(|_| 0);
    let last = |row: u16| slots.iter().rposition(|fr| fr.row == row).unwrap();
    for (i, first) in slots.iter().enumerate() {
        let by = |ns| channel(|fr| if fr.due() >= first.due() { ns } else { 0 });
        let want = if i < 6 {
            // only one VL has two frames before it: the reference begins at the new place
            0
        } else if i == last(1) || i == last(2) {
            // no frame of its VL follows this one, so the next of another VL moves the reference
            2
        } else {
            1
        };
        let late_at = late(&by(2 * MS));
        assert_eq!(late_at.len(), want, "from frame {i} on: {late_at:?}");
        assert!(want == 0 || late_at[0] == first.id(), "{i}: {late_at:?}");
        if want == 2 {
            // the next one, judged by the reference still in force
            assert_eq!(late_at[1], slots[i + 1].id(), "{i}: {late_at:?}");
        }
        // such a reference begins earlier than the few frames before the move: they are late
        let before = slots[..i].iter().map(Sent::id);
        let before: Vec<_> = before.take(if i < 6 { i } else { 0 }).collect();
        assert_eq!(late(&by(-1_500 * US)), before, "earlier from frame {i} on");
    }
}

#[test]
fn the_channel_moves_while_one_vl_is_always_later() {
    for row in 0..3 {
        // the first frame at the new place is one of VL 0, then one of VL 1
        for (from, first) in [(MOVE, (0, 128)), (MOVE + 2, (1, 64))] {
            let frames = channel(|fr| {
                let moved = if fr.due() >= from * MS { 2 * MS } else { 0 };
                moved + if fr.row == row { 300 * US } else { 0 }
            });
            let want = frames.iter().map(Sent::id);
            let want: Vec<_> = want.filter(|&id| id.0 == row || id == first).collect();
            assert_eq!(late(&frames), want, "VL {row}, from {from} ms on");
        }
    }
}

#[test]
fn the_channel_moves_while_one_frame_is_late() {
    // the first frame of each VL after the move
    for held_up in [(0, 128), (1, 64), (2, 32)] {
        let frames = channel(|fr| {
            let moved = if fr.due() >= MOVE * MS { 2 * MS } else { 0 };
            moved + if fr.id() == held_up { 1_500 * US } else { 0 }
        });
        let first = if held_up == (0, 128) {
            (1, 64)
        } else {
            (0, 128)
        };
        let mut want = vec![held_up, first];
        want.sort_by_key(|id| frames.iter().position(|fr| fr.id() == *id));
        assert_eq!(late(&frames), want);
    }
}

#[test]
fn a_vl_moves_and_the_others_follow_it_later() {
    for row in 0..3 {
        let frames = channel(|fr| {
            let from = if fr.row == row { 100 } else { MOVE };
            if fr.due() >= from * MS { 2 * MS } else { 0 }
        });
        // the first frame of the others moves the reference
        let moved = |fr: &&Sent| fr.off > 0;
        let mut first = frames.iter().filter(moved).filter(|fr| fr.row != row);
        let first = first.next().unwrap();
        let until = frames.iter().take_while(|fr| fr.due() <= first.due());
        let want = until
            .filter(moved)
            .filter(|fr| fr.row == row || fr.id() == first.id());
        assert_eq!(
            late(&frames),
            want.map(Sent::id).collect::<Vec<_>>(),
            "VL {row}"
        );
    }
}

#[test]
fn the_vls_move_one_after_the_other() {
    // each 100 ms after the one before; the last to leave the old place moves the reference
    for order in [[0, 1, 2], [1, 2, 0], [2, 0, 1]] {
        let from = |row: u16| {
            (300..)
                .step_by(100)
                .zip(order)
                .find(|o| o.1 == row)
                .unwrap()
                .0
        };
        let frames = channel(|fr| {
            if fr.due() >= from(fr.row) * MS {
                2 * MS
            } else {
                0
            }
        });
        let last = frames.iter().find(|fr| fr.row == order[2] && fr.off > 0);
        let until = last.unwrap().due();
        let want = frames.iter().filter(|fr| fr.off > 0 && fr.due() <= until);
        assert_eq!(
            late(&frames),
            want.map(Sent::id).collect::<Vec<_>>(),
            "{order:?}"
        );
    }
}

#[test]
fn vls_that_moved_alone_stay_late_when_the_one_at_the_old_place_stops() {
    for row in 0..3 {
        let mut frames = channel(|fr| {
            let moved = fr.row != row && fr.due() >= 40 * MS;
            if moved { 2_200 * US } else { 0 }
        });
        frames.retain(|fr| fr.row != row || fr.due() < MOVE * MS);
        let want = frames.iter().filter(|fr| fr.off > 0).map(Sent::id);
        assert_eq!(late(&frames), want.collect::<Vec<_>>(), "VL {row} stops");
    }
}

#[test]
fn a_vl_whose_last_frame_still_comes_at_the_old_place_holds_the_reference() {
    // the others move; its last frame comes after the first one of each other VL at the new place,
    // so none of them moves the reference, and no later frame of theirs moves it either
    for row in 0..3 {
        let mut frames = channel(|fr| {
            let moved = fr.row != row && fr.due() >= MOVE * MS;
            if moved { 2 * MS } else { 0 }
        });
        let first_of = |r: u16| frames.iter().find(|fr| fr.row == r && fr.off > 0);
        let others = (0..3).filter(|&r| r != row).filter_map(first_of);
        let first = others.map(Sent::due).max().unwrap();
        let after = frames.iter().find(|fr| fr.row == row && fr.due() > first);
        let last = after.unwrap().n;
        frames.retain(|fr| fr.row != row || fr.n <= last);
        let want = frames.iter().filter(|fr| fr.off > 0).map(Sent::id);
        assert_eq!(late(&frames), want.collect::<Vec<_>>(), "VL {row}");
    }
}

#[test]
fn the_first_frame_of_a_vl_does_not_move_the_reference() {
    // the channel moves, then VL 2 sends its first frame, then VL 0 its first at the new place
    let mut frames = channel(|fr| if fr.due() >= 17 * MS { 2 * MS } else { 0 });
    frames.retain(|fr| fr.row == 0 || fr.row == 2 && fr.n > 0);
    assert_eq!(late(&frames), [(2, 1), (0, 5)]);
    // and one that is always out of time begins just before the channel moves
    let mut frames = channel(|fr| {
        let moved = if fr.due() >= (MOVE + 2) * MS {
            2 * MS
        } else {
            0
        };
        moved + if fr.row == 0 { 300 * US } else { 0 }
    });
    frames.retain(|fr| fr.row != 0 || fr.n >= 126);
    let want = frames.iter().filter(|fr| fr.row == 0 || fr.id() == (1, 64));
    assert_eq!(late(&frames), want.map(Sent::id).collect::<Vec<_>>());
}

#[test]
fn a_vl_that_sends_no_more_does_not_hold_the_reference() {
    for row in 0..3 {
        let mut frames = channel(|fr| if fr.due() >= MOVE * MS { 2 * MS } else { 0 });
        frames.retain(|fr| fr.row != row || fr.due() < 256 * MS);
        let first = frames.iter().find(|fr| fr.off > 0).unwrap();
        assert_eq!(late(&frames), [first.id()], "VL {row}");
    }
}

/// The slope of `frames` by least squares, with a mean for the followers of each reference.
fn slope(frames: &[Sent]) -> f64 {
    let (mut cxx, mut cxy) = (0.0, 0.0);
    for r in judged(&seats(frames)).references {
        let at = r
            .followers
            .iter()
            .map(|&i| (f(frames[i].due()), f(frames[i].off)));
        let count = f(i64::try_from(r.followers.len()).unwrap());
        let (x, y) = at.clone().fold((0.0, 0.0), |m, p| (m.0 + p.0, m.1 + p.1));
        let (x, y) = (x / count, y / count);
        for p in at {
            cxx += (p.0 - x).powi(2);
            cxy += (p.0 - x) * (p.1 - y);
        }
    }
    cxy / cxx
}

#[test]
fn the_channel_drifts_away_for_a_while_and_stays() {
    // 2 ms in 160 ms, in a capture of 8 s
    let start = 4_000 * MS;
    let frames = sent(&VLS, 64, |fr| (fr.due() - start).clamp(0, 160 * MS) / 80);
    let first = frames.iter().find(|fr| fr.off > J).unwrap();
    assert_eq!(late(&frames), [first.id()]);
    assert!(slope(&frames).abs() < 1e-6, "{}", slope(&frames));
}

#[test]
fn a_vl_that_moved_alone_at_the_end_of_a_capture() {
    for row in 0..3 {
        for end in 400..=448 {
            let mut frames = channel(|fr| {
                if fr.row == row && fr.n >= 20 {
                    300 * US
                } else {
                    0
                }
            });
            frames.truncate(end);
            let want = frames.iter().filter(|fr| fr.off > 0).map(Sent::id);
            let want: Vec<_> = want.collect();
            assert_eq!(late(&frames), want, "VL {row}, {end} frames");
        }
    }
}

#[test]
fn two_vls_that_moved_alone_do_not_take_the_reference_from_the_third() {
    for row in 0..3 {
        // soon after the start, so most frames of the capture are at the new place
        let frames = channel(|fr| {
            let moved = fr.row != row && fr.due() >= 40 * MS;
            if moved { 2_200 * US } else { 0 }
        });
        let want = frames.iter().filter(|fr| fr.off > 0).map(Sent::id);
        assert_eq!(late(&frames), want.collect::<Vec<_>>(), "VL {row} stays");
    }
}

#[test]
fn an_early_first_frame_among_usual_jitter_makes_no_other_late() {
    let jitter = [0, 35, 60, 10, 50].map(|us| us * US);
    let frames = channel(|fr| {
        let usual = jitter[(3 * fr.n + usize::from(fr.row)) % 5];
        usual - if fr.id() == (0, 0) { 160 * US } else { 0 }
    });
    assert_eq!(late(&frames), []);
    let zero = judged(&seats(&frames)).references[0].zero;
    assert_eq!(zero, 0.0);
}

#[test]
fn each_vl_has_one_vote_for_the_zero() {
    // VL 0 has four frames for each one of VL 2, half of them 250 us late; counted by frames they
    // would put the zero 100 us after VL 2
    let vls = [VLS[0], VLS[2]];
    let mut frames = sent(&vls, 1, |fr| match (fr.row, fr.n % 2) {
        (0, 0) => 100 * US,
        (0, _) => 250 * US,
        _ => 0,
    });
    // up to the last frame of VL 2, which holds the reference
    while frames.pop_if(|fr| fr.row == 0).is_some() {}
    let odd = (1..29).step_by(2).map(|n| (0, n));
    assert_eq!(late(&frames), odd.collect::<Vec<_>>());
}

#[test]
fn of_zeros_with_equal_votes_the_earliest_is_taken() {
    // three frames of VL 0 and one of each other VL: two votes from 0 us on, and two from 100 us on
    let mut frames = channel(|fr| [0, 100 * US, 250 * US][usize::from(fr.row)]);
    frames.truncate(5);
    assert_eq!(late(&frames), [(2, 0)]);
}

/// `frames` of `vls`, sent from `start` ns on, through [`walk`] and [`judge`]: the slot each of
/// them gets and the late ones.
fn walked(
    vls: &[(i64, i64)],
    start: i64,
    frames: &[Sent],
) -> (Vec<Option<Place>>, Vec<(u16, usize)>) {
    let line = Line {
        a: f(start),
        b: 1.0,
    };
    let at = |fr: &Sent| start + fr.due() + fr.off;
    let mut order: Vec<usize> = (0..frames.len()).collect();
    order.sort_by_key(|&i| at(&frames[i]));
    let arrivals = order.iter().map(|&i| FrameIn {
        y: at(&frames[i]),
        at: at(&frames[i]),
        row: Some(frames[i].row),
        sn: sn(frames[i].n),
    });
    let arrivals: Vec<FrameIn> = arrivals.collect();
    let half: Vec<i64> = vls.iter().map(|vl| vl.0 / 2).collect();
    let places = walk(&arrivals, &table(vls), &half, line, J);
    let seats = arrivals.iter().zip(&places).map(|(a, place)| {
        let (place, row) = ((*place)?, a.row?);
        let off = f(a.at) - line.at(f(place.e_ns));
        Some(Seat { place, row, off })
    });
    let late_ns = judged(&seats.collect::<Vec<_>>()).late_ns;

    let mut slots = vec![None; frames.len()];
    let mut late = Vec::new();
    for ((&i, place), ns) in order.iter().zip(places).zip(late_ns) {
        slots[i] = place;
        if ns.is_some_and(|ns| ns > J) {
            late.push(frames[i].id());
        }
    }
    (slots, late)
}

/// The late ones of two VLs of 4 ms, the second 1 ms after the first in the table, whose frames
/// arrive at `at`, ms; each frame has its own slot. `None` is a frame that was lost.
fn late_at_ms<const N: usize>(at: [[Option<i64>; 5]; N]) -> Vec<(u16, i64)> {
    let vls = [(4 * MS, 0), (4 * MS, MS)];
    let mut frames = sent(&vls[..N], 1, |_| 0);
    let arrival = |fr: &Sent| at[usize::from(fr.row)].get(fr.n).copied().flatten();
    frames.retain(|fr| arrival(fr).is_some());
    for fr in &mut frames {
        fr.off = (arrival(fr).unwrap() - 1) * MS - fr.due();
    }
    let (slots, late) = walked(&vls[..N], MS, &frames);
    let own = frames.iter().map(|fr| Some(fr.place));
    assert_eq!(slots, own.collect::<Vec<_>>());
    let late = late.into_iter();
    late.map(|(row, n)| (row, at[usize::from(row)][n].unwrap()))
        .collect()
}

#[test]
fn one_vl_held_up_once_moved_and_with_a_frame_lost() {
    let late = |at| late_at_ms([at]);
    assert_eq!(late([1, 5, 11, 13, 17].map(Some)), [(0, 11)]);
    assert_eq!(late([1, 5, 11, 15, 19].map(Some)), [(0, 11)]);
    assert_eq!(late([Some(1), Some(5), None, Some(13), Some(17)]), []);
}

#[test]
fn a_channel_that_moved_is_late_once_and_a_vl_that_moved_alone_in_every_frame() {
    let moved = [2, 6, 12, 16, 20].map(Some);
    let channel = late_at_ms([[1, 5, 11, 15, 19].map(Some), moved]);
    assert_eq!(channel, [(0, 11)]);
    let alone = late_at_ms([[1, 5, 9, 13, 17].map(Some), moved]);
    assert_eq!(alone, [(1, 12), (1, 16), (1, 20)]);
}

/// [`channel`], each frame up to `jitter` ns late.
fn random_channel(random: &mut Random, jitter: i64) -> Vec<Sent> {
    let mut frames = channel(|_| 0);
    for fr in &mut frames {
        fr.off = random.within(0, jitter + 1);
    }
    frames
}

/// The usual jitter of the channels with random frames, ns. The nearer to [`J`], the more often an
/// early frame and one with the most jitter are too far apart for one reference.
const USUAL: [i64; 3] = [0, 60 * US, 150 * US];

#[test]
fn whatever_one_frame_does_no_other_is_late() {
    // the runs of one seed, not every possible one
    let mut random = Random(0x5eed_0664);
    for run in 0..600 {
        let mut frames = random_channel(&mut random, USUAL[run % 3]);
        let at = usize::try_from(random.within(0, 448)).unwrap();
        let (bag, _) = VLS[usize::from(frames[at].row)];
        // from before it meets the frame ahead of it to less than half an SN cycle late
        let by = match run % 4 {
            0 => random.within(-bag + 200 * US, 0),
            1 => random.within(0, bag),
            _ => random.within(0, 127 * bag - MS),
        };
        frames[at].off += by;
        let moved = frames[at].id();
        let (slots, late) = walked(&VLS, 0, &frames);
        let what = format!("{moved:?} {by} ns");
        for (i, (fr, slot)) in frames.iter().zip(slots).enumerate() {
            let early = i == at && by < 200 * US - bag / 2;
            assert!(early || slot == Some(fr.place), "{what}: {fr:?} {slot:?}");
        }
        assert!(late.iter().all(|&id| id == moved), "{what}: {late:?}");
        assert!(by < 400 * US || late == [moved], "{what}: {late:?}");
        // without jitter, anything past the allowed one
        assert!(
            USUAL[run % 3] > 0 || by <= J || late == [moved],
            "{what}: {late:?}"
        );
    }
}

#[test]
fn a_move_of_the_channel_at_any_frame_is_late_once() {
    // the runs of one seed, not every possible one
    let mut random = Random(0x0664_5eed);
    for run in 0..300 {
        let mut frames = random_channel(&mut random, USUAL[run % 3]);
        // each VL has two frames or more on both sides of it
        let from = usize::try_from(random.within(7, 448 - 14)).unwrap();
        let mut by = match run % 4 {
            0 => random.within(-1_700 * US, -400 * US),
            1 => random.within(400 * US, 2 * MS),
            _ => random.within(400 * US, 50 * MS),
        };
        // a VL that comes whole BAGs later reads as one that left out slots; every BAG is a
        // multiple of 4 ms
        if near_whole_bags(by, 4 * MS) {
            by += MS;
        }
        for fr in &mut frames[from..] {
            fr.off += by;
        }
        let (slots, late) = walked(&VLS, 0, &frames);
        let what = format!("{by} ns from frame {from} on");
        for (fr, slot) in frames.iter().zip(slots) {
            assert_eq!(slot, Some(fr.place), "{what}: {fr:?}");
        }
        let first = (by > 0).then_some(frames[from].id());
        assert_eq!(late, first.into_iter().collect::<Vec<_>>(), "{what}");
    }
}
