// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The reasons of the frame checks for the result file: each condition near its limits, several
//! that hold at one frame, and those of the headers against a second reading of the dictionary.

use super::*;
use crate::checks::testkit::{MF, Random, flags};
use crate::result::reasons::Reasons;

/// The reasons of the frame checks on table `t` and the records `recs` with `pauses`
/// ([`failing_over`]): the code, the place and the values of each. The checks give none unless they
/// are asked for, and the same failures either way.
fn over(t: &Table, recs: &[Rec], pauses: &[(usize, u64)]) -> Vec<String> {
    testkit::with_pauses(t, recs, pauses, |i| {
        let without = run_with(&FRAME_UIDS, REGISTRY, i);
        let detailed = Inputs {
            detailed: true,
            ..i.clone()
        };
        let mut with = run_with(&FRAME_UIDS, REGISTRY, &detailed);
        let mut reasons = std::mem::take(&mut with.reasons);
        assert_eq!(without, with);
        assert_eq!(without.reasons, Reasons::default());
        let mut lines = Vec::new();
        reasons.write(&mut lines).unwrap();
        let lines = String::from_utf8(lines).unwrap();
        lines.lines().map(short).collect()
    })
}

/// The reason line `line` without its kind and requirement.
fn short(line: &str) -> String {
    let words: Vec<&str> = line.split(' ').collect();
    [&words[2..3], &words[4..]].concat().join(" ")
}

/// Those of [`over`] without a pause.
fn reasons(t: &Table, recs: &[Rec]) -> Vec<String> {
    over(t, recs, &[])
}

/// Of `reasons` those of the codes that begin with one of `codes`.
fn only(codes: &[&str], mut reasons: Vec<String>) -> Vec<String> {
    reasons.retain(|r| codes.iter().any(|code| r.starts_with(code)));
    reasons
}

/// A frame of VL 19 in the identification `id` with the zero bytes `from..to` of its datagram.
fn part(id: u16, from: usize, to: usize, more: bool) -> Vec<u8> {
    let t = testkit::sample();
    testkit::frame(&t, VL19, &vec![0; to - from], id, flags(from, more), 0)
}

/// The reasons of the fragments `parts` of VL 19, 1 ms apart, of the codes `codes`.
fn of_parts(codes: &[&str], parts: &[Vec<u8>]) -> Vec<String> {
    only(
        codes,
        reasons(&testkit::sample(), &testkit::every_ms(parts)),
    )
}

/// Verifies TOR-TXCAP-161: the wrong constant, the wrong VL and the wrong `EtherType` hold at one
/// frame, and so does every fault of its IPv4 header.
#[test]
fn tor_txcap_161_conditions_of_one_frame_hold_each_by_itself() {
    let t = testkit::sample();
    let mut recs = valid(&t, 1);
    let d = &mut recs[VL17].data;
    d[0] = 7;
    d[5] = 0x99;
    d[12] = 0x86;
    // Version 5, header length 6, TOS 1, total length 1500, both flags, TTL 9, protocol 6.
    d[14..24].copy_from_slice(&[0x56, 1, 0x05, 0xDC, 0, 0, 0xC0, 0, 9, 6]);
    let found = only(&["ETH", "IPV4"], reasons(&t, &recs));
    let codes: Vec<&str> = found.iter().map(|r| r.split(' ').next().unwrap()).collect();
    let mut want = vec!["ETH-003", "ETH-004", "ETH-006", "ETH-008"];
    let of_ipv4: Vec<String> = (2..=10).map(|n| format!("IPV4-{n:03}")).collect();
    want.extend(of_ipv4.iter().map(String::as_str));
    assert_eq!(codes, want, "{found:#?}");
}

/// Verifies TOR-TXCAP-161: a UDP length that ends in the first fragment and is not that of the
/// complete datagram, and one that is, with a wrong checksum.
#[test]
fn tor_txcap_161_the_length_and_the_checksum_of_a_datagram_are_judged_beside_each_other() {
    let t = testkit::sample();
    let header = |length: u16, checksum: u16| -> Vec<u8> {
        let fields = [1003, 2003, length, checksum];
        fields.iter().flat_map(|v: &u16| v.to_be_bytes()).collect()
    };
    let of = |length, checksum, last: (usize, usize)| {
        let mut data = header(length, checksum);
        data.resize(24, 0);
        let first = testkit::frame(&t, VL19, &data, 1, MF, 0);
        of_parts(&["UDP"], &[first, part(1, last.0, last.1, false)])
    };
    assert_eq!(
        of(24, 9, (24, 32)),
        [
            "UDP-003 frame 1 found=24 bytes=24",
            "UDP-004 frame 1 found=24 expected=32",
            "UDP-006 frame 1",
        ]
    );
    assert_eq!(of(24, 0, (24, 32)).len(), 2);
    assert_eq!(
        of(25, 0, (24, 32)),
        ["UDP-004 frame 1 found=25 expected=32"]
    );
    assert_eq!(of(32, 0, (24, 32)), Vec::<String>::new());
    // The last fragment ends the datagram at byte 16, within the first one. By hand: the words of
    // the addresses 0a01 0203 e0e0 0013, 0011 and 0010, the header 03eb 07d3 0010 sum up to f8e6.
    let ends_within = of(16, 9, (8, 16));
    assert_eq!(
        ends_within,
        [
            "UDP-003 frame 1 found=16 bytes=24",
            "UDP-005 frame 1 found=0x0009 expected=0x0719",
        ]
    );
    assert_eq!(of(16, 0x0719, (8, 16)).len(), 1);
}

/// Verifies TOR-TXCAP-142, 143, 161: a header of 7 bytes is not whole, nor are UDP ports of 3.
/// The size of a message may be below 0.
#[test]
fn tor_txcap_161_what_a_first_fragment_holds_decides_what_is_judged() {
    let t = testkit::sample();
    // The UDP ports of no port, a length of 8.
    let data = [0, 1, 0, 2, 0, 8, 0, 0];
    let of = |len: usize| {
        let frame = testkit::frame(&t, VL17, &data[..len], 1, 0, 0);
        only(&["UDP", "MSG"], reasons(&t, &testkit::every_ms([frame])))
    };
    assert_eq!(
        of(3),
        [
            "MSG-010 frame 1 first=1 frames=1",
            "UDP-001 frame 1 bytes=3"
        ]
    );
    for (len, size) in [(4, -4), (7, -1)] {
        let want = [
            format!("MSG-007 frame 1 first=1 frames=1 size={size}"),
            format!("UDP-001 frame 1 bytes={len}"),
        ];
        assert_eq!(of(len), want);
    }
    assert_eq!(
        of(8),
        [
            "MSG-007 frame 1 first=1 frames=1 size=0",
            "UDP-002 frame 1 srcport=1 dstport=2 src=10.1.2.1 dst=224.224.0.17",
        ]
    );
}

/// Verifies TOR-TXCAP-142: the largest message is that of all ports of the addresses, and a port
/// that allows it has to be a queuing one when it comes in fragments.
#[test]
fn tor_txcap_142_the_size_of_a_message_near_its_limits() {
    // On VL 17 a sampling port of 40 bytes and a queuing one of 30, of the same addresses.
    let mut t = testkit::sample();
    let queuing = PortDef {
        max_msg: 30,
        depth: 1,
        mode: scope_decode::table::MODE_QUEUING,
        src_udp: 1009,
        ..t.ports[0]
    };
    t.ports.push(queuing);
    // The second part of a datagram whose first is not in the capture.
    let of = |size: usize| {
        let data = vec![0; size + 8 - 16];
        let frame = testkit::frame(&t, VL17, &data, 1, flags(16, false), 0);
        only(&["MSG"], reasons(&t, &testkit::every_ms([frame])))
    };
    assert_eq!(of(30), Vec::<String>::new());
    assert_eq!(of(31), ["MSG-009 frame 1 first=1 frames=1 size=31"]);
    assert_eq!(of(40), ["MSG-009 frame 1 first=1 frames=1 size=40"]);
    assert_eq!(
        of(41),
        ["MSG-008 frame 1 first=1 frames=1 size=41 limit=40"]
    );
}

/// Verifies TOR-TXCAP-142: a fragment that steps back and is no multiple of 8 has both reasons, and
/// the count is that of the frames up to it.
#[test]
fn tor_txcap_142_a_fragment_has_the_count_of_its_datagram_up_to_it() {
    let found = of_parts(
        &["MSG-001", "MSG-002", "MSG-004"],
        &[
            part(1, 0, 16, true),
            part(2, 16, 32, true),
            part(1, 8, 13, true),
            part(1, 16, 24, true),
            part(1, 24, 32, false),
        ],
    );
    assert_eq!(
        found,
        [
            "MSG-001 frame 3 first=1 frames=2 before=1 found=8 end=16",
            "MSG-002 frame 3 first=1 frames=2 found=5",
            "MSG-004 frame 4 first=1 frames=3 before=3 found=16 end=13",
        ]
    );
}

/// Verifies TOR-TXCAP-142: an identification taken again counts the datagram in progress, a frame
/// that interrupts one counts that one, also when it is in no datagram itself.
#[test]
fn tor_txcap_142_the_datagram_counted_is_the_one_in_progress() {
    let mut foreign = part(9, 0, 8, false);
    // Another protocol: a frame of the sub-VL in no datagram.
    foreign[23] = 6;
    let codes = ["MSG-003", "MSG-005", "MSG-006"];
    let found = of_parts(
        &codes,
        &[
            part(1, 0, 8, false),
            part(2, 0, 8, true),
            part(2, 8, 16, true),
            part(2, 0, 8, true),
            foreign,
            part(2, 8, 16, false),
            part(3, 8, 16, false),
        ],
    );
    assert_eq!(
        found,
        [
            "MSG-003 frame 4 first=2 frames=2 found=0x0002",
            "MSG-005 frame 4 first=2 frames=2 before=3",
            "MSG-005 frame 5 first=4 frames=1 before=4",
            "MSG-006 frame 7 before=6 found=8",
        ]
    );
}

/// Verifies TOR-TXCAP-142, 161: a pause with an entry of the VL ends what is judged across it.
#[test]
fn tor_txcap_142_a_pause_hides_what_was_before_it() {
    let t = testkit::sample();
    let recs = testkit::every_ms([part(1, 0, 8, true), part(2, 8, 16, false)]);
    let codes = ["MSG-005", "MSG-006", "SEQ-001", "SEQ-002"];
    let of = |pauses: &[(usize, u64)]| only(&codes, over(&t, &recs, pauses));
    assert_eq!(
        of(&[]),
        [
            "MSG-005 frame 2 first=1 frames=1 before=1",
            "MSG-006 frame 2 before=1 found=8",
            "SEQ-002 frame 2 expected=1 before=1",
        ]
    );
    assert_eq!(of(&[(1, 4)]), Vec::<String>::new());
}

/// The table's VLs of network A, by the dictionary's words: `vl_id`, `lmax`, source partition and
/// the destination of its port.
const VLS_OF_A: [(u16, usize, u8, [u8; 4]); 3] = [
    (17, 128, 1, [224, 224, 0, 17]),
    (18, 64, 2, [10, 3, 4, 5]),
    (19, 200, 3, [224, 224, 0, 19]),
];

/// The bytes of a range of a frame, in hex.
fn hex(bytes: &[u8]) -> String {
    let pairs: Vec<String> = bytes.iter().map(|b| format!("{b:02x}")).collect();
    pairs.concat()
}

/// The reasons of the Ethernet header, by the dictionary alone, of frame `d` of the End System in
/// record `n` of a capture of network A; the VL of the frame, when it has one.
fn ethernet(d: &[u8], n: usize, out: &mut Vec<String>) -> Option<usize> {
    let mut add = |code: &str, values: String| out.push(format!("ETH-{code} frame {n}{values}"));
    let len = d.len();
    if d[11] == 0x40 {
        let expected = "02:00:00:01:02:20";
        add(
            "001",
            format!(" found=02:00:00:01:02:40 expected={expected}"),
        );
    }
    if len < 14 {
        add("002", format!(" length={len}"));
    }
    let constant = d[..4] == [3, 0, 0, 0];
    if !constant {
        let found = hex(&d[..4]);
        add("003", format!(" found=0x{found} expected=0x03000000"));
    }
    let id = u16::from_be_bytes([d[4], d[5]]);
    if ![17, 18, 19, 21].contains(&id) {
        add("004", format!(" found=0x{id:04x}"));
    }
    if id == 21 {
        add("005", " found=0x0015".to_owned());
    }
    let ipv4 = len >= 14 && d[12..14] == [8, 0];
    if len >= 14 && !ipv4 {
        add("006", format!(" found=0x{}", hex(&d[12..14])));
    }
    let vl = VLS_OF_A.iter().position(|v| v.0 == id);
    let vl = vl.filter(|_| constant && ipv4);
    if len < 18 {
        add("007", format!(" length={len}"));
    }
    let total = (len >= 18).then(|| usize::from(d[16]) * 256 + usize::from(d[17]));
    if let Some(total) = total {
        let expected = 14 + (total + 1).max(46);
        if len != expected {
            add("008", format!(" found={len} expected={expected}"));
        }
    }
    if let Some(vl) = vl.filter(|&vl| len + 4 > VLS_OF_A[vl].1) {
        let limit = VLS_OF_A[vl].1;
        add("009", format!(" found={} limit={limit}", len + 4));
    }
    match total {
        Some(total) => {
            // After the IP packet, before the sequence number.
            if let Some(at) = (14 + total..len - 1).find(|&at| d[at] != 0) {
                add("010", format!(" offset={at} found=0x{:02x}", d[at]));
            }
        }
        None => add("011", String::new()),
    }
    vl
}

/// Those of the IPv4 header; `vl` is the VL of the frame.
fn ipv4(d: &[u8], n: usize, vl: Option<usize>, out: &mut Vec<String>) {
    let mut add = |code: &str, values: String| out.push(format!("IPV4-{code} frame {n}{values}"));
    let len = d.len();
    if len < 34 {
        add("001", format!(" length={len}"));
        if vl.is_some() {
            add("013", String::new());
        }
        return;
    }
    let h = &d[14..34];
    let mut check = |wrong: bool, code: &str, values: String| {
        if wrong {
            add(code, values);
        }
    };
    let expected = |found: u8, want: u8| format!(" found={found} expected={want}");
    check(h[0] / 16 != 4, "002", format!(" found={}", h[0] / 16));
    check(h[0] % 16 != 5, "003", format!(" found={}", h[0] % 16));
    let tos = format!(" found=0x{:02x} expected=0x00", h[1]);
    check(h[1] != 0, "004", tos);
    check(h[8] != 1, "005", expected(h[8], 1));
    check(h[9] != 17, "006", format!(" found={}", h[9]));
    check(h[6] >= 0x80, "007", String::new());
    check(h[6] % 0x80 >= 0x40, "008", String::new());
    let total = u32::from(h[2]) * 256 + u32::from(h[3]);
    check(
        !(21..=1499).contains(&total),
        "009",
        format!(" found={total}"),
    );
    // The sum of the words modulo 0xffff, but 0xffff for a multiple of it above 0.
    let word = |at: usize| u32::from(h[at]) * 256 + u32::from(h[at + 1]);
    let others: u32 = (0..20).step_by(2).filter(|&at| at != 10).map(word).sum();
    let sum = match others % 0xFFFF {
        0 if others > 0 => 0xFFFF,
        sum => sum,
    };
    let (found, want) = (word(10), 0xFFFF - sum);
    let zero = |field: u32| field.is_multiple_of(0xFFFF);
    let right = found == want || zero(found) && zero(want) && others > 0;
    let checksum = format!(" found=0x{found:04x} expected=0x{want:04x}");
    check(!right, "010", checksum);
    if let Some(vl) = vl {
        let (.., partition, dst) = VLS_OF_A[vl];
        let ip = |a: &[u8]| format!("{}.{}.{}.{}", a[0], a[1], a[2], a[3]);
        let source = [10, 1, 2, partition];
        let values = format!(" found={} expected={}", ip(&h[12..16]), ip(&source));
        check(h[12..16] != source, "011", values);
        check(
            h[16..20] != dst,
            "012",
            format!(" found={}", ip(&h[16..20])),
        );
    }
}

/// Changes frame `d` of the End System at random, its source an address of the End System after it.
fn change(d: &mut Vec<u8>, random: &mut Random) {
    let mut below = |n: u32| random.below(n);
    let byte = |n: u32| u8::try_from(n).unwrap();
    match below(11) {
        // Twice as often to a length near the ends of the headers.
        0 => d.truncate(12 + below(9) as usize),
        1 => d.truncate(30 + below(8) as usize),
        2 => d.extend(vec![byte(below(2)); 1 + below(70) as usize]),
        3 => d[11] = 0x40,
        4 => d[5] = byte(16 + below(8)),
        5 if d.len() >= 18 => {
            let total = [0, 19, 20, 21, 22, 27, 44, 45, 46, 47, 1499, 1500];
            let total: u16 = total[below(12) as usize];
            d[16..18].copy_from_slice(&total.to_be_bytes());
        }
        6 if d.len() >= 34 => fix_checksum(d),
        7 if d.len() >= 26 => d[24..26].fill([0, 0xFF][below(2) as usize]),
        8 => {
            let at = below(u32::try_from(d.len()).unwrap()) as usize;
            d[at] ^= 1 << below(8);
        }
        _ => {
            let at = below(u32::try_from(d.len()).unwrap().min(34)) as usize;
            d[at] = byte(below(256));
        }
    }
    d[6..11].copy_from_slice(&[2, 0, 0, 1, 2]);
    d[11] = if d[11] == 0x40 { 0x40 } else { 0x20 };
}

/// Verifies TOR-TXCAP-142, 143, 161: the reasons of the two headers of frames of any bytes and
/// length are those of a second reading of the dictionary, which shares no function with the
/// checks. Each code comes up.
#[test]
fn tor_txcap_142_143_161_the_header_reasons_are_those_of_the_dictionary() {
    let t = testkit::sample();
    let mut random = Random(20_261_227);
    let mut seen: Vec<String> = Vec::new();
    for _ in 0..400 {
        let mut recs = valid(&t, 4);
        for rec in &mut recs {
            for _ in 0..random.below(5) {
                change(&mut rec.data, &mut random);
            }
        }
        let mut want = Vec::new();
        for (n, rec) in (1..).zip(&recs) {
            let vl = ethernet(&rec.data, n, &mut want);
            ipv4(&rec.data, n, vl, &mut want);
        }
        let found = only(&["ETH", "IPV4"], reasons(&t, &recs));
        assert_eq!(found, want);
        seen.extend(
            found
                .iter()
                .map(|r| r.split(' ').next().unwrap().to_owned()),
        );
    }
    seen.sort();
    seen.dedup();
    assert_eq!(seen.len(), 11 + 13, "{seen:?}");
}
