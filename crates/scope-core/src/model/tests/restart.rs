// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! Runs in which the End System starts again: each part is matched and judged by itself, its
//! periods go on from the part before, and the frames of both networks are compared within it.

use std::collections::{BTreeMap, BTreeSet};

use super::ends::set_fragment;
use super::reference::{
    Sent, assert_own_slots, due, late, other_kinds, run_of, sent, three_vls, whole,
};
use super::*;

/// Added to the number of a frame in its VL for each restart before it.
pub(super) const AFTER: usize = 1_000;

/// When the End System stops, ns: between two frames.
pub(super) const STOP: i64 = 5 * PERIOD + 43_500_000;
/// How long it sends nothing, ns.
pub(super) const GAP: i64 = 107_300_000;

/// `parts` one after the other, each with the time its table begins, ns. The periods of one go on
/// from the last one that a part before has on any network, `periods` of them each.
pub(super) fn joined(parts: &[(i64, Sent)], periods: &[u32]) -> Sent {
    let mut raw = RawChannel::new(&parts[0].1.raw.iface, None);
    let mut of = Vec::new();
    let mut first = 0;
    for (k, (start, part)) in parts.iter().enumerate() {
        for (stamp, range) in part.raw.stamps.iter().zip(&part.raw.ranges) {
            raw.push(start + stamp, &part.raw.data[range.clone()]);
        }
        let numbered = part
            .of
            .iter()
            .map(|&(vl, nth, period, entry)| (vl, nth + k * AFTER, first + period, entry));
        of.extend(numbered);
        first += periods[k];
    }
    Sent { raw, of }
}

/// The frames up to [`STOP`] and 4 periods from [`GAP`] after it.
fn parts(t: &Table, src: u8) -> [Sent; 2] {
    [sent(t, 6, src, 0.0, |_, _, at| at < STOP), whole(t, 4, src)]
}

/// [`parts`] on one channel.
fn restarted(parts: [Sent; 2]) -> Sent {
    let [before, after] = parts;
    joined(&[(0, before), (STOP + GAP, after)], &[6, 4])
}

/// The channel of the network of `src` without the parts that are not `seen`.
fn seen(t: &Table, src: u8, seen: [bool; 2]) -> Sent {
    let [before, after] = parts(t, src);
    let kept = |part: Sent, seen: bool| part.dropped(|_, _| !seen);
    restarted([kept(before, seen[0]), kept(after, seen[1])])
}

impl Sent {
    /// Without the frames that `lost(VL, number)` names, whose SNs still count.
    fn dropped(self, lost: impl Fn(u16, usize) -> bool) -> Self {
        let mut raw = RawChannel::new("eth0", None);
        let mut of = Vec::new();
        for (i, &frame) in self.of.iter().enumerate() {
            if !lost(frame.0, frame.1) {
                raw.push(
                    self.raw.stamps[i],
                    &self.raw.data[self.raw.ranges[i].clone()],
                );
                of.push(frame);
            }
        }
        raw.clock = self.raw.clock;
        Self { raw, of }
    }
}

/// The warnings of `run` by kind.
fn kinds(run: &Run) -> BTreeMap<&'static str, usize> {
    let mut out = BTreeMap::new();
    for w in &run.warnings {
        *out.entry(w.kind.key()).or_default() += 1;
    }
    out
}

/// Both networks of table `t`, each as `of` makes it, with the offsets of their port clocks known
/// when `clocks`.
fn on_both(clocks: bool, of: impl Fn(u8) -> Sent) -> [Sent; 2] {
    [SRC_NET_A, SRC_NET_B].map(|src| of(src).clock(clocks))
}

/// Asserts that each slot of `run` that counts lies in its part, the second one beginning at
/// `start`, at its time in the table.
fn assert_slots_in_their_parts(run: &Run, t: &Table, start: i64, what: &str) {
    for s in run
        .channels
        .iter()
        .flat_map(|ch| &ch.vls)
        .flat_map(|r| &r.slots)
    {
        let at = if s.period < 6 {
            due(t, s)
        } else {
            start - 6 * PERIOD + due(t, s)
        };
        assert!((s.t_ns - at).abs() <= 1, "{what}: {s:?}, due at {at}");
        // none between the last frame before the restart and the first one after it
        let gap = STOP..start;
        assert!(!gap.contains(&s.t_ns), "{what}: {s:?}");
    }
}

#[test]
fn restart_makes_no_frame_late_and_no_slot_missing() {
    for (networks, clocks, periods) in [
        (0x01, false, None),
        (0x01, false, Some(4)),
        (0x03, false, None),
        (0x03, true, None),
        (0x03, false, Some(4)),
        (0x03, true, Some(10)),
    ] {
        let t = three_vls(networks);
        let what = format!("networks {networks}, clocks {clocks}, periods {periods:?}");
        let channels = on_both(clocks, |src| restarted(parts(&t, src)));
        let channels = &channels[..if networks == 0x03 { 2 } else { 1 }];
        let run = run_of(&t, channels, periods);
        assert_own_slots(&run, channels, &what);
        let restarts = 3 * channels.len();
        assert_eq!(
            kinds(&run),
            BTreeMap::from([("sn_restart", restarts)]),
            "{what}"
        );
        assert!(!run.periods_used, "{what}");
        assert_slots_in_their_parts(&run, &t, STOP + GAP, &what);
        for ch in &run.channels {
            let fit = ch.fit.expect("a fit");
            assert_eq!((fit.offset_ns, fit.spread_ns), (0, 0), "{what}");
            assert!(fit.drift_ppm.abs() < 1e-6, "{what}");
        }
    }
}

#[test]
fn restart_at_once_and_twice() {
    let t = three_vls(0x03);
    let starts = [0, 2 * PERIOD + 50 * MS, 4 * PERIOD];
    for clocks in [false, true] {
        let channels = on_both(clocks, |src| {
            let until = |end: i64| sent(&t, 3, src, 0.0, |_, _, at| at < end);
            let parts = [
                (starts[0], until(starts[1] - MS / 2)),
                (starts[1], until(starts[2] - starts[1] - 2 * MS)),
                (starts[2], whole(&t, 3, src)),
            ];
            joined(&parts, &[3, 2, 3])
        });
        let run = run_of(&t, &channels, None);
        let what = format!("clocks {clocks}");
        assert_own_slots(&run, &channels, &what);
        assert_eq!(kinds(&run), BTreeMap::from([("sn_restart", 12)]), "{what}");
    }
}

#[test]
fn restart_with_a_lost_and_a_late_frame_after_it() {
    let t = three_vls(0x03);
    for clocks in [false, true] {
        for (lost, late_one) in [((17, 1), (18, 1)), ((19, 0), (17, 3)), ((18, 0), (17, 5))] {
            for on in [[true, true], [true, false], [false, true]] {
                let what = format!("{lost:?} lost, {late_one:?} late on {on:?}, clocks {clocks}");
                let channels = on_both(clocks, |src| {
                    let [before, after] = parts(&t, src);
                    let on = on[usize::from(src == SRC_NET_B)];
                    let after = if on {
                        let after = after.dropped(|vl, nth| (vl, nth) == lost);
                        after.one(late_one.0, late_one.1, 2_200_000)
                    } else {
                        after
                    };
                    restarted([before, after])
                });
                let run = run_of(&t, &channels, None);
                assert_own_slots(&run, &channels, &what);
                let of = |c: usize| on[c].then_some((c, late_one.0, AFTER + late_one.1));
                let want: BTreeSet<_> = (0..2).filter_map(of).collect();
                assert_eq!(late(&run, &channels), want, "{what}");
                let empty = if on == [true, true] {
                    "missing"
                } else {
                    "copy_missing"
                };
                let faulty = want.len();
                let mut want = BTreeMap::from([("late", faulty), (empty, faulty)]);
                if lost.1 == 0 {
                    // the SN after a lost 0
                    want.insert("sn_rejected", faulty);
                }
                want.insert("sn_restart", 6 - if lost.1 == 0 { faulty } else { 0 });
                if clocks && on != [true, true] {
                    // the late copy against the one on time
                    want.insert("copy_skew", 1);
                }
                assert_eq!(kinds(&run), want, "{what}");
            }
        }
    }
}

#[test]
fn restart_that_cuts_a_message_leaves_it_incomplete() {
    // VL 18 sends two fragments a message, the last one before the restart is a first one; with
    // `head_lost` the first fragment after the restart is lost on both networks, and its tail
    // stays a message of its own
    let t = three_vls(0x03);
    for (clocks, head_lost) in [(false, false), (true, false), (false, true), (true, true)] {
        let channels = on_both(clocks, |src| {
            let fragments = |mut part: Sent| {
                let of_vl = (0..part.of.len()).filter(|&i| part.of[i].0 == 18);
                for i in of_vl.collect::<Vec<_>>() {
                    let nth = part.of[i].1;
                    set_id(&mut part.raw, i, u16::try_from(nth / 2).unwrap());
                    let begins = nth.is_multiple_of(2);
                    let offset = if begins { 0 } else { 3 };
                    set_fragment(&mut part.raw, i, offset, begins);
                }
                part
            };
            let [before, after] = parts(&t, src).map(fragments);
            let last = before.of.iter().rfind(|of| of.0 == 18).map(|of| of.1);
            let last = last.unwrap();
            // with an even number of frames the last one is left out
            let before = before.dropped(|vl, nth| vl == 18 && nth == last && last % 2 == 1);
            let after = after.dropped(|vl, nth| head_lost && vl == 18 && nth == 0);
            restarted([before, after])
        });
        let run = run_of(&t, &channels, None);
        let what = format!("clocks {clocks}, head lost {head_lost}");
        assert_own_slots(&run, &channels, &what);
        let mut want = BTreeMap::from([("incomplete_message", 2), ("sn_restart", 6)]);
        if head_lost {
            // the tail without its head, VL 18 without its SN 0, on each network
            want = BTreeMap::from([("incomplete_message", 4), ("sn_restart", 4)]);
            want.extend(BTreeMap::from([("sn_rejected", 2), ("missing", 2)]));
        }
        assert_eq!(kinds(&run), want, "{what}");
        for ch in &run.channels {
            // the cut head before the restart and, with `head_lost`, the tail after it
            let of_vl = ch.frames.iter().filter(|f| f.vl == 18);
            let alone = of_vl.filter(|f| (f.frag_k, f.frag_n) == (1, 1)).count();
            assert_eq!(alone, 1 + usize::from(head_lost), "{what}");
        }
    }
}

#[test]
fn restart_that_cuts_a_message_of_a_vl_silent_to_the_end_leaves_it_incomplete() {
    // VL 17 and 18 BAG 4 ms, VL 19 BAG 128 ms at 100 ms with two fragments a message, its last
    // one before the restart a first one; after the restart VL 19 sends nothing before the end
    // (30 ms) or sends again (200 ms): its message is cut by the restart, not by the end
    let mut e: Vec<(u32, u16)> = (0..32).map(|k| (k * 4000, 0)).collect();
    e.extend((0..32).map(|k| (1000 + k * 4000, 1)));
    e.push((100_000, 2));
    e.sort_unstable();
    let t = table(&[(17, 4, 0x01), (18, 4, 0x01), (19, 128, 0x01)], &e);
    let stop = 4 * PERIOD + 110 * MS;
    for tail_ms in [30, 200] {
        let mut raw = RawChannel::new("eth0", None);
        let mut sn = [1u8; 3];
        let mut nth19 = 0u16;
        for p in 0..5i64 {
            for &(us, v) in &e {
                let at = p * PERIOD + i64::from(us) * 1000;
                if at >= stop {
                    continue;
                }
                let v = usize::from(v);
                let s = sn[v];
                sn[v] = if s == 255 { 1 } else { s + 1 };
                let id = if v == 2 { nth19 / 2 } else { u16::from(s) };
                raw.push(at, &frame_id([17, 18, 19][v], SRC_NET_A, s, id));
                if v == 2 {
                    let first = nth19.is_multiple_of(2);
                    let i = raw.stamps.len() - 1;
                    set_fragment(&mut raw, i, if first { 0 } else { 3 }, first);
                    nth19 += 1;
                }
            }
        }
        let restart = stop + 20 * MS;
        let mut sn = [0u8; 2];
        for &(us, v) in e.iter().filter(|e| e.1 < 2) {
            let at = i64::from(us) * 1000;
            if at < tail_ms * MS {
                let v = usize::from(v);
                raw.push(restart + at, &frame([17, 18][v], SRC_NET_A, sn[v]));
                sn[v] += 1;
            }
        }
        if tail_ms > 100 {
            raw.push(restart + 100 * MS, &frame(19, SRC_NET_A, 0));
        }
        let run = Run::build(meta(), Some(t.clone()), vec![raw]);
        let what = format!("{tail_ms} ms after the restart");
        assert_eq!(run.count(WarningKind::IncompleteMessage), 1, "{what}");
        assert!(run.channels[0].ends.cut.is_empty(), "{what}");
    }
}

/// `run` has no twins, on any channel.
fn assert_no_twins(run: &Run, what: &str) {
    for ch in &run.channels {
        assert!(ch.frames.iter().all(|f| f.twin.is_none()), "{what}");
        assert!(ch.frames.iter().all(|f| f.slot.is_some()), "{what}");
    }
}

#[test]
fn restart_that_one_port_saw_in_part() {
    let t = three_vls(0x03);
    let both = [true, true];
    for part in [[true, false], [false, true]] {
        for c in [0, 1] {
            let what = format!("channel {c} saw {part:?}");
            let of = |src: u8| {
                let own = usize::from(src == SRC_NET_B) == c;
                seen(&t, src, if own { part } else { both })
            };
            let channels = on_both(true, of);
            let run = run_of(&t, &channels, None);
            assert_own_slots(&run, &channels, &what);
            // the part without a partner; the first SN 0 of a channel is no restart
            let want = BTreeMap::from([("phase_ambiguous", 1), ("sn_restart", 3)]);
            assert_eq!(kinds(&run), want, "{what}");
            let ambiguous = run
                .warnings
                .iter()
                .find(|w| w.kind.key() == "phase_ambiguous");
            assert_eq!(ambiguous.unwrap().channel, Some(1 - c), "{what}");

            let channels = on_both(false, of);
            let run = run_of(&t, &channels, None);
            assert_no_twins(&run, &what);
            let want = BTreeMap::from([("phase_ambiguous", 2), ("sn_restart", 3)]);
            assert_eq!(kinds(&run), want, "{what}");
        }
    }
}

#[test]
fn restart_beside_a_port_without_any_frame() {
    let t = three_vls(0x03);
    for clocks in [false, true] {
        for c in [0, 1] {
            let what = format!("channel {c} dead, clocks {clocks}");
            let mut channels = on_both(clocks, |src| restarted(parts(&t, src)));
            channels[c] = channels[c].clone().dropped(|_, _| true);
            channels[c].raw.net = Some([Net::A, Net::B][c]);
            let run = run_of(&t, &channels, None);
            let frames = &run.channels[1 - c].frames;
            let (live, dead) = (&run.channels[1 - c], &run.channels[c]);
            assert_eq!(empty_slots(dead).len(), frames.len(), "{what}");
            assert!(empty_slots(live).iter().all(|s| s.outside), "{what}");
            assert_slots_in_their_parts(&run, &t, STOP + GAP, &what);
            let want = BTreeMap::from([
                ("copy_missing", frames.len()),
                ("no_fit", 1),
                ("sn_restart", 3),
            ]);
            assert_eq!(kinds(&run), want, "{what}");
        }
    }
}

#[test]
fn restart_with_a_vl_that_sends_in_one_part_only() {
    let t = three_vls(0x03);
    for clocks in [false, true] {
        for silent in [0, 1] {
            let what = format!("VL 19 silent in part {silent}, clocks {clocks}");
            let channels = on_both(clocks, |src| {
                let mut parts = parts(&t, src);
                parts[silent] = parts[silent].clone().dropped(|vl, _| vl == 19);
                restarted(parts)
            });
            let run = run_of(&t, &channels, None);
            assert_own_slots(&run, &channels, &what);
            let frames = if silent == 0 {
                (0..100).filter(|k| k * 16 * MS + 2 * MS < STOP).count()
            } else {
                4 * 8
            };
            let want = BTreeMap::from([("missing", 2 * frames), ("sn_restart", 4)]);
            assert_eq!(kinds(&run), want, "{what}");
        }
    }
}

#[test]
fn restart_after_frames_lost_on_one_network_pairs_no_copies_of_the_other_part() {
    let t = three_vls(0x03);
    for clocks in [false, true] {
        for c in [0, 1] {
            for lost_ms in [30, 300] {
                let what = format!("{lost_ms} ms lost on channel {c}, clocks {clocks}");
                let mut lost = 0;
                let mut channels = on_both(clocks, |src| restarted(parts(&t, src)));
                let of = channels[c].of.clone();
                let from = STOP - lost_ms * MS;
                let time = |vl: u16, nth: usize| {
                    let (bag, first) = [(4, 0), (8, 1), (16, 2)][usize::from(vl - 17)];
                    (i64::try_from(nth).unwrap() * bag + first) * MS
                };
                for &(vl, nth, ..) in &of {
                    lost += usize::from(nth < AFTER && time(vl, nth) >= from);
                }
                channels[c] = channels[c]
                    .clone()
                    .dropped(|vl, nth| nth < AFTER && time(vl, nth) >= from);
                let run = run_of(&t, &channels, None);
                assert_own_slots(&run, &channels, &what);
                let want = BTreeMap::from([("copy_missing", lost), ("sn_restart", 6)]);
                assert_eq!(kinds(&run), want, "{what}");
            }
        }
    }
}

#[test]
fn restart_soon_after_the_start_pairs_no_copies_across_it() {
    // the same SNs come again 60 ms later; A lost VL 17 before the restart, B everything after it
    let t = three_vls(0x03);
    let mut channels = on_both(true, |src| {
        let before = sent(&t, 1, src, 0.0, |_, _, at| at < 40 * MS);
        joined(&[(0, before), (60 * MS, whole(&t, 2, src))], &[1, 2])
    });
    channels[0] = channels[0]
        .clone()
        .dropped(|vl, nth| vl == 17 && nth < AFTER);
    channels[1] = channels[1].clone().dropped(|_, nth| nth >= AFTER);
    let run = run_of(&t, &channels, None);
    assert_own_slots(&run, &channels, "lost on both");
    assert_eq!(run.count(WarningKind::CopySkew), 0);
    for ch in &run.channels {
        assert!(
            ch.frames
                .iter()
                .all(|f| f.copy_skew_ns.is_none_or(|ns| ns.abs() < MS))
        );
    }
}

#[test]
fn restarts_that_differ_between_the_ports_compare_nothing_without_clock_offsets() {
    // A saw the first two of three starts, B the last two, each as many parts
    let t = three_vls(0x03);
    let starts = [0, STOP + GAP, STOP + GAP + 2 * PERIOD + 33 * MS];
    let channels = on_both(false, |src| {
        let part = |k: usize, periods| {
            let seen = if src == SRC_NET_A { k < 2 } else { k > 0 };
            (starts[k], whole(&t, periods, src).dropped(|_, _| !seen))
        };
        joined(&[part(0, 5), part(1, 2), part(2, 4)], &[5, 2, 4])
    });
    let run = run_of(&t, &channels, None);
    assert_no_twins(&run, "other parts");
    assert_eq!(kinds(&run)["phase_ambiguous"], 2);
}

#[test]
fn restarts_at_other_distances_on_the_ports_compare_nothing_without_clock_offsets() {
    // both saw the first start and two more, but the third one 40 ms apart
    let t = three_vls(0x03);
    let channels = on_both(false, |src| {
        let second = STOP + GAP;
        let third = second + 2 * PERIOD + 33 * MS + if src == SRC_NET_B { 40 * MS } else { 0 };
        let until = |end: i64| sent(&t, 3, src, 0.0, |_, _, at| at < end);
        let parts = [
            (0, until(STOP)),
            (second, until(third - second - 2 * MS)),
            (third, whole(&t, 3, src)),
        ];
        joined(&parts, &[6, 3, 3])
    });
    let run = run_of(&t, &channels, None);
    assert_no_twins(&run, "other distances");
    assert_eq!(kinds(&run)["phase_ambiguous"], 2);
}

#[test]
fn restart_leaves_a_stray_copy_its_slot() {
    let t = three_vls(0x03);
    for nth in [20, 100, AFTER + 3, AFTER + 60] {
        for c in [0, 1] {
            for by in [800_000, -800_000, 3 * MS] {
                let what = format!("VL 17 frame {nth} of channel {c} by {by} ns");
                let mut channels = on_both(true, |src| restarted(parts(&t, src)));
                channels[c] = channels[c].clone().one(17, nth, by);
                let run = run_of(&t, &channels, None);
                assert_own_slots(&run, &channels, &what);
                let mut want = BTreeMap::from([("copy_skew", 1), ("sn_restart", 6)]);
                if by > 0 {
                    want.insert("late", 1);
                }
                assert_eq!(kinds(&run), want, "{what}");
            }
        }
    }
}

#[test]
fn restart_beside_slots_left_out() {
    let t = three_vls(0x03);
    for clocks in [false, true] {
        let channels = on_both(clocks, |src| {
            let [before, after] = parts(&t, src);
            let before = before.without(|vl, nth| nth % usize::from(vl - 12) == 3);
            let after = after.without(|vl, nth| nth % usize::from(vl - 10) == 4);
            restarted([before, after])
        });
        let run = run_of(&t, &channels, None);
        let what = format!("clocks {clocks}");
        assert_own_slots(&run, &channels, &what);
        assert_eq!(
            other_kinds(&run, &["missing"]),
            BTreeSet::from(["sn_restart"])
        );
        let inside: usize = channels.iter().map(left_out_inside_the_traffic).sum();
        assert_eq!(kinds(&run)["missing"], inside, "{what}");
    }
}

/// The slots left out in `channel`, a channel of [`restart_beside_slots_left_out`], between the
/// first and the last frame of their part: those before the first one or after the last one are
/// outside its traffic.
fn left_out_inside_the_traffic(channel: &Sent) -> usize {
    let src = channel.raw.data[channel.raw.ranges[0].start + 11];
    let all = restarted(parts(&three_vls(0x03), src));
    let kept: BTreeSet<(u16, usize)> = channel.of.iter().map(|of| (of.0, of.1)).collect();
    let slots = all.raw.stamps.iter().zip(&all.of);
    let slots: Vec<(i64, bool)> = slots
        .map(|(&t, of)| (t, kept.contains(&(of.0, of.1))))
        .collect();
    let in_part = |part: &dyn Fn(i64) -> bool| {
        let sent = slots.iter().filter(|s| s.1 && part(s.0)).map(|s| s.0);
        let (first, last) = (sent.clone().min().unwrap(), sent.max().unwrap());
        let left_out = slots.iter().filter(|s| !s.1 && part(s.0));
        left_out.filter(|s| (first..=last).contains(&s.0)).count()
    };
    in_part(&|t| t < STOP) + in_part(&|t| t >= STOP)
}

#[test]
fn restart_beside_a_slot_without_a_frame_where_one_network_had_stopped() {
    // channel c receives nothing in the last 30 ms before the restart; a slot in them is empty on
    // both
    let t = three_vls(0x03);
    let silent = STOP - 30 * MS;
    for c in [0, 1] {
        let channels = on_both(true, |src| {
            let own = usize::from(src == SRC_NET_B) == c;
            let before = sent(&t, 6, src, 0.0, |_, _, at| at < STOP);
            let before = before.dropped(|vl, nth| {
                // VL 18 is due 1 ms after every other frame of VL 17
                let at = i64::try_from(nth).unwrap() * 8 * MS + MS;
                vl == 18 && (silent + 8 * MS..silent + 16 * MS).contains(&at)
            });
            let kept = before.of.len();
            let dark = sent(&t, 6, src, 0.0, |_, _, at| at < silent).of.len();
            let keep: BTreeSet<_> = before.of.iter().take(dark).map(|of| (of.0, of.1)).collect();
            let before = before.dropped(|vl, nth| own && !keep.contains(&(vl, nth)));
            assert!(before.of.len() == kept || own);
            restarted([before, whole(&t, 4, src)])
        });
        let run = run_of(&t, &channels, None);
        let what = format!("channel {c}");
        assert_own_slots(&run, &channels, &what);
        let of = |kind: &str| {
            let of_kind = run.warnings.iter().filter(|w| w.kind.key() == kind);
            of_kind.map(|w| w.channel).collect::<Vec<_>>()
        };
        assert_eq!(of("missing"), [Some(1 - c)], "{what}");
        assert!(of("copy_missing").iter().all(|&of| of == Some(c)), "{what}");
    }
}

#[test]
fn restart_beside_a_frame_that_could_still_have_come() {
    // VL 18 is due right after VL 17; the last frame before the restart is one of VL 18, and that
    // of VL 17 beside it is not there
    let mut e: Vec<(u32, u16)> = (0..32).map(|k| (k * 4000, 0)).collect();
    e.extend((0..16).map(|k| (k * 8000, 1)));
    e.sort_unstable();
    let t = table(&[(17, 4, 0x01), (18, 8, 0x01)], &e);
    let stop = 2 * PERIOD + 42 * MS;
    let before = sent(&t, 3, SRC_NET_A, 0.0, |_, _, at| at < stop);
    let last = before.of.iter().rfind(|of| of.0 == 17).map(|of| of.1);
    let before = before.dropped(|vl, nth| vl == 17 && Some(nth) == last);
    assert_eq!(before.of.last().map(|of| of.0), Some(18));
    let parts = [(0, before), (stop + GAP, whole(&t, 2, SRC_NET_A))];
    let channels = [joined(&parts, &[3, 2])];
    let run = run_of(&t, &channels, None);
    assert_own_slots(&run, &channels, "one network");
    assert_eq!(kinds(&run), BTreeMap::from([("sn_restart", 2)]));
    assert_eq!(run.channels[0].ends.slots, []);
}

#[test]
fn restart_after_which_each_vl_begins_at_a_slot_of_its_own() {
    let t = three_vls(0x03);
    for clocks in [false, true] {
        for later in [[0, 5, 20], [20, 0, 5], [5, 20, 0], [3, 2, 1]] {
            let what = format!("{later:?} slots later, clocks {clocks}");
            let channels = on_both(clocks, |src| {
                let [before, after] = parts(&t, src);
                let after = after.without(|vl, nth| nth < later[usize::from(vl - 17)]);
                restarted([before, after])
            });
            let run = run_of(&t, &channels, None);
            assert_own_slots(&run, &channels, &what);
            // the slots a VL left out between the frames of the others
            let mut got = kinds(&run);
            got.remove("missing");
            assert_eq!(got, BTreeMap::from([("sn_restart", 6)]), "{what}");
        }
    }
}

/// Whether the End System leaves out slot `nth` of VL `vl`, due at `at`, in the runs of
/// [`no_restart_after_a_lost_link_beside_slots_left_out`]: those of all VLs for 48 ms before the
/// link is lost and for 32 ms while it is, so VL 17 and VL 18 tell the same start after it, one SN
/// cycle or two after the true one; and single ones before, in and after that.
fn left_out(vl: u16, nth: usize, at: i64) -> bool {
    let all = [600..648, 2_400..2_432].map(|ms| ms.start * MS..ms.end * MS);
    let single = match at / MS {
        ..1_500 => vl == 19 && nth % 11 == 3,
        1_500..4_500 => vl == 19 && nth % 7 == 2,
        _ => nth % 13 == usize::from(vl - 12),
    };
    single || all.iter().any(|part| part.contains(&at))
}

#[test]
fn no_restart_after_a_lost_link_beside_slots_left_out() {
    // the link is lost from 1.5 s on for 3 s; the run has 48 periods
    let gone = 1_500 * MS..4_500 * MS;
    let time = |vl: u16, nth: usize| {
        let k = usize::from(vl - 17);
        let nth = i64::try_from(nth).unwrap();
        (nth * [4, 8, 16][k] + [0, 1, 2][k]) * MS
    };
    for (networks, clocks, lost) in [
        (0x01, false, [true, true]),
        (0x03, false, [true, true]),
        (0x03, true, [true, true]),
        (0x03, false, [true, false]),
        (0x03, true, [true, false]),
        (0x03, true, [false, true]),
    ] {
        let t = three_vls(networks);
        let what = format!("networks {networks}, clocks {clocks}, lost {lost:?}");
        let channels = on_both(clocks, |src| {
            let sent = whole(&t, 48, src).without(|vl, nth| left_out(vl, nth, time(vl, nth)));
            let lost = lost[usize::from(src == SRC_NET_B)];
            sent.dropped(|vl, nth| lost && gone.contains(&time(vl, nth)))
        });
        let channels = &channels[..if networks == 0x03 { 2 } else { 1 }];
        let run = run_of(&t, channels, None);
        assert_own_slots(&run, channels, &what);
        assert_eq!(run.count(WarningKind::Late), 0, "{what}");
        // every slot between the first and the last frame without one
        let slots = run.channels[0].vls.iter().flat_map(|r| &r.slots).count();
        let empty: usize = channels.iter().map(|ch| 48 * 56 - ch.of.len()).sum();
        assert_eq!(slots, 48 * 56, "{what}");
        let missing = run.count(WarningKind::Missing) + run.count(WarningKind::CopyMissing);
        assert_eq!(missing, empty, "{what}");
        let but = ["missing", "copy_missing", "sn_rejected"];
        assert_eq!(other_kinds(&run, &but), BTreeSet::new(), "{what}");
    }
}

#[test]
fn restart_on_the_slots_of_the_part_before_whose_first_frames_both_networks_lost() {
    // no VL has its SN 0, and its frames come at slots of the part before
    let t = three_vls(0x03);
    let first = |vl: u16| [125, 63, 32][usize::from(vl - 17)];
    for clocks in [false, true] {
        for start in (300..316).map(|k| k * 16 * MS) {
            let what = format!("clocks {clocks}, start {start}");
            let channels = on_both(clocks, |src| {
                let [before, _] = parts(&t, src);
                let after = whole(&t, 8, src).dropped(|vl, nth| nth < first(vl));
                joined(&[(0, before), (start, after)], &[6, 8])
            });
            let run = run_of(&t, &channels, None);
            let got = kinds(&run);
            assert_eq!(got, BTreeMap::from([("sn_rejected", 6)]), "{what}");
        }
    }
}

#[test]
fn restart_of_two_vls_that_come_at_other_distances_from_the_slots_before() {
    // VL 17 (BAG 4 ms) is 1 ms after a slot of the part before, VL 18 (BAG 16 ms) 3 ms before one;
    // both lost the frames of the first 500 ms, SN 0 too
    let mut e: Vec<(u32, u16)> = (0..32).map(|k| (k * 4000, 0)).collect();
    e.extend((0..8).map(|k| (1000 + k * 16000, 1)));
    e.sort_unstable();
    let t = table(&[(17, 4, 0x03), (18, 16, 0x03)], &e);
    let (stop, start, up) = (1_000 * MS, 11_005 * MS, 500 * MS);
    for networks in [1, 2] {
        for clocks in [false, true] {
            let what = format!("{networks} networks, clocks {clocks}");
            let channels = on_both(clocks, |src| {
                let before = sent(&t, 8, src, 0.0, |_, _, at| at < stop);
                let after = sent(&t, 16, src, 0.0, |_, _, at| at >= up);
                joined(&[(0, before), (start, after)], &[8, 16])
            });
            let run = run_of(&t, &channels[..networks], None);
            let mut got = kinds(&run);
            if networks == 1 {
                // of a table with both networks and a capture of one
                got.remove("copy_missing");
            }
            let want = BTreeMap::from([("sn_rejected", 2 * networks)]);
            assert_eq!(got, want, "{what}");
        }
    }
}

#[test]
fn restart_whose_part_is_ambiguous_on_one_network_gives_it_no_twins() {
    // after the restart VL 19 of B is 10 ms later, so its pairs with A give no phase there
    let t = three_vls(0x03);
    let channels = on_both(false, |src| {
        let [before, after] = parts(&t, src);
        let after = if src == SRC_NET_B {
            after.moved(10 * MS, |vl, _| vl == 19)
        } else {
            after
        };
        restarted([before, after])
    });
    let run = run_of(&t, &channels, None);
    let want = BTreeMap::from([("late", 32), ("phase_ambiguous", 1), ("sn_restart", 6)]);
    assert_eq!(kinds(&run), want);
    let orders: Vec<_> = channels.iter().map(Sent::in_order).collect();
    for (c, order) in orders.iter().enumerate() {
        for (f, &(vl, nth, ..)) in run.channels[c].frames.iter().zip(order) {
            let what = format!("VL {vl} frame {nth} of channel {c}");
            let copy = orders[1 - c].iter().position(|o| (o.0, o.1) == (vl, nth));
            let want = copy.filter(|_| nth < AFTER);
            assert_eq!(f.twin.map(|t| t as usize), want, "{what}");
        }
    }
}

#[test]
fn no_restart_where_one_network_has_a_wrong_sn_0_and_the_other_goes_on() {
    // one VL alone: its SN 0 on B would be a restart, but A goes on there
    let e: Vec<(u32, u16)> = (0..32).map(|k| (k * 4000, 0)).collect();
    let t = table(&[(17, 4, 0x03)], &e);
    for nth in [40, 100, 200] {
        let mut channels = on_both(true, |src| whole(&t, 8, src));
        let raw = &mut channels[1].raw;
        let at = raw.ranges[nth].end - 1;
        raw.data[at] = 0;
        let run = run_of(&t, &channels, Some(8));
        let what = format!("SN 0 on frame {nth} of B");
        assert_own_slots(&run, &channels, &what);
        assert!(run.periods_used, "{what}");
        let but = ["sn_restart", "sn_rejected", "copy_sn_differs"];
        assert_eq!(other_kinds(&run, &but), BTreeSet::new(), "{what}");
        assert_eq!(run.count(WarningKind::SnRestart), 1, "{what}");
    }
}

#[test]
fn parts_share_the_room_for_slots_also_when_the_first_tells_no_phase() {
    let e: Vec<(u32, u16)> = (0..32).map(|k| (k * 4000, 0)).collect();
    let t = table(&[(17, 4, 0x01)], &e);
    let far = 30_000 * PERIOD;
    let mut raw = RawChannel::new("eth0", None);
    // part 0: two frames far apart, no phase of their own
    raw.push(0, &frame(17, SRC_NET_A, 0));
    raw.push(far + 3 * MS, &frame(17, SRC_NET_A, 5));
    // part 1: a period of frames from SN 0, the reference, and one far after them
    let start = 2 * far + 500 * MS;
    for k in 0..32u8 {
        raw.push(start + i64::from(k) * 4 * MS, &frame(17, SRC_NET_A, k));
    }
    raw.push(start + far, &frame(17, SRC_NET_A, 100));
    let limit = fit::period_limit(&[(raw.stamps.len(), 32)]);
    let run = Run::build(meta(), Some(t), vec![raw]);
    let ch = &run.channels[0];
    let slots: usize = ch.vls.iter().map(|r| r.slots.len()).sum();
    assert!(slots <= 32 * usize::try_from(limit).unwrap(), "{slots}");
    assert!(ch.frames[..34].iter().all(|f| f.slot.is_some()));
    // past the room that part 0 left
    assert_eq!(ch.frames[34].slot, None);
}
