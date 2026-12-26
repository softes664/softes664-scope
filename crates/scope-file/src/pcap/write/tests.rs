// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The bytes written, and that the decoder of this crate reads them back.

use super::*;
use crate::pcap::{PcapHeader, RECORD_HEADER_LEN, decode};

#[test]
fn a_file_without_frames_is_its_header() {
    let head = file_header();
    let expected = [
        0x4D, 0x3C, 0xB2, 0xA1, 2, 0, 4, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 4, 0, 1, 0, 0, 0,
    ];
    assert_eq!(head, expected);
    let file = decode(&head).unwrap();
    let header = PcapHeader {
        big_endian: false,
        nanos: true,
        snaplen: SNAPLEN,
        linktype: LINKTYPE_ETHERNET,
    };
    assert_eq!(
        (file.header, file.records.len(), file.truncated),
        (header, 0, false)
    );
}

#[test]
fn frames_are_read_back_equal() {
    let last_stamp = i64::from(u32::MAX) * NS_PER_S + NS_PER_S - 1;
    let frames = [
        (0, vec![]),
        (1, vec![7]),
        (NS_PER_S - 1, vec![1; 60]),
        (NS_PER_S, vec![2; 1518]),
        (last_stamp, vec![3; SNAPLEN as usize]),
    ];
    let mut file = file_header().to_vec();
    for (stamp_ns, data) in &frames {
        push_record(*stamp_ns, data, &mut file).unwrap();
    }
    let read = decode(&file).unwrap();
    assert!(!read.truncated);
    let records = read.records.iter();
    let records: Vec<(i64, Vec<u8>)> = records.map(|r| (r.stamp_ns, r.data.to_vec())).collect();
    assert_eq!(records, frames);
}

#[test]
fn both_lengths_of_a_record_are_those_of_the_frame() {
    let mut out = Vec::new();
    push_record(5 * NS_PER_S + 6, &[9; 60], &mut out).unwrap();
    let words = out[..RECORD_HEADER_LEN].as_chunks::<4>().0.iter();
    let words: Vec<u32> = words.map(|w| u32::from_le_bytes(*w)).collect();
    assert_eq!(words, [5, 6, 60, 60]);
}

#[test]
fn what_no_record_can_hold_is_refused_and_nothing_written() {
    let after = (i64::from(u32::MAX) + 1) * NS_PER_S;
    let long = vec![0; SNAPLEN as usize + 1];
    let mut out = vec![1];
    for (stamp_ns, data, why) in [
        (-1, &[][..], RecordError::Stamp(-1)),
        (after, &[], RecordError::Stamp(after)),
        (0, &long, RecordError::Length(long.len())),
    ] {
        assert_eq!(push_record(stamp_ns, data, &mut out), Err(why));
    }
    assert_eq!(out, [1]);
}
