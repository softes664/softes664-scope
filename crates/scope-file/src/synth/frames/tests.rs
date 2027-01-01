// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
use scope_core::frame::{Net, SRC_NET_AT};
use scope_core::table;
use scope_decode::bytes::be16;
use scope_decode::rules::rules;

use super::*;
use crate::scenario::{Planned, Scenario};
use crate::synth::table_bytes;
use crate::test_table::{Records, mixed, mixed_with_receive_vls, tx_port, tx_vl};

/// Where the data of a first frame begin.
const DATA: usize = ETH_HDR + IP_HDR + UDP_HDR;

/// The bytes written in `text`, two hexadecimal digits each.
fn hex(text: &str) -> Vec<u8> {
    let bytes = text.split_whitespace();
    bytes.map(|b| u8::from_str_radix(b, 16).unwrap()).collect()
}

/// The frames of `periods` periods of `records` at 100 Mb/s with numbered messages.
fn sent(records: &Records, periods: u32) -> Vec<Planned> {
    frames_at(records, periods, 100)
}

/// The same at `speed_mbps`.
fn frames_at(records: &Records, periods: u32, speed_mbps: u32) -> Vec<Planned> {
    let scenario = Scenario {
        table: records.table(speed_mbps),
        periods,
        data: Data::Numbered,
        faults: vec![],
    };
    let frames = scenario.frames().unwrap_or_else(|e| panic!("{e}"));
    frames.planned
}

/// The frames of VL `vl` on `net` among `frames`.
fn on(frames: &[Planned], net: Net, vl: u16) -> Vec<&Planned> {
    let of_vl = frames.iter().filter(|p| p.net == net && p.vl == vl);
    of_vl.collect()
}

/// The table of one VL with one port that sends messages of `len` bytes.
fn one_port(vl_id: u16, lmax: u16, udp: u16, len: u16) -> Table {
    let mut r = Records {
        vls: vec![tx_vl(vl_id, lmax)],
        ports: vec![tx_port("ONE", 0, udp, len)],
        entries: Vec::new(),
    };
    r.send(0, 0);
    table::parse(&r.table(100)).unwrap()
}

/// The first frame of message `n` of `len` bytes on VL 17 to UDP port 5000.
fn numbered(n: u32, len: u16) -> Vec<u8> {
    let t = one_port(17, 1518, 4000, len);
    let mut vl = VlFrames::new(&t, 0, 0, Data::Numbered).with_first_n(&[n]);
    vl.next_frame(&t).0
}

#[test]
fn the_tables_of_the_helper_are_right() {
    for records in [mixed(), mixed_with_receive_vls()] {
        for speed in [10, 100, 1000] {
            let d = scope_decode::table::decode(&records.table(speed)).unwrap();
            assert_eq!(d.diagnostics, []);
            assert_eq!(rules(&d.table), []);
            assert_eq!(d.table.speed_mbps, speed);
            assert_eq!(d.table.vls, records.vls);
            assert_eq!(d.table.ports, records.ports);
            assert_eq!(d.table.entries, records.entries);
            // no two overlap: `Scenario::frames` refuses those
            let frames = frames_at(&records, 2, speed);
            let count = |net, vl| on(&frames, net, vl).len();
            let counts = [33, 34, 291].map(|vl| (count(Net::A, vl), count(Net::B, vl)));
            assert_eq!(counts, [(32, 32), (16, 0), (0, 8)]);
        }
    }
}

/// Frames 0, 1, 3, 4 and 6 of VL 33: one of each of its ports, and the last one of a message in
/// three frames.
const OF_VL_33: [(usize, &str); 5] = [
    // port LONG, message 1 of 200 bytes from its begin
    (
        0,
        "03 00 00 00 00 21 02 00 00 02 03 20 08 00
         45 10 00 6c 00 00 20 00 03 11 a9 69 0a 02 03 05 e0 e0 00 21
         0b bb 0f a3 00 d0 00 00
         00 00 00 01 00 00 00 c8 00 21 0f a3
         00 00 00 01 00 0c 00 c8 00 21 0f a3
         00 00 00 01 00 18 00 c8 00 21 0f a3
         00 00 00 01 00 24 00 c8 00 21 0f a3
         00 00 00 01 00 30 00 c8 00 21 0f a3
         00 00 00 01 00 3c 00 c8 00 21 0f a3
         00 00 00 01 00 48 00 c8
         00",
    ),
    // port SAMPLING, 20 bytes
    (
        1,
        "03 00 00 00 00 21 02 00 00 02 03 20 08 00
         45 10 00 30 00 01 00 00 03 11 c9 a4 0a 02 03 05 e0 e0 00 21
         0b b9 0f a1 00 1c 00 00
         00 00 00 01 00 00 00 14 00 21 0f a1
         00 00 00 01 00 0c 00 14
         01",
    ),
    // port UNICAST, to user ID 0x0405, partition 9
    (
        3,
        "03 00 00 00 00 21 02 00 00 02 03 20 08 00
         45 10 00 6c 00 02 20 00 03 11 7b 5c 0a 02 03 05 0a 04 05 09
         0b ba 0f a2 00 6c 00 00
         00 00 00 01 00 00 00 64 00 21 0f a2
         00 00 00 01 00 0c 00 64 00 21 0f a2
         00 00 00 01 00 18 00 64 00 21 0f a2
         00 00 00 01 00 24 00 64 00 21 0f a2
         00 00 00 01 00 30 00 64 00 21 0f a2
         00 00 00 01 00 3c 00 64 00 21 0f a2
         00 00 00 01 00 48 00 64
         03",
    ),
    // port LONG, message 1 from byte 168
    (
        4,
        "03 00 00 00 00 21 02 00 00 02 03 20 08 00
         45 10 00 34 00 00 00 16 03 11 c9 8b 0a 02 03 05 e0 e0 00 21
         00 00 00 01 00 a8 00 c8 00 21 0f a3
         00 00 00 01 00 b4 00 c8 00 21 0f a3
         00 00 00 01 00 c0 00 c8
         04",
    ),
    // port SHORT, 81 bytes in one frame
    (
        6,
        "03 00 00 00 00 21 02 00 00 02 03 20 08 00
         45 10 00 6d 00 03 00 00 03 11 c9 65 0a 02 03 05 e0 e0 00 21
         0b bc 0f a4 00 59 00 00
         00 00 00 01 00 00 00 51 00 21 0f a4
         00 00 00 01 00 0c 00 51 00 21 0f a4
         00 00 00 01 00 18 00 51 00 21 0f a4
         00 00 00 01 00 24 00 51 00 21 0f a4
         00 00 00 01 00 30 00 51 00 21 0f a4
         00 00 00 01 00 3c 00 51 00 21 0f a4
         00 00 00 01 00 48 00 51 00
         06",
    ),
];

#[test]
fn a_frame_of_each_port_byte_for_byte() {
    // six frames of VL 291 take two periods
    let frames = sent(&mixed(), 2);
    let vl33 = on(&frames, Net::A, 33);
    for (nth, bytes) in OF_VL_33 {
        assert_eq!(vl33[nth].bytes, hex(bytes), "frame {nth}");
    }
    // port ONLY_A: 17 bytes, the most of one frame of Lmax 64
    let only_a = "03 00 00 00 00 22 02 00 00 02 03 20 08 00
                  45 10 00 2d 00 00 00 00 03 11 c9 a6 0a 02 03 06 e0 e0 00 22
                  0b bd 0f a5 00 19 00 00
                  00 00 00 01 00 00 00 11 00 22 0f a5
                  00 00 00 01 00
                  00";
    assert_eq!(on(&frames, Net::A, 34)[0].bytes, hex(only_a));
    // port ONLY_B: the last 840 of 8200 bytes, the message from byte 7352 on, which is byte 8 of a
    // record
    let last = on(&frames, Net::B, 291)[5];
    let begin = "03 00 00 00 01 23 02 00 00 02 03 40 08 00
                 45 10 03 5c 00 00 03 98 03 11 c1 dd 0a 02 03 07 e0 e0 01 23
                 01 23 0f a6
                 00 00 00 01 1c bc 20 00 01 23 0f a6";
    let begin = hex(begin);
    assert_eq!(last.bytes[..begin.len()], begin);
    // byte 8191 is byte 7 of the record of offset 8184
    let end = hex("00 00 00 01 1f f8 20 00 05");
    assert_eq!(last.bytes[last.bytes.len() - end.len()..], end);
    assert_eq!(last.bytes.len(), 14 + 20 + 840 + 1);
}

#[test]
fn sub_vls_take_turns_by_frame_and_ports_by_message() {
    let frames = sent(&mixed(), 1);
    let (sampling, unicast, long, short) = (0, 1, 2, 3);
    // port, number of its message, place in the IP payload, IPv4 identification
    let expected = [
        (long, 1, 0, 0),
        (sampling, 1, 0, 1),
        (long, 1, 88, 0),
        (unicast, 1, 0, 2),
        (long, 1, 176, 0),
        (unicast, 1, 88, 2),
        (short, 1, 0, 3),
        (sampling, 2, 0, 4),
        (long, 2, 0, 5),
        (unicast, 2, 0, 6),
        (long, 2, 88, 5),
        (unicast, 2, 88, 6),
    ];
    for net in [Net::A, Net::B] {
        let vl33 = on(&frames, net, 33);
        for (nth, (port, n, at, ip_id)) in expected.into_iter().enumerate() {
            let p = vl33[nth];
            let port = Some(port);
            assert_eq!(p.message, Message { port, n, at }, "frame {nth}");
            assert_eq!(p.ip_id(), ip_id, "frame {nth}");
            let units = be16(&p.bytes, IP_FLAGS_FRAG.start).unwrap() & 0x1FFF;
            assert_eq!(usize::from(units) * 8, at, "frame {nth}");
        }
    }
}

#[test]
fn a_message_of_numbered_records() {
    let sixteen = hex("00 00 00 03 00 00 00 10 00 11 13 88 00 00 00 03");
    assert_eq!(numbered(3, 16)[DATA..DATA + 16], sixteen);
    assert_eq!(numbered(3, 2)[DATA..DATA + 2], [0, 3]);
    let of = |len: u16| {
        let f = numbered(0x0102_0304, len);
        f[DATA..DATA + usize::from(len)].to_vec()
    };
    assert_eq!(of(1), hex("04"));
    assert_eq!(of(2), hex("03 04"));
    assert_eq!(of(3), hex("02 03 04"));
    assert_eq!(of(4), hex("01 02 03 04"));
    assert_eq!(of(12), hex("01 02 03 04 00 00 00 0c 00 11 13 88"));
    assert_eq!(of(13), hex("01 02 03 04 00 00 00 0d 00 11 13 88 01"));
}

#[test]
fn a_message_goes_in_one_frame_when_it_fits() {
    // Lmax, message, IP payload of each of its frames
    let cases: [(u16, u16, &[u16]); 6] = [
        (64, 17, &[25]),
        (64, 18, &[24, 2]),
        (65, 18, &[26]),
        (65, 19, &[24, 3]),
        (128, 81, &[89]),
        (128, 82, &[88, 2]),
    ];
    for (lmax, len, payloads) in cases {
        let t = one_port(17, lmax, 4000, len);
        let mut vl = VlFrames::new(&t, 0, 0, Data::Numbered);
        let mut at = 0;
        for (i, &payload) in payloads.iter().enumerate() {
            let (f, message) = vl.next_frame(&t);
            let what = format!("Lmax {lmax}, message {len}, frame {i}");
            assert_eq!((message.n, message.at), (1, at), "{what}");
            assert_eq!(be16(&f, IP_TOTAL_LEN.start), Some(20 + payload), "{what}");
            let more = i + 1 < payloads.len();
            let flags = be16(&f, IP_FLAGS_FRAG.start).unwrap();
            assert_eq!(flags & IP_MF != 0, more, "{what}");
            assert_eq!(f.len(), (35 + usize::from(payload)).max(60), "{what}");
            at += usize::from(payload);
        }
        let (_, next) = vl.next_frame(&t);
        assert_eq!((next.n, next.at), (2, 0), "Lmax {lmax}, message {len}");
    }
}

#[test]
fn receive_vls_change_no_frame() {
    let what = |records: &Records| -> Vec<_> {
        let of = |p: Planned| (p.net, p.t_ns, p.vl, p.nth, p.bytes);
        sent(records, 3).into_iter().map(of).collect()
    };
    let without = what(&mixed());
    assert_eq!(without.len(), 3 * (2 * 16 + 8 + 4));
    assert_eq!(what(&mixed_with_receive_vls()), without);
}

#[test]
fn copies_differ_in_the_network_alone_and_the_sn_wraps_to_1() {
    let frames = sent(&mixed(), 17);
    let (a, b) = (on(&frames, Net::A, 33), on(&frames, Net::B, 33));
    assert_eq!((a.len(), b.len()), (272, 272));
    // an entry at 0 us
    assert_eq!((a[0].t_ns, a[1].t_ns), (0, 8_000_000));
    for (a, b) in a.iter().zip(&b) {
        assert_eq!((a.t_ns, a.nth, a.message), (b.t_ns, b.nth, b.message));
        assert_eq!((a.bytes[SRC_NET_AT], b.bytes[SRC_NET_AT]), (0x20, 0x40));
        let mut copy = b.bytes.clone();
        copy[SRC_NET_AT] = 0x20;
        assert_eq!(copy, a.bytes);
    }
    let sns: Vec<u8> = a.iter().map(|p| p.sn()).collect();
    assert_eq!(sns[..3], [0, 1, 2]);
    assert_eq!(sns[253..258], [253, 254, 255, 1, 2]);
}

#[test]
fn a_vl_without_a_transmit_port_sends_64_bytes() {
    let mut t = one_port(17, 1518, 4000, 100);
    t.ports[0].dir = scope_decode::table::DIR_RX;
    let mut vl = VlFrames::new(&t, 0, 0, Data::Offsets);
    let (f, message) = vl.next_frame(&t);
    let port = None;
    assert_eq!(message, Message { port, n: 1, at: 0 });
    assert_eq!(f[IP_SRC], [10, 2, 3, 0]);
    assert_eq!(f[IP_DST], [224, 224, 0, 17]);
    assert_eq!(f[UDP_SRC.start..DATA], [0, 0, 0, 0, 0, 72, 0, 0]);
    let data: Vec<u8> = (8..72).collect();
    assert_eq!(f[DATA..f.len() - 1], data);
}

#[test]
fn frames_have_tx_100_sizes() {
    let t = table::parse(&table_bytes()).unwrap();
    let mut s = VlFrames::new(&t, 2, 1, Data::Offsets);
    let (a, b) = (s.next_frame(&t).0, s.next_frame(&t).0);
    // tx_100's VL 19: a 2000-byte message in fragments of 1507 and 571 bytes
    assert_eq!((a.len(), b.len()), (1507, 571));
    assert_eq!((a[a.len() - 1], b[b.len() - 1]), (1, 2));
    assert_eq!(ipv4_checksum(&a[ETH_HDR..ETH_HDR + IP_HDR]), 0);
}

#[test]
fn a_short_message_is_padded_before_its_sn() {
    let mut t = table::parse(&table_bytes()).unwrap();
    let port = t.ports.iter_mut().find(|p| p.vl == 0).unwrap();
    port.max_msg = 1;
    let (f, _) = VlFrames::new(&t, 0, 7, Data::Offsets).next_frame(&t);
    assert_eq!(f.len(), MIN_FRAME_LEN);
    assert_eq!(f[f.len() - 1], 7);
    // the IPv4 total length still counts the UDP header and the one byte of message only
    let total = be16(&f, IP_TOTAL_LEN.start).unwrap();
    assert_eq!(usize::from(total), IP_HDR + UDP_HDR + 1);
    assert!(f[DATA + 1..f.len() - 1].iter().all(|&b| b == 0));
}

#[test]
fn sn_wraps_from_255_to_1() {
    assert_eq!(next_sn(0), 1);
    assert_eq!(next_sn(254), 255);
    assert_eq!(next_sn(255), 1);
}
