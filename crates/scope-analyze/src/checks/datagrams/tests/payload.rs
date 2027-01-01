// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The bytes of a complete datagram and its UDP checksum.

use scope_decode::frame::Addresses;

use super::super::{Part, checksum, payload};
use super::ADDR_17;
use crate::checks::testkit;

/// The payload of the fragments `sent`, each given by its first byte and its data; all but the
/// last have more fragments set.
fn of(sent: &[(usize, &[u8])]) -> Vec<u8> {
    let t = testkit::sample();
    let frames: Vec<Vec<u8>> = sent
        .iter()
        .map(|&(start, data)| {
            let units = u16::try_from(start / 8).unwrap();
            // The padding of a short frame and its SN are no data.
            let mut frame = testkit::frame(&t, 2, data, 7, units, 0xee);
            frame[34 + data.len()..].fill(0xee);
            frame
        })
        .collect();
    let part = |(k, &(start, data)): (usize, &(usize, &[u8]))| Part {
        start,
        end: start + data.len(),
        more: k + 1 < sent.len(),
    };
    let parts = sent.iter().enumerate().map(part);
    let fragments: Vec<(Part, &[u8])> = parts.zip(frames.iter().map(Vec::as_slice)).collect();
    payload(&fragments)
}

#[test]
fn tor_txcap_035_the_payload_is_the_data_of_the_fragments() {
    let d: Vec<u8> = (0..101).collect();
    assert_eq!(of(&[(0, &d)]), d);
    assert_eq!(of(&[(0, &d[..5])]), d[..5]);
    assert_eq!(of(&[(0, &d[..40]), (40, &d[40..64]), (64, &d[64..])]), d);
    assert_eq!(of(&[(0, &[])]), []);
}

#[test]
fn tor_txcap_035_a_byte_of_several_fragments_is_that_of_the_last_in_file_order() {
    // Two copies of the bytes 8 to 15.
    assert_eq!(
        of(&[(0, &[1; 16]), (8, &[2; 16])]),
        [[1; 8], [2; 8], [2; 8]].concat()
    );
    // Three of the bytes 8 to 15, two of the bytes 16 to 23.
    assert_eq!(
        of(&[(0, &[1; 24]), (8, &[2; 16]), (8, &[3; 8]), (16, &[4; 16])]),
        [[1; 8], [3; 8], [4; 8], [4; 8]].concat()
    );
}

#[test]
fn tor_txcap_035_the_payload_ends_with_the_last_fragment() {
    // Bytes 0 to 8, 8 to 24 and 16 to 20.
    let sent: [(usize, &[u8]); 3] = [(0, &[1; 8]), (8, &[2; 16]), (16, &[3; 4])];
    assert_eq!(of(&sent), [&[1; 8][..], &[2; 8], &[3; 4]].concat());
    // A fragment beyond the end gives nothing: bytes 0 to 24, 24 to 32 and 8 to 12.
    let sent: [(usize, &[u8]); 3] = [(0, &[1; 24]), (24, &[2; 8]), (8, &[3; 4])];
    assert_eq!(of(&sent), [&[1; 8][..], &[3; 4]].concat());
}

/// The UDP datagram of ports 1001 and 2001, length `length`, checksum `checksum` and `data`.
fn udp(length: u16, checksum: u16, data: &[u8]) -> Vec<u8> {
    let mut d: Vec<u8> = [1001, 2001, length, checksum]
        .iter()
        .flat_map(|v: &u16| v.to_be_bytes())
        .collect();
    d.extend_from_slice(data);
    d
}

/// Whether the checksum in the datagram `d` is the one of its other bytes.
fn checksum_holds(addresses: Addresses, length: u16, d: &[u8]) -> bool {
    checksum(addresses, length, d).to_be_bytes() == d[6..8]
}

#[test]
fn tor_txcap_035_the_checksum_is_that_of_rfc_768() {
    // By hand: the pseudo header 0a01 0201 e0e0 0011 0011 000d, the header 03e9 07d1 000d and the
    // data 0102 0304 0500 sum up to 101de, with the carry 01df; the checksum is its complement.
    let odd = udp(13, 0xfe20, &[1, 2, 3, 4, 5]);
    assert!(checksum_holds(ADDR_17, 13, &odd));
    // The same data with the zero byte in the datagram are 14 bytes: another length.
    let even = udp(14, 0xfe20, &[1, 2, 3, 4, 5, 0]);
    assert!(!checksum_holds(ADDR_17, 14, &even));
    let even = udp(14, 0xfe1e, &[1, 2, 3, 4, 5, 0]);
    assert!(checksum_holds(ADDR_17, 14, &even));
}

#[test]
fn tor_txcap_035_a_sum_of_0_is_sent_as_ffff() {
    // The data make the sum over all but the checksum 0xffff, whose complement is 0.
    let d = udp(10, 0xffff, &[0x07, 0x2d]);
    assert!(checksum_holds(ADDR_17, 10, &d));
    assert!(!checksum_holds(
        ADDR_17,
        10,
        &udp(10, 0xfffe, &[0x07, 0x2d])
    ));
    assert!(!checksum_holds(
        ADDR_17,
        10,
        &udp(10, 0xffff, &[0x07, 0x2e])
    ));
}

#[test]
fn tor_txcap_035_one_bit_anywhere_breaks_the_checksum() {
    let t = testkit::sample();
    for length in [48_u16, 47] {
        let mut d = testkit::datagram(&t, 0, 7);
        d.truncate(usize::from(length));
        d[4..6].copy_from_slice(&length.to_be_bytes());
        let d = testkit::with_udp_checksum(&t, 0, d);
        assert!(checksum_holds(ADDR_17, length, &d));
        for bit in 0..d.len() * 8 {
            let mut other = d.clone();
            other[bit / 8] ^= 1 << (bit % 8);
            assert!(!checksum_holds(ADDR_17, length, &other), "bit {bit}");
        }
        for bit in 0..32 {
            let (mut src, mut dst) = ADDR_17;
            src[bit / 8] ^= 1 << (bit % 8);
            assert!(
                !checksum_holds((src, ADDR_17.1), length, &d),
                "source {bit}"
            );
            dst[bit / 8] ^= 1 << (bit % 8);
            assert!(
                !checksum_holds((ADDR_17.0, dst), length, &d),
                "destination {bit}"
            );
        }
        for other in [length - 1, length + 1] {
            assert!(!checksum_holds(ADDR_17, other, &d), "{other}");
        }
    }
}
