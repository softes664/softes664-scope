// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! 034, 035 and 043 on runs of the test kit, each with one change, and 035 and 043 on datagrams
//! built for them.
//!
//! In two periods of the sample run the records are, per period: VL 17 (index 0 of the table,
//! port 0: 10.1.2.1 to 224.224.0.17, UDP 1001 to 2001, `max_msg` 40), VL 18 (index 1, port 1:
//! 10.1.2.2 to 10.3.4.5 unicast, UDP 1002 to 2002, `max_msg` 8), the two fragments of VL 19
//! (index 2, port 2: 10.1.2.3 to 224.224.0.19, UDP 1003 to 2003, `max_msg` 200).

use scope_decode::table::{DST_UNICAST, MODE_QUEUING, PortDef};

use super::*;
use crate::checks::testkit::IPV6;

/// The checks of each frame's addresses and of each datagram's UDP header.
const TWO: [u16; 2] = [34, 35];

/// The frame of VL 17 in the second period of the records of [`valid`].
const VL17_AGAIN: usize = 4;

/// The lines of 034 and 035 on table `t` and `recs`.
fn two_in(t: &Table, recs: &[Rec]) -> [Vec<String>; 2] {
    let lines = lines_of(t, recs);
    TWO.map(|uid| of(uid, &lines))
}

/// Asserts that of 034 and 035 exactly `failing` have lines on table `t` and `recs`, one
/// judging line at each record of `at` and no other; gives those lines.
fn only_at(t: &Table, recs: &[Rec], at: &[usize], failing: &[u16]) -> Vec<String> {
    let want: Vec<(u16, &[usize])> = failing.iter().map(|&uid| (uid, at)).collect();
    judged_only_at(&TWO, t, recs, &want)
}

/// [`changed`] with the IPv4 source of record `i` set to `src`.
fn with_src(t: &Table, i: usize, src: [u8; 4]) -> Vec<Rec> {
    changed(t, i, |d| d[26..30].copy_from_slice(&src))
}

/// [`changed`] with the IPv4 destination of record `i` set to `dst`.
fn with_dst(t: &Table, i: usize, dst: [u8; 4]) -> Vec<Rec> {
    changed(t, i, |d| d[30..34].copy_from_slice(&dst))
}

#[test]
fn a_valid_run_gives_no_034_or_035_line() {
    let t = testkit::sample();
    for lines in two_in(&t, &valid(&t, 3)) {
        assert_eq!(lines, Vec::<String>::new());
    }
}

#[test]
fn another_source_fails_034_and_035() {
    let t = testkit::sample();
    // 10.1.2.2 is the source of the port of VL 18, not of a port of VL 17.
    let lines = only_at(&t, &with_src(&t, VL17, [10, 1, 2, 2]), &[VL17], &[34, 35]);
    assert!(lines[0].contains("10.1.2.2"), "{lines:?}");
}

#[test]
fn another_multicast_destination_fails_034_and_035() {
    let t = testkit::sample();
    let lines = only_at(
        &t,
        &with_dst(&t, VL17, [224, 224, 0, 18]),
        &[VL17],
        &[34, 35],
    );
    assert!(lines[0].contains("224.224.0.18"), "{lines:?}");
}

#[test]
fn another_unicast_destination_fails_034_and_035() {
    let t = testkit::sample();
    let recs = with_dst(&t, VL18, [10, 3, 4, 6]);
    only_at(&t, &recs, &[VL18], &[34, 35]);
}

#[test]
fn a_vl_id_of_two_bytes_is_both_bytes_of_the_multicast_destination() {
    let mut t = testkit::sample();
    t.vls[0].vl_id = 0x0111;
    let t = testkit::decoded(&t).table;
    let recs = valid(&t, 2);
    assert_eq!(recs[VL17].data[30..34], [224, 224, 1, 17]);
    only_at(&t, &recs, &[], &[]);
    // Its low byte alone fails at every frame of the VL.
    let mut low = recs;
    for i in [VL17, VL17_AGAIN] {
        low[i].data[32] = 0;
        fix_checksum(&mut low[i].data);
    }
    only_at(&t, &low, &[VL17, VL17_AGAIN], &[34, 35]);
}

#[test]
fn a_later_fragment_with_the_addresses_of_no_port_fails_034_at_it() {
    let t = testkit::sample();
    let recs = with_src(&t, VL19_SECOND, [10, 1, 2, 4]);
    let lines = only_at(&t, &recs, &[VL19_SECOND], &[34]);
    let text = "addresses 10.1.2.4 to 224.224.0.19 are not those of a transmit port of VL 19";
    assert!(lines[0].ends_with(&format!(" {text}")), "{lines:?}");
}

#[test]
fn a_later_fragment_with_the_addresses_of_another_port_of_its_vl_passes_034() {
    let mut t = testkit::sample();
    let mut p = t.ports[2];
    (p.dst_kind, p.dst_user_id, p.dst_partition) = (DST_UNICAST, 0x0304, 4);
    t.ports.push(p);
    let t = testkit::decoded(&t).table;
    // The run is the sample's, so no message goes to the new port.
    let mut recs = valid(&testkit::sample(), 2);
    recs[VL19_SECOND].data[30..34].copy_from_slice(&[10, 3, 4, 4]);
    fix_checksum(&mut recs[VL19_SECOND].data);
    only_at(&t, &recs, &[], &[]);
}

#[test]
fn a_later_fragment_is_judged_by_034_without_the_addresses_of_the_first() {
    let t = testkit::sample();
    let mut recs = valid(&t, 2);
    recs[VL19].data.truncate(33);
    assert_eq!(of(34, &lines_of(&t, &recs)), [blocked(34, 33)]);
    let out = outcome_of(check_034, &t, &recs);
    assert_eq!((out.failures, out.blocked_by), (vec![], Some(UID_033)));
}

#[test]
fn another_udp_source_port_fails_035_alone() {
    let t = testkit::sample();
    let lines = only_at(&t, &with_u16(&t, VL17, 34, 1009), &[VL17], &[35]);
    assert!(lines[0].contains("1009"), "{lines:?}");
}

#[test]
fn another_udp_destination_port_fails_035_alone() {
    let t = testkit::sample();
    only_at(&t, &with_u16(&t, VL19, 36, 2001), &[VL19], &[35]);
}

#[test]
fn a_udp_length_not_that_of_the_datagram_fails_035_alone() {
    let t = testkit::sample();
    let lines = only_at(&t, &with_u16(&t, VL17, 38, 71), &[VL17], &[35]);
    assert!(lines[0].contains("UDP length 71"), "{lines:?}");
    assert!(lines[0].contains("48 bytes"), "{lines:?}");
}

#[test]
fn a_wrong_udp_checksum_fails_035_alone() {
    let t = testkit::sample();
    let lines = only_at(&t, &with_u16(&t, VL17, 40, 0x1234), &[VL17], &[35]);
    assert!(lines[0].contains("0x1234"), "{lines:?}");
}

#[test]
fn a_first_fragment_whose_ip_length_holds_no_udp_header_fails_035_alone() {
    let t = testkit::sample();
    for total in [25_usize, 20] {
        let mut recs = valid(&t, 2);
        let d = testkit::datagram(&t, 0, 1);
        recs[VL17].data = testkit::frame(&t, 0, &d[..total - 20], 1, 0, 0);
        let lines = only_at(&t, &recs, &[VL17], &[35]);
        assert!(
            lines[0].contains(&format!("total length {total}")),
            "{lines:?}"
        );
    }
}

#[test]
fn a_port_with_another_udp_destination_and_no_message_of_it_passes() {
    let mut t = testkit::sample();
    let mut p = t.ports[0];
    p.dst_udp = 2009;
    t.ports.push(p);
    let t = testkit::decoded(&t).table;
    only_at(&t, &valid(&testkit::sample(), 2), &[], &[]);
}

#[test]
fn a_frame_without_a_vl_gives_neither() {
    let t = testkit::sample();
    let recs = changed(&t, VL17, |d| {
        d[5] = 99;
        d[26..30].copy_from_slice(&[10, 9, 9, 9]);
    });
    only_at(&t, &recs, &[], &[]);
}

#[test]
fn tor_txcap_007_a_frame_that_ends_within_its_headers_blocks_034_alone_by_033() {
    let t = testkit::sample();
    for len in [33, 21, 14] {
        let mut recs = valid(&t, 2);
        recs[VL17].data.truncate(len);
        assert_eq!(two_in(&t, &recs), [vec![blocked(34, 33)], vec![]], "{len}");
    }
    // With the addresses 034 judges; 035 has no datagram.
    for len in [34, 40] {
        let mut recs = valid(&t, 2);
        recs[VL17].data.truncate(len);
        only_at(&t, &recs, &[], &[]);
    }
    // Other frames are still judged.
    let mut recs = with_src(&t, VL18, [10, 1, 2, 9]);
    recs[VL17].data.truncate(30);
    let at = place_of(&recs, VL18);
    let [l34, l35] = two_in(&t, &recs);
    // The run line comes before the frame lines.
    assert_eq!((l34.len(), l35.len()), (2, 1), "{l34:?} {l35:?}");
    assert_eq!(l34[0], blocked(34, 33));
    assert!(l34[1].starts_with(&format!("FAIL TOR-TXCAP-034 {at} ")));
    assert!(l35[0].starts_with(&format!("FAIL TOR-TXCAP-035 {at} ")));
}

#[test]
fn a_frame_of_another_ethertype_without_its_addresses_does_not_block_034() {
    let t = testkit::sample();
    for len in [14, 33] {
        let mut recs = changed(&t, VL17, |d| d[12..14].copy_from_slice(&IPV6));
        recs[VL17].data.truncate(len);
        only_at(&t, &recs, &[], &[]);
        assert_eq!(of(31, &lines_of(&t, &recs)).len(), 1, "{len}");
    }
}

/// The UDP datagram of a message of `len` bytes of port `port` of `t`, its checksum 0.
fn message(t: &Table, port: usize, len: usize) -> Vec<u8> {
    let p = &t.ports[port];
    let mut d = Vec::new();
    for v in [p.src_udp, p.dst_udp, u16::try_from(8 + len).unwrap(), 0] {
        d.extend_from_slice(&v.to_be_bytes());
    }
    d.extend(testkit::payload(5, len));
    d
}

/// `d` with its UDP length `length`.
fn of_length(mut d: Vec<u8>, length: u16) -> Vec<u8> {
    d[4..6].copy_from_slice(&length.to_be_bytes());
    d
}

/// The records, 1 ms apart, of the datagram `d` of port `port` of `t` sent as `parts`: of each the
/// first byte, the end and whether more fragments follow.
fn sent(t: &Table, port: usize, d: &[u8], parts: &[(usize, usize, bool)]) -> Vec<Rec> {
    let frame = |&(from, to, more): &(usize, usize, bool)| {
        let flags = testkit::flags(from, more);
        testkit::frame(t, port, &d[from..to], 7, flags, 0)
    };
    testkit::every_ms(parts.iter().map(frame))
}

/// The indices of `parts` ([`sent`]) at which `check` fails, no pause between them.
fn failing(
    check: CheckFn,
    t: &Table,
    (port, d): (usize, &[u8]),
    parts: &[(usize, usize, bool)],
) -> Vec<usize> {
    failing_over(check, t, &sent(t, port, d, parts), &[])
}

/// Of a datagram of 208 bytes: whole in two fragments, without the second, and with a hole between
/// the two.
const WHOLE: [(usize, usize, bool); 2] = [(0, 160, true), (160, 208, false)];
const CUT: [(usize, usize, bool); 1] = [WHOLE[0]];
const HOLE: [(usize, usize, bool); 2] = [WHOLE[0], (168, 208, false)];

#[test]
fn tor_txcap_035_the_ip_data_hold_a_udp_header_of_8_bytes() {
    let t = testkit::sample();
    let d = message(&t, 0, 0);
    assert_eq!(d.len(), 8);
    for end in 0..=8 {
        let want: &[usize] = if end < 8 { &[0] } else { &[] };
        let parts = [(0, end, false)];
        assert_eq!(failing(check_035, &t, (0, &d), &parts), want, "{end}");
    }
    // The first fragment of a cut datagram holds one too.
    for end in 0..8 {
        let parts = [(0, end, true)];
        let recs = sent(&t, 0, &d, &parts);
        assert_eq!(failing_over(check_035, &t, &recs, &[]), [0], "{end}");
        let lines = of(35, &lines_of(&t, &recs));
        assert!(lines[0].contains("below the 8 of a UDP"), "{lines:?}");
    }
    let lines = of(35, &lines_of(&t, &sent(&t, 0, &d, &[(0, 7, false)])));
    assert!(lines[0].contains("total length 27"), "{lines:?}");
}

/// The sample table with a second port on VL 17 (index 5): unicast to 10.3.4.4 and UDP 1009 to
/// 2009.
fn unicast_on_vl17() -> Table {
    let mut t = testkit::sample();
    t.ports.push(PortDef {
        dst_kind: DST_UNICAST,
        dst_user_id: 0x0304,
        dst_partition: 4,
        src_udp: 1009,
        dst_udp: 2009,
        ..t.ports[0]
    });
    t
}

#[test]
fn tor_txcap_035_the_addresses_and_the_udp_ports_are_those_of_one_port() {
    let t = unicast_on_vl17();
    let one = [(0, 48, false)];
    // The frames of either port with the UDP ports of either.
    for (addresses, udp) in [(0, 0), (5, 5), (0, 5), (5, 0)] {
        let d = message(&t, udp, 40);
        let want: &[usize] = if addresses == udp { &[] } else { &[0] };
        let found = failing(check_035, &t, (addresses, &d), &one);
        assert_eq!(found, want, "{addresses} {udp}");
        let found = failing(check_043, &t, (addresses, &d), &one);
        assert_eq!(found, want, "{addresses} {udp}");
    }
}

#[test]
fn tor_txcap_035_the_addresses_and_the_udp_ports_of_a_cut_datagram_are_judged() {
    let t = testkit::sample();
    let right = message(&t, 2, 200);
    let mut wrong = right.clone();
    wrong[0..2].copy_from_slice(&999_u16.to_be_bytes());
    // Without the last part, and with a hole.
    for parts in [&CUT[..], &HOLE] {
        assert_eq!(failing(check_035, &t, (2, &right), parts), [], "{parts:?}");
        let recs = sent(&t, 2, &wrong, parts);
        let lines = judged_only_at(&[35], &t, &recs, &[(35, &[0])]);
        assert!(lines[0].contains("UDP ports 999 to 2003"), "{lines:?}");
        let mut recs = sent(&t, 2, &right, parts);
        for r in &mut recs {
            r.data[29] = 9;
        }
        let lines = judged_only_at(&[35], &t, &recs, &[(35, &[0])]);
        assert!(lines[0].contains("addresses 10.1.2.9 to"), "{lines:?}");
    }
}

#[test]
fn tor_txcap_035_a_first_fragment_with_more_to_come_has_a_udp_length_above_its_data() {
    let t = testkit::sample();
    let d = message(&t, 2, 200);
    // Of the cut datagram nothing else shows the length.
    for (length, want) in [
        (0, &[0][..]),
        (159, &[0]),
        (160, &[0]),
        (161, &[]),
        (9999, &[]),
    ] {
        let d = of_length(d.clone(), length);
        assert_eq!(failing(check_035, &t, (2, &d), &CUT), want, "{length}");
    }
    // A datagram with a hole is cut too.
    let d161 = of_length(d.clone(), 161);
    assert_eq!(failing(check_035, &t, (2, &d161), &HOLE), []);
    // Of a complete one the length is that of all its data.
    let d160 = of_length(d, 160);
    assert_eq!(failing(check_035, &t, (2, &d160), &WHOLE), [0]);
    let lines = of(35, &lines_of(&t, &sent(&t, 2, &d160, &WHOLE)));
    assert!(lines[0].contains("UDP length 160"), "{lines:?}");
}

#[test]
fn tor_txcap_035_the_udp_length_of_a_complete_datagram_is_that_of_its_data() {
    let t = testkit::sample();
    for (port, parts) in [(0, &[(0, 48, false)][..]), (2, &WHOLE)] {
        let len = parts.last().unwrap().1;
        let d = message(&t, port, len - 8);
        for (length, want) in [(len - 1, &[0][..]), (len, &[]), (len + 1, &[0])] {
            let d = of_length(d.clone(), u16::try_from(length).unwrap());
            assert_eq!(failing(check_035, &t, (port, &d), parts), want, "{length}");
        }
    }
}

#[test]
fn tor_txcap_035_a_checksum_of_a_complete_datagram_is_0_or_right() {
    let t = testkit::sample();
    let right = testkit::with_udp_checksum(&t, 2, message(&t, 2, 200));
    assert_ne!(right[6..8], [0, 0]);
    let mut wrong = right.clone();
    wrong[207] ^= 1;
    let three = [(0, 80, true), (80, 160, true), (160, 208, false)];
    for parts in [&[(0, 208, false)][..], &WHOLE, &three] {
        assert_eq!(failing(check_035, &t, (2, &right), parts), [], "{parts:?}");
        assert_eq!(failing(check_035, &t, (2, &wrong), parts), [0], "{parts:?}");
    }
    // Of a cut one it is not judged: without the last part, with a hole.
    assert_eq!(failing(check_035, &t, (2, &wrong), &CUT), []);
    let hole = [(0, 80, true), (160, 208, false)];
    assert_eq!(failing(check_035, &t, (2, &wrong), &hole), []);
}

#[test]
fn tor_txcap_035_the_checksum_is_over_the_later_copy_of_an_overlap() {
    let t = testkit::sample();
    let right = testkit::with_udp_checksum(&t, 2, message(&t, 2, 16));
    assert_ne!(right[6..8], [0, 0]);
    let mut wrong = right.clone();
    wrong[8..16].fill(0xee);
    // Bytes 0 to 16 of one, then 8 to 24 of the other; they differ in the overlap only.
    for (first, second, want) in [(&wrong, &right, &[][..]), (&right, &wrong, &[0])] {
        let mut recs = sent(&t, 2, first, &[(0, 16, true)]);
        recs.extend(sent(&t, 2, second, &[(8, 24, false)]));
        let recs = testkit::every_ms(recs.iter().map(|r| &r.data));
        let lines = judged_only_at(&[35], &t, &recs, &[(35, want)]);
        for line in lines {
            assert!(line.contains("UDP checksum"), "{line}");
        }
    }
}

#[test]
fn tor_txcap_035_a_datagram_without_its_first_fragment_is_not_judged() {
    let t = testkit::sample();
    let d = [0xff; 208];
    for parts in [&WHOLE[1..], &[(8, 160, true), (160, 208, false)]] {
        assert_eq!(failing(check_035, &t, (2, &d), parts), [], "{parts:?}");
    }
    // Nor a later fragment of one that has it.
    let mut d = message(&t, 2, 200);
    d[160..].fill(0xff);
    assert_eq!(failing(check_035, &t, (2, &d), &WHOLE), []);
}

/// A step back, its last fragment ending at byte 20 below the end 24 of the one before.
const STEP_BACK: [(usize, usize, bool); 3] = [(0, 8, true), (8, 24, true), (16, 20, false)];

#[test]
fn tor_txcap_035_after_a_step_back_the_datagram_ends_with_its_last_fragment() {
    let t = testkit::sample();
    for (length, want) in [(20, &[][..]), (24, &[0])] {
        let d = of_length(message(&t, 2, 16), length);
        let found = failing(check_035, &t, (2, &d), &STEP_BACK);
        assert_eq!(found, want, "{length}");
    }
    // The checksum is over the 20 bytes.
    let d = testkit::with_udp_checksum(&t, 2, message(&t, 2, 12));
    let d = [&d[..], &[0xff; 4]].concat();
    assert_eq!(failing(check_035, &t, (2, &d), &STEP_BACK), []);
}

#[test]
fn tor_txcap_043_ip_data_that_end_before_the_udp_header_does_are_no_failure() {
    let t = testkit::sample();
    let d = message(&t, 0, 40);
    for end in [7, 4] {
        let parts = [(0, end, false)];
        assert_eq!(failing(check_035, &t, (0, &d), &parts), [0], "{end}");
        assert_eq!(failing(check_043, &t, (0, &d), &parts), [], "{end}");
    }
}

#[test]
fn tor_txcap_043_a_message_is_not_above_the_max_msg_of_its_port() {
    let t = testkit::sample();
    for len in [0, 1, 39, 40] {
        let parts = [(0, 8 + len, false)];
        let d = message(&t, 0, len);
        assert_eq!(failing(check_043, &t, (0, &d), &parts), [], "{len}");
        assert_eq!(failing(check_035, &t, (0, &d), &parts), [], "{len}");
    }
    let recs = sent(&t, 0, &message(&t, 0, 41), &[(0, 49, false)]);
    let lines = judged_only_at(&[35, 43], &t, &recs, &[(43, &[0])]);
    for want in ["byte 49", "max_msg 40", "VL 17"] {
        assert!(lines[0].contains(want), "{want}: {lines:?}");
    }
}

#[test]
fn tor_txcap_043_a_fragment_needs_a_queuing_port() {
    let mut t = testkit::sample();
    let d = message(&t, 0, 40);
    // Each alone in its datagram, on a sampling port.
    let first = [(0, 16, true)];
    let last = [(16, 24, false)];
    assert_eq!(failing(check_043, &t, (0, &d), &first), [0]);
    assert_eq!(failing(check_043, &t, (0, &d), &last), [0]);
    let lines = of(43, &lines_of(&t, &sent(&t, 0, &d, &first)));
    assert!(lines[0].contains("no queuing"), "{lines:?}");
    (t.ports[0].mode, t.ports[0].depth) = (MODE_QUEUING, 1);
    assert_eq!(failing(check_043, &t, (0, &d), &first), []);
    assert_eq!(failing(check_043, &t, (0, &d), &last), []);
}

#[test]
fn tor_txcap_043_the_udp_ports_name_the_port_of_the_addresses_that_sizes_a_message() {
    // Port 2 of max_msg 200, port 5 of 300, both queuing and of the same addresses.
    let t = two_sizes_on_vl19();
    for (port, max) in [(2, 200), (5, 300)] {
        for (len, want) in [(max, &[][..]), (max + 1, &[1])] {
            let d = message(&t, port, len);
            let parts = [(0, 160, true), (160, d.len(), false)];
            assert_eq!(failing(check_043, &t, (port, &d), &parts), want, "{len}");
        }
    }
    // Without the first fragment the larger one allows it, whichever sent it.
    let d = message(&t, 2, 301);
    assert_eq!(failing(check_043, &t, (2, &d), &[(160, 308, false)]), []);
    assert_eq!(failing(check_043, &t, (2, &d), &[(160, 309, false)]), [0]);
}

#[test]
fn tor_txcap_043_fragments_are_sized_by_the_queuing_ports_only() {
    // On VL 19 a sampling port of max_msg 150 and a queuing one of 100, of the same addresses.
    let mut t = two_sizes_on_vl19();
    t.ports[5].max_msg = 100;
    (t.ports[2].max_msg, t.ports[2].mode, t.ports[2].depth) = (150, t.ports[0].mode, 0);
    let d = message(&t, 2, 150);
    assert_eq!(failing(check_043, &t, (2, &d), &[(80, 108, false)]), []);
    assert_eq!(failing(check_043, &t, (2, &d), &[(80, 109, false)]), [0]);
    assert_eq!(failing(check_043, &t, (2, &d), &[(0, 158, false)]), []);
    assert_eq!(failing(check_043, &t, (2, &d), &[(0, 80, true)]), [0]);
}

#[test]
fn tor_txcap_043_a_cut_datagram_is_judged_by_the_end_of_its_last_fragment() {
    let t = testkit::sample();
    let d = message(&t, 2, 300);
    for (parts, want) in [
        (&[(0, 160, true), (160, 208, true)][..], &[][..]),
        (&[(0, 160, true), (160, 216, true)], &[1]),
        (&[(0, 160, true), (208, 216, true)], &[1]),
        // After a step back by the last one, though byte 216 was shown.
        (&[(0, 160, true), (160, 216, true), (200, 208, false)], &[]),
        (&[(0, 160, true), (160, 216, true), (200, 209, false)], &[2]),
    ] {
        assert_eq!(failing(check_043, &t, (2, &d), parts), want, "{parts:?}");
    }
}

#[test]
fn tor_txcap_043_a_datagram_of_the_addresses_of_no_port_fails_at_its_last_frame() {
    let t = testkit::sample();
    let d = message(&t, 2, 200);
    for parts in [&WHOLE[..], &WHOLE[1..], &CUT] {
        let mut recs = sent(&t, 2, &d, parts);
        for r in &mut recs {
            r.data[29] = 9;
        }
        let last = parts.len() - 1;
        assert_eq!(failing_over(check_043, &t, &recs, &[]), [last], "{parts:?}");
        let lines = of(43, &lines_of(&t, &recs));
        assert!(lines[0].contains("10.1.2.9"), "{lines:?}");
    }
}

#[test]
fn tor_txcap_043_a_first_fragment_without_its_udp_ports_leaves_only_the_line_blocked_by_035() {
    let t = testkit::sample();
    let d = message(&t, 0, 40);
    // Beside a datagram above max_msg on VL 18, which is still judged.
    let other = sent(&t, 1, &message(&t, 1, 9), &[(0, 17, false)]).remove(0);
    for end in 0..=4 {
        for source in [1, 9] {
            let mut recs = sent(&t, 0, &d, &[(0, end, false)]);
            recs[0].data[29] = source;
            // The bytes after the IP data would complete the UDP ports.
            recs[0].data[34..38].copy_from_slice(&d[..4]);
            recs.push(other.clone());
            recs[1].stamp_ns += 1_000_000;
            let lines = lines_of(&t, &recs);
            let of_035 = format!("FAIL TOR-TXCAP-035 {} ", place_of(&recs, 0));
            let of_035 = |l: &&String| l.starts_with(&of_035);
            assert_eq!(lines.iter().filter(of_035).count(), 1, "{lines:?}");
            let mut want = Vec::new();
            if end < 4 {
                want.push(blocked(43, 35));
            } else if source == 9 {
                want.push(format!("FAIL TOR-TXCAP-043 {} ", place_of(&recs, 0)));
            }
            want.push(format!("FAIL TOR-TXCAP-043 {} ", place_of(&recs, 1)));
            let found = of(43, &lines);
            assert_eq!(found.len(), want.len(), "{end} {source}: {found:?}");
            for (line, want) in found.iter().zip(&want) {
                assert!(line.starts_with(want), "{end} {source}: {found:?}");
            }
        }
    }
}

#[test]
fn tor_txcap_043_a_later_fragment_does_not_give_the_ports_a_first_one_lacks() {
    let t = testkit::sample();
    let recs = sent(
        &t,
        2,
        &message(&t, 2, 300),
        &[(0, 3, true), (8, 308, false)],
    );
    let out = outcome_of(check_043, &t, &recs);
    assert_eq!((out.failures, out.blocked_by), (vec![], Some(35)));
}

#[test]
fn tor_txcap_007_udp_ports_of_no_port_fail_043_and_block_nothing() {
    let t = testkit::sample();
    let mut d = message(&t, 0, 40);
    d[0..2].copy_from_slice(&999_u16.to_be_bytes());
    let recs = sent(&t, 0, &d, &[(0, 48, false)]);
    let lines = judged_only_at(&[35, 43], &t, &recs, &[(35, &[0]), (43, &[0])]);
    for line in &lines {
        assert!(line.contains("999 to 2001"), "{lines:?}");
    }
    let mut d = message(&t, 2, 200);
    d[2..4].copy_from_slice(&999_u16.to_be_bytes());
    let recs = sent(&t, 2, &d, &WHOLE);
    judged_only_at(&[35, 43], &t, &recs, &[(35, &[0]), (43, &[1])]);
}

#[test]
fn tor_txcap_007_a_frame_in_no_datagram_leaves_035_and_043_without_a_line() {
    let t = testkit::sample();
    for len in [14, 21, 33, 40] {
        for i in [VL17, VL19, VL19_SECOND] {
            let mut recs = valid(&t, 2);
            recs[i].data.truncate(len);
            judged_only_at(&[35, 43], &t, &recs, &[]);
        }
    }
}

#[test]
fn tor_txcap_043_datagrams_that_interleave_fail_each_at_its_own_last_frame() {
    let t = testkit::sample();
    let d = message(&t, 2, 201);
    let parts = [
        (0, 160, true),
        (0, 160, true),
        (160, 209, false),
        (160, 209, false),
    ];
    let mut recs = sent(&t, 2, &d, &parts);
    for i in [1, 2] {
        recs[i].data[19] = 8;
        fix_checksum(&mut recs[i].data);
    }
    let want: [(u16, &[usize]); 1] = [(43, &[2, 3])];
    judged_only_at(&[35, 36, 37, 43], &t, &recs, &want);
}

#[test]
fn tor_txcap_012_the_lines_of_043_do_not_grow_with_the_ports_of_a_vl() {
    // The tails of VL 19 end at byte 208, above every max_msg.
    let recs = without(valid(&testkit::sample(), 1), VL19);
    let lines_with = |ports: u16| {
        let mut t = testkit::sample();
        t.ports[2].max_msg = 100;
        let more = (1..ports).map(|k| PortDef {
            src_udp: 2000 + k,
            ..t.ports[2]
        });
        let more: Vec<PortDef> = more.collect();
        t.ports.extend(more);
        of(43, &lines_of(&t, &recs))
    };
    let few = lines_with(2);
    assert_eq!(few.len(), 1, "{few:?}");
    assert_eq!(lines_with(200), few);
}
