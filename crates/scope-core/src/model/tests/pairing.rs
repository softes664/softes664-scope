// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
use super::super::work::Part;
use super::*;
use crate::fit::Line;

/// Every twin is the copy with the same VL and SN; returns the number of twins.
fn twins_are_copies(run: &Run) -> usize {
    let (a, b) = (&run.channels[0], &run.channels[1]);
    let mut n = 0;
    for f in &b.frames {
        if let Some(tw) = f.twin {
            let fa = &a.frames[tw as usize];
            assert_eq!(
                (fa.vl, fa.sn),
                (f.vl, f.sn),
                "twin of B frame at {}",
                f.t_ns
            );
            let (sa, sb) = (slot(a, tw), slot(b, a.frames[tw as usize].twin.unwrap()));
            assert_eq!((sa.period, sa.entry), (sb.period, sb.entry));
            n += 1;
        }
    }
    n
}

#[test]
fn model_a_starting_late_mid_run_pairs_no_other_sn_cycle() {
    // mid-run (SNs from 10), A's capture starts 1 period and 2 entries after B's (more
    // than half a period): B's first frames have no copy on A in their SN cycle, only one
    // cycle later, and must not be paired with it. (A, the reference, starts in the first
    // 8 ms of a period: later, the 8 ms pattern of this table gives its anchor no phase.)
    let t = two_vls(0x03);
    let a = frames_of(&t, 30, SRC_NET_A, 0, 0.0, 10, |p, k| {
        p >= 1 && !(p == 1 && k < 2)
    });
    let b = frames_of(&t, 30, SRC_NET_B, 30_000, 0.0, 10, all);
    let run = Run::build(meta(), Some(t), vec![a, b]);
    // A's copies before its capture started are left out
    assert_eq!(run.warnings, vec![]);
    assert_eq!(run.channels[1].ends.no_copy.len(), 48 + 2);
    assert_eq!(twins_are_copies(&run), 30 * 48 - 50);
    assert_invariant(&run);
}

#[test]
fn model_a_dead_for_the_first_sn_cycles_pairs_no_other_sn_cycle() {
    // A's link is dead for the first 20 of 40 periods (2.5 SN cycles of VL 16, more
    // than one of VL 32)
    for dead in [9, 16, 20] {
        let t = two_vls(0x03);
        let a = frames_of(&t, 40, SRC_NET_A, 0, 0.0, 0, |p, _| p >= dead);
        let b = frames_of(&t, 40, SRC_NET_B, 30_000, 0.0, 0, all);
        let run = Run::build(meta(), Some(t), vec![a, b]);
        let n = usize::try_from(dead).unwrap() * 48;
        assert_eq!(run.warnings, vec![], "dead {dead}");
        assert_eq!(run.channels[1].ends.no_copy.len(), n, "dead {dead}");
        assert_eq!(twins_are_copies(&run), 40 * 48 - n, "dead {dead}");
    }
}

#[test]
fn model_b_captured_apart_from_a_is_phase_ambiguous() {
    // A captured periods 0-2 only, B periods 20-22 only: B's SNs come round on A, but
    // seconds away (other SN cycles): no pair, no phase
    let t = two_vls(0x03);
    let a = frames_of(&t, 23, SRC_NET_A, 0, 0.0, 0, |p, _| p < 3);
    let b = frames_of(&t, 23, SRC_NET_B, 30_000, 0.0, 0, |p, _| p >= 20);
    let run = Run::build(meta(), Some(t), vec![a, b]);
    assert_eq!(
        run.count(WarningKind::PhaseAmbiguous),
        1,
        "{:?}",
        run.warnings
    );
    assert_eq!(run.channels[1].twins, None);
    assert_eq!(run.count(WarningKind::CopyMissing), 0);
}

#[test]
fn model_implausible_periods_do_not_allocate_and_are_unknown() {
    let t = two_vls(0x01);
    // more periods than MAX_SLOTS slots (a corrupt console line): not used, and said so
    let limit = fit::period_limit(&[(96, 48)]);
    assert_eq!(limit, u32::try_from(fit::MAX_SLOTS / 48).unwrap() + 2);
    for periods in [limit + 1, u32::MAX] {
        let raw = frames_of(&t, 2, SRC_NET_A, 0, 0.0, 0, all);
        let m = Meta {
            periods: Some(periods),
            ..meta()
        };
        let run = Run::build(m, Some(t.clone()), vec![raw]);
        assert_eq!(
            run.warnings,
            vec![Warning::run(WarningKind::PeriodsDropped { periods, limit })]
        );
        let slots: usize = run.channels[0].vls.iter().map(|r| r.slots.len()).sum();
        assert_eq!(slots, 2 * 48);
    }
    // one frame stamped a year late: unmatched, the slots stay bounded
    let mut raw = frames_of(&t, 2, SRC_NET_A, 0, 0.0, 0, all);
    raw.push(365 * 86_400 * 1_000_000_000, &frame(0x10, SRC_NET_A, 64));
    let run = Run::build(meta(), Some(t), vec![raw]);
    assert_eq!(run.count(WarningKind::Unmatched), 1);
    let slots: usize = run.channels[0].vls.iter().map(|r| r.slots.len()).sum();
    assert!(slots <= 16 * 97 + 2 * 48, "{slots}");
}

#[test]
fn model_a_table_with_slots_of_a_vl_at_one_time_and_frames_far_apart_overflows_nothing() {
    // a corrupt table: 256 slots of one VL at the same time; two frames 4e16 ns apart
    let t = table(&[(0x10, 4, 0x01)], &[(0, 0); 256]);
    let mut raw = RawChannel::new("eth0", None);
    raw.push(0, &frame(0x10, SRC_NET_A, 1));
    raw.push(40_000_000_000_000_000, &frame(0x10, SRC_NET_A, 2));
    let run = Run::build(meta(), Some(t), vec![raw]);
    assert_eq!(run.channels[0].frames.len(), 2);
}

#[test]
fn model_stamps_near_i64_max_are_dropped_with_a_warning() {
    // stamps near i64::MAX (a corrupt pcapng): slot times would overflow; the frames are
    // left out and said so, no panic, no wrapped times
    let t = two_vls(0x01);
    let mut raw = RawChannel::new("eth0", None);
    raw.push(i64::MAX - 5 * MS, &frame(0x10, SRC_NET_A, 1));
    raw.push(i64::MAX - MS, &frame(0x10, SRC_NET_A, 2));
    let run = Run::build(meta(), Some(t.clone()), vec![raw]);
    assert_eq!(run.channels[0].frames.len(), 0);
    assert_eq!(run.count(WarningKind::StampsDropped { n: 2 }), 1);
    // mixed with a plausible capture: the rest of it is kept and fitted
    let mut raw = frames_of(&t, 2, SRC_NET_A, 0, 0.0, 0, all);
    raw.push(i64::MAX - MS, &frame(0x10, SRC_NET_A, 64));
    raw.push(i64::MIN + MS, &frame(0x10, SRC_NET_A, 65));
    let run = Run::build(meta(), Some(t), vec![raw]);
    let ch = &run.channels[0];
    assert_eq!(ch.frames.len(), 2 * 48);
    assert!(ch.frames.iter().all(|f| f.slot.is_some()));
    assert_eq!(
        run.warnings,
        vec![Warning::run(WarningKind::StampsDropped { n: 2 })]
    );
    assert_invariant(&run);
}

#[test]
fn model_slot_times_saturate_instead_of_wrapping() {
    let mut part = Part::new(0..0, &[]);
    part.y_ref = MAX_STAMP_NS;
    let line = Line { a: 0.0, b: 1.0 };
    assert_eq!(part.abs(line.at(fit::f(i64::MAX))), i64::MAX);
    part.y_ref = MIN_STAMP_NS;
    assert_eq!(part.abs(line.at(fit::f(i64::MIN))), i64::MIN);
}

#[test]
fn model_idle_channel_without_scheduled_vls_has_no_warnings() {
    // the table schedules nothing on B: an idle B gets no NoFit and no PhaseAmbiguous
    let t = two_vls(0x01);
    let a = frames_of(&t, 2, SRC_NET_A, 0, 0.0, 0, all);
    let run = Run::build(
        meta(),
        Some(t),
        vec![a, RawChannel::new("port2", Some(Net::B))],
    );
    assert_eq!(run.warnings, vec![]);
    assert_eq!(run.channels[1].fit, None);
}

#[test]
fn model_meta_and_warning_from_console() {
    let c = crate::console::parse(
        "es_tx_run: run tpm=0x00000bb8 speed=0x00000064 periods=0x00000028\n\
         es_tx_run: net net=0x00000000 late_max=0x0000001d lb=0x00000249\n\
         es_tx_run: net net=0x00000001 late_max=0x00000000 lb=0x00000072\n",
    );
    let m = Meta::from_console(&c);
    assert_eq!(m.tpm, Some(3000));
    assert_eq!(m.speed_mbps, Some(100));
    assert_eq!(m.periods, Some(40));
    assert_eq!(
        (m.lb_ns(Net::A), m.late_max_ns(Net::A)),
        (Some(195_000), Some(9_666))
    );
    assert_eq!(
        (m.lb_ns(Net::B), m.late_max_ns(Net::B)),
        (Some(38_000), Some(0))
    );
    assert_eq!(m.lb_source, Some(LbSource::Console));
    assert_eq!(Warning::console(&c), None);

    let bad = crate::console::parse("es_tx_run: run tpm=0x00000000 speed=0x00000064\n");
    assert_eq!(
        Warning::console(&bad),
        Some(Warning::run(WarningKind::ConsoleUnusable))
    );
    let m = Meta::from_console(&bad);
    assert_eq!((m.tpm, m.lb_a_ns, m.speed_mbps), (None, None, Some(100)));
}

/// Warnings of `run` as `(kind, channel) -> count`.
fn kinds_of(run: &Run) -> std::collections::BTreeMap<(String, Option<usize>), usize> {
    let mut out = std::collections::BTreeMap::new();
    for w in &run.warnings {
        *out.entry((format!("{:?}", w.kind), w.channel)).or_default() += 1;
    }
    out
}

#[test]
fn model_b_clock_behind_and_b_late_keeps_a_the_reference() {
    // the port clocks are not synchronised: B's clock behind A's by more than the real gap
    // between the capture starts must not make B the reference; A is (it has a schedule)
    for (off, late) in [(-30 * MS, 3), (-2 * MS, 1), (-10 * MS, 2), (-100 * MS, 20)] {
        for periods in [None, Some(10)] {
            let t = two_vls(0x03);
            let m = Meta { periods, ..meta() };
            let a = frames_of(&t, 10, SRC_NET_A, 0, 0.0, 10, all);
            let b = frames_of(&t, 10, SRC_NET_B, off, 0.0, 10, move |p, k| {
                p > 0 || k >= late
            });
            let run = Run::build(m, Some(t), vec![a, b]);
            // without the period count they lie before its first frame and are left out
            let reported = periods.map(|_| (("CopyMissing".to_string(), Some(1)), late));
            let want: std::collections::BTreeMap<_, _> = reported.into_iter().collect();
            assert_eq!(kinds_of(&run), want, "off {off} late {late} {periods:?}");
            let left_out = if periods.is_some() { 0 } else { late };
            assert_eq!(run.channels[0].ends.no_copy.len(), left_out);
            assert_invariant(&run);
        }
    }
}

#[test]
fn model_b_starting_first_with_a_clock_behind_moves_the_run_start_back() {
    // mirror: B's capture really starts first, A's clock is behind; A stays the reference
    // and the run starts at B's first frame in schedule terms: B's leading frames are
    // matched, their copies missing on A. (Not 3 entries late: A's first frame would then
    // start an 8 ms block, and the 8 ms pattern of this table gives its anchor no phase.)
    for (off, late) in [(-30 * MS, 2), (-2 * MS, 1), (-10 * MS, 2), (-100 * MS, 1)] {
        for periods in [None, Some(10)] {
            let t = two_vls(0x03);
            let m = Meta { periods, ..meta() };
            let a = frames_of(&t, 10, SRC_NET_A, off, 0.0, 10, move |p, k| {
                p > 0 || k >= late
            });
            let b = frames_of(&t, 10, SRC_NET_B, 0, 0.0, 10, all);
            let run = Run::build(m, Some(t), vec![a, b]);
            // without the period count they lie before its first frame and are left out
            let reported = periods.map(|_| (("CopyMissing".to_string(), Some(0)), late));
            let want: std::collections::BTreeMap<_, _> = reported.into_iter().collect();
            assert_eq!(kinds_of(&run), want, "off {off} late {late} {periods:?}");
            let left_out = if periods.is_some() { 0 } else { late };
            assert_eq!(run.channels[1].ends.no_copy.len(), left_out);
            assert!(run.channels[1].frames.iter().all(|f| f.slot.is_some()));
            // B's first frame is in the run's first slot
            let first = slot(&run.channels[1], 0);
            let start = run.channels[1]
                .vls
                .iter()
                .filter_map(|r| r.slots.first())
                .min_by_key(|s| s.t_ns);
            assert_eq!(Some(first), start.copied());
            assert_eq!(twins_are_copies(&run), 10 * 48 - late);
            assert_invariant(&run);
        }
    }
}

#[test]
fn model_single_earliest_b_frame_keeps_a_the_reference() {
    // B's capture holds one frame, stamped before all of A's (B's capture started first, or
    // B's clock is ahead): A has a schedule and stays the reference, healthy, not
    // phase-ambiguous
    for (a_from, b_off) in [(1, 0), (0, -30 * MS)] {
        let t = two_vls(0x03);
        let m = meta();
        let a = frames_of(&t, 10, SRC_NET_A, 0, 0.0, 10, move |p, k| {
            p > 0 || k >= a_from
        });
        let b = frames_of(&t, 10, SRC_NET_B, b_off, 0.0, 10, |p, k| p == 0 && k == 0);
        let run = Run::build(m, Some(t), vec![a, b]);
        let ws = kinds_of(&run);
        assert!(ws.keys().all(|(_, c)| *c == Some(1)), "{a_from}: {ws:?}");
        assert!(run.channels[0].frames.iter().all(|f| f.slot.is_some()));
        assert!(run.channels[0].fit.is_some());
        assert_eq!(run.channels[0].frames[0].t_ns, 0, "{a_from}");
        assert_invariant(&run);
    }
}

#[test]
fn model_sparse_a_does_not_phase_a_complete_b() {
    // A holds only 2-3 frames of a near-dead link: its anchor has no unique phase, so A has
    // no schedule of its own and B (complete) is the reference; B stays healthy, the rest of
    // A is CopyMissing with the period count. VL 48 once a period: the table does not repeat within
    // the period.
    let mut e: Vec<(u32, u16)> = (0..32).map(|k| (k * 4000, 0)).collect();
    e.extend((0..16).map(|k| (1000 + k * 8000, 1)));
    e.push((50_500, 2));
    e.sort_unstable();
    for (pa, ks) in [(3u32, 5usize..8usize), (0, 10..12)] {
        for periods in [None, Some(10)] {
            let t = table(&[(0x10, 4, 0x03), (0x20, 8, 0x03), (0x30, 128, 0x03)], &e);
            let n = ks.len();
            let keep = ks.clone();
            let a = frames_of(&t, 10, SRC_NET_A, 0, 0.0, 10, move |p, k| {
                p == pa && keep.contains(&k)
            });
            let b = frames_of(&t, 10, SRC_NET_B, 30 * MS, 0.0, 10, all);
            let run = Run::build(Meta { periods, ..meta() }, Some(t), vec![a, b]);
            // unknown periods: A's slots run to the reference's (B's) last period too, and the
            // copies before A's first frame and after its last one are left out
            let lost = 10 * 49 - n;
            let reported = periods.map(|_| (("CopyMissing".to_string(), Some(0)), lost));
            let want: std::collections::BTreeMap<_, _> = reported.into_iter().collect();
            let left_out = if periods.is_some() { 0 } else { lost };
            assert_eq!(run.channels[1].ends.no_copy.len(), left_out);
            assert_eq!(kinds_of(&run), want, "A p{pa} n{n} {periods:?}");
            assert!(run.channels[0].frames.iter().all(|f| f.slot.is_some()));
            assert!(run.channels[1].frames.iter().all(|f| f.slot.is_some()));
            assert_eq!(twins_are_copies(&run), n, "A p{pa} n{n} {periods:?}");
            assert_invariant(&run);
        }
    }
}

#[test]
fn model_a_with_few_frames_each_period_does_not_phase_a_complete_b() {
    // A keeps five VL 16 frames a period (their anchor fits many phases), B is complete:
    // A's matches over all periods add up to more than a period's slots, but no single
    // period pins its phase, so B is the reference and stays healthy
    let mut e: Vec<(u32, u16)> = (0..32).map(|k| (k * 4000, 0)).collect();
    e.extend((0..16).map(|k| (1000 + k * 8000, 1)));
    e.push((50_500, 2));
    e.sort_unstable();
    let t = table(&[(0x10, 4, 0x03), (0x20, 8, 0x03), (0x30, 128, 0x03)], &e);
    let keep: Vec<usize> = t
        .tx_entries()
        .enumerate()
        .filter(|(_, (_, en))| en.vl == 0)
        .map(|(k, _)| k)
        .take(5)
        .collect();
    let a = frames_of(&t, 10, SRC_NET_A, 0, 0.0, 10, move |_, k| keep.contains(&k));
    let b = frames_of(&t, 10, SRC_NET_B, 30 * MS, 0.0, 10, all);
    let run = Run::build(
        Meta {
            periods: Some(10),
            ..meta()
        },
        Some(t),
        vec![a, b],
    );
    let ws = kinds_of(&run);
    assert!(ws.keys().all(|(_, c)| *c == Some(0)), "{ws:?}");
    assert_eq!(run.origin_channel, Some(1));
    assert!(run.channels[1].frames.iter().all(|f| f.slot.is_some()));
    assert_invariant(&run);
}

#[test]
fn model_origin_channel_is_the_reference_with_a_fit() {
    let t = two_vls(0x03);
    // A complete: A's first slot is time 0
    let a = frames_of(&t, 3, SRC_NET_A, 0, 0.0, 10, all);
    let b = frames_of(&t, 3, SRC_NET_B, 30 * MS, 0.0, 10, all);
    let run = Run::build(meta(), Some(t.clone()), vec![a, b]);
    assert_eq!(run.origin_channel, Some(0));
    // A holds one frame (no fit), B complete: B is the reference, its first slot is time 0
    let a = frames_of(&t, 3, SRC_NET_A, 0, 0.0, 10, |p, k| p == 1 && k == 3);
    let b = frames_of(&t, 3, SRC_NET_B, 30 * MS, 0.0, 10, all);
    let run = Run::build(meta(), Some(t.clone()), vec![a, b]);
    assert!(run.channels[0].fit.is_none());
    assert!(run.channels[1].fit.is_some());
    assert_eq!(run.origin_channel, Some(1));
    let first_b = run.channels[1].vls.iter().filter_map(|r| r.slots.first());
    assert_eq!(first_b.map(|s| s.t_ns).min(), Some(0));
    // no table: the first frame
    let a = frames_of(&t, 1, SRC_NET_A, 0, 0.0, 10, all);
    let run = Run::build(meta(), None, vec![a]);
    assert_eq!(run.origin_channel, None);
}

#[test]
fn model_uneven_schedule_pairs_no_other_sn_cycle() {
    // one VL, BAG 1 ms, 32 slots at 0-31 ms of the 128 ms period: 255 frames take 927 ms
    // from slot 0 (1020 ms on average). The port clocks 450 ms apart (less than half of
    // 927 ms); captures disjoint in time: the copies on A are all from other SN cycles
    let e: Vec<(u32, u16)> = (0..32).map(|k| (k * 1000, 0)).collect();
    let t = table(&[(0x10, 1, 0x03)], &e);
    for (a_p, b_p) in [(8..12, 0..4), (10..14, 0..6)] {
        let a = frames_of(&t, 16, SRC_NET_A, 0, 0.0, 0, |p, _| a_p.contains(&p));
        let b = frames_of(&t, 16, SRC_NET_B, 450 * MS, 0.0, 0, |p, _| b_p.contains(&p));
        let run = Run::build(meta(), Some(t.clone()), vec![a, b]);
        let kinds: Vec<WarningKind> = run.warnings.iter().map(|w| w.kind).collect();
        assert_eq!(kinds, vec![WarningKind::PhaseAmbiguous], "{a_p:?} {b_p:?}");
        assert_eq!(run.channels[1].twins, None);
    }
    // captured together: every frame twinned with its own copy 450 ms away
    let a = frames_of(&t, 16, SRC_NET_A, 0, 0.0, 0, all);
    let b = frames_of(&t, 16, SRC_NET_B, 450 * MS, 0.0, 0, all);
    let run = Run::build(meta(), Some(t), vec![a, b]);
    assert_eq!(run.warnings, vec![]);
    assert_eq!(twins_are_copies(&run), 16 * 32);
}

#[test]
fn model_twins_pair_with_the_reference_channel() {
    // interfaces [empty A, healthy A, B]: the healthy A is the reference; B is phased and
    // paired with it, not with the empty A
    let t = two_vls(0x03);
    let empty = RawChannel::new("eth2", Some(Net::A));
    let a = frames_of(&t, 3, SRC_NET_A, 0, 0.0, 10, all);
    // B misses one frame (period 1, entry 5)
    let b = frames_of(&t, 3, SRC_NET_B, 30 * MS, 0.0, 10, |p, k| {
        !(p == 1 && k == 5)
    });
    let run = Run::build(meta(), Some(t), vec![empty, a, b]);
    assert_eq!(run.channels.len(), 3);
    let (ha, hb) = (&run.channels[1], &run.channels[2]);
    assert_eq!((ha.net, hb.net), (Net::A, Net::B));
    assert_eq!(hb.twins, Some(1));
    assert_eq!(ha.twins, Some(2));
    assert_eq!(run.channels[0].twins, None);
    let twinned = hb.frames.iter().filter(|f| f.twin.is_some()).count();
    assert_eq!(twinned, 3 * 48 - 1);
    for f in &hb.frames {
        let fa = &ha.frames[f.twin.unwrap() as usize];
        assert_eq!((fa.vl, fa.sn), (f.vl, f.sn));
    }
    let on_b: Vec<WarningKind> = run
        .warnings
        .iter()
        .filter(|w| w.channel == Some(2))
        .map(|w| w.kind)
        .collect();
    assert_eq!(on_b, vec![WarningKind::CopyMissing]);
    let cm = run
        .warnings
        .iter()
        .find(|w| w.kind == WarningKind::CopyMissing)
        .unwrap();
    assert_eq!(cm.other.map(|o| o.0), Some(1));
}

#[test]
fn model_twins_with_two_channels_on_the_other_network_index_one() {
    // [A, B1, B2], B2 misses one frame: every A frame's twin is the frame of its schedule
    // position on the one channel `twins` names; no A frame resolves to another B frame
    let t = two_vls(0x03);
    let a = frames_of(&t, 3, SRC_NET_A, 0, 0.0, 10, all);
    let b1 = frames_of(&t, 3, SRC_NET_B, 30 * MS, 0.0, 10, all);
    let b2 = frames_of(&t, 3, SRC_NET_B, 40 * MS, 0.0, 10, |p, k| {
        !(p == 1 && k == 5)
    });
    let run = Run::build(meta(), Some(t), vec![a, b1, b2]);
    assert_eq!(run.channels.len(), 3);
    let a = &run.channels[0];
    let o = a.twins.expect("A has twins");
    let b = &run.channels[o];
    assert_eq!(b.twins, Some(0));
    let mut twinned = 0;
    for (i, f) in a.frames.iter().enumerate() {
        let Some(tw) = f.twin else { continue };
        twinned += 1;
        let fb = &b.frames[tw as usize];
        assert_eq!((fb.vl, fb.sn), (f.vl, f.sn), "A frame {i}");
        let (sa, sb) = (slot(a, idx32(i)), slot(b, tw));
        assert_eq!((sa.period, sa.entry), (sb.period, sb.entry), "A frame {i}");
        assert_eq!(fb.twin, Some(idx32(i)));
    }
    assert_eq!(twinned, 3 * 48);
    // the other B channel: no twins, its missing frame is Missing (not CopyMissing)
    let other = 3 - o;
    assert_eq!(run.channels[other].twins, None);
    assert!(run.channels[other].frames.iter().all(|f| f.twin.is_none()));
    assert_eq!(run.count(WarningKind::CopyMissing), 0);
    assert_eq!(run.count(WarningKind::Missing), usize::from(other == 2));
}

#[test]
fn model_empty_scheduled_interface_shows_its_slots_missing() {
    // healthy A and a B interface without a frame, 40 known periods: B gets the run's
    // slots, every one a missing copy of A's frame (as a link that dies mid-run)
    let t = two_vls(0x03);
    let a = frames_of(&t, 40, SRC_NET_A, 0, 0.0, 0, all);
    let m = Meta {
        periods: Some(40),
        ..meta()
    };
    let empty = RawChannel::new("port2", Some(Net::B));
    let run = Run::build(m, Some(t), vec![a, empty]);
    let (a, b) = (&run.channels[0], &run.channels[1]);
    let slots = |ch: &Channel| ch.vls.iter().map(|r| r.slots.len()).sum::<usize>();
    assert_eq!(slots(a), 40 * 48);
    assert_eq!(slots(b), 40 * 48);
    assert_eq!(run.count(WarningKind::CopyMissing), 40 * 48);
    assert_eq!(run.count(WarningKind::Missing), 0);
    assert_eq!(run.count(WarningKind::NoFit), 1);
    assert!(run.warnings.iter().all(|w| w.channel == Some(1)));
    // B's slots are on A's schedule (B has no clock of its own)
    for (ra, rb) in a.vls.iter().zip(&b.vls) {
        for (sa, sb) in ra.slots.iter().zip(&rb.slots) {
            assert_eq!(
                (sa.t_ns, sa.period, sa.entry),
                (sb.t_ns, sb.period, sb.entry)
            );
        }
    }
    assert_eq!((a.twins, b.twins), (Some(1), Some(0)));
    // an A frame lost on B points at B's empty slot
    let cm = run
        .warnings
        .iter()
        .find(|w| w.kind == WarningKind::CopyMissing)
        .unwrap();
    assert_eq!(cm.other.map(|o| o.0), Some(0));
    // without known periods: B's slots end with A's
    let t = two_vls(0x03);
    let a = frames_of(&t, 40, SRC_NET_A, 0, 0.0, 0, all);
    let empty = RawChannel::new("port2", Some(Net::B));
    let run = Run::build(meta(), Some(t), vec![a, empty]);
    assert_eq!(slots(&run.channels[1]), slots(&run.channels[0]));
    assert_eq!(run.count(WarningKind::CopyMissing), 40 * 48);
}

#[test]
fn model_implausible_lb_and_late_max_are_unknown() {
    let t = two_vls(0x01);
    for bad in [i64::MAX, i64::MIN, MAX_LIMIT_NS + 1, -MAX_LIMIT_NS - 1] {
        let m = Meta {
            lb_a_ns: Some(bad),
            late_max_b_ns: Some(bad),
            late_max_a_ns: Some(9_666),
            ..meta()
        };
        let raw = frames_of(&t, 2, SRC_NET_A, 0, 0.0, 0, all);
        let run = Run::build(m, Some(t.clone()), vec![raw]);
        assert_eq!(
            run.warnings,
            vec![Warning::run(WarningKind::LimitsImplausible)]
        );
        assert_eq!(run.meta.lb_a_ns, None);
        assert_eq!(run.meta.late_max_b_ns, None);
        assert_eq!(run.meta.late_max_a_ns, Some(9_666));
        assert_eq!(run.meta.lb_b_ns, Some(195_000));
    }
    // the edges are kept
    let m = Meta {
        lb_a_ns: Some(MAX_LIMIT_NS),
        late_max_a_ns: Some(-MAX_LIMIT_NS),
        ..meta()
    };
    let run = Run::build(m, Some(t), vec![]);
    assert_eq!(run.count(WarningKind::LimitsImplausible), 0);
    assert_eq!(run.meta.lb_a_ns, Some(MAX_LIMIT_NS));
}
