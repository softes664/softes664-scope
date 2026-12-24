// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
use super::*;

#[test]
fn model_clean_run_all_matched() {
    let t = two_vls(0x01);
    let raw = frames_of(&t, 4, SRC_NET_A, 5 * MS, 0.0, 0, all);
    let run = Run::build(meta(), Some(t), vec![raw]);
    let ch = &run.channels[0];
    assert_eq!(ch.frames.len(), 4 * 48);
    assert!(ch.frames.iter().all(|f| f.slot.is_some()));
    assert_eq!(run.warnings, vec![]);
    let fit = ch.fit.unwrap();
    assert_eq!((fit.entry, fit.spread_ns), (0, 0));
    assert_eq!(fit.offset_ns, 5 * MS);
    assert!(fit.drift_ppm.abs() < 1e-6);
    assert_eq!(ch.frames[0].t_ns, 0);
    assert_eq!(ch.frames[0].wire_ns, Some(6720));
    assert_invariant(&run);
}

#[test]
fn model_missing_frame_leaves_its_slot_empty() {
    let t = two_vls(0x01);
    let raw = frames_of(&t, 4, SRC_NET_A, 0, 0.0, 0, |p, k| !(p == 2 && k == 5));
    let run = Run::build(meta(), Some(t), vec![raw]);
    let ch = &run.channels[0];
    assert!(ch.frames.iter().all(|f| f.slot.is_some()));
    let empty = empty_slots(ch);
    assert_eq!(empty.len(), 1);
    assert_eq!(empty[0].period, 2);
    assert_eq!(run.count(WarningKind::Missing), 1);
    let w = run.warnings[0];
    assert_eq!(
        (w.net, w.t_ns, w.frame),
        (Some(Net::A), empty[0].t_ns, None)
    );
    assert_invariant(&run);
}

#[test]
fn model_extra_frame_is_unmatched() {
    let t = two_vls(0x01);
    let mut raw = frames_of(&t, 4, SRC_NET_A, 0, 0.0, 0, all);
    raw.push(PERIOD + 10_000, &frame(0x10, SRC_NET_A, 77));
    let run = Run::build(meta(), Some(t), vec![raw]);
    let ch = &run.channels[0];
    let unmatched: Vec<_> = ch.frames.iter().filter(|f| f.slot.is_none()).collect();
    assert_eq!(unmatched.len(), 1);
    assert_eq!(unmatched[0].sn, 77);
    assert_eq!(unmatched[0].late_ns, None);
    let empty = empty_slots(ch);
    assert!(empty.is_empty(), "{empty:?}");
    assert_eq!(run.count(WarningKind::Unmatched), 1);
    // SN 77 between VL 16's SNs 32 and 33: outside the window, and so is 33 after it
    assert_eq!(run.count(WarningKind::SnRejected { psn: 32 }), 1);
    assert_eq!(run.count(WarningKind::SnRejected { psn: 77 }), 1);
    assert_eq!(run.warnings.len(), 3);
    assert_invariant(&run);
}

#[test]
fn model_sn_wrap_with_twins() {
    // 10 periods: VL 16 sends 320 frames, SN 0..255, then 1..
    let t = two_vls(0x03);
    let a = frames_of(&t, 10, SRC_NET_A, 0, 0.0, 0, all);
    let b = frames_of(&t, 10, SRC_NET_B, 3 * MS, 0.0, 0, all);
    let run = Run::build(meta(), Some(t), vec![a, b]);
    let a = &run.channels[0];
    let row = a.vls.iter().find(|r| r.vl_id == 0x10).unwrap();
    let sns: Vec<u8> = row
        .frames
        .iter()
        .map(|&i| a.frames[i as usize].sn)
        .collect();
    assert_eq!(sns.len(), 320);
    assert_eq!((sns[255], sns[256], sns[257]), (255, 1, 2));
    for ch in &run.channels {
        assert!(ch.frames.iter().all(|f| f.slot.is_some()));
        assert!(
            ch.frames
                .iter()
                .enumerate()
                .all(|(i, f)| f.twin == Some(u32::try_from(i).unwrap()))
        );
    }
    assert_eq!(run.warnings, vec![]);
}

#[test]
fn model_fewer_than_two_frames_no_fit() {
    let t = two_vls(0x01);
    let raw = frames_of(&t, 1, SRC_NET_A, 7 * MS, 0.0, 0, |p, k| p == 0 && k == 1);
    let run = Run::build(meta(), Some(t), vec![raw]);
    let ch = &run.channels[0];
    assert_eq!(ch.frames.len(), 1);
    assert_eq!(ch.fit, None);
    assert_eq!(run.count(WarningKind::NoFit), 1);
    assert_eq!(ch.frames[0].t_ns, 0);
    assert_eq!(ch.frames[0].late_ns, Some(0));
    let s = slot(ch, 0);
    assert_eq!((s.t_ns, s.period, s.entry), (0, 0, 1));
    assert_invariant(&run);

    let run = Run::build(
        meta(),
        Some(two_vls(0x01)),
        vec![RawChannel::new("eth0", Some(Net::A))],
    );
    assert_eq!(run.channels[0].fit, None);
    assert_eq!(run.count(WarningKind::NoFit), 1);
}

#[test]
fn model_frame_later_than_the_allowed_jitter_with_its_own_sn() {
    let t = two_vls(0x01);
    let mut raw = frames_of(&t, 4, SRC_NET_A, 0, 0.0, 0, |p, k| !(p == 2 && k == 11));
    // the frame of period 2, entry 11 (VL 16 at 28 ms) 300 us late
    raw.push(2 * PERIOD + 28 * MS + 300_000, &frame(0x10, SRC_NET_A, 71));
    let run = Run::build(meta(), Some(t), vec![raw]);
    assert_eq!(run.warnings.len(), 1, "{:?}", run.warnings);
    let w = &run.warnings[0];
    assert_eq!(w.kind, WarningKind::Late);
    let f = &run.channels[0].frames[w.frame.unwrap() as usize];
    assert_eq!((f.sn, w.t_ns), (71, f.t_ns));
    assert!(f.late_ns > run.allowed_jitter_ns(Net::A), "{:?}", f.late_ns);
    assert_invariant(&run);
}

#[test]
fn model_frame_later_than_the_allowed_jitter() {
    let t = two_vls(0x01);
    let mut raw = frames_of(&t, 4, SRC_NET_A, 0, 0.0, 0, |p, k| !(p == 2 && k == 11));
    // the frame of period 2, entry 11 (VL 16 at 28 ms) 300 us late
    raw.push(2 * PERIOD + 28 * MS + 300_000, &frame(0x10, SRC_NET_A, 200));
    let run = Run::build(meta(), Some(t), vec![raw]);
    let ch = &run.channels[0];
    assert!(ch.frames.iter().all(|f| f.slot.is_some()));
    let late: Vec<_> = run
        .warnings
        .iter()
        .filter(|w| w.kind == WarningKind::Late)
        .collect();
    assert_eq!(late.len(), 1);
    let f = &ch.frames[late[0].frame.unwrap() as usize];
    assert_eq!(f.sn, 200);
    assert!(f.late_ns > run.allowed_jitter_ns(Net::A), "{:?}", f.late_ns);
    assert_eq!(late[0].t_ns, f.t_ns);
    // SN 200 in the slot of SN 71: outside the window, and so is 72 after it
    assert_eq!(run.count(WarningKind::SnRejected { psn: 70 }), 1);
    assert_eq!(run.count(WarningKind::SnRejected { psn: 200 }), 1);
    assert_eq!(run.warnings.len(), 3);
    assert_invariant(&run);
}

#[test]
fn model_drift_50_ppm_over_10_minutes_bag_1ms() {
    let e: Vec<(u32, u16)> = (0..128).map(|k| (k * 1000, 0)).collect();
    let t = table(&[(0x30, 1, 0x01)], &e);
    let periods = 4688; // 600 s
    let raw = frames_of(&t, periods, SRC_NET_A, 0, 50.0, 0, all);
    let run = Run::build(
        Meta {
            periods: Some(periods),
            ..meta()
        },
        Some(t),
        vec![raw],
    );
    let ch = &run.channels[0];
    assert_eq!(ch.frames.len(), 128 * 4688);
    assert!(ch.frames.iter().all(|f| f.slot.is_some()));
    assert_eq!(run.warnings, vec![]);
    let fit = ch.fit.unwrap();
    assert!((fit.drift_ppm - 50.0).abs() < 0.01, "{}", fit.drift_ppm);
    assert!(fit.spread_ns <= 1, "{}", fit.spread_ns);
}

/// A healthy run of one network: every frame in a slot, no warning, the drift fitted.
fn assert_healthy_drift(run: &Run, frames: usize, ppm: f64) {
    let ch = &run.channels[0];
    assert_eq!(ch.frames.len(), frames);
    assert!(ch.frames.iter().all(|f| f.slot.is_some()));
    assert_eq!(run.warnings, vec![]);
    let fit = ch.fit.unwrap();
    assert!((fit.drift_ppm - ppm).abs() < 0.01, "{}", fit.drift_ppm);
    assert_invariant(run);
}

#[test]
fn model_one_slot_per_period_at_100_ppm_follows_the_drift() {
    // one slot at the period start, BAG 128 ms, 6000 periods at +100 ppm
    let t = table(&[(0x30, 128, 0x01)], &[(0, 0)]);
    let raw = frames_of(&t, 6000, SRC_NET_A, 0, 100.0, 0, all);
    for periods in [Some(6000), None] {
        let run = Run::build(
            Meta { periods, ..meta() },
            Some(t.clone()),
            vec![raw.clone()],
        );
        assert_healthy_drift(&run, 6000, 100.0);
    }
}

#[test]
fn model_unknown_periods_of_a_slow_clock_keep_the_last_period() {
    // VLs at 0 and 64 ms, BAG 128 ms, 25 000 periods at -100 ppm
    let t = table(
        &[(0x30, 128, 0x01), (0x31, 128, 0x01)],
        &[(0, 0), (64_000, 1)],
    );
    let raw = frames_of(&t, 25_000, SRC_NET_A, 0, -100.0, 0, all);
    let run = Run::build(meta(), Some(t), vec![raw]);
    assert_healthy_drift(&run, 50_000, -100.0);
    let ch = &run.channels[0];
    let last = ch.vls.iter().flat_map(|v| &v.slots).map(|s| s.t_ns).max();
    assert_eq!(
        last,
        Some(ch.frames[49_999].t_ns - ch.frames[49_999].late_ns.unwrap())
    );
}

#[test]
fn model_ab_twins_by_schedule_position_clocks_30ms_apart() {
    let t = two_vls(0x03);
    let a = frames_of(&t, 4, SRC_NET_A, 0, 0.0, 0, all);
    let b = frames_of(&t, 4, SRC_NET_B, 30 * MS + 1_234, 0.0, 0, all);
    // given B first: A is still the first channel
    let run = Run::build(meta(), Some(t), vec![b, a]);
    assert_eq!(run.channels[0].net, Net::A);
    assert_eq!(run.channels[1].net, Net::B);
    let (a, b) = (&run.channels[0], &run.channels[1]);
    assert_eq!(a.frames.len(), b.frames.len());
    for i in 0..a.frames.len() {
        let i32_ = u32::try_from(i).unwrap();
        assert_eq!(a.frames[i].twin, Some(i32_));
        assert_eq!(b.frames[i].twin, Some(i32_));
        let (sa, sb) = (slot(a, i32_), slot(b, i32_));
        assert_eq!((sa.period, sa.entry), (sb.period, sb.entry));
    }
    // B's axis carries the offset of its port clock
    assert_eq!(b.frames[0].t_ns, 30 * MS + 1_234);
    assert_eq!(b.fit.unwrap().entry, 0);
    assert_eq!(run.warnings, vec![]);
    assert_invariant(&run);
}

#[test]
fn model_b_missing_first_frame_phase_from_sn() {
    let t = two_vls(0x03);
    let a = frames_of(&t, 4, SRC_NET_A, 0, 0.0, 0, all);
    let b = frames_of(&t, 4, SRC_NET_B, 30 * MS, 0.0, 0, |p, k| {
        !(p == 0 && k == 0)
    });
    let run = Run::build(meta(), Some(t), vec![a, b]);
    let (a, b) = (&run.channels[0], &run.channels[1]);
    assert!(b.frames.iter().all(|f| f.slot.is_some()));
    // B's first frame is A's second
    assert_eq!(b.frames[0].twin, Some(1));
    assert_eq!(a.frames[1].twin, Some(0));
    assert_eq!(a.frames[0].twin, None);
    assert_eq!(b.fit.unwrap().entry, 1);
    let empty = empty_slots(b);
    assert_eq!(empty.len(), 1);
    assert_eq!((empty[0].period, empty[0].entry), (0, 0));
    // it lies before B's first frame: no warning
    assert_eq!(run.warnings, vec![]);
    assert!(empty[0].outside);
    assert_eq!(a.ends.no_copy, [(0, End::First)]);
    assert_invariant(&run);
}

#[test]
fn model_b_missing_a_whole_period() {
    let t = two_vls(0x03);
    let a = frames_of(&t, 5, SRC_NET_A, 0, 0.0, 0, all);
    let b = frames_of(&t, 5, SRC_NET_B, 30 * MS, 0.0, 0, |p, _| p != 2);
    let run = Run::build(meta(), Some(t), vec![a, b]);
    let b = &run.channels[1];
    assert!(b.frames.iter().all(|f| f.slot.is_some()));
    let empty = empty_slots(b);
    assert_eq!(empty.len(), 48);
    assert!(empty.iter().all(|s| s.period == 2));
    assert_eq!(run.count(WarningKind::CopyMissing), 48);
    // a whole period lost on B: VL 16 goes on from SN 63 to 96, VL 32 from 31 to 48
    assert_eq!(run.count(WarningKind::SnRejected { psn: 63 }), 1);
    assert_eq!(run.count(WarningKind::SnRejected { psn: 31 }), 1);
    assert_eq!(run.warnings.len(), 50);
    let twins = run.channels[0]
        .frames
        .iter()
        .filter(|f| f.twin.is_some())
        .count();
    assert_eq!(twins, 4 * 48);
    assert_invariant(&run);
}

#[test]
fn model_b_without_pairable_frame_is_phase_ambiguous() {
    let t = two_vls(0x03);
    let a = frames_of(&t, 2, SRC_NET_A, 0, 0.0, 0, all);
    let b = frames_of(&t, 2, SRC_NET_B, 30 * MS, 0.0, 100, all);
    let run = Run::build(meta(), Some(t), vec![a, b]);
    let b = &run.channels[1];
    assert!(b.frames.iter().all(|f| f.slot.is_some()));
    assert!(b.fit.is_some());
    assert!(
        run.channels
            .iter()
            .all(|c| c.frames.iter().all(|f| f.twin.is_none()))
    );
    assert_eq!(run.count(WarningKind::PhaseAmbiguous), 1);
    assert_eq!(run.warnings.len(), 1);
    assert_eq!(run.warnings[0].net, Some(Net::B));
}

#[test]
fn model_two_channels_without_table_are_not_phase_ambiguous() {
    // no table: no slots, so no phase to find; B's copies must not read as ambiguous
    let t = two_vls(0x03);
    let a = frames_of(&t, 2, SRC_NET_A, 0, 0.0, 0, all);
    let b = frames_of(&t, 2, SRC_NET_B, 3_500, 0.0, 0, all);
    let run = Run::build(meta(), None, vec![a, b]);
    assert_eq!(run.channels.len(), 2);
    assert_eq!(run.warnings, vec![Warning::run(WarningKind::SpeedUnknown)]);
}

#[test]
fn model_last_expected_period_empty_is_missing() {
    let t = two_vls(0x01);
    let raw = frames_of(&t, 4, SRC_NET_A, 0, 0.0, 0, all);
    let m = Meta {
        periods: Some(5),
        ..meta()
    };
    let run = Run::build(m, Some(t), vec![raw]);
    let empty = empty_slots(&run.channels[0]);
    assert_eq!(empty.len(), 48);
    assert!(empty.iter().all(|s| s.period == 4));
    assert_eq!(run.count(WarningKind::Missing), 48);
}

#[test]
fn model_unknown_periods_cover_the_capture() {
    // periods 0 and 1 whole, period 2 only its first 10 frames: the 38 empty slots after the
    // last frame are outside the traffic (no warning), the 3 * 48 slots are all there
    let t = two_vls(0x01);
    let raw = frames_of(&t, 3, SRC_NET_A, 0, 0.0, 0, |p, k| p < 2 || k < 10);
    let run = Run::build(meta(), Some(t), vec![raw]);
    let ch = &run.channels[0];
    let slots: Vec<Slot> = ch.vls.iter().flat_map(|r| r.slots.clone()).collect();
    assert_eq!(slots.len(), 3 * 48, "periods 0..=2");
    let last = ch.frames.last().unwrap().t_ns;
    let outside: Vec<&Slot> = slots.iter().filter(|s| s.outside).collect();
    assert_eq!(outside.len(), 38);
    assert!(outside.iter().all(|s| s.frame.is_none() && s.t_ns > last));
    assert_eq!(run.count(WarningKind::Missing), 0);
}

#[test]
fn model_missing_inside_the_traffic_stay_missing() {
    // unknown periods: a gap in the middle is a miss, the slots around it are inside
    let t = two_vls(0x01);
    let raw = frames_of(&t, 3, SRC_NET_A, 0, 0.0, 0, |p, k| !(p == 1 && k == 5));
    let run = Run::build(meta(), Some(t), vec![raw]);
    let ch = &run.channels[0];
    assert_eq!(run.count(WarningKind::Missing), 1);
    assert_eq!(
        ch.vls
            .iter()
            .flat_map(|r| &r.slots)
            .filter(|s| s.outside)
            .count(),
        0
    );
}

#[test]
fn model_late_start_gives_no_slots_before_the_traffic() {
    // unknown periods: period 0 without its first 5 frames; the run starts at its first
    // matched slot, so no slot precedes the traffic and nothing is missing
    let t = two_vls(0x01);
    let raw = frames_of(&t, 3, SRC_NET_A, 0, 0.0, 0, |p, k| p > 0 || k >= 5);
    let run = Run::build(meta(), Some(t), vec![raw]);
    let ch = &run.channels[0];
    let first = ch.frames[0].t_ns;
    assert_eq!(run.count(WarningKind::Missing), 0);
    assert!(
        ch.vls
            .iter()
            .flat_map(|r| &r.slots)
            .all(|s| s.t_ns >= first)
    );
}

#[test]
fn model_known_periods_silent_vl_after_period_30_stays_missing() {
    // expected 40 periods, VL 33 silent from period 30 on: its 10 * 16 slots are missing
    let t = two_vls(0x01);
    let raw = frames_of(&t, 40, SRC_NET_A, 0, 0.0, 0, |p, k| {
        p < 30 || t.tx_entries().nth(k).is_some_and(|(_, e)| e.vl == 0)
    });
    let run = Run::build(
        Meta {
            periods: Some(40),
            ..meta()
        },
        Some(t),
        vec![raw],
    );
    assert_eq!(run.count(WarningKind::Missing), 160);
    assert_eq!(
        run.channels[0]
            .vls
            .iter()
            .flat_map(|r| &r.slots)
            .filter(|s| s.outside)
            .count(),
        0
    );
}

#[test]
fn model_matched_late_first_frame_keeps_its_slot() {
    // the first frame is 30 us late: its slot holds it, is not outside, and nothing is missing
    let t = two_vls(0x01);
    let mut raw = frames_of(&t, 3, SRC_NET_A, 0, 0.0, 0, all);
    raw.stamps[0] += 30_000;
    let run = Run::build(meta(), Some(t), vec![raw]);
    let ch = &run.channels[0];
    let (row, k) = ch.frames[0].slot.expect("matched");
    assert!(ch.frames[0].late_ns.unwrap() > 0);
    assert!(!ch.vls[usize::from(row)].slots[k as usize].outside);
    assert_eq!(run.count(WarningKind::Missing), 0);
}

#[test]
fn model_without_table_rows_from_frames() {
    let t = two_vls(0x01);
    let raw = frames_of(&t, 1, SRC_NET_A, 9 * MS, 0.0, 0, all);
    let run = Run::build(meta(), None, vec![raw]);
    let ch = &run.channels[0];
    assert_eq!(ch.fit, None);
    assert_eq!(
        ch.vls.iter().map(|r| r.vl_id).collect::<Vec<_>>(),
        vec![0x10, 0x20]
    );
    assert!(ch.vls.iter().all(|r| r.slots.is_empty() && r.bag_ns == 0));
    assert_eq!(ch.frames[0].t_ns, 0);
    assert!(
        ch.frames
            .iter()
            .all(|f| f.wire_ns.is_none() && f.late_ns.is_none())
    );
    // no speed: one SpeedUnknown; no NoFit/Unmatched without a table
    assert_eq!(run.warnings, vec![Warning::run(WarningKind::SpeedUnknown)]);

    let m = Meta {
        speed_mbps: Some(10),
        ..meta()
    };
    let raw = frames_of(&two_vls(0x01), 1, SRC_NET_A, 0, 0.0, 0, all);
    let run = Run::build(m, None, vec![raw]);
    assert_eq!(run.channels[0].frames[0].wire_ns, Some(67_200));
    assert_eq!(run.warnings, vec![]);
}
