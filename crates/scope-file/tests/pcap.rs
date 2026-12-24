// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! Classic pcap on `tx_100`: its 2240 records as decoded against the reference; the reader on it
//! and on cut or edited copies, into the channel, with `FileTruncated` and the decoder's errors
//! passed through. The decoder's own cases are its unit tests.

use std::path::PathBuf;

use scope_core::model::{Warning, WarningKind};
use scope_file::pcap::{self, Pcap, PcapError};

fn data(name: &str) -> Vec<u8> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/data");
    std::fs::read(path.join(name)).unwrap()
}

fn tx_100() -> Vec<u8> {
    data("tx_100.pcap")
}

/// Records of a pcap as (stamp ns, bytes).
fn records(p: &Pcap) -> Vec<(i64, &[u8])> {
    let c = &p.channel;
    assert_eq!(c.stamps.len(), c.ranges.len());
    c.stamps
        .iter()
        .zip(&c.ranges)
        .map(|(&s, r)| (s, &c.data[r.clone()]))
        .collect()
}

/// The decoder's records of `d` as (stamp ns, bytes).
fn decoded(d: &[u8]) -> Vec<(i64, &[u8])> {
    let c = pcap::decode(d).unwrap();
    c.records.iter().map(|r| (r.stamp_ns, r.data)).collect()
}

fn truncated(frames: u64) -> Vec<Warning> {
    vec![Warning::run(WarningKind::FileTruncated { frames })]
}

#[test]
fn tx100_records_equal_the_reference() {
    let d = tx_100();
    let c = pcap::decode(&d).unwrap();
    let j: serde_json::Value = serde_json::from_slice(&data("tx_100.reference.json")).unwrap();
    let frames = j["frames"].as_array().unwrap();
    assert_eq!(c.records.len(), 2240);
    assert_eq!(frames.len(), 2240);
    assert!(!c.truncated);
    assert!(c.header.nanos);
    assert!(!c.header.big_endian);
    assert_eq!(c.header.linktype, pcap::LINKTYPE_ETHERNET);
    let mut offset = pcap::HEADER_LEN;
    for (i, (r, f)) in c.records.iter().zip(frames).enumerate() {
        assert_eq!(r.stamp_ns, f["stamp"].as_i64().unwrap(), "record {i}");
        // SN is the last byte of the frame.
        assert_eq!(
            i64::from(*r.data.last().unwrap()),
            f["sn"].as_i64().unwrap(),
            "record {i}"
        );
        offset += pcap::RECORD_HEADER_LEN + r.data.len();
    }
    // The records fill the file, back to back.
    assert_eq!(offset, d.len());
}

#[test]
fn tx100_records_go_into_the_channel() {
    let d = tx_100();
    let p = pcap::read(&d).unwrap();
    let recs = records(&p);
    assert_eq!(recs.len(), 2240);
    assert_eq!(recs, decoded(&d));
    assert!(p.warnings.is_empty(), "{:?}", p.warnings);
    assert_eq!(p.channel.iface, pcap::IFACE);
    assert_eq!(p.channel.net, None);
    // Bytes are the captured lengths of the file, back to back.
    let total: usize = recs.iter().map(|(_, b)| b.len()).sum();
    assert_eq!(p.channel.data.len(), total);
    assert_eq!(
        d.len(),
        pcap::HEADER_LEN + 2240 * pcap::RECORD_HEADER_LEN + total
    );
}

#[test]
fn tx100_cut_inside_a_record_gives_the_records_before_and_file_truncated() {
    let d = tx_100();
    let all = decoded(&d);
    // Inside the last record's data.
    let p = pcap::read(&d[..d.len() - 1]).unwrap();
    assert_eq!(records(&p), all[..2239].to_vec());
    assert_eq!(p.warnings, truncated(2239));
    // Inside the second record's header.
    let second = pcap::HEADER_LEN + pcap::RECORD_HEADER_LEN + all[0].1.len();
    let p = pcap::read(&d[..second + 10]).unwrap();
    assert_eq!(records(&p), all[..1].to_vec());
    assert_eq!(p.warnings, truncated(1));
}

#[test]
fn decoder_errors_pass_through_with_their_texts() {
    let d = tx_100();
    assert_eq!(pcap::read(&d[..23]).unwrap_err(), PcapError::Short);
    let mut no_magic = d.clone();
    no_magic[..4].copy_from_slice(&[0x0A, 0x0D, 0x0D, 0x0A]);
    let e = pcap::read(&no_magic).unwrap_err();
    assert_eq!(e, PcapError::Magic(0x0A0D_0D0A));
    assert!(e.to_string().contains("not a pcap"), "{e}");
    no_magic[..4].copy_from_slice(&[0x01, 0x02, 0x03, 0x04]);
    assert_eq!(
        pcap::read(&no_magic).unwrap_err(),
        PcapError::Magic(0x0102_0304)
    );
    let mut raw_ip = d;
    raw_ip[20] = 101; // the link type field, little-endian
    let e = pcap::read(&raw_ip).unwrap_err();
    assert_eq!(e, PcapError::LinkType(101));
    assert!(e.to_string().contains("Ethernet"), "{e}");
}

#[test]
fn a_version_other_than_2_4_and_the_fcs_present_bit_are_not_shown() {
    let mut d = tx_100();
    d[6] = 3;
    d[23] |= 0x04;
    let p = pcap::read(&d).unwrap();
    assert_eq!(records(&p).len(), 2240);
    assert!(p.warnings.is_empty(), "{:?}", p.warnings);
}
