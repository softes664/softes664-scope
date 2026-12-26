// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! 038 and 101 on frames of VL 19 of the sample table, with one port or a port for each sub-VL.
//!
//! The TX entries of network A are, per period, those of VL 17, 18, 19 and 19; the first frame
//! lies on that of VL 17. So a pause after it loses an entry of VL 19 from 2 entries on.

use super::*;
use crate::checks::testkit::{port_of, sample_of_sub_vls, with_sub_vls};

/// A fragment to send: its sub-VL, identification, first byte and end in a datagram of 208 bytes,
/// more fragments.
type Sent = (u8, u16, usize, usize, bool);

/// The frame of `fragment` of VL record `vl` on table `t`.
fn frame(t: &Table, vl: usize, (sub_vl, id, from, to, more): Sent) -> Vec<u8> {
    let port = port_of(t, vl, sub_vl);
    let flags = testkit::flags(from, more);
    let mut d = testkit::datagram(t, port, 0);
    d.resize(208, 0);
    testkit::frame(t, port, &d[from..to], id, flags, 0)
}

/// The records of the fragments `sent` of VL 19 on table `t`.
fn sent(t: &Table, sent: &[Sent]) -> Vec<Rec> {
    let frames: Vec<Vec<u8>> = sent.iter().map(|&s| frame(t, VL19, s)).collect();
    testkit::every_ms(&frames)
}

/// The indices of `parts` ([`sent`]) at which 038 fails, no pause between them.
fn holes(t: &Table, parts: &[Sent]) -> Vec<usize> {
    failing_over(check_038, t, &sent(t, parts), &[])
}

/// The lines of 038 on `parts` ([`sent`]).
fn hole_lines(t: &Table, parts: &[Sent]) -> Vec<String> {
    of(38, &lines_of(t, &sent(t, parts)))
}

/// The two parts of a datagram of sub-VL 0 and a datagram of one frame.
const FIRST: Sent = (0, 7, 0, 160, true);
const LAST: Sent = (0, 7, 160, 208, false);
const ONE: Sent = (0, 9, 0, 208, false);

#[test]
fn tor_txcap_038_a_fragment_starts_above_the_end_of_the_one_before_it() {
    let t = sample_of_sub_vls(&[0]);
    for (from, want) in [(160, &[][..]), (168, &[1]), (152, &[]), (200, &[1])] {
        let parts = [FIRST, (0, 7, from, 208, false)];
        assert_eq!(holes(&t, &parts), want, "{from}");
    }
    let lines = hole_lines(&t, &[FIRST, (0, 7, 168, 208, false)]);
    assert_eq!(lines.len(), 1, "{lines:?}");
    for want in ["byte 168", "byte 160", "frame 1"] {
        assert!(lines[0].contains(want), "{want}: {lines:?}");
    }
}

#[test]
fn tor_txcap_038_a_hole_in_a_datagram_of_unknown_sub_vl_fails() {
    let parts = [(1, 7, 8, 16, true), (1, 7, 24, 208, false)];
    assert_eq!(holes(&sample_of_sub_vls(&[0, 1]), &parts), [1]);
    let whole = [(1, 7, 8, 16, true), (1, 7, 16, 208, false)];
    assert_eq!(holes(&sample_of_sub_vls(&[0, 1]), &whole), []);
}

#[test]
fn tor_txcap_038_after_a_step_back_a_hole_is_measured_from_the_fragment_before() {
    let t = sample_of_sub_vls(&[0]);
    let back = [FIRST, (0, 7, 80, 120, true), LAST];
    assert_eq!(holes(&t, &back), [2]);
}

#[test]
fn tor_txcap_038_a_missing_last_part_fails_at_the_next_frame_of_the_sub_vl() {
    let t = sample_of_sub_vls(&[0]);
    assert_eq!(holes(&t, &[FIRST, ONE, ONE]), [1]);
    // The same identification sent again: another datagram.
    assert_eq!(holes(&t, &[FIRST, FIRST, LAST]), [1]);
    let lines = hole_lines(&t, &[FIRST, ONE]);
    assert_eq!(lines.len(), 1, "{lines:?}");
    for want in ["frame 1", "more fragments set", "sub-VL 0 of VL 19"] {
        assert!(lines[0].contains(want), "{want}: {lines:?}");
    }
    // On a VL of two the next frame of its own sub-VL.
    let t = sample_of_sub_vls(&[0, 1]);
    let other = (1, 8, 0, 208, false);
    assert_eq!(holes(&t, &[FIRST, other, ONE]), [2]);
}

#[test]
fn tor_txcap_038_a_missing_first_part_fails_after_a_frame_of_the_sub_vl() {
    let t = sample_of_sub_vls(&[0]);
    assert_eq!(holes(&t, &[LAST]), []);
    assert_eq!(holes(&t, &[ONE, LAST]), [1]);
    let lines = hole_lines(&t, &[ONE, LAST]);
    assert_eq!(lines.len(), 1, "{lines:?}");
    for want in ["byte 160", "frame 1"] {
        assert!(lines[0].contains(want), "{want}: {lines:?}");
    }
    // Where the VL has two, its sub-VL is not known.
    assert_eq!(holes(&sample_of_sub_vls(&[0, 1]), &[ONE, LAST]), []);
}

#[test]
fn tor_txcap_038_a_frame_of_another_vl_is_none_of_the_sub_vl() {
    let t = sample_of_sub_vls(&[0]);
    let vl17 = frame(&t, VL17, (0, 9, 0, 48, false));
    let on_19 = |s| frame(&t, VL19, s);
    let after = testkit::every_ms(&[vl17.clone(), on_19(LAST)]);
    assert_eq!(failing_over(check_038, &t, &after, &[]), []);
    let between = testkit::every_ms(&[on_19(FIRST), vl17, on_19(LAST)]);
    assert_eq!(failing_over(check_038, &t, &between, &[]), []);
}

#[test]
fn tor_txcap_038_the_first_and_the_last_datagram_of_a_capture_may_be_cut() {
    for sub_vls in [&[0][..], &[0, 1]] {
        let parts = [LAST, ONE, FIRST];
        assert_eq!(
            holes(&sample_of_sub_vls(sub_vls), &parts),
            [],
            "{sub_vls:?}"
        );
    }
}

#[test]
fn tor_txcap_038_fragments_of_two_sub_vls_interleave_and_of_one_do_not() {
    let t = sample_of_sub_vls(&[0, 1]);
    let other = |sub_vl| [(sub_vl, 8, 0, 160, true), (sub_vl, 8, 160, 208, false)];
    let [a, b] = other(1);
    assert_eq!(holes(&t, &[FIRST, a, LAST, b]), []);
    // Of one sub-VL each frame but the last comes after one with more to follow.
    let [a, b] = other(0);
    assert_eq!(holes(&t, &[FIRST, a, LAST, b]), [1, 2]);
    assert_eq!(holes(&t, &[FIRST, ONE, LAST]), [1]);
}

#[test]
fn tor_txcap_038_two_rules_broken_at_a_frame_give_one_line() {
    let t = sample_of_sub_vls(&[0]);
    // A missing last part and a missing first part; then a hole after a frame between.
    let missing = [FIRST, (0, 8, 160, 208, false)];
    let hole = [FIRST, (0, 8, 0, 160, true), (0, 7, 168, 208, false)];
    for (parts, at, words) in [
        (&missing[..], 1, ["more fragments set", "byte 160"]),
        (&hole, 2, ["more fragments set", "byte 168"]),
    ] {
        assert_eq!(holes(&t, parts).last(), Some(&at));
        let lines = hole_lines(&t, parts);
        assert_eq!(lines.len(), at, "{lines:?}");
        let line = lines.last().unwrap();
        assert!(line.contains("; "), "{line}");
        assert!(words.iter().all(|w| line.contains(w)), "{line}");
    }
}

#[test]
fn tor_txcap_038_a_pause_with_an_entry_of_the_vl_hides_what_is_missing() {
    let t = sample_of_sub_vls(&[0]);
    let hole = [FIRST, (0, 7, 168, 208, false)];
    for parts in [&[FIRST, ONE][..], &[ONE, LAST], &hole] {
        let recs = sent(&t, parts);
        for (size, want) in [(0, &[1][..]), (1, &[1]), (2, &[]), (3, &[]), (7, &[])] {
            let found = failing_over(check_038, &t, &recs, &[(1, size)]);
            assert_eq!(found, want, "{parts:?} {size}");
        }
        // The two frames after such a pause are judged by each other.
        let recs = sent(&t, &[&[ONE], parts].concat());
        assert_eq!(failing_over(check_038, &t, &recs, &[(1, 5)]), [2]);
    }
}

#[test]
fn tor_txcap_038_a_frame_in_no_datagram_counts_where_its_sub_vl_is_known() {
    // A wrong captured length; an end before the addresses. Neither blocks 038.
    let breaks: [fn(&mut Vec<u8>); 2] = [|d| d.push(0), |d| d.truncate(20)];
    let one = sample_of_sub_vls(&[0]);
    let two = sample_of_sub_vls(&[0, 1]);
    for broken in breaks {
        let failing = |t: &Table, parts: &[Sent], at: usize| {
            let mut recs = sent(t, parts);
            broken(&mut recs[at].data);
            failing_over(check_038, t, &recs, &[])
        };
        // After a frame with more to follow; before a datagram without its first part.
        assert_eq!(failing(&one, &[FIRST, ONE, LAST], 1), [1]);
        assert_eq!(failing(&one, &[ONE, LAST], 0), [1]);
        assert_eq!(failing(&two, &[FIRST, ONE, LAST], 1), []);
        assert_eq!(failing(&two, &[ONE, LAST], 0), []);
    }
}

/// The records of frames of VL 19 on table `t`, each of one of `turns`: a datagram of that
/// sub-VL, or a fragment of a datagram without its first, whose sub-VL is not known.
fn taking(t: &Table, turns: &[Option<u8>]) -> Vec<Rec> {
    let parts: Vec<Sent> = (0..)
        .zip(turns)
        .map(|(id, turn)| match *turn {
            Some(sub_vl) => (sub_vl, id, 0, 48, false),
            None => (t.ports[VL19].sub_vl, id, 160, 208, false),
        })
        .collect();
    sent(t, &parts)
}

/// The indices of `turns` ([`taking`]) at which 101 fails, with `pauses` as [`failing_over`].
fn out_of_turn(t: &Table, turns: &[Option<u8>], pauses: &[(usize, u64)]) -> Vec<usize> {
    failing_over(check_101, t, &taking(t, turns), pauses)
}

/// `sub_vls`, all known.
fn known<const N: usize>(sub_vls: [u8; N]) -> [Option<u8>; N] {
    sub_vls.map(Some)
}

#[test]
fn tor_txcap_101_the_sub_vls_take_turns_in_rising_order() {
    for cycle in [&[0, 1][..], &[0, 1, 2], &[0, 1, 2, 3], &[0, 2]] {
        let t = sample_of_sub_vls(cycle);
        let turns: Vec<Option<u8>> = cycle.iter().cycle().take(9).copied().map(Some).collect();
        assert_eq!(out_of_turn(&t, &turns, &[]), [], "{cycle:?}");
        for (k, &from) in cycle.iter().enumerate() {
            for &to in cycle {
                let next = cycle[(k + 1) % cycle.len()];
                let want: &[usize] = if to == next { &[] } else { &[1] };
                let found = out_of_turn(&t, &known([from, to]), &[]);
                assert_eq!(found, want, "{cycle:?} {from} {to}");
            }
        }
    }
}

#[test]
fn tor_txcap_101_the_order_is_that_of_the_sub_vls_not_of_the_ports() {
    let t = sample_of_sub_vls(&[2, 0, 1, 2]);
    assert_eq!(out_of_turn(&t, &known([2, 0, 1, 2]), &[]), []);
    assert_eq!(out_of_turn(&t, &known([2, 1]), &[]), [1]);
}

#[test]
fn tor_txcap_101_the_text_names_the_sub_vls_and_the_frame_before() {
    let t = sample_of_sub_vls(&[0, 1, 2]);
    let recs = taking(&t, &[Some(1), None, Some(2)]);
    let results = outcome_of(check_101, &t, &recs).failures;
    let texts: Vec<&str> = results.iter().map(|f| f.text.as_str()).collect();
    assert_eq!(texts.len(), 1);
    for want in [
        "VL 19", "sub-VL 2", "sub-VL 0", "sub-VL 1", "frame 1", "turn 2 ",
    ] {
        assert!(texts[0].contains(want), "{want}: {texts:?}");
    }
}

#[test]
fn tor_txcap_101_frames_of_unknown_sub_vl_take_a_turn_and_are_not_judged() {
    let t = sample_of_sub_vls(&[0, 1, 2]);
    for unknown in 0..5_u8 {
        for sub_vl in 0..3 {
            let mut turns = vec![None; usize::from(unknown) + 1];
            turns[0] = Some(1);
            turns.push(Some(sub_vl));
            let right = (1 + unknown + 1) % 3 == sub_vl;
            let want = if right { vec![] } else { vec![turns.len() - 1] };
            assert_eq!(out_of_turn(&t, &turns, &[]), want, "{turns:?}");
        }
    }
    // None before the first known one, none known at all.
    assert_eq!(out_of_turn(&t, &[None, Some(2), Some(0)], &[]), []);
    assert_eq!(out_of_turn(&t, &[None, None], &[]), []);
}

#[test]
fn tor_txcap_101_the_entries_lost_in_pauses_take_a_turn_each() {
    let t = sample_of_sub_vls(&[0, 1, 2]);
    // The entries of VL 19 among the 1, 2, ... after the first.
    for (size, lost) in [(0, 0), (1, 0), (2, 1), (3, 2), (5, 2), (6, 3), (7, 4)] {
        for sub_vl in 0..3 {
            let want: &[usize] = if (1 + lost) % 3 == sub_vl { &[] } else { &[1] };
            let turns = known([0, sub_vl]);
            let found = out_of_turn(&t, &turns, &[(1, size)]);
            assert_eq!(found, want, "{size} {sub_vl}");
        }
    }
    // Two pauses with a frame of unknown sub-VL between: the frames lie on the positions 0, 3
    // and 7, one entry lost before the second and one before the third.
    for sub_vl in 0..3 {
        let want: &[usize] = if sub_vl == 1 { &[] } else { &[2] };
        let turns = [Some(0), None, Some(sub_vl)];
        let found = out_of_turn(&t, &turns, &[(1, 2), (2, 3)]);
        assert_eq!(found, want, "{sub_vl}");
    }
}

/// A frame before which the number of entries lost is not known, which no placement gives, fails
/// 038 and 101.
#[test]
fn an_unknown_number_of_lost_entries_is_not_passed() {
    let t = sample_of_sub_vls(&[0, 1]);
    let recs = taking(&t, &known([0, 1, 0]));
    for check in [check_038, check_101] {
        let failing = |unknown: &[usize]| -> Vec<Place> {
            let found = testkit::with_pauses(&t, &recs, &[(1, 0)], |i| {
                let mut inputs = i.clone();
                for &frame in unknown {
                    inputs.datagrams.passed[frame].lost = None;
                }
                check(&inputs)
            });
            found.failures.iter().map(|f| f.place).collect()
        };
        let at = |frame| testkit::place(&recs, frame);
        assert_eq!(failing(&[]), []);
        assert_eq!(failing(&[1]), [at(1)]);
        assert_eq!(failing(&[1, 2]), [at(1), at(2)]);
    }
}

#[test]
fn tor_txcap_101_only_the_first_wrong_frame_of_a_segment_fails() {
    let t = sample_of_sub_vls(&[0, 1]);
    let turns = known([0, 0, 0, 0, 0]);
    assert_eq!(out_of_turn(&t, &turns, &[]), [1]);
    // Every pause begins a segment, one without an entry too.
    assert_eq!(out_of_turn(&t, &turns, &[(2, 0)]), [1, 2]);
    assert_eq!(out_of_turn(&t, &turns, &[(1, 0), (4, 0)]), [1, 4]);
    // The first frame of a segment right, the next one wrong.
    let turns = known([0, 0, 1, 1, 1]);
    assert_eq!(out_of_turn(&t, &turns, &[(2, 0)]), [1, 3]);
}

#[test]
fn tor_txcap_101_a_frame_is_judged_by_the_one_before_it_also_a_wrong_one() {
    let t = sample_of_sub_vls(&[0, 1, 2]);
    // 0 is right after the wrong 2, not two turns after the first 0.
    assert_eq!(out_of_turn(&t, &known([0, 2, 0]), &[(2, 0)]), [1]);
    assert_eq!(out_of_turn(&t, &known([0, 2, 2]), &[(2, 0)]), [1, 2]);
}

#[test]
fn tor_txcap_101_each_vl_has_its_own_turns_and_its_own_line() {
    let t = with_sub_vls(sample_of_sub_vls(&[0, 1]), VL17, &[0, 1]);
    let frames = |turns: &[(usize, u8)]| {
        let one =
            |(id, &(vl, sub_vl)): (u16, &(usize, u8))| frame(&t, vl, (sub_vl, id, 0, 48, false));
        testkit::every_ms((0..).zip(turns).map(one))
    };
    let right = [(VL17, 0), (VL19, 0), (VL17, 1), (VL19, 1), (VL19, 0)];
    assert_eq!(failing_over(check_101, &t, &frames(&right), &[]), []);
    let wrong = [
        (VL17, 0),
        (VL19, 0),
        (VL17, 0),
        (VL19, 0),
        (VL17, 0),
        (VL19, 0),
    ];
    assert_eq!(failing_over(check_101, &t, &frames(&wrong), &[]), [2, 3]);
}

#[test]
fn tor_txcap_101_the_fragments_of_a_datagram_take_a_turn_each() {
    let t = sample_of_sub_vls(&[0, 1]);
    let other = (1, 8, 0, 208, false);
    let failing = |parts: &[Sent]| failing_over(check_101, &t, &sent(&t, parts), &[]);
    assert_eq!(failing(&[FIRST, other, LAST]), []);
    assert_eq!(failing(&[FIRST, LAST, other]), [1]);
}

#[test]
fn tor_txcap_101_a_vl_of_one_value_is_not_judged() {
    for sub_vls in [&[0][..], &[1], &[1, 1]] {
        let t = sample_of_sub_vls(sub_vls);
        let turns = [t.ports[VL19].sub_vl; 3].map(Some);
        assert_eq!(out_of_turn(&t, &turns, &[(1, 3)]), [], "{sub_vls:?}");
    }
}
