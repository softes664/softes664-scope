// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The frames, the VL rows and the board's values of a run.
use super::*;

#[test]
fn a_run_has_its_rows_from_the_frames_without_a_table() {
    let raw = frames_of(&two_vls(0x01), 1, SRC_NET_A, 9 * MS, all);
    let run = Run::build(meta(), None, vec![raw.clone()]);
    let ch = &run.channels[0];
    let rows: Vec<u16> = ch.vls.iter().map(|r| r.vl_id).collect();
    assert_eq!(rows, [0x10, 0x20]);
    assert!((ch.vls.iter()).all(|r| (r.bag_ns, r.lmax) == (None, None)));
    assert_eq!(ch.frames[0].t_ns, 0);
    assert!(ch.frames.iter().all(|f| f.wire_ns.is_none()));
}

#[test]
fn the_speed_of_the_capture_goes_before_that_of_the_table() {
    let t = two_vls(0x01); // 100 Mb/s
    let raw = frames_of(&t, 1, SRC_NET_A, 0, all);
    for (speed_mbps, table, want, wire_ns) in [
        (Some(10), Some(&t), Some(10), Some(67_200)),
        (Some(10), None, Some(10), Some(67_200)),
        (None, Some(&t), Some(100), Some(6720)),
        (Some(0), Some(&t), Some(100), Some(6720)),
        (None, None, None, None),
    ] {
        let m = Meta {
            speed_mbps,
            ..meta()
        };
        let run = Run::build(m, table.cloned(), vec![raw.clone()]);
        assert_eq!(run.speed_mbps(), want);
        assert_eq!(run.channels[0].frames[0].wire_ns, wire_ns);
    }
}

/// The largest table there is opens at once: its rows are not looked up one by one.
#[test]
fn a_table_of_65535_vls_has_its_rows_in_no_time() {
    let vls: Vec<_> = (0..u16::MAX).map(|vl| (vl, 128, 0x03)).collect();
    let entries: Vec<_> = (0..u16::MAX).map(|i| (u32::from(i), i)).collect();
    let t = table(&vls, &entries);
    let start = std::time::Instant::now();
    let run = Run::build(meta(), Some(t), vec![RawChannel::new("eth0", Some(Net::A))]);
    let took = start.elapsed();
    assert_eq!(run.channels[0].vls.len(), 65_535);
    // several seconds with a search of the table per row
    assert!(took.as_secs() < 3, "{took:?}");
}

#[test]
fn a_row_has_the_values_of_the_table_and_the_frames_of_its_vl() {
    let t = two_vls(0x03);
    let a = frames_of(&t, 4, SRC_NET_A, 5 * MS, all);
    let b = frames_of(&t, 4, SRC_NET_B, 5 * MS, all);
    // given B first: A is still the first channel
    let run = Run::build(meta(), Some(t), vec![b, a]);
    assert_eq!(
        [0, 1].map(|c| run.channels[c].net),
        [Some(Net::A), Some(Net::B)]
    );
    for ch in &run.channels {
        assert_eq!((ch.frames.len(), ch.frames[0].t_ns), (4 * 48, 0));
        assert_eq!(ch.frames[0].wire_ns, Some(6720));
        let rows = ch.vls.iter().map(|r| (r.vl_id, r.bag_ns, r.frames.len()));
        let want = [(0x10, Some(4 * MS), 4 * 32), (0x20, Some(8 * MS), 4 * 16)];
        assert_eq!(rows.collect::<Vec<_>>(), want);
        for row in &ch.vls {
            let of_vl = |&i: &u32| ch.frames[i as usize].vl == row.vl_id;
            assert!(row.frames.iter().all(of_vl) && row.frames.is_sorted());
        }
    }
}

#[test]
fn frames_of_every_kind_keep_their_place_and_their_bytes() {
    let host = [0x00, 0x1b, 0x21, 0x3c, 0x4d, SRC_NET_A];
    let mut raw = RawChannel::new("eth0", Some(Net::A));
    raw.mac = Some(host);
    raw.push(0, &frame(0x10, SRC_NET_A, 0));
    raw.push(3 * MS, &[0u8; 10]); // short: no whole Ethernet header
    raw.push(MS, &frame(0x20, 0x99, 0)); // the source MAC names no network
    raw.push(2 * MS, &arp(host));
    let run = Run::build(meta(), Some(two_vls(0x01)), vec![raw.clone()]);
    let ch = &run.channels[0];
    let kinds: Vec<FrameKind> = ch.frames.iter().map(|f| f.kind).collect();
    let other = FrameKind::Other(Proto::Arp);
    let short = FrameKind::Unparsed(Unparsed::Short);
    assert_eq!(kinds, [FrameKind::Data, FrameKind::Data, other, short]);
    let records: Vec<u32> = ch.frames.iter().map(|f| f.record).collect();
    assert_eq!(records, [1, 3, 4, 2], "in the order of time");
    assert_eq!(
        &ch.data[ch.frames[1].bytes.start..][..6],
        &[3, 0, 0, 0, 0, 0x20]
    );
    assert_eq!((ch.frames[1].net, ch.net), (Some(Net::A), Some(Net::A)));
    let from_host = |run: &Run| -> Vec<bool> {
        let frames = run.channels[0].frames.iter();
        frames.map(|f| f.from_host).collect()
    };
    assert_eq!(from_host(&run), [false, false, true, false]);
    // without the port's MAC no frame is known as the host's
    raw.mac = None;
    let run = Run::build(meta(), Some(two_vls(0x01)), vec![raw]);
    assert_eq!(from_host(&run), [false; 4]);
}

#[test]
fn a_vl_frame_is_on_the_row_of_its_vl_whatever_the_constant_of_the_table() {
    let mut other = frame(0x20, SRC_NET_A, 0);
    other[1] = 0x55;
    let mut raw = RawChannel::new("eth0", None);
    raw.push(0, &frame(0x10, SRC_NET_A, 0));
    raw.push(MS, &other);
    for table in [Some(two_vls(0x01)), None] {
        let run = Run::build(meta(), table, vec![raw.clone()]);
        let ch = &run.channels[0];
        assert!(ch.frames.iter().all(|f| f.kind == FrameKind::Data));
        let rows: Vec<_> = ch.vls.iter().map(|r| (r.vl_id, &r.frames[..])).collect();
        assert_eq!(rows, [(0x10, &[0][..]), (0x20, &[1][..])]);
    }
}

/// Each destination has both bits of a VL address.
#[test]
fn broadcast_and_ipv6_multicast_are_on_no_row() {
    let mut ipv4 = frame(0x10, SRC_NET_A, 0);
    ipv4[..6].fill(0xff);
    let mut ipv6 = arp([2, 0, 0, 0, 0, SRC_NET_A]);
    ipv6[..6].copy_from_slice(&[0x33, 0x33, 0, 0, 0, 0x10]);
    ipv6[12..14].copy_from_slice(&[0x86, 0xdd]);
    let other = Proto::Ether { ethertype: 0x86dd };
    for (bytes, proto) in [
        (arp([2, 0, 0, 0, 0, SRC_NET_A]), Proto::Arp),
        (ipv4, Proto::Udp),
        (ipv6, other),
    ] {
        for table in [Some(two_vls(0x01)), None] {
            let mut raw = RawChannel::new("eth0", Some(Net::A));
            raw.push(0, &bytes);
            let run = Run::build(meta(), table, vec![raw]);
            let ch = &run.channels[0];
            assert_eq!(ch.frames[0].kind, FrameKind::Other(proto));
            assert_eq!(ch.vls.len(), if run.table.is_some() { 2 } else { 0 });
            assert!(ch.vls.iter().all(|r| r.frames.is_empty()), "{proto:?}");
        }
    }
}

#[test]
fn a_channel_counts_what_a_search_for_frames_of_no_vl_and_of_the_host_finds() {
    let host = [0x00, 0x1b, 0x21, 0x3c, 0x4d, SRC_NET_A];
    let mut raw = RawChannel::new("eth0", Some(Net::A));
    raw.mac = Some(host);
    let mut ipv6 = arp([2; 6]);
    ipv6[12..14].copy_from_slice(&[0x86, 0xdd]);
    let short = vec![0; 10]; // not parsed: no other traffic
    let vl = frame(0x10, SRC_NET_A, 0);
    for (t, bytes) in (0..).zip([ipv6, arp(host), vl, arp([2; 6]), short]) {
        raw.push(t * MS, &bytes);
    }
    let run = Run::build(meta(), None, vec![raw]);
    let ch = &run.channels[0];
    let ipv6 = Proto::Ether { ethertype: 0x86dd };
    assert_eq!(ch.other_counts(), [(Proto::Arp, 2), (ipv6, 1)]);
    assert_eq!((ch.unparsed_frames(), ch.host_frames()), (1, 1));
    let found = |text| {
        let query = crate::query::parse(text).unwrap();
        crate::query::find(&run, &query).unwrap().len()
    };
    let counts = ["other", "unparsed", "host"].map(found);
    assert_eq!(counts, [3, 1, 1]);

    let mut raw = RawChannel::new("eth0", Some(Net::A));
    raw.push(0, &frame(0x10, SRC_NET_A, 0));
    let ch = &Run::build(meta(), None, vec![raw]).channels[0];
    let counts = (ch.other_counts(), ch.unparsed_frames(), ch.host_frames());
    assert_eq!(counts, (vec![], 0, 0));
}

#[test]
fn a_run_has_the_values_of_the_console_log() {
    let c = crate::console::parse(
        "es_tx_run: run tpm=0x00000bb8 speed=0x00000064 periods=0x00000028\n\
         es_tx_run: net net=0x00000000 late_max=0x0000001d lb=0x00000249\n\
         es_tx_run: net net=0x00000001 late_max=0x00000000 lb=0x00000072\n",
    );
    let m = Meta::from_console(&c);
    let run = (m.tpm, m.speed_mbps, m.periods);
    assert_eq!(run, (Some(3000), Some(100), Some(40)));
    let of_net = |net| [m.lb(net), m.late_max(net)].map(|t| t.and_then(BoardTime::ns));
    assert_eq!(of_net(Net::A), [Some(195_000), Some(9_666)]);
    assert_eq!(of_net(Net::B), [Some(38_000), Some(0)]);
    assert_eq!(m.lb_source, Some(LbSource::Console));

    let bad = crate::console::parse("es_tx_run: run tpm=0x00000000 speed=0x00000064\n");
    let m = Meta::from_console(&bad);
    assert_eq!((m.tpm, m.lb_a_ns, m.speed_mbps), (None, None, Some(100)));
}
