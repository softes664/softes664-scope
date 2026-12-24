// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! An empty slot at the end of the capture whose frame could still have come: it is no missed one.

use super::*;
use crate::jitter::allowed_jitter_ns;

/// When both ports stop: behind [`FAST`]'s frame, before [`BURST`]'s, which is due with it.
const STOP: i64 = 3 * PERIOD + BEHIND / 2;

const WITH_TABLE: [Known; 2] = [Known::Clocks, Known::Table];

/// The slot of [`BURST`] at [`STOP`] on channel `c`, as `(VL row, slot index)`, and itself.
fn edge_slot(r: &Run, c: usize) -> ((u16, u32), Slot) {
    let rows = (0u16..).zip(&r.channels[c].vls);
    let (row, vl) = { rows }.find(|(_, v)| v.vl_id == u16::from(BURST)).unwrap();
    let mut slots = (0u32..).zip(&vl.slots);
    let (k, s) = slots.find(|(_, s)| s.period == 3).unwrap();
    ((row, k), *s)
}

/// The run of `raw` with a last frame `after` ns behind the slot of [`BURST`] on each network that
/// has one: an ARP frame, which moves no slot.
fn ended(t: &Table, raw: &[RawChannel], after: [Option<i64>; 2]) -> Run {
    let before = run_of((Some(t.clone()), raw.to_vec()));
    let mut raw = raw.to_vec();
    for (c, after) in after.into_iter().enumerate() {
        let Some(after) = after else { continue };
        let ch = &before.channels[c];
        let axis = raw[c].stamps.last().unwrap() - ch.frames.last().unwrap().t_ns;
        raw[c].push(edge_slot(&before, c).1.t_ns + after + axis, &arp_record());
    }
    run_of((Some(t.clone()), raw))
}

/// Missed slots on each channel; nothing else may be reported but the ARP frames.
fn missed(r: &Run) -> Vec<usize> {
    let other = |w: &&Warning| !matches!(w.kind, WarningKind::Missing | WarningKind::Other);
    let other: Vec<WarningKind> = r.warnings.iter().filter(other).map(|w| w.kind).collect();
    assert_eq!(other, []);
    let on = |c| {
        let on = r.warnings.iter().filter(|w| w.channel == Some(c));
        on.filter(|w| w.kind == WarningKind::Missing).count()
    };
    (0..r.channels.len()).map(on).collect()
}

fn limit(t: &Table, net: Net) -> i64 {
    allowed_jitter_ns(t, net).unwrap()
}

#[test]
fn a_frame_may_come_until_its_allowed_jitter_is_over() {
    let t = schedule();
    let most = limit(&t, Net::A);
    for known in WITH_TABLE {
        let (_, raw) = capture(known, [(0, STOP); 2], none_lost);
        assert_eq!(missed(&ended(&t, &raw, [None; 2])), [0, 0], "{known:?}");
        for (after, want) in [(most - 1, 0), (most, 1), (most + 1, 1)] {
            let r = ended(&t, &raw, [Some(after); 2]);
            assert_eq!(missed(&r), [want; 2], "{known:?} {after}");
            for c in 0..2 {
                let (at, s) = edge_slot(&r, c);
                let left_out = r.channels[c].ends.slots.contains(&at);
                assert_eq!((s.outside, left_out), (want == 0, want == 0));
            }
            // one network alone
            let r = ended(&t, &raw[..1], [Some(after), None]);
            assert_eq!(missed(&r), [want], "{known:?} {after} alone");
        }
    }
}

#[test]
fn each_network_has_its_own_limit() {
    // one more VL on A only, without a slot here
    let mut t = schedule();
    t.vls.push(VlDef {
        vl_id: 0x50,
        networks: 0x01,
        ..t.vls[0]
    });
    let (a, b) = (limit(&t, Net::A), limit(&t, Net::B));
    assert!(b < a);
    for known in WITH_TABLE {
        let (_, raw) = capture(known, [(0, STOP); 2], none_lost);
        for (after, want) in [(b - 1, [0, 0]), (b, [0, 1]), (a - 1, [0, 1]), (a, [1, 1])] {
            let r = ended(&t, &raw, [Some(after); 2]);
            assert_eq!(missed(&r), want, "{known:?} {after}");
        }
    }
}

#[test]
fn a_network_that_went_on_without_the_frame_tells_that_it_was_not_sent() {
    let t = schedule();
    let most = limit(&t, Net::A);
    for known in WITH_TABLE {
        let (_, raw) = capture(known, [(0, STOP); 2], none_lost);
        for (after, want) in [(most - 1, 0), (most, 1)] {
            for after in [[Some(after), None], [None, Some(after)]] {
                assert_eq!(missed(&ended(&t, &raw, after)), [want; 2], "{known:?}");
            }
        }
        // with more VL frames, as a port that stops 10 ms later has them
        for c in [0, 1] {
            let mut ranges = [(0, STOP); 2];
            ranges[c].1 += 10 * MS;
            let r = run(known, ranges, |_, at, vl| {
                (at, vl) == (3 * PERIOD + BEHIND, BURST)
            });
            assert_eq!(missed(&r), [1, 1], "{known:?} {c}");
        }
    }
}

#[test]
fn only_the_networks_of_the_vl_tell_about_its_slot() {
    // BURST is sent on A only: B goes on, and A's port may have stopped before the frame
    let mut t = schedule();
    t.vls[3].networks = 0x01;
    let most = limit(&t, Net::A);
    for known in WITH_TABLE {
        let ranges = [(0, STOP), (0, WHOLE)];
        let (_, raw) = capture(known, ranges, |s, _, vl| s == SRC_NET_B && vl == BURST);
        for (after, want) in [(None, 0), (Some(most - 1), 0), (Some(most), 1)] {
            let r = ended(&t, &raw, [after, None]);
            assert_eq!(missed(&r), [want, 0], "{known:?} {after:?}");
        }
    }
}

#[test]
fn without_a_speed_the_most_any_table_allows_counts() {
    let mut t = schedule();
    t.speed_mbps = 0;
    let (_, raw) = capture(Known::Table, [(0, STOP); 2], none_lost);
    for (after, want) in [(499_999, 0), (500_000, 1)] {
        assert_eq!(missed(&ended(&t, &raw, [Some(after); 2])), [want; 2]);
    }
}

#[test]
fn a_slot_empty_on_both_networks_before_the_end_is_missed() {
    for known in WITH_TABLE {
        // in the middle, and the last one before another frame
        for p in [1, 2] {
            let lost = |_, at, vl| (at, vl) == (p * PERIOD + BEHIND, BURST);
            let r = run(known, [(0, 2 * PERIOD + 5 * MS); 2], lost);
            assert_eq!(missed(&r), [1, 1], "{known:?} {p}");
        }
    }
}

#[test]
fn a_known_number_of_periods_keeps_the_slot_missed() {
    for known in WITH_TABLE {
        let (table, raw) = capture(known, [(0, STOP); 2], none_lost);
        let m = Meta {
            periods: Some(PERIODS),
            ..meta()
        };
        let r = Run::build(m, table, raw);
        for c in 0..2 {
            let (at, _) = edge_slot(&r, c);
            let of_slot = |w: &&Warning| (w.channel, w.slot) == (Some(c), Some(at));
            let kinds: Vec<_> = r.warnings.iter().filter(of_slot).map(|w| w.kind).collect();
            assert_eq!(kinds, [WarningKind::Missing]);
            assert_eq!(r.channels[c].ends.slots, []);
        }
    }
}

#[test]
fn without_a_table_there_is_no_slot_to_miss() {
    let r = run(Known::Nothing, [(0, STOP); 2], none_lost);
    assert_eq!(r.warnings, []);
    assert!(r.channels.iter().all(|ch| ch.ends.slots.is_empty()));
}
