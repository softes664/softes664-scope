// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
use super::skew::{clock, measured, skew_warnings};
use super::*;

mod left_out;
mod moved;

/// B's delay after A in the runs with a late copy, ns.
pub(super) const DELAY: i64 = 3_500;

/// One VL of BAG 1 ms on both networks, 128 slots per period.
pub(super) fn one_vl() -> Table {
    let entries: Vec<(u32, u16)> = (0..128).map(|k| (k * 1000, 0)).collect();
    table(&[(0x10, 1, 0x03)], &entries)
}

/// 4 periods of `t` on A and B, B `skew` ns after A, every frame of a channel on its schedule;
/// the offsets of both clocks known.
pub(super) fn on_schedule(t: &Table, skew: i64) -> Vec<RawChannel> {
    [(SRC_NET_A, 0), (SRC_NET_B, skew)]
        .map(|(src, t0)| {
            let mut raw = frames_of(t, 4, src, t0, 20.0, 1, all);
            raw.clock = Some(clock(0));
            raw
        })
        .into()
}

/// A run of `raw` with table `t` and the expected periods.
pub(super) fn build_run(t: &Table, raw: Vec<RawChannel>, periods: Option<u32>) -> Run {
    let meta = Meta {
        periods,
        ..Meta::default()
    };
    Run::build(meta, Some(t.clone()), raw)
}

/// Period and table entry of a frame's slot.
fn place(ch: &Channel, f: u32) -> (u32, u16) {
    let s = slot(ch, f);
    (s.period, s.entry)
}

/// A frame's `(slot, SN, slot of the twin, lateness)`, the slots as [`place`] gives them.
type Placed = ((u32, u16), u8, Option<(u32, u16)>, Option<i64>);

/// Every frame of channel `c`, in slot order.
fn placed(run: &Run, c: usize) -> Vec<Placed> {
    let ch = &run.channels[c];
    let mut out: Vec<Placed> = (0u32..)
        .zip(&ch.frames)
        .map(|(i, f)| {
            let twin = f.twin.map(|tw| place(&run.channels[1 - c], tw));
            (place(ch, i), f.sn, twin, f.late_ns)
        })
        .collect();
    out.sort_unstable();
    out
}

/// Builds `raw` with frame `k` of channel `c` sent `by` ns late: the late copy has one `Late` and
/// one `CopySkew` warning, the run has no other, and all else is as without the delay.
fn assert_only_the_late_copy_differs(
    t: &Table,
    raw: &[RawChannel],
    periods: Option<u32>,
    late: (usize, usize, i64),
) {
    assert_late_copy_differs(t, raw, periods, late, None);
}

/// [`assert_only_the_late_copy_differs`], the late copy also rejected after SN `psn` when given:
/// it was sent after its VL's next frame, so its SN is behind its PSN.
pub(super) fn assert_late_copy_differs(
    t: &Table,
    raw: &[RawChannel],
    periods: Option<u32>,
    (c, k, by): (usize, usize, i64),
    psn: Option<u8>,
) {
    let what = format!("frame {k} of channel {c} late by {by} ns, periods {periods:?}");
    let on_time = build_run(t, raw.to_vec(), periods);
    assert_eq!(on_time.warnings, vec![], "{what}: on time");
    let mut raw = raw.to_vec();
    raw[c].stamps[k] += by;
    // the frames are in stamp order
    let before = raw[c].stamps.iter().filter(|&&s| s < raw[c].stamps[k]);
    let late = Some(idx32(before.count()));
    let run = build_run(t, raw, periods);

    let warnings: Vec<_> = run
        .warnings
        .iter()
        .map(|w| (w.kind, w.channel, w.frame))
        .collect();
    let mut want_warnings = vec![
        (WarningKind::Late, Some(c), late),
        (WarningKind::CopySkew, Some(c), late),
    ];
    want_warnings.extend(psn.map(|psn| (WarningKind::SnRejected { psn }, Some(c), late)));
    assert_eq!(warnings, want_warnings, "{what}");
    let mut want = placed(&on_time, c);
    // the frames on time are in slot order, so `k` is the late one's place too
    want[k].3 = want[k].3.map(|l| l + by);
    assert_eq!(placed(&run, c), want, "{what}");
    assert_eq!(placed(&run, 1 - c), placed(&on_time, 1 - c), "{what}");
    for c in 0..2 {
        assert_same_fit(&run.channels[c], &on_time.channels[c], &what);
        let empty = empty_slots(&run.channels[c]).len();
        assert_eq!(empty, empty_slots(&on_time.channels[c]).len(), "{what}");
    }
    assert_invariant(&run);
}

/// Every delay and period count for frame `k` of channel `c` of the one VL of BAG 1 ms.
fn assert_stray_copy_keeps_its_slot(c: usize, k: usize) {
    let t = one_vl();
    let raw = on_schedule(&t, DELAY);
    for by in [510_000, 600_000, 900_000] {
        for periods in [None, Some(4)] {
            assert_only_the_late_copy_differs(&t, &raw, periods, (c, k, by));
        }
    }
}

#[test]
fn copy_skew_stray_copy_on_b_keeps_its_slot_in_the_first_period() {
    assert_stray_copy_keeps_its_slot(1, 5);
}

#[test]
fn copy_skew_stray_copy_on_b_keeps_its_slot_in_a_later_period() {
    assert_stray_copy_keeps_its_slot(1, 2 * 128 + 7);
}

#[test]
fn copy_skew_stray_copy_on_a_keeps_its_slot_in_the_first_period() {
    assert_stray_copy_keeps_its_slot(0, 5);
}

#[test]
fn copy_skew_stray_copy_on_a_keeps_its_slot_in_a_later_period() {
    assert_stray_copy_keeps_its_slot(0, 2 * 128 + 7);
}

#[test]
fn copy_skew_stray_first_frame_of_a_does_not_move_the_run() {
    assert_stray_copy_keeps_its_slot(0, 0);
}

#[test]
fn copy_skew_stray_first_frame_of_b_does_not_move_its_channel() {
    assert_stray_copy_keeps_its_slot(1, 0);
}

#[test]
fn copy_skew_stray_last_frame_keeps_its_slot() {
    for c in 0..2 {
        assert_stray_copy_keeps_its_slot(c, 4 * 128 - 1);
    }
}

#[test]
fn copy_skew_stray_copy_sent_after_later_frames_keeps_its_slot() {
    // VL 16 (BAG 4 ms) is due at 0, 4, 8 ms, VL 32 at 1, 9, 17 ms: entries 0, 3 and 48 (the
    // first of period 1) are of VL 16 with a VL 32 slot 1 ms later
    let t = two_vls(0x03);
    let raw = on_schedule(&t, DELAY);
    for c in 0..2 {
        for k in [0, 3, 48] {
            // 2.5 ms: nearer to the next slot of the VL; 5.5 ms: after its own next frame, whose
            // SN (one more) its own then falls behind
            let r = &raw[c];
            let next_sn = r.data[r.ranges[k].end - 1] + 1;
            for by in [1_500_000, 2_500_000, 5_500_000] {
                let psn = (by == 5_500_000).then_some(next_sn);
                for periods in [None, Some(4)] {
                    assert_late_copy_differs(&t, &raw, periods, (c, k, by), psn);
                }
            }
        }
    }
}

#[test]
fn copy_skew_little_over_the_limit_adds_to_the_lateness_of_both_copies() {
    // 20 us late on both networks, the copy on B about 0.5 ms more: past half the BAG
    let t = one_vl();
    for k in [5, 2 * 128 + 7] {
        for (by, over) in [(490_000, 0), (497_000, 1), (510_000, 1)] {
            for periods in [None, Some(4)] {
                let mut raw = on_schedule(&t, DELAY);
                for r in &mut raw {
                    r.stamps[k] += 20_000;
                }
                raw[1].stamps[k] += by;
                let run = build_run(&t, raw, periods);
                let what = format!("frame {k}, {by} ns, {periods:?}");
                assert_eq!(run.count(WarningKind::CopySkew), over, "{what}");
                assert_eq!(run.count(WarningKind::Late), 1, "{what}");
                assert_eq!(run.warnings.len(), over + 1, "{what}");
                let late = run.channels[1].frames[k].late_ns.expect("a slot");
                assert!((late - 20_000 - by).abs() < 10, "{what}: {late}");
            }
        }
    }
}

#[test]
fn copy_skew_copy_out_of_time_is_left_out_of_the_spread() {
    // a quarter of a ms is more than the allowed jitter, whether the copy is a stray one or not
    let t = one_vl();
    for by in [250_000_i64, -250_000] {
        for by in [by, by + by.signum()] {
            let mut raw = on_schedule(&t, DELAY);
            raw[1].stamps[200] += by;
            let run = build_run(&t, raw, None);
            for ch in &run.channels {
                assert_eq!(ch.fit.expect("a fit").spread_ns, 0, "{by} ns");
            }
        }
    }
}

#[test]
fn copy_skew_stray_copy_does_not_bring_the_lateness_of_its_twin() {
    // frame 200 is 30 us late on both networks, the only late one, and its copy on B 0.8 ms more
    let t = one_vl();
    let mut raw = on_schedule(&t, DELAY);
    for r in &mut raw {
        r.stamps[200] += 30_000;
    }
    raw[1].stamps[200] += 800_000;
    let run = build_run(&t, raw, None);
    let spread = |c: usize| run.channels[c].fit.expect("a fit").spread_ns;
    assert!((29_000..=31_000).contains(&spread(0)), "{}", spread(0));
    assert!(spread(1) < 1_000, "{}", spread(1));
}

/// Channel `c` of `run` is as in `good`, the run without the fault on the other channel: slots,
/// twins, lateness, fit, and no warning but of copies too far apart.
fn assert_untouched(run: &Run, good: &Run, c: usize, what: &str) {
    assert_same_fit(&run.channels[c], &good.channels[c], what);
    assert_eq!(placed(run, c), placed(good, c), "{what}");
    assert_eq!(marks(run, c), marks(good, c), "{what}");
}

/// Kind, frame and slot of a warning.
type Mark = (WarningKind, Option<u32>, Option<(u16, u32)>);

/// The warnings of channel `c` but `CopySkew`.
fn marks(run: &Run, c: usize) -> Vec<Mark> {
    let of_c = run.warnings.iter().filter(|w| w.channel == Some(c));
    of_c.filter(|w| w.kind != WarningKind::CopySkew)
        .map(|w| (w.kind, w.frame, w.slot))
        .collect()
}

/// `raw` with the frames of channel `c` from the last `percent` on sent `by` ns late; also the
/// first late one.
fn late_from(raw: &[RawChannel], c: usize, percent: usize, by: i64) -> (Vec<RawChannel>, usize) {
    let mut raw = raw.to_vec();
    let n = raw[c].stamps.len();
    let first = n - n * percent / 100;
    for s in &mut raw[c].stamps[first..] {
        *s += by;
    }
    (raw, first)
}

#[test]
fn copy_skew_of_a_network_late_from_some_point_leaves_the_other_alone() {
    for t in [one_vl(), two_vls(0x03)] {
        let raw = on_schedule(&t, DELAY);
        for periods in [None, Some(4)] {
            let good = build_run(&t, raw.clone(), periods);
            assert_eq!(good.warnings, vec![]);
            for (c, percent, by) in [0, 1].into_iter().flat_map(|c| {
                let percents = [40, 60, 95, 99].into_iter();
                percents.flat_map(move |p| [600_000, 800_000, 2 * MS].map(|by| (c, p, by)))
            }) {
                let what = format!("last {percent} % of channel {c} late by {by} ns, {periods:?}");
                let (raw, first) = late_from(&raw, c, percent, by);
                let run = build_run(&t, raw, periods);
                assert_untouched(&run, &good, 1 - c, &what);
                // the late channel keeps its slots, and only the frame it moved with is marked
                let slots = |run: &Run| placed(run, c).into_iter().map(|p| (p.0, p.1));
                assert!(slots(&run).eq(slots(&good)), "{what}");
                let marked: Vec<_> = marks(&run, c).iter().map(|m| (m.0, m.1)).collect();
                // with one frame of each VL before it, nothing tells that the channel moved
                let moved = (first > 2).then_some((WarningKind::Late, Some(idx32(first))));
                assert_eq!(marked, Vec::from_iter(moved), "{what}");
                let late = run.channels[c].frames.len() - first;
                assert_eq!(run.count(WarningKind::CopySkew), late, "{what}");
            }
        }
    }
}

#[test]
fn copy_skew_of_a_late_network_leaves_the_other_alone_without_every_copy() {
    // the healthy port starts 20 frames later and loses two copies: the late network has frames
    // without a pair, at the start and in the middle
    let t = one_vl();
    for c in [0, 1] {
        let mut raw = on_schedule(&t, DELAY);
        let keep = |k: usize| k >= 20 && k != 100 && k != 400;
        let stamps = raw[1 - c].stamps.iter().enumerate();
        raw[1 - c].stamps = stamps.filter(|(k, _)| keep(*k)).map(|(_, s)| *s).collect();
        let ranges = raw[1 - c].ranges.iter().enumerate();
        raw[1 - c].ranges = ranges
            .filter(|(k, _)| keep(*k))
            .map(|(_, r)| r.clone())
            .collect();
        let good = build_run(&t, raw.clone(), None);
        for percent in [40, 60, 95] {
            let what = format!("last {percent} % of channel {c} late");
            let (raw, _) = late_from(&raw, c, percent, 800_000);
            let run = build_run(&t, raw, None);
            assert_untouched(&run, &good, 1 - c, &what);
        }
    }
}

#[test]
fn copy_skew_of_a_copy_sent_early_leaves_the_twin_alone() {
    for t in [one_vl(), two_vls(0x03)] {
        let raw = on_schedule(&t, DELAY);
        let good = build_run(&t, raw.clone(), None);
        for c in [0, 1] {
            for k in [0, 5, 100] {
                let what = format!("frame {k} of channel {c} early");
                let mut raw = raw.clone();
                raw[c].stamps[k] -= 800_000;
                let run = build_run(&t, raw, None);
                assert_untouched(&run, &good, 1 - c, &what);
                assert_eq!(marks(&run, c), vec![], "{what}");
                assert_eq!(run.channels[c].frames[k].late_ns, Some(-800_000), "{what}");
                assert_eq!(run.warnings.len(), 1, "{what}");
            }
        }
    }
}

#[test]
fn copy_skew_of_one_vl_late_as_a_whole_leaves_the_other_network_alone() {
    // VL 16 has two thirds of the frames: late, it gives the usual skew
    let t = two_vls(0x03);
    let raw = on_schedule(&t, DELAY);
    let good = build_run(&t, raw.clone(), None);
    for c in [0, 1] {
        for (vl, frames) in [(0x10, 4 * 32), (0x20, 4 * 16)] {
            let mut raw = raw.clone();
            delay_vl(&mut raw[c], vl, 800_000);
            let run = build_run(&t, raw, None);
            assert_untouched(&run, &good, 1 - c, &format!("VL {vl} of channel {c} late"));
            assert_eq!(run.count(WarningKind::CopySkew), frames);
        }
    }
}

#[test]
fn copy_skew_of_a_network_off_for_more_than_an_sn_cycle_leaves_the_other_alone() {
    // the last 409 of 1024 frames, late or early: the SN comes round before the run ends
    let t = one_vl();
    let raw: Vec<RawChannel> = [(SRC_NET_A, 0), (SRC_NET_B, DELAY)]
        .map(|(src, t0)| {
            let mut raw = frames_of(&t, 8, src, t0, 20.0, 1, all);
            raw.clock = Some(clock(0));
            raw
        })
        .into();
    let good = build_run(&t, raw.clone(), None);
    for c in [0, 1] {
        // the first one off is late, the others keep the new reference
        for (by, late) in [(800_000, 1), (-800_000, 0)] {
            let (raw, _) = late_from(&raw, c, 40, by);
            let run = build_run(&t, raw, None);
            assert_untouched(&run, &good, 1 - c, &format!("channel {c} off by {by} ns"));
            assert_eq!(run.count(WarningKind::Late), late);
        }
    }
}

#[test]
fn copy_skew_is_told_on_an_uneven_schedule_from_the_period_with_the_most_frames() {
    // due at 0, 1 and 3 ms of every 8 ms; most of the late channel is late, and so is one frame of
    // its first period: that one alone fits each of the three
    let entries = (0..16).flat_map(|k| [0, 1, 3].map(|ms| (k * 8000 + ms * 1000, 0)));
    let t = table(&[(0x10, 1, 0x03)], &entries.collect::<Vec<_>>());
    let raw = on_schedule(&t, DELAY);
    let good = build_run(&t, raw.clone(), None);
    for c in [0, 1] {
        for k in [10, 11, 12] {
            let (mut raw, _) = late_from(&raw, c, 60, 800_000);
            raw[c].stamps[k] += 800_000;
            let run = build_run(&t, raw, None);
            assert_untouched(&run, &good, 1 - c, &format!("frame {k} of channel {c}"));
        }
    }
}

#[test]
fn copy_skew_with_one_usual_frame_of_a_vl_leaves_the_other_network_alone() {
    // VL 16 is due at 0, 1 and 3 ms of each period, VL 32 every 8 ms. One network has all its
    // copies of VL 16 off but one, and that one alone fits each of the three slots.
    let mut entries: Vec<(u32, u16)> = (0..16).map(|k| (k * 8000 + 4000, 1)).collect();
    entries.extend([(0, 0), (1000, 0), (3000, 0)]);
    entries.sort_unstable();
    let t = table(&[(0x10, 1, 0x03), (0x20, 8, 0x03)], &entries);
    let raw = on_schedule(&t, DELAY);
    let good = build_run(&t, raw.clone(), None);
    for c in [0, 1] {
        for usual in 0..3 {
            for by in [-800_000, 800_000] {
                let mut raw = raw.clone();
                let on_time = raw[c].stamps[usual];
                delay_vl(&mut raw[c], 0x10, by);
                raw[c].stamps[usual] = on_time;
                let run = build_run(&t, raw, None);
                let what = format!("channel {c} off by {by} ns, frame {usual} on time");
                assert_untouched(&run, &good, 1 - c, &what);
                assert_eq!(run.count(WarningKind::CopySkew), 4 * 3 - 1, "{what}");
            }
        }
    }
}

#[test]
fn copy_skew_of_a_vl_without_certain_slots_leaves_copies_on_possible_slots_as_they_are() {
    // the only VL is due at 0, 1 and 3 ms; one pair of three is usual and fits each of them. The
    // other copies of B are 1 and 2 ms nearer to it: there is a slot for them at some place too.
    let t = table(&[(0x10, 1, 0x03)], &[(0, 0), (1000, 0), (3000, 0)]);
    let mut raw = on_schedule(&t, DELAY);
    for r in &mut raw {
        r.stamps.truncate(3);
        r.ranges.truncate(3);
    }
    let good = build_run(&t, raw.clone(), None);
    for usual in 0..3 {
        let mut raw = raw.clone();
        let others = (0..3usize).filter(|&k| k != usual);
        for (k, by) in others.zip([MS, 2 * MS]) {
            raw[1].stamps[k] += if k < usual { by } else { -by };
        }
        let run = build_run(&t, raw.clone(), None);
        for r in &mut raw {
            r.clock = None;
        }
        let by_stamps = build_run(&t, raw, None);
        for (c, want) in [(0, &good), (1, &by_stamps)] {
            let what = format!("channel {c}, frame {usual} on time");
            assert_eq!(run.channels[c].fit, want.channels[c].fit, "{what}");
            // the twins of A may differ: the copies of B keep the slots their own times give
            let slots = |run: &Run| {
                let frames = run.channels[c].frames.iter();
                frames.map(|f| (f.slot, f.late_ns)).collect::<Vec<_>>()
            };
            assert_eq!(slots(&run), slots(want), "{what}");
        }
    }
}

#[test]
fn copy_skew_of_a_whole_vl_off_in_a_capture_that_starts_inside_a_period_keeps_its_slots() {
    // Both captures start inside a period and VL 32 is off as a whole on one network: the usual
    // frames are those of VL 16, every 1 ms, which fit the schedule at 128 places.
    let mut entries: Vec<(u32, u16)> = (0..128).map(|k| (k * 1000, 0)).collect();
    entries.extend((0..4).map(|k| (k * 32_000 + 10_500, 1)));
    entries.sort_unstable();
    let t = table(&[(0x10, 1, 0x03), (0x20, 32, 0x03)], &entries);
    let mut raw = on_schedule(&t, DELAY);
    for r in &mut raw {
        r.stamps.drain(..3);
        r.ranges.drain(..3);
        // one frame of VL 32 is 30 us late on both
        let vl_32 = r.ranges.iter().position(|b| r.data[b.start + 5] == 0x20);
        r.stamps[vl_32.unwrap()] += 30_000;
    }
    let good = build_run(&t, raw.clone(), None);
    // off by 0.86 ms most of its frames have no slot at any of these places, off by whole ms they
    // have one at some
    for (c, by) in [
        (0, 860_000),
        (1, 860_000),
        (1, MS),
        (1, 3 * MS),
        (1, -3 * MS),
    ] {
        let mut raw = raw.clone();
        delay_vl(&mut raw[c], 0x20, by);
        let run = build_run(&t, raw, None);
        let what = format!("VL 32 of channel {c} off by {by} ns");
        assert_untouched(&run, &good, 1 - c, &what);
        // the frames that are off have their own slots and no part in the spread
        for (got, want) in placed(&run, c).iter().zip(placed(&good, c)) {
            assert_eq!((got.0, got.1, got.2), (want.0, want.1, want.2), "{what}");
            let vl_32 = t.entries[usize::from(got.0.1)].vl == 1;
            let off = got.3.zip(want.3).map(|(got, want)| got - want);
            // of two VLs that disagree the earlier one is the reference
            let want = if vl_32 { by.max(0) } else { (-by).max(0) };
            let off = off.expect("slots") - want;
            // the frame 30 us late tilts the line of `good` a little
            assert!(off.abs() < 10_000, "{what}: {got:?}, {off} ns");
        }
        let spread = run.channels[c].fit.expect("a fit").spread_ns;
        assert!(spread < 100_000, "{what}: spread {spread}");
    }
}

#[test]
fn copy_skew_of_one_vl_late_as_a_whole_keeps_its_slots() {
    // VL 16 (BAG 1 ms) is past half its BAG on one network; VL 32 shows when it is due
    let mut entries: Vec<(u32, u16)> = (0..128).map(|k| (k * 1000, 0)).collect();
    entries.extend((0..128).map(|k| (k * 1000 + 250, 1)));
    entries.extend((0..32).map(|k| (k * 4000 + 500, 2)));
    entries.sort_unstable();
    let vls = [(0x10, 1, 0x03), (0x20, 1, 0x03), (0x30, 4, 0x03)];
    let t = table(&vls, &entries);
    let raw = on_schedule(&t, DELAY);
    let good = build_run(&t, raw.clone(), None);
    for c in [0, 1] {
        let mut raw = raw.clone();
        delay_vl(&mut raw[c], 0x10, 800_000);
        let run = build_run(&t, raw, None);
        let what = format!("VL 16 of channel {c} late");
        assert_untouched(&run, &good, 1 - c, &what);
        assert_same_fit(&run.channels[c], &good.channels[c], &what);
        assert_eq!(run.count(WarningKind::Late), 4 * 128, "{what}");
        assert_eq!(run.count(WarningKind::CopySkew), 4 * 128, "{what}");
        assert_eq!(run.warnings.len(), 2 * 4 * 128, "{what}");
    }
}

#[test]
fn copy_skew_of_a_whole_channel_late_is_no_stray_copy() {
    let t = one_vl();
    for periods in [None, Some(4)] {
        let on_time = build_run(&t, on_schedule(&t, 0), periods);
        let run = build_run(&t, on_schedule(&t, 2 * MS), periods);
        assert_eq!(measured(&run), (512, 512, Some(2 * MS)));
        assert_eq!(run.warnings, skew_warnings(&run), "only `CopySkew`");
        assert_eq!(run.warnings.len(), 512);
        for c in 0..2 {
            assert_eq!(placed(&run, c), placed(&on_time, c), "channel {c}");
        }
    }
}

#[test]
fn copy_skew_stray_copy_of_two_pairs_leaves_both_channels_a_fit() {
    let t = one_vl();
    let mut raw = on_schedule(&t, DELAY);
    for r in &mut raw {
        r.stamps.truncate(2);
        r.ranges.truncate(2);
    }
    let good = build_run(&t, raw.clone(), None);
    for c in 0..2 {
        for k in 0..2 {
            let mut raw = raw.clone();
            raw[c].stamps[k] += 900_000;
            let run = build_run(&t, raw, None);
            let what = format!("frame {k} of channel {c}");
            assert!(run.channels.iter().all(|c| c.fit.is_some()), "{what}");
            assert_untouched(&run, &good, 1 - c, &what);
            let slots = |run: &Run| placed(run, c).into_iter().map(|p| (p.0, p.1, p.2));
            assert!(slots(&run).eq(slots(&good)), "{what}");
            // with two frames nothing tells which is out of time: the first is the reference
            let late = if k == 0 { vec![] } else { vec![Some(1)] };
            let marked: Vec<_> = marks(&run, c).iter().map(|m| m.1).collect();
            assert_eq!(marked, late, "{what}");
            assert_eq!(run.count(WarningKind::Late), late.len(), "{what}");
        }
    }
}

#[test]
fn copy_skew_without_the_clock_offsets_late_copy_keeps_its_slot_by_its_sn() {
    // its own stamp is nearest to the next slot
    let t = one_vl();
    let k = 2 * 128 + 7;
    let mut raw = on_schedule(&t, DELAY);
    for r in &mut raw {
        r.clock = None;
    }
    raw[1].stamps[k] += 900_000;
    let run = build_run(&t, raw, None);
    assert_eq!(run.copy_skew, CopySkew::NoClocks);
    assert_eq!(place(&run.channels[1], idx32(k)), (2, 7));
    assert_eq!(run.channels[1].frames[k].twin, Some(idx32(k)));
    assert_eq!(
        marks(&run, 1)
            .iter()
            .map(|m| (m.0, m.1))
            .collect::<Vec<_>>(),
        [(WarningKind::Late, Some(idx32(k)))]
    );
    assert_eq!(run.warnings.len(), 1);
}

/// VL 16 due at 0, 2 and 124 ms, VL 17 at 9.25 and 12.25 ms, on A and B; A lost the first copy of
/// 2 ms, B that of 0 ms. Returns the run without a fault and the one with the copies `late` of B
/// (by their place on B) `by` ns late.
fn without_first_pairs(late: &[usize], by: i64) -> (Run, Run) {
    let t = table(
        &[(0x10, 2, 0x03), (0x11, 2, 0x03)],
        &[(0, 0), (2000, 0), (9250, 1), (12_250, 1), (124_000, 0)],
    );
    let raw: Vec<RawChannel> = [(SRC_NET_A, 0, 1), (SRC_NET_B, DELAY, 0)]
        .map(|(src, t0, lost)| {
            let mut raw = frames_of(&t, 4, src, t0, 20.0, 1, |p, k| (p, k) != (0, lost));
            raw.clock = Some(clock(0));
            raw
        })
        .into();
    let good = build_run(&t, raw.clone(), None);
    let mut raw = raw;
    for &k in late {
        raw[1].stamps[k] += by;
    }
    (good, build_run(&t, raw, None))
}

#[test]
fn copy_skew_frame_without_a_pair_is_not_moved_by_the_pairs_of_another_vl() {
    // B's first two copies of VL 17 are late; its copy of 2 ms, of VL 16, is on time
    let (good, run) = without_first_pairs(&[1, 2], 5_800_000);
    assert_untouched(&run, &good, 0, "VL 17 of B late");
    assert_eq!(place(&run.channels[1], 0), place(&good.channels[1], 0));
}

#[test]
fn copy_skew_frame_without_a_pair_on_time_stays_where_it_is() {
    // B's first copy of 124 ms is late, the copy of 2 ms before it, of the same VL, is on time
    let (good, run) = without_first_pairs(&[3], 3_500_000);
    assert_untouched(&run, &good, 0, "VL 16 of B late");
    assert_eq!(place(&run.channels[1], 0), place(&good.channels[1], 0));
}

/// What [`few_on_b`] makes: the copies of B kept, the frames of A made later, the copy off.
#[derive(Clone, Copy)]
struct FewOnB {
    /// B has the copies up to this one and `off.0`.
    last: usize,
    /// The copies of A up to `last` are this much more late each, ns.
    per_frame: i64,
    /// The clocks of both ports run this fast, ppm.
    ppm: f64,
    /// Copy of B and how far it is off its time, ns.
    off: (usize, i64),
}

/// Four periods of [`one_vl`] on A and B, B [`DELAY`] after A, the offsets of both clocks known,
/// as `how` says.
fn few_on_b(how: &FewOnB) -> Vec<RawChannel> {
    let t = one_vl();
    let mut raw: Vec<RawChannel> = [(SRC_NET_A, 0), (SRC_NET_B, DELAY)]
        .map(|(src, t0)| {
            let mut raw = frames_of(&t, 4, src, t0, how.ppm, 1, all);
            raw.clock = Some(clock(0));
            raw
        })
        .into();
    for (n, s) in (0..).zip(&mut raw[0].stamps[..=how.last]) {
        *s += n * how.per_frame;
    }
    keep_only(&mut raw[1], |n| n <= how.last || n == how.off.0);
    raw[1].stamps[how.last + 1] += how.off.1;
    raw
}

/// Keeps the frames of `raw` whose place `keep` takes.
fn keep_only(raw: &mut RawChannel, keep: impl Fn(usize) -> bool) {
    let stamps = raw.stamps.iter().enumerate();
    raw.stamps = stamps.filter(|(n, _)| keep(*n)).map(|(_, s)| *s).collect();
    let ranges = raw.ranges.iter().enumerate();
    raw.ranges = ranges
        .filter(|(n, _)| keep(*n))
        .map(|(_, r)| r.clone())
        .collect();
}

/// Builds [`few_on_b`] with and without the copy off: A keeps its fit, slots, lateness and
/// warnings. Its twins may differ, as the copy off is matched by its own time.
fn assert_a_alone_with_few_on_b(how: &FewOnB) {
    let on_time = FewOnB {
        off: (how.off.0, 0),
        ..*how
    };
    let good = build_run(&one_vl(), few_on_b(&on_time), None);
    let run = build_run(&one_vl(), few_on_b(how), None);
    assert_a_alone(&run, &good);
}

/// A of `run` keeps the fit, slots, lateness and warnings it has in `good`.
fn assert_a_alone(run: &Run, good: &Run) {
    assert_eq!(run.channels[0].fit, good.channels[0].fit);
    let slots = |run: &Run| {
        let frames = run.channels[0].frames.iter();
        frames.map(|f| (f.slot, f.late_ns)).collect::<Vec<_>>()
    };
    assert_eq!(slots(run), slots(good));
    assert_eq!(marks(run, 0), marks(good, 0));
}

#[test]
fn copy_skew_is_not_told_beyond_the_reach_of_the_usual_frames() {
    // The usual frames, the first three, give no drift, and the clocks run 600 ppm fast: by them
    // the copy of A at 444 ms is 0.27 ms late, and its twin, 0.3 ms early, is on time.
    assert_a_alone_with_few_on_b(&FewOnB {
        last: 2,
        per_frame: 0,
        ppm: 600.0,
        off: (444, -300_000),
    });
}

#[test]
fn copy_skew_usual_frames_within_a_period_tell_no_drift() {
    // The usual frames, the first 101, put A's clock 900 ppm fast: by them the copy of A at
    // 220 ms is 0.2 ms early, and its twin, 0.26 ms late, is on time.
    assert_a_alone_with_few_on_b(&FewOnB {
        last: 100,
        per_frame: 900,
        ppm: 20.0,
        off: (220, 260_000),
    });
}

#[test]
fn copy_skew_usual_frames_within_a_period_are_trusted_only_as_far_as_any_drift_allows() {
    // The usual frames, the first 101, give no drift, and the clocks run 600 ppm fast: by them the
    // copy of A at 300 ms is 0.15 ms late, and its twin, 0.26 ms early, is on time.
    assert_a_alone_with_few_on_b(&FewOnB {
        last: 100,
        per_frame: 0,
        ppm: 600.0,
        off: (300, -260_000),
    });
}

#[test]
fn copy_skew_pair_is_not_judged_where_the_line_holds_for_one_copy_only() {
    // VL 16 is due every 1 ms, VL 32 at 10.5 ms of every 32 ms. B has the copies of VL 16 before
    // 100 ms, whose line holds within 62.5 ms of their mean, and that of VL 32 at 138.5 ms, 27 ms
    // early: on a slot VL 32 could have, as its slots are not certain. Its twin is beyond the
    // reach, so neither is moved.
    let mut entries: Vec<(u32, u16)> = (0..128).map(|k| (k * 1000, 0)).collect();
    entries.extend((0..4).map(|k| (k * 32_000 + 10_500, 1)));
    entries.sort_unstable();
    let t = table(&[(0x10, 1, 0x03), (0x20, 32, 0x03)], &entries);
    let build = |off: i64| {
        let mut raw = on_schedule(&t, DELAY);
        let b = &raw[1];
        let of_32 = |n: usize| b.data[b.ranges[n].start + 5] == 0x20;
        let n = b.stamps.len();
        let early = (0..n).find(|&k| of_32(k) && b.stamps[k] > PERIOD);
        let early = early.expect("VL 32 in the second period");
        let keep: Vec<bool> = (0..n)
            .map(|k| k == early || (!of_32(k) && b.stamps[k] < 100 * MS))
            .collect();
        raw[1].stamps[early] -= off;
        keep_only(&mut raw[1], |k| keep[k]);
        build_run(&t, raw, None)
    };
    assert_a_alone(&build(27 * MS), &build(0));
}

#[test]
fn copy_skew_frame_without_a_pair_beyond_the_reach_moves_with_the_copies_of_its_vl() {
    // VL 16 is due every 1 ms, VL 32 at 10.5 ms of every 32 ms. B has the copies of VL 16 before
    // 100 ms, whose line holds within 62.5 ms of their mean, and those of VL 32 at 74.5 and
    // 106.5 ms, both 30.3 ms late; A lost its copy of 106.5 ms. The copy of 74.5 ms is moved, and
    // the frame after it too: beyond the reach at its own time, it is on a slot at 106.5 ms.
    let mut entries: Vec<(u32, u16)> = (0..128).map(|k| (k * 1000, 0)).collect();
    entries.extend((0..4).map(|k| (k * 32_000 + 10_500, 1)));
    entries.sort_unstable();
    let t = table(&[(0x10, 1, 0x03), (0x20, 32, 0x03)], &entries);
    let mut raw = on_schedule(&t, DELAY);
    let of_32 = |r: &RawChannel, k: usize| r.data[r.ranges[k].start + 5] == 0x20;
    let late: Vec<usize> = (0..raw[1].stamps.len())
        .filter(|&k| of_32(&raw[1], k) && raw[1].stamps[k] > 70 * MS)
        .take(2)
        .collect();
    let keep: Vec<bool> = (0..raw[1].stamps.len())
        .map(|k| late.contains(&k) || (!of_32(&raw[1], k) && raw[1].stamps[k] < 100 * MS))
        .collect();
    for &k in &late {
        raw[1].stamps[k] += 30_300_000;
    }
    keep_only(&mut raw[1], |k| keep[k]);
    keep_only(&mut raw[0], |k| k != late[1]);
    let run = build_run(&t, raw, None);
    let b = &run.channels[1].frames;
    let of_vl_32 = |k: &usize| b[*k].vl == 0x20;
    let lates: Vec<Option<i64>> = (0..b.len())
        .filter(of_vl_32)
        .map(|k| b[k].late_ns)
        .collect();
    assert_eq!(lates, [Some(30_300_000); 2]);
}

#[test]
fn copy_skew_fitted_line_of_scattered_usual_frames_is_trusted_only_within_its_error() {
    // B has copies 0 to 3, 136 to 139 and 400; 136 and 138 are 110 us late on both networks. The
    // line of the usual frames tilts by some 400 ppm and they scatter 55 us about it: by it the
    // copy of A at 400 ms is 0.16 ms early, and its twin, 0.26 ms late, is on time.
    let build = |off: i64| {
        let mut raw = on_schedule(&one_vl(), DELAY);
        for r in &mut raw {
            r.stamps[136] += 110_000;
            r.stamps[138] += 110_000;
        }
        raw[1].stamps[400] += off;
        keep_only(&mut raw[1], |n| {
            n <= 3 || (136..=139).contains(&n) || n == 400
        });
        build_run(&one_vl(), raw, None)
    };
    assert_a_alone(&build(260_000), &build(0));
}

#[test]
fn copy_skew_frame_without_a_pair_on_a_slot_either_way_stays_where_it_is() {
    // B's copies 100 to 199 are 2 ms late but copy 150, whose copy on A was lost, is on time: it is
    // on a slot at its own time and at the time of the copies around it
    let mut raw = on_schedule(&one_vl(), DELAY);
    raw[0].stamps.remove(150);
    raw[0].ranges.remove(150);
    let good = build_run(&one_vl(), raw.clone(), None);
    for k in (100..200).filter(|&k| k != 150) {
        raw[1].stamps[k] += 2 * MS;
    }
    let run = build_run(&one_vl(), raw, None);
    assert_untouched(&run, &good, 0, "B late");
    // the first frame with the SN of copy 150; the late copies before it are after it on B
    let first_151 = |run: &Run| {
        let ch = &run.channels[1];
        let k = ch
            .frames
            .iter()
            .position(|f| f.sn == 151)
            .expect("copy 150");
        place(ch, idx32(k))
    };
    assert_eq!(first_151(&run), first_151(&good));
}

#[test]
fn copy_skew_frame_without_a_pair_off_by_whole_slots_is_placed_by_its_sn() {
    // B's copies from 400 on are 2 ms late, copy 450 too, whose copy on A was lost: it is on a
    // slot at its own time and at the time of the copies around it, and the SNs tell which
    let mut raw = on_schedule(&one_vl(), DELAY);
    raw[0].stamps.remove(450);
    raw[0].ranges.remove(450);
    let good = build_run(&one_vl(), raw.clone(), None);
    for s in &mut raw[1].stamps[400..] {
        *s += 2 * MS;
    }
    let run = build_run(&one_vl(), raw, None);
    assert_untouched(&run, &good, 0, "B late");
    let ch = &run.channels[1];
    assert_eq!(place(ch, 450), place(&good.channels[1], 450));
    // copy 400 moved the reference of B
    assert_eq!(ch.frames[450].late_ns, Some(0));
    let marked: Vec<_> = marks(&run, 1)
        .iter()
        .filter(|m| m.0 == WarningKind::Late)
        .map(|m| m.1)
        .collect();
    assert_eq!(marked, [Some(400)]);
}

#[test]
fn copy_skew_frame_without_a_pair_is_not_judged_by_the_pairs_of_another_vl() {
    // VL 16 is due every 1 ms, VL 32 at 10.5 ms of every 32 ms; A has no copy of VL 32, so its
    // slots are not certain. On B, the copies of VL 16 at 9 and 10 ms are 0.7 ms late and the copy
    // of VL 32 between them 0.3 ms early: the shift of the copies around it would put it on a slot
    // of VL 32 1 ms earlier.
    let mut entries: Vec<(u32, u16)> = (0..128).map(|k| (k * 1000, 0)).collect();
    entries.extend((0..4).map(|k| (k * 32_000 + 10_500, 1)));
    entries.sort_unstable();
    let t = table(&[(0x10, 1, 0x03), (0x20, 32, 0x03)], &entries);
    let mut raw = on_schedule(&t, DELAY);
    let vl_32: Vec<bool> = raw[0]
        .ranges
        .iter()
        .map(|b| raw[0].data[b.start + 5] == 0x20)
        .collect();
    let keep = |k: &usize| !vl_32[*k];
    raw[0].stamps = (0..vl_32.len())
        .filter(keep)
        .map(|k| raw[0].stamps[k])
        .collect();
    raw[0].ranges = (0..vl_32.len())
        .filter(keep)
        .map(|k| raw[0].ranges[k].clone())
        .collect();
    let good = build_run(&t, raw.clone(), None);
    for (k, by) in [(9, 700_000), (10, 700_000), (11, -300_000)] {
        raw[1].stamps[k] += by;
    }
    let run = build_run(&t, raw, None);
    assert_untouched(&run, &good, 0, "B off");
    // the early copy, now before the one of 10 ms, has its own slot
    let ch = &run.channels[1];
    assert_eq!(place(ch, 10), place(&good.channels[1], 11));
    let late = ch.frames[10].late_ns.expect("a slot");
    assert!((late + 300_000).abs() < 3_000, "{late}");
}
