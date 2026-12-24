// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
use super::*;

/// An ARP request record (broadcast destination, Ethertype 0x0806), 60 bytes.

#[test]
fn model_other_traffic_counted_per_network_over_channels() {
    let t = two_vls(0x01);
    let arp = arp_record();
    let mut a1 = RawChannel::new("eth0", Some(Net::A));
    a1.push(0, &frame(0x10, SRC_NET_A, 0));
    a1.push(1_000_000, &arp);
    a1.push(2_000_000, &arp);
    let mut a2 = RawChannel::new("eth1", Some(Net::A));
    a2.push(3_000_000, &arp);
    let mut b1 = RawChannel::new("eth2", Some(Net::B));
    b1.push(4_000_000, &arp);
    let run = Run::build(meta(), Some(t), vec![a1, a2, b1]);
    assert_eq!(run.count(WarningKind::Other), 4);
    assert_eq!(run.count(WarningKind::Unparsed), 0);
    assert_eq!(
        crate::model::other_counts(&run, Net::A),
        vec![(Proto::Arp, 3)],
        "both interfaces of network A"
    );
    assert_eq!(
        crate::model::other_counts(&run, Net::B),
        vec![(Proto::Arp, 1)]
    );
    let kinds: Vec<FrameKind> = run.channels[0].frames.iter().map(|f| f.kind).collect();
    assert_eq!(kinds[1], FrameKind::Other(Proto::Arp));
    assert_eq!(run.channels[0].frames[1].slot, None);
}

#[test]
fn model_frames_sent_by_the_capture_host_get_one_warning_per_channel() {
    // the port's MAC (`if_MACaddr`) is the source of two of the frames: a VL frame and an ARP
    let t = two_vls(0x01);
    let host = [0x00, 0x1b, 0x21, 0x3c, 0x4d, SRC_NET_A];
    let mut own_vl = frame(0x10, SRC_NET_A, 0);
    own_vl[6..12].copy_from_slice(&host);
    let mut own_arp = arp_record();
    own_arp[6..12].copy_from_slice(&host);
    let mut raw = RawChannel::new("eth0", Some(Net::A));
    raw.mac = Some(host);
    raw.push(0, &frame(0x10, SRC_NET_A, 0));
    raw.push(1_000_000, &own_vl);
    raw.push(2_000_000, &own_arp);
    let run = Run::build(meta(), Some(t.clone()), vec![raw.clone()]);
    assert_eq!(run.count(WarningKind::HostFrame), 1, "one per channel");
    assert_eq!(run.host_frames(), 2, "the count of frames is `info`'s");
    let first_host = run
        .warnings
        .iter()
        .find(|w| w.kind == WarningKind::HostFrame);
    assert_eq!(first_host.and_then(|w| w.frame), Some(1));
    let from_host: Vec<bool> = run.channels[0].frames.iter().map(|f| f.from_host).collect();
    assert_eq!(from_host, [false, true, true]);
    // a second channel with a host frame gets its own warning
    let mut other = RawChannel::new("eth1", Some(Net::B));
    other.mac = Some(host);
    other.push(3_000_000, &own_arp);
    let two = Run::build(meta(), Some(t.clone()), vec![raw.clone(), other]);
    assert_eq!(two.count(WarningKind::HostFrame), 2);
    assert_eq!(two.host_frames(), 3);
    assert_eq!(
        run.count(WarningKind::Other),
        1,
        "the ARP is still other traffic"
    );

    // no MAC: no frame is from the host, whatever its source bytes
    raw.mac = None;
    let run = Run::build(meta(), Some(t), vec![raw]);
    assert_eq!(run.count(WarningKind::HostFrame), 0);
    assert!(run.channels[0].frames.iter().all(|f| !f.from_host));
}

#[test]
fn model_one_vl_frame_is_its_own_traffic_window() {
    // unknown periods: one VL frame (period 1, the first slot of VL 16) is the whole
    // traffic; its slot is inside, the other slots are outside and give no warning
    let t = two_vls(0x01);
    let raw = frames_of(&t, 3, SRC_NET_A, 0, 0.0, 0, |p, k| p == 1 && k == 0);
    let run = Run::build(meta(), Some(t), vec![raw]);
    let ch = &run.channels[0];
    assert_eq!(ch.frames.len(), 1);
    let (row, k) = ch.frames[0].slot.expect("matched");
    assert!(!ch.vls[usize::from(row)].slots[k as usize].outside);
    let inside = ch
        .vls
        .iter()
        .flat_map(|r| &r.slots)
        .filter(|s| !s.outside)
        .count();
    assert_eq!(inside, 1, "only the frame's own slot");
    assert_eq!(run.count(WarningKind::Missing), 0);
}

#[test]
fn model_channel_without_vl_frame_warns_no_fit_and_no_missing() {
    // a channel with a table but only other traffic (ARP) under unknown periods: no VL
    // frame, so no traffic window and no miss; its slots are not drawn
    // and the channel gets its "no clock fit" warning
    let t = two_vls(0x01);
    let a = frames_of(&t, 3, SRC_NET_A, 0, 0.0, 0, all);
    let mut b = RawChannel::new("eth1", Some(Net::A));
    b.push(5 * MS, &arp_record());
    let run = Run::build(meta(), Some(t), vec![a, b]);
    let dead = &run.channels[1];
    assert!(dead.vls.iter().flat_map(|r| &r.slots).all(|s| s.outside));
    assert_eq!(run.count(WarningKind::Missing), 0);
    assert!(
        run.warnings
            .iter()
            .any(|w| w.kind == WarningKind::NoFit && w.channel == Some(1))
    );
}

#[test]
fn model_frame_warnings_unparsed_incomplete_network_from_interface() {
    let t = two_vls(0x01);
    let mut raw = RawChannel::new("eth0", Some(Net::A));
    raw.push(0, &frame(0x10, SRC_NET_A, 0));
    raw.push(1_000_000, &frame(0x20, 0x99, 0)); // source MAC names no network
    raw.push(4_000_000, &[0u8; 10]); // short: no whole Ethernet header
    let mut mf = frame(0x10, SRC_NET_A, 1);
    mf[20] = 0x20; // MF set, never closed
    set_ip_checksum(&mut mf);
    raw.push(4_000_000 + 1, &mf);
    raw.push(8_000_000, &frame(0x10, SRC_NET_A, 2)); // the next message
    let run = Run::build(meta(), Some(t), vec![raw]);
    let ch = &run.channels[0];
    assert_eq!(ch.frames.len(), 5);
    assert_eq!(ch.frames[2].kind, FrameKind::Unparsed(Unparsed::Short));
    assert_eq!(&ch.data[ch.frames[1].bytes.start..][..4], &[0x03, 0, 0, 0]);
    assert_eq!(run.count(WarningKind::NetworkFromInterface), 1);
    assert_eq!(run.count(WarningKind::Unparsed), 1);
    assert_eq!(run.count(WarningKind::IncompleteMessage), 1);
    let w = run
        .warnings
        .iter()
        .find(|w| w.kind == WarningKind::Unparsed)
        .unwrap();
    assert_eq!((w.frame, w.t_ns), (Some(2), ch.frames[2].t_ns));
}

#[test]
fn model_late_against_the_allowed_jitter_of_each_network() {
    // VL 32 of the largest Lmax only on A: A allows more than B, and than the lateness of the one
    // late pair of copies
    let mut t = two_vls(0x03);
    t.vls[1].networks = 0x01;
    t.vls[1].lmax = 1518;
    let (on_a, on_b) = (40_000 + (84 + 1538) * 80, 40_000 + 84 * 80);
    let keep = |p, k| !(p == 1 && k == 3);
    let mut a = frames_of(&t, 2, SRC_NET_A, 0, 0.0, 0, keep);
    let mut b = frames_of(&t, 2, SRC_NET_B, 0, 0.0, 0, |p, k| {
        keep(p, k) && t.entries[k].vl == 0
    });
    let e = PERIOD + 8 * MS; // period 1, entry 3 (VL 16 at 8 ms)
    a.push(e + 60_000, &frame(0x10, SRC_NET_A, 34));
    b.push(e + 60_000, &frame(0x10, SRC_NET_B, 34));
    let run = Run::build(Meta::default(), Some(t), vec![a, b]);
    assert_eq!(run.allowed_jitter_ns(Net::A), Some(on_a));
    assert_eq!(run.allowed_jitter_ns(Net::B), Some(on_b));
    let late: Vec<_> = run
        .warnings
        .iter()
        .filter(|w| w.kind == WarningKind::Late)
        .collect();
    assert_eq!(late.len(), 1, "{:?}", run.warnings);
    assert_eq!((late[0].net, late[0].channel), (Some(Net::B), Some(1)));
    let f = &run.channels[1].frames[late[0].frame.unwrap() as usize];
    assert_eq!(f.sn, 34);
}

/// A run of [`two_vls`] on A with the board's values `meta`, whose frame of period 2, entry 11
/// (VL 16 at 28 ms) is sent `late` ns late.
fn one_late(late: i64, meta: &Meta) -> Run {
    let t = two_vls(0x01);
    let mut raw = frames_of(&t, 4, SRC_NET_A, 0, 0.0, 0, all);
    let due = 2 * PERIOD + 28 * MS;
    let at = raw.stamps.iter().position(|&s| s == due);
    raw.stamps[at.expect("the frame")] = due + late;
    Run::build(meta.clone(), Some(t), vec![raw])
}

#[test]
fn model_frame_at_the_allowed_jitter_is_not_late() {
    let limit = 40_000 + 2 * 84 * 80;
    for (by, late) in [(limit, 0), (limit + 1, 1)] {
        let run = one_late(by, &Meta::default());
        assert_eq!(run.count(WarningKind::Late), late, "{by} ns");
        assert_eq!(run.warnings.len(), late, "{by} ns");
    }
}

#[test]
fn model_lb_of_the_board_judges_nothing() {
    let limit = 40_000 + 2 * 84 * 80;
    for lb in [
        None,
        Some(0),
        Some(1_000),
        Some(100_000),
        Some(MAX_LIMIT_NS),
    ] {
        for source in [LbSource::Console, LbSource::Manual] {
            let board = Meta {
                lb_a_ns: lb,
                lb_b_ns: lb,
                lb_source: lb.map(|_| source),
                ..Meta::default()
            };
            for (by, late) in [(limit, 0), (limit + 1, 1)] {
                let run = one_late(by, &board);
                assert_eq!(run.count(WarningKind::Late), late, "{by} ns, Lb {lb:?}");
                assert_eq!(run.meta.lb_ns(Net::A), lb, "still shown");
            }
        }
    }
}

#[test]
fn model_no_allowed_jitter_without_a_speed_or_a_table() {
    let mut t = two_vls(0x01);
    t.speed_mbps = 0;
    let raw = frames_of(&t, 2, SRC_NET_A, 0, 0.0, 0, all);
    for table in [Some(t), None] {
        // the speed of the capture does not stand in for the table's
        let meta = Meta {
            speed_mbps: Some(100),
            ..meta()
        };
        let run = Run::build(meta, table, vec![raw.clone()]);
        assert_eq!(run.allowed_jitter_ns(Net::A), None);
        assert_eq!(run.count(WarningKind::Late), 0);
    }
}

#[test]
fn model_copy_missing_on_a_points_at_the_b_frame() {
    let t = two_vls(0x03);
    let a = frames_of(&t, 3, SRC_NET_A, 0, 0.0, 0, |p, k| !(p == 1 && k == 7));
    let b = frames_of(&t, 3, SRC_NET_B, 2 * MS, 0.0, 0, all);
    let run = Run::build(meta(), Some(t), vec![a, b]);
    let (ca, cb) = (&run.channels[0], &run.channels[1]);
    assert_eq!((ca.twins, cb.twins), (Some(1), Some(0)));
    assert_eq!(run.warnings.len(), 1, "{:?}", run.warnings);
    let w = run.warnings[0];
    assert_eq!(w.kind, WarningKind::CopyMissing);
    assert_eq!((w.net, w.channel, w.frame), (Some(Net::A), Some(0), None));
    let (row, k) = w.slot.unwrap();
    let s = ca.vls[usize::from(row)].slots[k as usize];
    assert_eq!((s.period, s.entry, s.frame, s.t_ns), (1, 7, None, w.t_ns));
    // the B frame of that slot has no twin, and the warning points at it
    let (o, fb) = w.other.unwrap();
    assert_eq!(o, 1);
    let sb = slot(cb, fb);
    assert_eq!((sb.period, sb.entry), (1, 7));
    assert_eq!(cb.frames[fb as usize].twin, None);
    assert_eq!(
        cb.frames.iter().filter(|f| f.twin.is_none()).count(),
        1,
        "only that B frame lacks a twin"
    );
    assert_invariant(&run);
}

#[test]
fn model_two_channels_on_one_network_are_fitted_alone() {
    let t = two_vls(0x01);
    let a = frames_of(&t, 2, SRC_NET_A, 0, 0.0, 0, all);
    let mut a2 = frames_of(&t, 2, SRC_NET_A, 7 * MS, 0.0, 100, |p, k| {
        !(p == 1 && k == 2)
    });
    a2.iface = "eth9".into();
    let run = Run::build(meta(), Some(t), vec![a, a2]);
    assert_eq!(run.channels.len(), 2);
    for ch in &run.channels {
        assert_eq!(ch.net, Net::A);
        assert_eq!(ch.twins, None);
        assert!(ch.fit.is_some());
        assert!(
            ch.frames
                .iter()
                .all(|f| f.twin.is_none() && f.slot.is_some())
        );
    }
    // the second channel's own empty slot: Missing on channel 1, no CopyMissing
    assert_eq!(run.count(WarningKind::PhaseAmbiguous), 0);
    assert_eq!(run.count(WarningKind::CopyMissing), 0);
    assert_eq!(run.warnings.len(), 1, "{:?}", run.warnings);
    let w = run.warnings[0];
    assert_eq!((w.kind, w.channel), (WarningKind::Missing, Some(1)));
    let (row, k) = w.slot.unwrap();
    let s = run.channels[1].vls[usize::from(row)].slots[k as usize];
    assert_eq!((s.period, s.entry), (1, 2));
}

#[test]
fn model_known_periods_from_another_entry_have_no_false_warnings() {
    // the board ran 3 periods from entry 5: the last 5 frames fall in period 3. VL 32
    // once a period, so no shift of the period maps the schedule onto itself.
    let mut e: Vec<(u32, u16)> = (0..32).map(|k| (k * 4000, 0)).collect();
    e.push((1000, 1));
    e.sort_unstable();
    let t = table(&[(0x10, 4, 0x01), (0x20, 128, 0x01)], &e);
    let n = t.tx_entries().count();
    let mut raw = RawChannel::new("eth0", None);
    let mut sn = [0u8; 2];
    let entries: Vec<_> = t.tx_entries().map(|(_, e)| *e).collect();
    for k in 5..5 + 3 * n {
        let e = entries[k % n];
        let p = i64::try_from(k / n).unwrap();
        let v = usize::from(e.vl);
        raw.push(
            p * PERIOD + i64::from(e.time_us) * 1000,
            &frame(t.vls[v].vl_id, SRC_NET_A, sn[v]),
        );
        sn[v] = sn[v].wrapping_add(1);
    }
    let m = Meta {
        periods: Some(3),
        ..meta()
    };
    let run = Run::build(m, Some(t), vec![raw]);
    assert_eq!(run.warnings, vec![]);
    let ch = &run.channels[0];
    assert_eq!(ch.fit.unwrap().entry, 5);
    let slots: usize = ch.vls.iter().map(|r| r.slots.len()).sum();
    assert_eq!(slots, 3 * n);
    assert_invariant(&run);
}

#[test]
fn model_b_pairs_that_disagree_are_phase_ambiguous() {
    // B's VL 16 SNs run 10 ahead of A's: its pairs land 10 slots off VL 32's
    let t = two_vls(0x03);
    let a = frames_of(&t, 10, SRC_NET_A, 0, 0.0, 0, all);
    let mut b = frames_of(&t, 2, SRC_NET_B, 3 * MS, 0.0, 0, all);
    for r in &b.ranges {
        let f = &mut b.data[r.clone()];
        if f[5] == 0x10 {
            f[59] += 10;
        }
    }
    let run = Run::build(meta(), Some(t), vec![a, b]);
    assert_eq!(
        run.count(WarningKind::PhaseAmbiguous),
        1,
        "{:?}",
        run.warnings
    );
    let w = run
        .warnings
        .iter()
        .find(|w| w.kind == WarningKind::PhaseAmbiguous)
        .unwrap();
    assert_eq!((w.net, w.channel), (Some(Net::B), Some(1)));
    assert_eq!(run.channels[1].twins, None);
    assert!(
        run.channels
            .iter()
            .all(|c| c.frames.iter().all(|f| f.twin.is_none()))
    );
    assert_eq!(run.count(WarningKind::CopyMissing), 0);
}

#[test]
fn model_b_starting_sn_cycles_after_a_pairs_the_nearest_copy() {
    // VL 16's SNs cycle every 255 frames (8 periods): B starts in period 9, past A's
    // first cycle, and must pair with A's frames there, not with the first cycle
    let t = two_vls(0x03);
    let a = frames_of(&t, 12, SRC_NET_A, 0, 0.0, 0, all);
    let b = frames_of(&t, 12, SRC_NET_B, 30 * MS, 0.0, 0, |p, _| p >= 9);
    let run = Run::build(meta(), Some(t), vec![a, b]);
    // only the copies before B started are not there, and they are left out
    assert_eq!(run.warnings, vec![]);
    let slots = &run.channels[1].ends.slots;
    assert_eq!(slots.len(), 9 * 48);
    assert!(slots.iter().all(|&(row, k)| {
        let s = run.channels[1].vls[usize::from(row)].slots[k as usize];
        s.period < 9 && s.frame.is_none()
    }));
    let (a, b) = (&run.channels[0], &run.channels[1]);
    let first = slot(b, 0);
    assert_eq!((first.period, first.entry), (9, 0));
    for (i, f) in b.frames.iter().enumerate() {
        let tw = f.twin.expect("twin");
        let (sa, sb) = (slot(a, tw), slot(b, u32::try_from(i).unwrap()));
        assert_eq!((sa.period, sa.entry), (sb.period, sb.entry));
    }
}

#[test]
fn model_a_drop_in_b_first_period_is_copy_missing() {
    // A loses one frame in B's first period, in a run longer than one SN cycle: B's frame
    // pairs with A's copy one cycle away; that pair is left out, the others phase B
    let t = two_vls(0x03);
    let a = frames_of(&t, 10, SRC_NET_A, 0, 0.0, 0, |p, k| !(p == 0 && k == 3));
    let b = frames_of(&t, 10, SRC_NET_B, 2 * MS, 0.0, 0, all);
    let run = Run::build(meta(), Some(t), vec![a, b]);
    let kinds: Vec<WarningKind> = run.warnings.iter().map(|w| w.kind).collect();
    assert_eq!(kinds, [WarningKind::CopyMissing]);
    let w = run.warnings[0];
    assert_eq!(w.channel, Some(0));
    let (row, k) = w.slot.unwrap();
    let s = run.channels[0].vls[usize::from(row)].slots[k as usize];
    assert_eq!((s.period, s.entry), (0, 3));
    assert_eq!(
        (run.channels[0].twins, run.channels[1].twins),
        (Some(1), Some(0))
    );
    assert_invariant(&run);
}

#[test]
fn model_b_starting_before_a_keeps_twins() {
    // A's capture starts two entries after B's, mid-run (SNs from 10): B's first two
    // frames pair with A's copies one SN cycle later; left out, B is phased by the rest
    let t = two_vls(0x03);
    let a = frames_of(&t, 20, SRC_NET_A, 0, 0.0, 10, |p, k| !(p == 0 && k < 2));
    let b = frames_of(&t, 20, SRC_NET_B, 30 * MS, 0.0, 10, all);
    let run = Run::build(meta(), Some(t), vec![a, b]);
    assert_eq!(
        run.count(WarningKind::PhaseAmbiguous),
        0,
        "{:?}",
        run.warnings
    );
    assert_eq!(
        (run.channels[0].twins, run.channels[1].twins),
        (Some(1), Some(0))
    );
    let (a, b) = (&run.channels[0], &run.channels[1]);
    for f in b.frames.iter().filter_map(|f| f.twin) {
        assert!(a.frames[f as usize].twin.is_some());
    }
    assert_eq!(
        b.frames.iter().filter(|f| f.twin.is_some()).count(),
        20 * 48 - 2
    );
    assert_invariant(&run);
}

#[test]
fn model_dead_link_keeps_the_known_periods() {
    // B dies after 2 of 40 periods: its slots still span the run, every copy is missing
    let t = two_vls(0x03);
    let m = Meta {
        periods: Some(40),
        ..meta()
    };
    let a = frames_of(&t, 40, SRC_NET_A, 0, 0.0, 0, all);
    let b = frames_of(&t, 40, SRC_NET_B, 30 * MS, 0.0, 0, |p, _| p < 2);
    let run = Run::build(m.clone(), Some(t.clone()), vec![a, b]);
    let slots = |c: &Channel| c.vls.iter().map(|r| r.slots.len()).sum::<usize>();
    assert_eq!(slots(&run.channels[0]), 40 * 48);
    assert_eq!(slots(&run.channels[1]), 40 * 48);
    assert_eq!(run.count(WarningKind::CopyMissing), 38 * 48);
    assert!(run.warnings.iter().all(|w| w.channel == Some(1)));
    // A dies: its copies are missing the same way
    let a = frames_of(&t, 40, SRC_NET_A, 0, 0.0, 0, |p, _| p < 2);
    let b = frames_of(&t, 40, SRC_NET_B, 30 * MS, 0.0, 0, all);
    let run = Run::build(m, Some(t), vec![a, b]);
    assert_eq!(slots(&run.channels[0]), 40 * 48);
    assert_eq!(run.count(WarningKind::CopyMissing), 38 * 48);
    assert!(run.warnings.iter().all(|w| w.channel == Some(0)));
}

#[test]
fn model_dead_link_without_known_periods_has_slots_to_the_end_of_a() {
    // periods unknown: A sends 64 frames (4 periods), B sends 16 (one period) then dies;
    // B's slots run to A's last period and the 48 after B's last frame are left out
    let e: Vec<(u32, u16)> = (0..16).map(|k| (k * 8000, 0)).collect();
    let t = table(&[(0x10, 8, 0x03)], &e);
    let a = frames_of(&t, 4, SRC_NET_A, 0, 0.0, 0, all);
    let b = frames_of(&t, 4, SRC_NET_B, 30 * MS, 0.0, 0, |p, _| p < 1);
    let run = Run::build(meta(), Some(t), vec![a, b]);
    let slots = |c: &Channel| c.vls.iter().map(|r| r.slots.len()).sum::<usize>();
    assert_eq!(slots(&run.channels[0]), 64);
    assert_eq!(slots(&run.channels[1]), 64);
    assert!(run.channels[1].frames.iter().all(|f| f.slot.is_some()));
    assert_eq!(run.warnings, vec![]);
    assert_eq!(run.channels[1].ends.slots.len(), 48);
    assert_invariant(&run);
}

#[test]
fn model_second_a_interface_starting_late_is_not_extended_without_known_periods() {
    // periods unknown: A sends 10 periods; a second A interface carries the same traffic
    // from period 3 to the end. It is anchored on its own clock (its period 0 is A's
    // period 3), so it must not get slots out to A's last period index: that would put
    // 3 periods of phantom slots past the end of the capture
    let e: Vec<(u32, u16)> = (0..16).map(|k| (k * 8000, 0)).collect();
    let t = table(&[(0x10, 8, 0x01)], &e);
    let a = frames_of(&t, 10, SRC_NET_A, 0, 0.0, 0, all);
    let mut a2 = frames_of(&t, 10, SRC_NET_A, 5_000, 0.0, 0, |p, _| p >= 3);
    a2.iface = "eth9".into();
    let run = Run::build(meta(), Some(t), vec![a, a2]);
    let slots = |c: &Channel| c.vls.iter().map(|r| r.slots.len()).sum::<usize>();
    assert_eq!(slots(&run.channels[0]), 10 * 16);
    assert_eq!(slots(&run.channels[1]), 7 * 16);
    assert!(run.channels[1].frames.iter().all(|f| f.slot.is_some()));
    assert_eq!(run.count(WarningKind::Missing), 0, "{:?}", run.warnings);
    assert!(run.warnings.is_empty(), "{:?}", run.warnings);
    assert_invariant(&run);
}

#[test]
fn model_empty_capture_warns_no_frames() {
    // no frame on any channel: no time base, so no slots are invented; one red run-wide
    // warning names the expected period count
    let t = two_vls(0x03);
    let m = Meta {
        periods: Some(40),
        ..meta()
    };
    let chans = vec![
        RawChannel::new("eth0", Some(Net::A)),
        RawChannel::new("eth1", Some(Net::B)),
    ];
    let run = Run::build(m, Some(t.clone()), chans);
    let w = Warning::run(WarningKind::NoFrames { periods: Some(40) });
    assert_eq!(run.warnings.first(), Some(&w));
    assert_eq!(run.count(WarningKind::NoFrames { periods: Some(40) }), 1);
    assert_eq!(w.kind.label(), "no frames captured (40 periods expected)");
    assert!(
        run.channels
            .iter()
            .all(|c| c.vls.iter().all(|r| r.slots.is_empty()))
    );
    // no channel at all, periods unknown
    let run = Run::build(meta(), Some(t), vec![]);
    assert_eq!(
        run.warnings,
        vec![Warning::run(WarningKind::NoFrames { periods: None })]
    );
    assert_eq!(
        WarningKind::NoFrames { periods: None }.label(),
        "no frames captured"
    );
    // a capture with frames has none
    let t = two_vls(0x01);
    let run = Run::build(
        meta(),
        Some(t.clone()),
        vec![frames_of(&t, 2, SRC_NET_A, 0, 0.0, 0, all)],
    );
    assert!(
        run.warnings
            .iter()
            .all(|w| !matches!(w.kind, WarningKind::NoFrames { .. }))
    );
}

#[test]
fn model_board_stopped_early_keeps_the_known_periods() {
    // one channel (a trio), the board stops after 2 of 40 periods: the rest is missing
    let t = two_vls(0x01);
    let m = Meta {
        periods: Some(40),
        ..meta()
    };
    let raw = frames_of(&t, 40, SRC_NET_A, 0, 0.0, 0, |p, _| p < 2);
    let run = Run::build(m, Some(t), vec![raw]);
    let slots: usize = run.channels[0].vls.iter().map(|r| r.slots.len()).sum();
    assert_eq!(slots, 40 * 48);
    assert_eq!(run.count(WarningKind::Missing), 38 * 48);
    assert_eq!(run.warnings.len(), 38 * 48);
    // A and B both stop: the same on both, every slot after the stop missing
    let t = two_vls(0x03);
    let m = Meta {
        periods: Some(40),
        ..meta()
    };
    let a = frames_of(&t, 40, SRC_NET_A, 0, 0.0, 0, |p, _| p < 2);
    let b = frames_of(&t, 40, SRC_NET_B, 30 * MS, 0.0, 0, |p, _| p < 2);
    let run = Run::build(m, Some(t), vec![a, b]);
    assert_eq!(run.count(WarningKind::Missing), 2 * 38 * 48);
    assert_eq!(run.warnings.len(), 2 * 38 * 48);
}

#[test]
fn model_the_network_of_a_channel_is_the_one_its_frames_name() {
    // cables swapped at the host: the port set up as A receives network B and the other way round
    let t = two_vls(0x03);
    let mut a_port = RawChannel::new("eth0", Some(Net::A));
    let mut b_port = RawChannel::new("eth1", Some(Net::B));
    for k in 0..4 {
        a_port.push(
            k * 4_000_000,
            &frame(0x10, SRC_NET_B, u8::try_from(k).unwrap()),
        );
        b_port.push(
            k * 4_000_000 + 1_000,
            &frame(0x10, SRC_NET_A, u8::try_from(k).unwrap()),
        );
    }
    let run = Run::build(meta(), Some(t), vec![a_port, b_port]);
    let nets: Vec<(Net, &str)> = run
        .channels
        .iter()
        .map(|c| (c.net, c.iface.as_str()))
        .collect();
    assert_eq!(nets, [(Net::A, "eth1"), (Net::B, "eth0")]);
    assert!(
        !run.warnings
            .iter()
            .any(|w| matches!(w.kind, WarningKind::NetworksMixed { .. }))
    );
    assert_eq!(run.count(WarningKind::NetworkFromInterface), 0);
    // the swap itself is reported: one warning per channel, naming the port's network
    let mut swapped: Vec<(Option<Net>, WarningKind, Option<u32>)> = run
        .warnings
        .iter()
        .filter(|w| matches!(w.kind, WarningKind::PortNetworkDiffers { .. }))
        .map(|w| (w.net, w.kind, w.frame))
        .collect();
    swapped.sort_by_key(|s| s.0);
    assert_eq!(
        swapped,
        [
            (
                Some(Net::A),
                WarningKind::PortNetworkDiffers { port: Net::B },
                None
            ),
            (
                Some(Net::B),
                WarningKind::PortNetworkDiffers { port: Net::A },
                None
            ),
        ]
    );
}

#[test]
fn model_a_port_whose_frames_name_its_own_network_gets_no_swap_warning() {
    let t = two_vls(0x03);
    let mut a_port = RawChannel::new("eth0", Some(Net::A));
    let mut b_port = RawChannel::new("eth1", Some(Net::B));
    let mut no_net = RawChannel::new("eth2", None);
    for k in 0..4 {
        let sn = u8::try_from(k).unwrap();
        a_port.push(k * 4_000_000, &frame(0x10, SRC_NET_A, sn));
        b_port.push(k * 4_000_000 + 1_000, &frame(0x10, SRC_NET_B, sn));
        no_net.push(k * 4_000_000 + 2_000, &frame(0x10, SRC_NET_B, sn));
    }
    for raws in [vec![a_port, b_port], vec![no_net]] {
        let run = Run::build(meta(), Some(t.clone()), raws);
        assert!(
            !run.warnings
                .iter()
                .any(|w| matches!(w.kind, WarningKind::PortNetworkDiffers { .. }))
        );
    }
}

#[test]
fn model_a_port_with_frames_of_both_networks_gets_one_warning() {
    let t = two_vls(0x03);
    let mut raw = RawChannel::new("eth0", Some(Net::A));
    raw.push(0, &frame(0x10, SRC_NET_B, 0));
    raw.push(1_000_000, &frame(0x10, SRC_NET_A, 1));
    raw.push(4_000_000, &frame(0x10, SRC_NET_B, 2));
    raw.push(5_000_000, &frame(0x10, SRC_NET_A, 3));
    raw.push(8_000_000, &frame(0x10, SRC_NET_B, 4));
    let run = Run::build(meta(), Some(t), vec![raw]);
    assert_eq!(run.channels[0].net, Net::B, "the network most frames name");
    let mixed: Vec<&Warning> = run
        .warnings
        .iter()
        .filter(|w| matches!(w.kind, WarningKind::NetworksMixed { .. }))
        .collect();
    assert_eq!(mixed.len(), 1, "once per channel");
    assert_eq!(mixed[0].kind, WarningKind::NetworksMixed { frames: 2 });
    assert_eq!(mixed[0].net, Some(Net::B));
    assert_eq!(mixed[0].frame, Some(1), "on the first frame of network A");
    assert!(
        run.warnings
            .iter()
            .any(|w| w.kind == WarningKind::PortNetworkDiffers { port: Net::A }),
        "most frames name B on the port set as A"
    );
}

#[test]
fn model_the_port_network_is_used_when_no_frame_names_one() {
    let t = two_vls(0x03);
    let mut raw = RawChannel::new("eth0", Some(Net::B));
    raw.push(0, &frame(0x10, 0x99, 0));
    let run = Run::build(meta(), Some(t), vec![raw]);
    assert_eq!(run.channels[0].net, Net::B);
    assert_eq!(run.count(WarningKind::NetworkFromInterface), 1);
    assert!(
        !run.warnings
            .iter()
            .any(|w| matches!(w.kind, WarningKind::NetworksMixed { .. }))
    );
}
