// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
use super::*;

mod edge_slot;

/// VL sent every 4 ms.
const FAST: u8 = 0x10;
/// VL sent every 8 ms from 1 ms on, each message in two fragments ([`PARTS`] of them in period).
const PARTS: u8 = 0x20;
/// VL sent once a period, at 50.5 ms: no shift maps the schedule onto itself.
const ONCE: u8 = 0x30;
/// VL due with every fourth frame of [`FAST`] and sent [`BEHIND`] it.
const BURST: u8 = 0x40;
/// Time the frames of [`BURST`] wait for those of [`FAST`], ns.
const BEHIND: i64 = 12_000;
/// Periods of a capture that is not cut.
const PERIODS: u32 = 5;
/// End of the capture that is not cut, ns.
const WHOLE: i64 = PERIODS as i64 * PERIOD;

/// How far the clock of B's port is ahead of A's, ns.
const AHEAD: i64 = 7 * MS;
/// Time of B's copies after A's, ns.
const SKEW: i64 = 3_000;

fn schedule() -> Table {
    let mut e: Vec<(u32, u16)> = (0..32).map(|k| (k * 4000, 0)).collect();
    e.extend((0..16).map(|k| (1000 + k * 8000, 1)));
    e.push((50_500, 2));
    e.extend((0..8).map(|k| (k * 16_000, 3)));
    e.sort_unstable();
    table(
        &[
            (FAST.into(), 4, 0x03),
            (PARTS.into(), 8, 0x03),
            (ONCE.into(), 128, 0x03),
            (BURST.into(), 16, 0x03),
        ],
        &e,
    )
}

/// The frames of VL `vl` in `raw`, by their place in it.
fn of_vl(raw: &RawChannel, vl: u8) -> Vec<usize> {
    let is_vl = |&i: &usize| raw.data[raw.ranges[i].start + 5] == vl;
    (0..raw.ranges.len()).filter(is_vl).collect()
}

/// Makes frame `i` of `raw` the fragment at `offset` (in units of 8 bytes), the last one unless
/// `more`.
pub(super) fn set_fragment(raw: &mut RawChannel, i: usize, offset: u16, more: bool) {
    let at = raw.ranges[i].start + 20;
    let field = offset | if more { 0x2000 } else { 0 };
    raw.data[at..at + 2].copy_from_slice(&field.to_be_bytes());
    set_ip_checksum(&mut raw.data[raw.ranges[i].clone()]);
}

/// The whole capture of the network of `src`, its first slot at `t0` on the port's clock.
fn whole(src: u8, t0: i64) -> RawChannel {
    let mut raw = frames_of(&schedule(), PERIODS, src, t0, 0.0, 1, all);
    delay_vl(&mut raw, BURST, BEHIND);
    share_ids(&mut raw, PARTS);
    for (k, i) in of_vl(&raw, PARTS).into_iter().enumerate() {
        set_fragment(&mut raw, i, if k % 2 == 0 { 0 } else { 3 }, k % 2 == 0);
    }
    raw
}

/// The frames of `raw` that `keep` by stamp and VL.
fn kept(raw: &RawChannel, keep: impl Fn(i64, u8) -> bool) -> RawChannel {
    let mut out = RawChannel {
        stamps: vec![],
        ranges: vec![],
        data: vec![],
        ..raw.clone()
    };
    for (&t, r) in raw.stamps.iter().zip(&raw.ranges) {
        if keep(t, raw.data[r.start + 5]) {
            out.push(t, &raw.data[r.clone()]);
        }
    }
    out
}

/// What scope knows besides the frames.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Known {
    /// The table and the offset between the port clocks.
    Clocks,
    /// The table.
    Table,
    /// Nothing.
    Nothing,
}

const ALL_KNOWN: [Known; 3] = [Known::Clocks, Known::Table, Known::Nothing];

/// A and B, each recorded while its range `[from, to)` ran (from the first slot, ns), without the
/// frames that `lost(network's source byte, time, VL)`.
fn capture(
    known: Known,
    [a, b]: [(i64, i64); 2],
    lost: impl Fn(u8, i64, u8) -> bool,
) -> (Option<Table>, Vec<RawChannel>) {
    let of = |src, t0, (from, to), offset_ns| {
        let mut raw = kept(&whole(src, t0), |t, vl| {
            (from..to).contains(&(t - t0)) && !lost(src, t - t0, vl)
        });
        raw.net = Some(if src == SRC_NET_A { Net::A } else { Net::B });
        raw.clock = (known == Known::Clocks).then_some(ClockOffset {
            offset_ns,
            error_ns: 0,
        });
        raw
    };
    let raw = vec![
        of(SRC_NET_A, 0, a, 0),
        of(SRC_NET_B, AHEAD + SKEW, b, AHEAD),
    ];
    ((known != Known::Nothing).then(schedule), raw)
}

fn run_of((table, raw): (Option<Table>, Vec<RawChannel>)) -> Run {
    let meta = Meta {
        speed_mbps: Some(100),
        ..meta()
    };
    Run::build(meta, table, raw)
}

/// The run of [`capture`].
fn run(known: Known, ranges: [(i64, i64); 2], lost: impl Fn(u8, i64, u8) -> bool) -> Run {
    run_of(capture(known, ranges, lost))
}

fn none_lost(_: u8, _: i64, _: u8) -> bool {
    false
}

/// `(copies missing, messages incomplete)` on channel `c`.
fn reported(run: &Run, c: usize) -> (usize, usize) {
    let of = |kind| {
        let on = run.warnings.iter().filter(|w| w.channel == Some(c));
        on.filter(|w| w.kind == kind).count()
    };
    (
        of(WarningKind::CopyMissing),
        of(WarningKind::IncompleteMessage),
    )
}

/// Frames a table schedules in `[from, to)` ns.
fn due_in(from: i64, to: i64) -> usize {
    let raw = whole(SRC_NET_A, 0);
    raw.stamps.iter().filter(|t| (from..to).contains(t)).count()
}

const WHOLE_BOTH: [(i64, i64); 2] = [(0, WHOLE); 2];

// What stays as it was.

#[test]
fn a_whole_capture_has_no_warning() {
    for known in ALL_KNOWN {
        assert_eq!(run(known, WHOLE_BOTH, none_lost).warnings, [], "{known:?}");
    }
}

#[test]
fn a_channel_without_any_frame_misses_every_copy() {
    for known in [Known::Clocks, Known::Table] {
        for dead in [0, 1] {
            let mut ranges = WHOLE_BOTH;
            ranges[dead] = (0, 0);
            let r = run(known, ranges, none_lost);
            let want = (due_in(0, WHOLE), 0);
            assert_eq!(reported(&r, dead), want, "{known:?} {dead}");
            assert_eq!(reported(&r, 1 - dead), (0, 0));
            assert_eq!(r.channels[dead].ends, Ends::default());
            assert_eq!(r.channels[1 - dead].ends.no_copy, []);
        }
    }
}

#[test]
fn a_channel_without_any_vl_frame_misses_every_copy() {
    // an ARP frame shows that the port recorded, so the copies were not sent or were lost
    let (table, mut raw) = capture(Known::Clocks, [(0, WHOLE), (0, 0)], none_lost);
    raw[1].push(AHEAD + 2 * PERIOD, &arp_record());
    let r = run_of((table, raw));
    assert_eq!(reported(&r, 1), (due_in(0, WHOLE), 0));
    assert_eq!(r.channels[1].ends.span, None);
}

#[test]
fn a_known_number_of_periods_keeps_every_warning() {
    for known in [Known::Clocks, Known::Table] {
        // B stops after 3 of 5 periods, inside a message
        let to = 3 * PERIOD + 2 * MS;
        let (table, raw) = capture(known, [(0, WHOLE), (0, to)], none_lost);
        let m = Meta {
            periods: Some(PERIODS),
            ..meta()
        };
        let r = Run::build(m, table, raw);
        assert_eq!(reported(&r, 1), (due_in(to, WHOLE), 1), "{known:?}");
        for ch in &r.channels {
            let Ends { span, .. } = ch.ends;
            let only = Ends {
                span,
                ..Ends::default()
            };
            assert_eq!(ch.ends, only);
        }
    }
    // without a table the periods are not used for slots, and the message is still reported
    let (_, raw) = capture(Known::Nothing, [(0, WHOLE), (0, 2 * MS)], none_lost);
    let m = Meta {
        periods: Some(PERIODS),
        ..meta()
    };
    assert_eq!(reported(&Run::build(m, None, raw), 1), (0, 1));
}

#[test]
fn a_link_lost_and_back_misses_the_copies_between() {
    for known in [Known::Clocks, Known::Table] {
        for (c, src) in [(0, SRC_NET_A), (1, SRC_NET_B)] {
            // over more than a period, from the middle of a message or up to that of one
            for (from, to) in [(2 * MS, 10 * MS), (10 * MS, 2 * MS)] {
                let gap = PERIOD + from..3 * PERIOD + to;
                let r = run(known, WHOLE_BOTH, |s, t, _| s == src && gap.contains(&t));
                let want = (due_in(gap.start, gap.end), 1);
                assert_eq!(reported(&r, c), want, "{known:?} {c}");
                assert_eq!(reported(&r, 1 - c), (0, 0));
            }
        }
    }
}

#[test]
fn a_fragment_missing_in_the_middle_is_reported() {
    for known in ALL_KNOWN {
        // the last fragment of one message, the first of another, on A
        for t in [2 * PERIOD + 9 * MS, 2 * PERIOD + 17 * MS] {
            let r = run(known, WHOLE_BOTH, |s, at, vl| {
                (s, at, vl) == (SRC_NET_A, t, PARTS)
            });
            let copies = usize::from(known != Known::Nothing);
            assert_eq!(reported(&r, 0), (copies, 1), "{known:?} {t}");
        }
    }
}

#[test]
fn a_fragment_due_before_the_last_frame_is_reported() {
    // the message at 1 ms and 9 ms of the last period, its last fragment lost on A, on A and B, or
    // with only A captured; the last frame is FAST's at 12 ms
    let start = 3 * PERIOD;
    let to = start + 13 * MS;
    let lost = |s: u8, t, vl| s == SRC_NET_A && (t, vl) == (start + 9 * MS, PARTS);
    let on_both = |_, t, vl| (t, vl) == (start + 9 * MS, PARTS);
    for known in ALL_KNOWN {
        let copies = usize::from(known != Known::Nothing);
        let r = run(known, [(0, to), (0, to)], lost);
        assert_eq!(reported(&r, 0), (copies, 1), "{known:?}");
        let r = run(known, [(0, to), (0, to)], on_both);
        assert_eq!((reported(&r, 0), reported(&r, 1)), ((0, 1), (0, 1)));
        let (table, raw) = capture(known, [(0, to), (0, to)], lost);
        let r = run_of((table, raw[..1].to_vec()));
        assert_eq!(reported(&r, 0), (0, 1), "{known:?} alone");
    }
}

#[test]
fn a_fragment_due_after_the_first_frame_is_reported() {
    // the capture starts with FAST's frame at 16 ms of period 1; the message at 17 and 25 ms lost
    // its first fragment
    let from = PERIOD + 16 * MS;
    let lost = |s: u8, t, vl| s == SRC_NET_A && (t, vl) == (PERIOD + 17 * MS, PARTS);
    let on_both = |_, t, vl| (t, vl) == (PERIOD + 17 * MS, PARTS);
    for known in ALL_KNOWN {
        let copies = usize::from(known != Known::Nothing);
        let r = run(known, [(from, WHOLE); 2], lost);
        assert_eq!(reported(&r, 0), (copies, 1), "{known:?}");
        let r = run(known, [(from, WHOLE); 2], on_both);
        assert_eq!((reported(&r, 0), reported(&r, 1)), ((0, 1), (0, 1)));
        let (table, raw) = capture(known, [(from, WHOLE); 2], lost);
        let r = run_of((table, raw[..1].to_vec()));
        assert_eq!(reported(&r, 0), (0, 1), "{known:?} alone");
    }
}

// The rule.

/// Where a capture is cut in the sweeps: every ms of a message and more.
fn cuts() -> impl Iterator<Item = i64> {
    (0..40).map(|k| k * MS + MS / 2)
}

/// Asserts that the capture of `ranges` has no warning, with any knowledge and with one network
/// only.
fn assert_silent(ranges: [(i64, i64); 2]) {
    for known in ALL_KNOWN {
        let (table, raw) = capture(known, ranges, none_lost);
        for one in &raw {
            let r = run_of((table.clone(), vec![one.clone()]));
            assert_eq!(r.warnings, [], "{known:?} {ranges:?} alone");
        }
        assert_eq!(run_of((table, raw)).warnings, [], "{known:?} {ranges:?}");
    }
}

#[test]
fn ports_that_stop_anywhere_give_no_warning() {
    for k in cuts() {
        let to = 3 * PERIOD + k;
        for by in [0, 2 * MS, 10 * MS, PERIOD + 20 * MS] {
            assert_silent([(0, to), (0, to + by)]);
            assert_silent([(0, to + by), (0, to)]);
        }
    }
}

#[test]
fn ports_that_start_anywhere_give_no_warning() {
    for k in cuts() {
        for by in [0, 2 * MS, 10 * MS, PERIOD + 20 * MS] {
            assert_silent([(k, WHOLE), (k + by, WHOLE)]);
            assert_silent([(k + by, WHOLE), (k, WHOLE)]);
        }
    }
}

#[test]
fn a_network_silent_to_the_end_is_not_reported() {
    // however long: A has 4 periods more
    for (known, c) in [(Known::Clocks, 1), (Known::Table, 1), (Known::Table, 0)] {
        let mut ranges = WHOLE_BOTH;
        ranges[c].1 = PERIOD + 2 * MS;
        let r = run(known, ranges, none_lost);
        assert_eq!(r.warnings, [], "{known:?} {c}");
        let left_out = due_in(PERIOD + 2 * MS, WHOLE);
        assert_eq!(r.channels[1 - c].ends.no_copy.len(), left_out);
    }
}

#[test]
fn a_silence_of_the_vl_frames_before_another_frame_is_reported() {
    // the VL frames of B stop inside a message, an ARP frame comes two periods later: the port
    // recorded until then
    let to = 2 * PERIOD + 2 * MS;
    let (table, mut raw) = capture(Known::Clocks, [(0, WHOLE), (0, to)], none_lost);
    let arp = 4 * PERIOD + 2 * MS;
    raw[1].push(AHEAD + SKEW + arp, &arp_record());
    let r = run_of((table, raw));
    assert_eq!(reported(&r, 1), (due_in(to, arp), 1));
}

#[test]
fn a_fault_between_the_ends_is_reported_beside_a_cut_one() {
    // B stops 10 ms before A inside a message and lost a frame and a fragment before that
    let to = 3 * PERIOD + 2 * MS;
    for known in [Known::Clocks, Known::Table] {
        let r = run(known, [(0, to + 10 * MS), (0, to)], |s, t, vl| {
            let lost = [(2 * PERIOD + 8 * MS, FAST), (2 * PERIOD + 25 * MS, PARTS)];
            s == SRC_NET_B && lost.contains(&(t, vl))
        });
        assert_eq!(reported(&r, 1), (2, 1), "{known:?}");
        assert_eq!(reported(&r, 0), (0, 0));
    }
}

#[test]
fn a_message_of_a_vl_seen_once_is_judged_by_what_tells_when_its_rest_is_due() {
    // PARTS sends one message only, at 1 and 9 ms; A holds its first fragment and goes on
    let only = |t, vl| vl != PARTS || t < 10 * MS;
    let lost = |s: u8, t, vl| !only(t, vl) || (s, t, vl) == (SRC_NET_A, 9 * MS, PARTS);
    for known in ALL_KNOWN {
        // the message on B, or the slots of the table, tell that the rest was due
        let r = run(known, WHOLE_BOTH, lost);
        assert_eq!(reported(&r, 0).1, 1, "{known:?}");
        // nothing tells it without a table and B
        let (table, raw) = capture(known, WHOLE_BOTH, lost);
        let r = run_of((table, raw[..1].to_vec()));
        let told = usize::from(known != Known::Nothing);
        assert_eq!(reported(&r, 0).1, told, "{known:?} alone");
    }
}

#[test]
fn a_fragment_that_may_still_come_within_the_jitter_is_not_missing() {
    // A alone stops between the slot of a last fragment and the end of its allowed jitter, after
    // another frame
    let due = 3 * PERIOD + 9 * MS;
    let (table, raw) = capture(Known::Table, WHOLE_BOTH, none_lost);
    let allowed = crate::jitter::allowed_jitter_ns(&schedule(), Net::A).unwrap();
    // the slots are placed by the clock fit, well within a microsecond here
    for (after, want) in [(allowed - 1_000, 0), (allowed + 1_000, 1)] {
        let mut one = kept(&raw[0], |t, _| t < due);
        one.push(due + after, &arp_record());
        let r = run_of((table.clone(), vec![one]));
        assert_eq!(reported(&r, 0), (0, want), "{after}");
    }
}

#[test]
fn ports_that_stop_between_two_frames_of_one_slot_time_miss_no_copy() {
    // B stops behind FAST's frame, with BURST's due at the same time and sent after it, or starts
    // between the two; A goes on, or was there before
    let t = 3 * PERIOD + BEHIND / 2;
    for known in [Known::Clocks, Known::Table] {
        for ranges in [[(0, WHOLE), (0, t)], [(0, t), (0, WHOLE)]] {
            assert_eq!(run(known, ranges, none_lost).warnings, [], "{known:?}");
        }
        let t = BEHIND / 2;
        for ranges in [[(0, WHOLE), (t, WHOLE)], [(t, WHOLE), (0, WHOLE)]] {
            assert_eq!(run(known, ranges, none_lost).warnings, [], "{known:?}");
        }
    }
}

#[test]
fn a_copy_that_strayed_moves_no_other_one() {
    // the last two copies on B were 0.25 ms late there; the one of FAST lost between
    // them is still due before B's last frame
    let last = 3 * PERIOD + 16 * MS;
    for known in [Known::Clocks, Known::Table] {
        let lost = |s: u8, t, vl| s == SRC_NET_B && (t, vl) == (last - 4 * MS, FAST);
        let (table, mut raw) = capture(known, [(0, WHOLE), (0, last + MS / 2)], lost);
        let n = raw[1].stamps.len();
        for t in &mut raw[1].stamps[n - 2..] {
            *t += MS / 4;
        }
        let r = run_of((table, raw));
        assert_eq!(
            (reported(&r, 0), reported(&r, 1)),
            ((0, 0), (1, 0)),
            "{known:?}"
        );
    }
}

#[test]
fn a_fragment_whose_copy_tells_its_time_needs_no_jitter() {
    // A lost a last fragment and received a frame 10 us after it was due: within the allowed jitter
    // the slot does not tell, the copy on B does, as for the copy missing
    let due = 3 * PERIOD + 9 * MS;
    let (table, mut raw) = capture(Known::Table, WHOLE_BOTH, none_lost);
    raw[0] = kept(&raw[0], |t, _| t < due);
    raw[0].push(due + 10_000, &arp_record());
    let alone = run_of((table.clone(), raw[..1].to_vec()));
    assert_eq!(reported(&alone, 0), (0, 0));
    assert_eq!(reported(&run_of((table, raw)), 0), (1, 1));
}

#[test]
fn a_tail_after_a_whole_message_of_its_vl_is_reported() {
    // one network without a table, and no message shows the time between its fragments
    let mut raw = RawChannel::new("eth0", None);
    for sn in 1..3 {
        raw.push(i64::from(sn) * 8 * MS, &frame(0x20, SRC_NET_A, sn));
    }
    set_fragment(&mut raw, 1, 3, false);
    assert_eq!(reported(&run_of((None, vec![raw])), 0), (0, 1));
}

#[test]
fn a_copy_is_placed_by_the_copies_not_by_the_slots() {
    // all frames are 40 us late but those of A's first period, which B does not have: the slots of
    // A lie 40 us farther before its frames than those of B. B starts between two frames of one
    // slot time
    let (late, from) = (40_000, PERIOD + BEHIND / 2);
    for known in [Known::Clocks, Known::Table] {
        let (table, mut raw) = capture(known, [(0, WHOLE), (from, WHOLE)], none_lost);
        for t in raw[0].stamps.iter_mut().filter(|t| **t >= PERIOD) {
            *t += late;
        }
        for t in &mut raw[1].stamps {
            *t += late;
        }
        let r = run_of((table, raw));
        assert_eq!(r.warnings, [], "{known:?}");
        assert_eq!(r.channels[0].ends.no_copy.len(), due_in(0, from));
    }
}

#[test]
fn a_copy_is_placed_by_the_copies_next_to_it() {
    // the frame of FAST at `last` is the last one of B; A's next one, sent early or late there, is
    // beyond it by the time it was sent, not by its slot
    let last = 3 * PERIOD + 16 * MS;
    for known in [Known::Clocks, Known::Table] {
        let (table, mut raw) = capture(known, [(0, WHOLE), (0, last + 1)], none_lost);
        // B's last frame 40 us late, as A's
        let late = 40_000;
        *raw[1].stamps.last_mut().unwrap() += late;
        let i = raw[0].stamps.iter().position(|&t| t == last).unwrap();
        raw[0].stamps[i] += late;
        // BURST's frame, due with it and behind it on both
        raw[0].stamps[i + 1] += late;
        let r = run_of((table, raw));
        assert_eq!(r.warnings, [], "{known:?}");
    }
}

#[test]
fn a_skew_over_the_limit_at_the_edge_moves_the_copy_with_it() {
    // all copies of B 2 ms after A's: B's port stops 1 ms after A's, A's last frames came before
    let shift = 2 * MS;
    let to = 3 * PERIOD + 10 * MS;
    let (table, mut raw) = capture(Known::Clocks, WHOLE_BOTH, none_lost);
    for t in &mut raw[1].stamps {
        *t += shift;
    }
    raw[0] = kept(&raw[0], |t, _| t < to);
    raw[1] = kept(&raw[1], |t, _| t - AHEAD < to + MS);
    let r = run_of((table, raw));
    assert_eq!((reported(&r, 0), reported(&r, 1)), ((0, 0), (0, 0)));
    let beyond = due_in(to - MS, to);
    assert!(beyond > 0);
    assert_eq!(r.channels[0].ends.no_copy.len(), beyond);
}

// What the model keeps for the drawing.

/// The end of each entry of `list`, its time on channel `ch`.
fn times(ch: &Channel, list: &[(u32, End)]) -> Vec<(i64, End)> {
    let t = |i: u32| ch.frames[i as usize].t_ns;
    list.iter().map(|&(i, end)| (t(i), end)).collect()
}

#[test]
fn the_ends_keep_the_span_and_what_was_left_out() {
    for known in [Known::Clocks, Known::Table] {
        for c in [0, 1] {
            // channel c starts 10 ms after the other and stops 10 ms before it, inside messages
            let (from, to) = (18 * MS, 3 * PERIOD + 2 * MS);
            let mut ranges = [(from - 10 * MS, to + 10 * MS); 2];
            ranges[c] = (from, to);
            let r = run(known, ranges, none_lost);
            let (short, long) = (&r.channels[c], &r.channels[1 - c]);
            assert_eq!(r.warnings, [], "{known:?} {c}");
            let (first, last) = (&short.frames[0], short.frames.last().unwrap());
            let span = short.ends.span.unwrap();
            assert_eq!((span.first_ns, span.last_ns), (first.t_ns, last.t_ns));
            assert_eq!(span.end_ns, last.t_ns + last.wire_ns.unwrap());

            let (before, after) = (due_in(8 * MS, from), due_in(to, to + 10 * MS));
            let no_copy = &long.ends.no_copy;
            assert_eq!(no_copy.len(), before + after);
            assert!(no_copy.is_sorted());
            let ends = no_copy.iter().map(|&(_, end)| end);
            assert_eq!(ends.filter(|&e| e == End::First).count(), before);
            for &(i, end) in no_copy {
                let place = match end {
                    End::First => i < idx32(before),
                    End::Last => i as usize >= long.frames.len() - after,
                };
                assert!(
                    place && long.frames[i as usize].twin.is_none(),
                    "{i} {end:?}"
                );
            }
            assert_eq!(short.ends.no_copy, []);

            // the slots of those frames, where the shorter channel has them
            for &(row, k) in &short.ends.slots {
                let s = short.vls[usize::from(row)].slots[k as usize];
                assert!(s.outside && s.frame.is_none());
            }
            assert!(short.ends.slots.len() >= before);

            // PARTS: 25 ms is the rest of the message from 17 ms, 1 ms its begin
            let cut = times(short, &short.ends.cut);
            let of_parts = short.frames.iter().filter(|f| f.vl == u16::from(PARTS));
            let of_parts: Vec<i64> = of_parts.map(|f| f.t_ns).collect();
            let want = [
                (of_parts[0], End::First),
                (*of_parts.last().unwrap(), End::Last),
            ];
            assert_eq!(cut, want, "{known:?} {c}");
        }
    }
}

#[test]
fn the_span_takes_every_frame_received() {
    // ARP frames around the VL frames count, a later frame sent by the host does not; the span is
    // kept with a known number of periods too
    let (table, mut raw) = capture(Known::Table, [(2 * MS, PERIOD), (0, 0)], none_lost);
    let host = [0x02, 0x11, 0x22, 0x33, 0x44, 0x55];
    let mut own = arp_record();
    own[6..12].copy_from_slice(&host);
    raw[0].mac = Some(host);
    for (t, f) in [
        (0, arp_record()),
        (2 * PERIOD, arp_record()),
        (3 * PERIOD, own),
    ] {
        raw[0].push(t, &f);
    }
    for periods in [None, Some(1)] {
        let m = Meta { periods, ..meta() };
        let r = Run::build(m, table.clone(), raw.clone());
        let (ch, n) = (&r.channels[0], r.channels[0].frames.len());
        let span = ch.ends.span.unwrap();
        let want = (ch.frames[0].t_ns, ch.frames[n - 2].t_ns);
        assert_eq!((span.first_ns, span.last_ns), want);
    }
}

#[test]
fn a_message_of_three_cut_keeps_all_its_frames() {
    // three fragments a message; the capture ends after the second, or starts with the second
    let whole = |from: usize, to: usize| {
        let mut raw = RawChannel::new("eth0", None);
        for k in 0..6u8 {
            raw.push(
                i64::from(k) * 8 * MS,
                &frame_id(0x20, SRC_NET_A, k + 1, 1 + u16::from(k) / 3),
            );
            set_fragment(&mut raw, k.into(), u16::from(k % 3) * 3, k % 3 < 2);
        }
        kept(&raw, |t, _| {
            (from..to).contains(&usize::try_from(t / (8 * MS)).unwrap())
        })
    };
    let cut = |from, to| {
        let r = run_of((None, vec![whole(from, to)]));
        assert_eq!(r.warnings, []);
        r.channels[0].ends.cut.clone()
    };
    assert_eq!(cut(0, 5), [(3, End::Last), (4, End::Last)]);
    assert_eq!(cut(1, 6), [(0, End::First), (1, End::First)]);
    assert_eq!(cut(0, 6), []);
    // the middle fragment alone
    assert_eq!(cut(1, 2), [(0, End::First), (0, End::Last)]);
}

// Fragments that the capturing host sent itself.

/// Of the form an End System has: the frames of another are not VL frames.
const HOST: [u8; 6] = [0x02, 0, 0, 0x01, 0x09, SRC_NET_A];

/// Channel A alone and without a table, with the frames `(ms, VL, IPv4 identification, fragment
/// offset, more fragments, sent by HOST)`: what is reported when its port has the address `mac`.
fn reported_with(
    mac: Option<[u8; 6]>,
    frames: &[(i64, u8, u16, u16, bool, bool)],
) -> (usize, usize) {
    let mut raw = RawChannel::new("eth0", None);
    raw.mac = mac;
    for (k, &(ms, vl, id, offset, more, by_host)) in frames.iter().enumerate() {
        let mut f = frame_id(vl.into(), SRC_NET_A, u8::try_from(k).unwrap() + 1, id);
        if by_host {
            f[6..12].copy_from_slice(&HOST);
        }
        raw.push(ms * MS, &f);
        set_fragment(&mut raw, k, offset, more);
    }
    reported(&run_of((None, vec![raw])), 0)
}

#[test]
fn a_message_with_a_fragment_of_the_host_is_not_cut_by_the_end() {
    // the capture ends after the second of three fragments, which the host sent
    let frames = [
        (0, PARTS, 1, 0, true, false),
        (8, PARTS, 1, 3, true, false),
        (16, PARTS, 1, 6, false, false),
        (24, PARTS, 2, 0, true, false),
        (32, PARTS, 2, 3, true, true),
    ];
    assert_eq!(reported_with(None, &frames), (0, 0), "cut");
    assert_eq!(reported_with(Some(HOST), &frames), (0, 1));
}

#[test]
fn a_fragment_of_the_host_does_not_tell_when_the_next_is_due() {
    // 8 ms from fragment to fragment, but 15 ms to the one of the host; 10 ms after the second
    // fragment of the last message the channel still receives
    let frames = [
        (0, PARTS, 1, 0, true, false),
        (8, PARTS, 1, 3, true, false),
        (23, PARTS, 1, 6, false, true),
        (24, PARTS, 2, 0, true, false),
        (32, PARTS, 2, 3, true, false),
        (42, FAST, 3, 0, false, false),
    ];
    assert_eq!(reported_with(None, &frames), (0, 0), "due 15 ms later");
    assert_eq!(reported_with(Some(HOST), &frames), (0, 1), "due 8 ms later");
}
