// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The selection of the board frames: by source, in file order, the other records counted, and the
//! VL of each frame and of its destination, on inputs of the test kit.

use super::*;
use crate::checks::testkit::{self, IPV6, NETWORK_B_ONLY, RECEIVE_VL, Rec, rec};
use crate::pcapng::{self, Resolution};

/// What `body` makes of the board of the records `recs` (a file of ns stamps) for table `t`.
fn with_board<T>(t: &Table, recs: &[Rec], body: impl FnOnce(&Board<'_>) -> T) -> T {
    let file = testkit::capture_file(recs, true);
    let capture = pcapng::decode(&file).unwrap();
    body(&select(t, &capture, Net::A))
}

/// The record numbers of the board frames in the board's order, their VLs, networks and stamps,
/// and the number of records skipped.
#[derive(Debug, PartialEq, Eq)]
struct Seen {
    numbers: Vec<u64>,
    vls: Vec<Option<usize>>,
    nets: Vec<Net>,
    stamps: Vec<i64>,
    skipped: usize,
}

/// What [`Seen`] holds of the board of [`with_board`].
fn seen_of(t: &Table, recs: &[Rec]) -> Seen {
    with_board(t, recs, |b| Seen {
        numbers: b.frames.iter().map(|f| f.record.number).collect(),
        vls: b.frames.iter().map(|f| f.vl).collect(),
        nets: b.frames.iter().map(|f| f.net).collect(),
        stamps: b.frames.iter().map(|f| f.record.stamp_ns).collect(),
        skipped: b.skipped,
    })
}

/// A frame of the sample run with its source MAC set to `src`.
fn with_source(src: [u8; 6]) -> Vec<u8> {
    let mut data = testkit::run(&testkit::sample(), 1)[0].data.clone();
    data[6..12].copy_from_slice(&src);
    data
}

/// The sources of the sample's End System on network A and B.
const ON_A: [u8; 6] = [2, 0, 0, 1, 2, 0x20];
const ON_B: [u8; 6] = [2, 0, 0, 1, 2, 0x40];

#[test]
fn tor_txcap_030_the_frames_of_the_end_system_are_board_frames() {
    let t = testkit::sample();
    let sent = testkit::run(&t, 2);
    with_board(&t, &testkit::recs(&sent), |b| {
        assert_eq!((b.frames.len(), b.skipped), (8, 0));
        for ((f, s), number) in b.frames.iter().zip(&sent).zip(1..) {
            assert_eq!(f.record.number, number);
            assert_eq!(f.record.data, s.data.as_slice());
            assert_eq!(f.record.stamp_ns, s.stamp_ns);
            assert_eq!(f.place, Place::frame(Resolution::Nanos, &f.record));
            assert_eq!(f.net, Net::A);
        }
    });
}

#[test]
fn tor_txcap_030_a_frame_with_the_address_of_network_b_is_a_board_frame_with_its_vl() {
    let t = testkit::sample();
    let recs = [
        rec(10_000, &with_source(ON_A)),
        rec(20_000, &with_source(ON_B)),
        rec(30_000, &with_source(ON_A)),
    ];
    let s = seen_of(&t, &recs);
    assert_eq!((s.numbers, s.skipped), (vec![1, 2, 3], 0));
    assert_eq!(s.nets, [Net::A, Net::B, Net::A]);
    assert_eq!(s.vls, [Some(0); 3]);
}

#[test]
fn tor_txcap_030_a_record_of_another_source_is_skipped_and_counted() {
    let t = testkit::sample();
    let own = with_source(ON_A);
    // Another user_id with the constant of the End Systems, no such constant, and of each byte of
    // the address after it one bit.
    let others = [
        [2, 0, 0, 5, 6, 0x20],
        [0x00, 0x1b, 0x21, 1, 2, 0x20],
        [2, 0, 1, 1, 2, 0x20],
        [2, 0, 0, 0, 2, 0x20],
        [2, 0, 0, 1, 3, 0x20],
        [2, 0, 0, 1, 2, 0x60],
        [2, 0, 0, 1, 2, 0x21],
        [2, 0, 0, 1, 2, 0],
    ];
    let mut recs = vec![rec(10_000, &own)];
    recs.extend(others.map(|src| rec(20_000, &with_source(src))));
    recs.push(rec(30_000, &own));
    let s = seen_of(&t, &recs);
    assert_eq!((s.numbers, s.skipped), (vec![1, 10], 8));
}

#[test]
fn tor_txcap_030_a_record_shorter_than_12_bytes_is_skipped_and_one_of_12_is_not() {
    let t = testkit::sample();
    let own = with_source(ON_A);
    let recs = [
        rec(10_000, &[]),
        rec(20_000, &own[..11]),
        rec(30_000, &own[..12]),
    ];
    let s = seen_of(&t, &recs);
    assert_eq!((s.numbers, s.skipped), (vec![3], 2));
}

#[test]
fn tor_txcap_030_stamps_swapped_within_twice_the_accuracy_leave_the_file_order() {
    let t = testkit::sample();
    let sent = testkit::run(&t, 1);
    // The kit's stamps have an accuracy of 2000 ns: a step back of 4000 ns at most.
    let recs = [
        rec(14_000, &sent[0].data),
        rec(10_000, &sent[1].data),
        rec(10_000, &sent[2].data),
        rec(12_000, &sent[3].data),
    ];
    let s = seen_of(&t, &recs);
    assert_eq!(s.numbers, [1, 2, 3, 4]);
    assert_eq!(s.stamps, [14_000, 10_000, 10_000, 12_000]);
}

#[test]
fn a_capture_without_a_record_has_an_empty_board() {
    with_board(&testkit::sample(), &[], |b| {
        assert_eq!((b.frames.len(), b.skipped), (0, 0));
    });
}

#[test]
fn each_frame_to_a_transmit_vl_of_the_network_has_its_vl() {
    let t = testkit::sample();
    let sent = testkit::run(&t, 1);
    let s = seen_of(&t, &testkit::recs(&sent));
    assert_eq!(s.vls, [Some(0), Some(1), Some(2), Some(2)]);
}

#[test]
fn a_frame_to_no_transmit_vl_of_the_network_has_none() {
    let t = testkit::sample();
    let to = |dst: [u8; 6]| {
        let mut data = testkit::run(&t, 1)[0].data.clone();
        data[..6].copy_from_slice(&dst);
        data
    };
    let vl_id = |i: usize| t.vls[i].vl_id.to_be_bytes();
    let [rh, rl] = vl_id(RECEIVE_VL);
    let [bh, bl] = vl_id(NETWORK_B_ONLY);
    let [h, l] = vl_id(0);
    let recs = [
        rec(10_000, &to([3, 0, 0, 0, rh, rl])),
        rec(20_000, &to([3, 0, 0, 1, h, l])),
        rec(30_000, &to([3, 0, 0, 0, bh, bl])),
        rec(40_000, &to([3, 0, 0, 0, 0, 99])),
        rec(50_000, &to([3, 0, 0, 0, h, l])),
    ];
    let s = seen_of(&t, &recs);
    assert_eq!(s.numbers, [1, 2, 3, 4, 5]);
    assert_eq!(s.vls, [None, None, None, None, Some(0)]);
    assert_eq!(destinations(&t, &recs), s.vls);
}

/// The VL the destination of each board frame of `recs` names for table `t`.
fn destinations(t: &Table, recs: &[Rec]) -> Vec<Option<usize>> {
    with_board(t, recs, |b| {
        let vl = |f: &BoardFrame<'_>| b.destination_vl(f.record.data);
        b.frames.iter().map(vl).collect()
    })
}

#[test]
fn tor_txcap_031_a_frame_has_the_vl_of_its_destination_only_with_the_ethertype_of_ipv4() {
    let t = testkit::sample();
    let own = with_source(ON_A);
    let mut ipv6 = own.clone();
    ipv6[12..14].copy_from_slice(&IPV6);
    let recs = [
        rec(10_000, &own[..12]),
        rec(20_000, &own[..13]),
        rec(30_000, &ipv6),
        rec(40_000, &own[..14]),
    ];
    assert_eq!(seen_of(&t, &recs).vls, [None, None, None, Some(0)]);
    assert_eq!(destinations(&t, &recs), [Some(0); 4]);
}

#[test]
fn a_record_that_ends_within_its_destination_names_no_vl() {
    let t = testkit::sample();
    let own = with_source(ON_A);
    let vls = with_board(&t, &[], |b| [5, 6].map(|len| b.destination_vl(&own[..len])));
    assert_eq!(vls, [None, Some(0)]);
}

#[test]
fn the_board_reaches_the_checks_through_the_inputs() {
    let t = testkit::sample();
    let file = testkit::capture_file(&testkit::recs(&testkit::run(&t, 1)), false);
    let frames = testkit::with_inputs(&t, &file, |i| i.board.frames.len());
    assert_eq!(frames, 4);
}

#[test]
fn the_source_on_each_network() {
    assert_eq!(source(0x0102, Net::A), [2, 0, 0, 1, 2, 0x20]);
    assert_eq!(source(0xABCD, Net::A), [2, 0, 0, 0xAB, 0xCD, 0x20]);
    assert_eq!(source(0x0102, Net::B), [2, 0, 0, 1, 2, 0x40]);
}
