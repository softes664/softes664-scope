// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! 031, 032, 033 and 039 on runs of the test kit, each with one change.
//!
//! In two periods of the sample run the records are, per period: VL 17 (index 0 of the table, one
//! frame of 83 bytes, IP total length 68), VL 18 (index 1, one frame of 60 bytes, IP total length
//! 36, padding bytes 50 to 58), the two fragments of VL 19 (index 2).

use super::*;
use crate::checks::testkit::{IPV6, rec};

/// The four checks of this file, in UID order.
const FOUR: [u16; 4] = [31, 32, 33, 39];

/// The lines of each of [`FOUR`] on table `t` and `recs`.
fn four(t: &Table, recs: &[Rec]) -> [Vec<String>; 4] {
    let lines = lines_of(t, recs);
    FOUR.map(|uid| of(uid, &lines))
}

/// Asserts that of [`FOUR`] exactly `failing` have a line, one each, a judging one at record `i`
/// of `recs`, when run on table `t`.
fn only_at(t: &Table, recs: &[Rec], i: usize, failing: &[u16]) {
    only_judged_at(t, recs, i, failing, &[]);
}

/// [`only_at`] of a record too short for the requirements of `unjudged`, each of which has one
/// line, blocked by the requirement given with it.
fn only_judged_at(t: &Table, recs: &[Rec], i: usize, failing: &[u16], unjudged: &[(u16, u16)]) {
    let place = place_of(recs, i);
    for (uid, lines) in FOUR.into_iter().zip(four(t, recs)) {
        if failing.contains(&uid) {
            let head = format!("FAIL TOR-TXCAP-{uid:03} {place} ");
            assert_eq!(lines.len(), 1, "{uid}: {lines:?}");
            assert!(lines[0].starts_with(&head), "{uid}: {lines:?}");
            assert!(!lines[0].contains("not judged"), "{uid}: {lines:?}");
        } else if let Some(&(_, by)) = unjudged.iter().find(|(u, _)| *u == uid) {
            assert_eq!(lines, [blocked(uid, by)]);
        } else {
            assert_eq!(lines, Vec::<String>::new(), "{uid}");
        }
    }
}

/// Record `i` of `recs` as a frame of its first `len` bytes.
fn cut(mut recs: Vec<Rec>, i: usize, len: usize) -> Vec<Rec> {
    recs[i].data.truncate(len);
    recs
}

/// The sample table with VL 19 of lmax 1518 and its port of `max_msg` 1471: one frame of 1514
/// bytes (IP total length 1499) per message.
fn long_frames() -> Table {
    let mut t = testkit::sample();
    t.vls[VL19].lmax = 1518;
    t.ports[2].max_msg = 1471;
    t
}

#[test]
fn a_valid_run_gives_no_line_of_the_four() {
    let t = testkit::sample();
    for lines in four(&t, &valid(&t, 3)) {
        assert_eq!(lines, Vec::<String>::new());
    }
}

#[test]
fn one_frame_with_a_fault_for_each_of_the_four_fails_them_all() {
    let t = testkit::sample();
    // EtherType 0x8600, TOS 0x10, padding from byte 51 with byte 52 set, 58 of 60 bytes.
    let recs = changed(&t, VL18, |d| {
        d[12] = 0x86;
        d[15] = 0x10;
        d[16..18].copy_from_slice(&37_u16.to_be_bytes());
        d[52] = 1;
    });
    only_at(&t, &cut(recs, VL18, 58), VL18, &FOUR);
}

#[test]
fn a_destination_constant_changed_fails_031_alone() {
    let t = testkit::sample();
    only_at(&t, &changed(&t, VL18, |d| d[0] = 0x04), VL18, &[31]);
}

#[test]
fn the_vl_id_of_the_receive_vl_fails_031_alone() {
    let t = testkit::sample();
    let id = t.vls[testkit::RECEIVE_VL].vl_id.to_be_bytes();
    let recs = changed(&t, VL17, |d| d[4..6].copy_from_slice(&id));
    only_at(&t, &recs, VL17, &[31]);
}

#[test]
fn the_vl_id_of_a_vl_of_network_b_only_fails_031_alone() {
    let t = testkit::sample();
    let id = t.vls[testkit::NETWORK_B_ONLY].vl_id.to_be_bytes();
    let recs = changed(&t, VL19, |d| d[4..6].copy_from_slice(&id));
    only_at(&t, &recs, VL19, &[31]);
}

#[test]
fn ethertype_86dd_fails_031_and_the_ipv4_fields_are_still_read() {
    let t = testkit::sample();
    let recs = changed(&t, VL17, |d| d[12..14].copy_from_slice(&IPV6));
    only_at(&t, &recs, VL17, &[31]);
    // A wrong total length behind that EtherType still fails 032, a wrong TTL 033.
    let recs = changed(&t, VL17, |d| {
        d[12..14].copy_from_slice(&IPV6);
        d[16..18].copy_from_slice(&70_u16.to_be_bytes());
        d[22] = 9;
    });
    only_at(&t, &recs, VL17, &[31, 32, 33]);
    // A padding byte 1 fails 039.
    let recs = changed(&t, VL18, |d| {
        d[12..14].copy_from_slice(&IPV6);
        d[52] = 1;
    });
    only_at(&t, &recs, VL18, &[31, 39]);
}

#[test]
fn a_record_of_12_or_13_bytes_from_the_board_fails_031_without_ethertype() {
    let t = testkit::sample();
    for len in [12, 13] {
        let mut recs = valid(&t, 2);
        let data = recs[VL18].data[..len].to_vec();
        recs[VL18] = rec(recs[VL18].stamp_ns, &data);
        only_judged_at(&t, &recs, VL18, &[31, 32, 33], &[(39, 32)]);
        // It has no VL, so 034 does not take it.
        assert_eq!(of(34, &lines_of(&t, &recs)), Vec::<String>::new(), "{len}");
        let [l031, ..] = four(&t, &recs);
        let want = format!("captured length {len} holds no EtherType");
        assert!(l031[0].ends_with(&format!(" {want}")), "{l031:?}");
        assert!(!l031[0].contains("destination"), "{l031:?}");
    }
}

#[test]
fn tor_txcap_031_names_only_what_is_wrong() {
    let t = testkit::sample();
    let destination = "destination 04:00:00:00:00:11 is not the table's constant and the vl_id \
                       of a transmit VL of network A";
    let ethertype = "EtherType 0x86dd is not 0x0800";
    let text = |dst0: u8, ethertype: [u8; 2]| {
        let recs = changed(&t, VL17, |d| {
            d[0] = dst0;
            d[12..14].copy_from_slice(&ethertype);
        });
        let [l031, ..] = four(&t, &recs);
        assert_eq!(l031.len(), 1, "{l031:?}");
        let head = format!("FAIL TOR-TXCAP-031 {} ", place_of(&recs, VL17));
        l031[0].strip_prefix(&head).unwrap().to_owned()
    };
    assert_eq!(text(3, IPV6), ethertype);
    assert_eq!(text(4, [0x08, 0x00]), destination);
    assert_eq!(text(4, IPV6), format!("{destination}; {ethertype}"));
}

#[test]
fn a_frame_of_another_ethertype_is_not_judged_by_the_lmax_of_its_destination() {
    // The 1514 bytes to VL 18, whose lmax is 64.
    let t = long_frames();
    let id = t.vls[VL18].vl_id.to_be_bytes();
    let recs = changed(&t, VL19, |d| {
        d[4..6].copy_from_slice(&id);
        d[12..14].copy_from_slice(&IPV6);
    });
    only_at(&t, &recs, VL19, &[31]);
}

#[test]
fn a_frame_of_another_ethertype_is_in_no_check_of_the_frames_of_a_vl() {
    let t = testkit::sample();
    let mut recs = valid(&t, 3);
    // Both fragments of VL 19 in the second period: from another address, to another UDP port,
    // and the second with another offset.
    let fragments = [4 + VL19, 4 + VL19 + 1];
    for i in fragments {
        let d = &mut recs[i].data;
        d[12..14].copy_from_slice(&IPV6);
        d[29] = 9;
        d[37] ^= 1;
    }
    recs[fragments[1]].data[21] = 1;
    for i in fragments {
        fix_checksum(&mut recs[i].data);
    }
    // 040 alone sees them, as a step of the numbers at the next frame of the VL.
    let uids = [31, 32, 33, 34, 35, 36, 37, 38, 39, 40, 43];
    let want: [(u16, &[usize]); 2] = [(31, &fragments), (40, &[8 + VL19])];
    judged_only_at(&uids, &t, &recs, &want);
}

#[test]
fn a_frame_of_14_bytes_fails_032_and_033_and_is_not_judged_by_034_and_039() {
    let t = testkit::sample();
    let mut recs = valid(&t, 2);
    let data = recs[VL17].data[..14].to_vec();
    recs[VL17] = rec(recs[VL17].stamp_ns, &data);
    only_judged_at(&t, &recs, VL17, &[32, 33], &[(39, 32)]);
    assert_eq!(of(34, &lines_of(&t, &recs)), [blocked(34, 33)]);
}

#[test]
fn a_frame_without_its_total_length_is_not_judged_by_039_and_the_others_are() {
    let t = testkit::sample();
    // Another frame with a padding byte 1.
    let recs = cut(changed(&t, VL18, |d| d[52] = 1), VL17, 17);
    let [.., l039] = four(&t, &recs);
    assert_eq!(l039.len(), 2, "{l039:?}");
    assert_eq!(l039[0], blocked(39, 32));
    let at = format!("FAIL TOR-TXCAP-039 {} ", place_of(&recs, VL18));
    assert!(l039[1].starts_with(&at), "{l039:?}");
    // The total length ends at byte 18: held, it places the padding past the frame.
    only_at(&t, &cut(valid(&t, 2), VL17, 18), VL17, &[32, 33]);
}

/// Verifies TOR-TXCAP-033, 039.
#[test]
fn a_total_length_of_0_takes_the_padding_from_byte_14_on() {
    let t = testkit::sample();
    let recs = changed(&t, VL18, |d| d[16..18].fill(0));
    only_at(&t, &recs, VL18, &[33, 39]);
    let [.., l039] = four(&t, &recs);
    let text = "byte 14 of the padding from byte 14 is 0x45, not 0";
    assert!(l039[0].ends_with(&format!(" {text}")), "{l039:?}");
}

#[test]
fn a_header_one_byte_short_fails_033_and_a_whole_one_is_judged() {
    let t = testkit::sample();
    let recs = cut(valid(&t, 2), VL17, 33);
    only_at(&t, &recs, VL17, &[32, 33]);
    let [.., l033, _] = four(&t, &recs);
    let text = "captured length 33 holds not the 20 bytes of the IPv4 header";
    assert!(l033[0].ends_with(&format!(" {text}")), "{l033:?}");
    only_at(&t, &cut(valid(&t, 2), VL17, 34), VL17, &[32]);
}

#[test]
fn a_frame_ending_within_its_total_length_fails_032_for_want_of_it() {
    let t = testkit::sample();
    for (len, text) in [
        (17, "captured length 17 holds no IP total length"),
        (
            18,
            "captured length 18 is not 14 + max(46, IP total length 68 + 1) = 83",
        ),
    ] {
        let recs = cut(valid(&t, 2), VL17, len);
        let [_, l032, ..] = four(&t, &recs);
        let want = format!("FAIL TOR-TXCAP-032 {} {text}", place_of(&recs, VL17));
        assert_eq!(l032, [want]);
    }
}

#[test]
fn a_byte_0_before_the_sn_fails_032_alone() {
    let t = testkit::sample();
    let recs = changed(&t, VL17, |d| {
        let at = d.len() - 1;
        d.insert(at, 0);
    });
    only_at(&t, &recs, VL17, &[32]);
}

#[test]
fn a_frame_that_ends_within_its_ip_packet_fails_032_and_no_039() {
    let t = testkit::sample();
    // The bytes from 34 on are UDP header and payload, not padding.
    let recs = cut(valid(&t, 2), VL17, 60);
    only_at(&t, &recs, VL17, &[32]);
}

#[test]
fn the_padding_a_frame_too_short_for_032_holds_is_judged() {
    let t = testkit::sample();
    let mut recs = valid(&t, 2);
    recs[VL18].data[55] = 1;
    // The last byte of a frame is its SN: byte 55 is padding in 57 bytes, and not held by 55.
    only_at(&t, &cut(recs.clone(), VL18, 57), VL18, &[32, 39]);
    only_at(&t, &cut(recs, VL18, 55), VL18, &[32]);
}

#[test]
fn a_frame_of_lmax_with_fcs_passes_and_one_byte_more_fails_032() {
    let t = long_frames();
    let recs = valid(&t, 2);
    assert_eq!(recs[VL19].data.len(), 1514);
    assert!(four(&t, &recs).iter().all(Vec::is_empty));
    let mut less = t.clone();
    less.vls[VL19].lmax = 1517;
    let lines = four(&less, &recs);
    // Two messages of VL 19 per period.
    assert_eq!(lines[1].len(), 4, "{lines:?}");
    assert!(lines[1][0].starts_with(&format!("FAIL TOR-TXCAP-032 {} ", place_of(&recs, VL19))));
    for l in [&lines[0], &lines[2], &lines[3]] {
        assert_eq!(*l, Vec::<String>::new());
    }
}

#[test]
fn the_lmax_is_that_of_the_destinations_vl_and_a_frame_without_one_has_none() {
    // The frame of VL 19 to VL 18's destination: 1514 bytes, far above VL 18's lmax of 64.
    let t = long_frames();
    let id = t.vls[VL18].vl_id.to_be_bytes();
    let recs = changed(&t, VL19, |d| d[4..6].copy_from_slice(&id));
    only_at(&t, &recs, VL19, &[32]);
    let recs = changed(&t, VL19, |d| d[4] = 0x77);
    only_at(&t, &recs, VL19, &[31]);
}

#[test]
fn each_field_of_the_ipv4_header_fails_033() {
    let t = testkit::sample();
    type Change = (&'static str, fn(&mut Vec<u8>));
    // Each change with the words of its failure.
    let changes: [Change; 7] = [
        ("version 6 is not 4", |d| d[14] = 0x65),
        ("header length 6 words is not 5", |d| d[14] = 0x46),
        ("TOS 0x10 is not the table's 0x00", |d| d[15] = 0x10),
        ("TTL 2 is not the table's 1", |d| d[22] = 2),
        ("protocol 6 is not 17", |d| d[23] = 6),
        ("DF flag set", |d| d[20] |= 0x40),
        ("reserved flag set", |d| d[20] |= 0x80),
    ];
    for (text, change) in changes {
        let recs = changed(&t, VL18, change);
        let lines = four(&t, &recs);
        assert_eq!(lines[2].len(), 1, "{text}: {lines:?}");
        assert!(lines[2][0].contains(text), "{text}: {lines:?}");
        only_at(&t, &recs, VL18, &[33]);
    }
}

#[test]
fn a_total_length_outside_21_to_1499_fails_033() {
    let t = testkit::sample();
    // The length of the frame no longer agrees with it; at 20 the UDP header reads as padding.
    for (total, failing) in [(20_u16, &[32, 33, 39][..]), (1500, &[32, 33])] {
        let recs = changed(&t, VL17, |d| {
            d[16..18].copy_from_slice(&total.to_be_bytes());
        });
        only_at(&t, &recs, VL17, failing);
    }
    for total in [21_u16, 1499] {
        let recs = changed(&t, VL17, |d| {
            d[16..18].copy_from_slice(&total.to_be_bytes());
        });
        let [.., l033, _] = four(&t, &recs);
        assert_eq!(l033, Vec::<String>::new(), "{total}");
    }
}

/// Verifies TOR-TXCAP-033.
#[test]
fn a_checksum_field_of_0xffff_or_0x0000_is_right_where_the_sum_of_the_others_is_0xffff() {
    let t = testkit::sample();
    // The identification that makes the sum of the nine other words 0xffff.
    let mut recs = changed(&t, VL17, |d| d[18..20].fill(0));
    let d = &mut recs[VL17].data;
    d.copy_within(24..26, 18);
    d[24..26].fill(0);
    assert_eq!(testkit::checksum(&d[14..34]), 0);
    let with_field = |field: u16| {
        let mut recs = recs.clone();
        recs[VL17].data[24..26].copy_from_slice(&field.to_be_bytes());
        recs
    };
    for right in [0x0000, 0xFFFF] {
        only_at(&t, &with_field(right), VL17, &[]);
    }
    for wrong in [0x0001, 0x8000, 0xFFFE, 0x7FFF] {
        only_at(&t, &with_field(wrong), VL17, &[33]);
    }
}

#[test]
fn a_checksum_with_any_one_bit_changed_fails_033_alone() {
    let t = testkit::sample();
    for bit in 0..16 {
        let mut recs = valid(&t, 2);
        let field = &mut recs[VL19].data[24..26];
        field[bit / 8] ^= 1 << (bit % 8);
        only_at(&t, &recs, VL19, &[33]);
    }
}

#[test]
fn a_checksum_one_off_fails_033_alone() {
    let t = testkit::sample();
    let mut recs = valid(&t, 2);
    let d = &mut recs[VL19].data;
    let c = u16::from_be_bytes([d[24], d[25]]).wrapping_add(1);
    d[24..26].copy_from_slice(&c.to_be_bytes());
    only_at(&t, &recs, VL19, &[33]);
}

#[test]
fn the_tables_ttl_changed_fails_033_at_every_frame() {
    let mut t = testkit::sample();
    let recs = valid(&t, 2);
    t.ttl = 2;
    let lines = four(&t, &recs);
    assert_eq!(lines[2].len(), recs.len(), "{lines:?}");
    for (i, l) in lines[2].iter().enumerate() {
        assert!(l.starts_with(&format!("FAIL TOR-TXCAP-033 {} ", place_of(&recs, i))));
    }
    for l in [&lines[0], &lines[1], &lines[3]] {
        assert_eq!(*l, Vec::<String>::new());
    }
}

#[test]
fn tor_txcap_033_the_tos_is_that_of_the_table() {
    let mut t = testkit::sample();
    let of_0 = valid(&t, 2);
    t.tos = 0x20;
    judged_only_at(&FOUR, &t, &valid(&t, 2), &[]);
    let every: Vec<usize> = (0..of_0.len()).collect();
    let lines = judged_only_at(&FOUR, &t, &of_0, &[(33, &every)]);
    let text = "TOS 0x00 is not the table's 0x20";
    assert!(lines.iter().all(|l| l.ends_with(&format!(" {text}"))));
}

#[test]
fn a_padding_byte_1_fails_039_alone() {
    let t = testkit::sample();
    let recs = changed(&t, VL18, |d| d[52] = 1);
    only_at(&t, &recs, VL18, &[39]);
}

#[test]
fn a_frame_with_7_bytes_of_padding_passes() {
    let mut t = testkit::sample();
    // A datagram of 18 bytes: IP total length 38, padding bytes 52 to 58.
    t.ports[1].max_msg = 10;
    let recs = valid(&t, 2);
    let d = &recs[VL18].data;
    assert_eq!((d.len(), u16::from_be_bytes([d[16], d[17]])), (60, 38));
    assert!(four(&t, &recs).iter().all(Vec::is_empty));
}

/// Verifies TOR-TXCAP-032, 039.
#[test]
fn a_total_length_of_45_leaves_no_padding_and_one_of_46_makes_the_frame_longer() {
    // Total length, captured length, the first byte after the IP packet.
    for (total, len, end) in [(44_u16, 60, 58), (45, 60, 59), (46, 61, 60)] {
        let mut t = testkit::sample();
        t.ports[VL17].max_msg = total - 28;
        let recs = valid(&t, 2);
        let d = &recs[VL17].data;
        assert_eq!(
            (d.len(), u16::from_be_bytes([d[16], d[17]])),
            (len, total),
            "{total}"
        );
        // The last byte of the packet is not 0 and no padding.
        assert_ne!(d[end - 1], 0, "{total}");
        only_at(&t, &recs, VL17, &[]);
        // One byte more or less than that length fails 032.
        let mut longer = recs.clone();
        longer[VL17].data.insert(end, 0);
        only_at(&t, &longer, VL17, &[32]);
        only_at(&t, &cut(recs.clone(), VL17, len - 1), VL17, &[32]);
        // Byte 58 is padding at a total length of 44 alone.
        let ones = changed(&t, VL17, |d| d[58] = 1);
        let failing: &[u16] = if total == 44 { &[39] } else { &[] };
        only_at(&t, &ones, VL17, failing);
    }
}
