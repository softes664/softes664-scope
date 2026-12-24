// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
use super::*;
use crate::model::sn::{in_window, sn_next};

/// The SN warnings of `run`: `(channel, frame, kind)`.
fn sn_warnings(run: &Run) -> Vec<(usize, u32, WarningKind)> {
    run.warnings
        .iter()
        .filter(|w| is_sn_warning(w.kind))
        .map(|w| (w.channel.unwrap(), w.frame.unwrap(), w.kind))
        .collect()
}

/// A channel of interface `iface` with one frame per `(vl, sn)` of `seq`, 1 ms apart, from `src`.
fn seq_channel(iface: &str, src: u8, seq: &[(u16, u8)]) -> RawChannel {
    let mut raw = RawChannel::new(iface, None);
    for (k, &(vl, sn)) in seq.iter().enumerate() {
        raw.push(i64::try_from(k).unwrap() * MS, &frame(vl, src, sn));
    }
    raw
}

/// The SN warnings of one channel on A holding the SNs `sns` of VL 16.
fn of_vl16(sns: &[u8]) -> Vec<(usize, u32, WarningKind)> {
    let seq: Vec<(u16, u8)> = sns.iter().map(|&s| (0x10, s)).collect();
    let run = Run::build(meta(), None, vec![seq_channel("eth0", SRC_NET_A, &seq)]);
    sn_warnings(&run)
}

#[test]
fn sn_next_wraps_to_1_and_the_window_is_two_ahead() {
    assert_eq!([sn_next(0), sn_next(1), sn_next(254)], [1, 2, 255]);
    assert_eq!(sn_next(255), 1, "255 wraps to 1, not 0");
    for (psn, ok) in [(254, [255, 1]), (255, [1, 2]), (0, [1, 2]), (20, [21, 22])] {
        for rsn in 0..=255u8 {
            assert_eq!(in_window(psn, rsn), ok.contains(&rsn), "{psn} -> {rsn}");
        }
    }
}

#[test]
fn a_repeated_backward_or_far_sn_is_rejected() {
    let rejected = |psn| vec![(0, 2, WarningKind::SnRejected { psn })];
    assert_eq!(of_vl16(&[19, 20, 20]), rejected(20), "repeat");
    assert_eq!(of_vl16(&[20, 21, 20]), rejected(21), "backward");
    assert_eq!(of_vl16(&[18, 19, 119]), rejected(19), "far jump");
    assert_eq!(of_vl16(&[18, 19, 22]), rejected(19), "two frames lost");
    assert_eq!(of_vl16(&[254, 255, 3]), rejected(255), "+3 across the wrap");
}

#[test]
fn a_step_of_one_or_two_is_accepted_across_the_wrap_too() {
    for sns in [
        &[10, 11, 13][..],
        &[253, 254, 1],
        &[254, 255, 1],
        &[254, 255, 2],
        &[0, 1, 2],
    ] {
        assert_eq!(of_vl16(sns), [], "{sns:?}");
    }
}

#[test]
fn sn_0_after_a_frame_is_a_restart_and_the_first_frame_is_free() {
    assert_eq!(
        of_vl16(&[19, 20, 0, 1]),
        [(0, 2, WarningKind::SnRestart)],
        "a restart only, and 0 -> 1 goes on"
    );
    for first in [0, 1, 77, 255] {
        assert_eq!(of_vl16(&[first]), [], "first frame at SN {first}");
    }
}

#[test]
fn an_sn_warning_names_its_frame_channel_network_and_time() {
    let raw = seq_channel("eth0", SRC_NET_A, &[(0x10, 5), (0x10, 50)]);
    let run = Run::build(meta(), None, vec![raw]);
    let w = run
        .warnings
        .iter()
        .find(|w| w.kind == WarningKind::SnRejected { psn: 5 })
        .expect("rejected");
    let f = &run.channels[0].frames[1];
    assert_eq!(
        (w.net, w.channel, w.frame, w.t_ns, w.slot, w.other),
        (Some(Net::A), Some(0), Some(1), f.t_ns, None, None)
    );
}

#[test]
fn each_vl_keeps_its_own_psn() {
    // VL 32's SN 11 right after VL 16's 11 is no repeat; VL 32's 60 is checked against its 50
    let seq = [(0x10, 10), (0x20, 11), (0x10, 11), (0x20, 12), (0x10, 12)];
    let run = Run::build(meta(), None, vec![seq_channel("eth0", SRC_NET_A, &seq)]);
    assert_eq!(sn_warnings(&run), []);
    let seq = [(0x10, 10), (0x20, 50), (0x10, 11), (0x20, 60)];
    let run = Run::build(meta(), None, vec![seq_channel("eth0", SRC_NET_A, &seq)]);
    assert_eq!(
        sn_warnings(&run),
        [(0, 3, WarningKind::SnRejected { psn: 50 })]
    );
}

#[test]
fn a_vl_is_checked_per_channel() {
    // the same VL on A and B, each network with its own SNs: no frame of A is B's predecessor
    let a = seq_channel("eth0", SRC_NET_A, &[(0x10, 10), (0x10, 11)]);
    let b = seq_channel("eth1", SRC_NET_B, &[(0x10, 30), (0x10, 31), (0x10, 40)]);
    let run = Run::build(meta(), None, vec![a, b]);
    assert_eq!(
        sn_warnings(&run),
        [(1, 2, WarningKind::SnRejected { psn: 31 })]
    );
    let w = run
        .warnings
        .iter()
        .find(|w| w.kind == WarningKind::SnRejected { psn: 31 })
        .unwrap();
    assert_eq!(w.net, Some(Net::B));
}

#[test]
fn other_unparsed_and_host_frames_are_skipped() {
    // VL 0 (the VL number an ARP or an unparsed frame gets, with SN 0) between SNs 10 and 11
    let host = [0x00, 0x1b, 0x21, 0x3c, 0x4d, SRC_NET_A];
    let mut own = frame(0, SRC_NET_A, 99);
    own[6..12].copy_from_slice(&host);
    let mut arp = vec![0xff; 6];
    arp.extend_from_slice(&[0x02, 0, 0, 0x01, 0x02, SRC_NET_A, 0x08, 0x06]);
    arp.resize(60, 0);
    let mut not_ipv4 = frame(0, SRC_NET_A, 0);
    not_ipv4[12] = 0x86;
    let mut raw = RawChannel::new("eth0", Some(Net::A));
    raw.mac = Some(host);
    for (k, bytes) in [
        frame(0, SRC_NET_A, 10),
        arp,
        not_ipv4,
        own,
        frame(0, SRC_NET_A, 11),
    ]
    .iter()
    .enumerate()
    {
        raw.push(i64::try_from(k).unwrap() * MS, bytes);
    }
    let run = Run::build(meta(), None, vec![raw]);
    let kinds: Vec<FrameKind> = run.channels[0].frames.iter().map(|f| f.kind).collect();
    assert_eq!(kinds[1], FrameKind::Other(Proto::Arp));
    assert_eq!(kinds[2], FrameKind::Unparsed(Unparsed::NotIpv4));
    assert!(run.channels[0].frames[3].from_host);
    assert_eq!(sn_warnings(&run), []);
}

#[test]
fn a_clean_run_with_a_wrap_has_no_sn_warning() {
    // 10 periods: VL 16 sends 320 frames, so its SNs wrap from 255 to 1 on both networks
    let t = two_vls(0x03);
    let a = frames_of(&t, 10, SRC_NET_A, 0, 0.0, 0, all);
    let b = frames_of(&t, 10, SRC_NET_B, 3_500, 0.0, 0, all);
    let run = Run::build(meta(), Some(t), vec![a, b]);
    let sns: Vec<u8> = run.channels[0]
        .frames
        .iter()
        .filter(|f| f.vl == 0x10)
        .map(|f| f.sn)
        .collect();
    assert!(sns.windows(2).any(|w| w == [255, 1]), "the SNs wrap");
    assert_eq!(sn_warnings(&run), []);
}

#[test]
fn a_vl_sent_on_one_network_is_checked_on_that_network() {
    // VL 32 on A only (the table says so, and B never carries it); A loses its frames 19 and 20
    let mut e: Vec<(u32, u16)> = (0..32).map(|k| (k * 4000, 0)).collect();
    e.extend((0..16).map(|k| (1000 + k * 8000, 1)));
    e.sort_unstable();
    let t = table(&[(0x10, 4, 0x03), (0x20, 8, 0x01)], &e);
    let nth_of_32: Vec<Option<usize>> = t
        .tx_entries()
        .scan(0, |n, (_, e)| {
            let nth = (e.vl == 1).then_some(*n);
            *n += usize::from(e.vl == 1);
            Some(nth)
        })
        .collect();
    let keep_a = |p: u32, k: usize| !(p == 1 && matches!(nth_of_32[k], Some(2 | 3)));
    let a = frames_of(&t, 2, SRC_NET_A, 0, 0.0, 1, keep_a);
    let b = frames_of(&t, 2, SRC_NET_B, 3_500, 0.0, 1, |_, k| {
        nth_of_32[k].is_none()
    });
    let run = Run::build(meta(), Some(t), vec![a, b]);
    assert!(run.channels[1].frames.iter().all(|f| f.vl == 0x10));
    let after_gap = run.channels[0]
        .frames
        .iter()
        .position(|f| (f.vl, f.sn) == (0x20, 21))
        .expect("SN 21 of VL 32 on A");
    assert_eq!(
        sn_warnings(&run),
        [(0, idx32(after_gap), WarningKind::SnRejected { psn: 18 })]
    );
}

/// One channel of interface `eth0` with one VL 16 frame per `(src, sn)` of `seq`, 1 ms apart.
fn mixed_channel(seq: &[(u8, u8)]) -> RawChannel {
    let mut raw = RawChannel::new("eth0", None);
    for (k, &(src, sn)) in seq.iter().enumerate() {
        raw.push(i64::try_from(k).unwrap() * MS, &frame(0x10, src, sn));
    }
    raw
}

#[test]
fn a_port_with_frames_of_both_networks_checks_each_network_on_its_own() {
    // A and B copies interleave on one port: each network's SNs step by one
    let (a, b) = (SRC_NET_A, SRC_NET_B);
    let seq = [(a, 5), (b, 5), (a, 6), (b, 6), (a, 7), (b, 7)];
    let run = Run::build(meta(), None, vec![mixed_channel(&seq)]);
    assert!(
        run.warnings
            .iter()
            .any(|w| matches!(w.kind, WarningKind::NetworksMixed { .. })),
        "the port carries both networks"
    );
    assert_eq!(sn_warnings(&run), []);
}

#[test]
fn a_repeat_within_one_network_on_a_mixed_port_is_still_rejected() {
    // A repeats SN 5 with B's copy between; B's 6 follows its own 5
    let (a, b) = (SRC_NET_A, SRC_NET_B);
    let seq = [(a, 5), (b, 5), (a, 5), (b, 6)];
    let run = Run::build(meta(), None, vec![mixed_channel(&seq)]);
    assert_eq!(
        sn_warnings(&run),
        [(0, 2, WarningKind::SnRejected { psn: 5 })]
    );
}
