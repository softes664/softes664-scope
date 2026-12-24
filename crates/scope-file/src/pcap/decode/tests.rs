// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! Hand-built pcap files in every magic and byte order, the fatal errors, cut files and what is not
//! judged.

use super::*;

/// One record of a hand-built file: seconds, fraction, captured and original length, data.
#[derive(Clone)]
struct Rec {
    sec: u32,
    frac: u32,
    caplen: u32,
    origlen: u32,
    data: Vec<u8>,
}

/// A whole record of `data` at `sec` and `frac`.
fn rec(sec: u32, frac: u32, data: &[u8]) -> Rec {
    let len = u32::try_from(data.len()).unwrap();
    Rec {
        sec,
        frac,
        caplen: len,
        origlen: len,
        data: data.to_vec(),
    }
}

/// The parts of a hand-built file header.
#[derive(Clone, Copy)]
struct Head {
    magic: u32,
    big: bool,
    major: u16,
    minor: u16,
    linktype: u32,
}

/// The ns magic, little-endian, version 2.4, Ethernet.
const NS_LE: Head = Head {
    magic: 0xA1B2_3C4D,
    big: false,
    major: 2,
    minor: 4,
    linktype: 1,
};

/// A file of `head` and `recs`, written field by field, independent of the decoder.
fn build(head: Head, recs: &[Rec]) -> Vec<u8> {
    let w32 = |out: &mut Vec<u8>, v: u32| {
        out.extend_from_slice(&if head.big {
            v.to_be_bytes()
        } else {
            v.to_le_bytes()
        });
    };
    let w16 = |out: &mut Vec<u8>, v: u16| {
        out.extend_from_slice(&if head.big {
            v.to_be_bytes()
        } else {
            v.to_le_bytes()
        });
    };
    let mut out = Vec::new();
    w32(&mut out, head.magic);
    w16(&mut out, head.major);
    w16(&mut out, head.minor);
    w32(&mut out, 0); // Reserved1
    w32(&mut out, 0); // Reserved2
    w32(&mut out, 262_144); // SnapLen
    w32(&mut out, head.linktype);
    for r in recs {
        w32(&mut out, r.sec);
        w32(&mut out, r.frac);
        w32(&mut out, r.caplen);
        w32(&mut out, r.origlen);
        out.extend_from_slice(&r.data);
    }
    out
}

const F1: &[u8] = &[1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17];
const F2: &[u8] = &[0xAA; 60];
const F3: &[u8] = &[0x55; 3];

/// Three records whose fractions are valid in us and in ns.
fn sample() -> Vec<Rec> {
    vec![
        rec(1_796_919_295, 70_274, F1),
        rec(1_796_919_295, 72_273, F2),
        rec(1_796_919_296, 1, F3),
    ]
}

/// The records of a capture as (stamp ns, data).
fn plain<'a>(c: &Capture<'a>) -> Vec<(i64, &'a [u8])> {
    c.records.iter().map(|r| (r.stamp_ns, r.data)).collect()
}

/// The records `recs` as [`plain`] gives them, their fractions of `unit_ns`.
fn stamped(recs: &[Rec], unit_ns: i64) -> Vec<(i64, &[u8])> {
    let ns = |r: &Rec| i64::from(r.sec) * 1_000_000_000 + i64::from(r.frac) * unit_ns;
    recs.iter().map(|r| (ns(r), &r.data[..])).collect()
}

#[test]
fn every_magic_and_byte_order_gives_the_same_records() {
    let s = sample();
    for magic in [0xA1B2_C3D4, 0xA1B2_3C4D] {
        for big in [false, true] {
            let head = Head {
                magic,
                big,
                ..NS_LE
            };
            let d = build(head, &s);
            let c = decode(&d).unwrap();
            let what = format!("magic {magic:08x} big {big}");
            assert_eq!(c.header.big_endian, big, "{what}");
            assert_eq!(c.header.nanos, magic == 0xA1B2_3C4D, "{what}");
            assert_eq!(c.header.snaplen, 262_144, "{what}");
            assert_eq!(c.header.linktype, 1, "{what}");
            let unit_ns = if c.header.nanos { 1 } else { 1000 };
            assert_eq!(plain(&c), stamped(&s, unit_ns), "{what}");
            assert!(!c.truncated, "{what}");
            assert_eq!(decode_header(&d), Ok(c.header), "{what}");
        }
    }
}

#[test]
fn us_stamps_become_ns() {
    let head = Head {
        magic: 0xA1B2_C3D4,
        ..NS_LE
    };
    let d = build(head, &[rec(5, 7, F3)]);
    let c = decode(&d).unwrap();
    assert_eq!(c.records[0].stamp_ns, 5_000_007_000);
    let d = build(NS_LE, &[rec(5, 7, F3)]);
    let c = decode(&d).unwrap();
    assert_eq!(c.records[0].stamp_ns, 5_000_000_007);
}

#[test]
fn stamp_extremes_do_not_overflow() {
    let r = RecordHeader {
        sec: u32::MAX,
        frac: u32::MAX,
        caplen: 0,
        origlen: 0,
    };
    let exact_ns = i128::from(u32::MAX) * 1_000_000_000 + i128::from(u32::MAX);
    let exact_us = i128::from(u32::MAX) * 1_000_000_000 + i128::from(u32::MAX) * 1000;
    assert_eq!(i128::from(r.stamp_ns(true)), exact_ns);
    assert_eq!(i128::from(r.stamp_ns(false)), exact_us);
}

#[test]
fn header_only_gives_no_records() {
    let d = build(NS_LE, &[]);
    let c = decode(&d).unwrap();
    assert!(c.records.is_empty(), "{:?}", c.records);
    assert!(!c.truncated);
}

#[test]
fn file_shorter_than_the_header_is_short() {
    assert_eq!(decode(&[]).unwrap_err(), PcapError::Short);
    let d = build(NS_LE, &[]);
    assert_eq!(decode(&d[..23]).unwrap_err(), PcapError::Short);
    assert_eq!(decode_header(&d[..23]).unwrap_err(), PcapError::Short);
    assert!(PcapError::Short.to_string().contains("24"));
}

#[test]
fn wrong_magic_is_an_error() {
    let mut d = build(NS_LE, &sample());
    d[..4].copy_from_slice(&[0x0A, 0x0D, 0x0D, 0x0A]); // pcapng section header block
    let e = decode(&d).unwrap_err();
    assert_eq!(e, PcapError::Magic(0x0A0D_0D0A));
    assert!(e.to_string().contains("not a pcap"), "{e}");
    // A magic that is no byte palindrome shows the order the value is given in.
    d[..4].copy_from_slice(&[0x01, 0x02, 0x03, 0x04]);
    assert_eq!(decode(&d).unwrap_err(), PcapError::Magic(0x0102_0304));
}

#[test]
fn link_type_other_than_ethernet_is_an_error() {
    let head = Head {
        linktype: 101,
        ..NS_LE
    };
    let d = build(head, &sample());
    let e = decode(&d).unwrap_err();
    assert_eq!(e, PcapError::LinkType(101));
    assert!(e.to_string().contains("Ethernet"), "{e}");
    // The header alone does not judge the link type.
    assert_eq!(decode_header(&d).unwrap().linktype, 101);
}

#[test]
fn what_nothing_reads_is_not_judged() {
    // A version other than 2.4; the FCS present bit (26) with an FCS length of 2 (bits 28 to 31).
    for head in [
        Head { minor: 3, ..NS_LE },
        Head { major: 3, ..NS_LE },
        Head {
            linktype: 0x2400_0001,
            ..NS_LE
        },
    ] {
        let d = build(head, &sample());
        let c = decode(&d).unwrap();
        assert_eq!(c.header.linktype, 1);
        assert_eq!((c.records.len(), c.truncated), (3, false));
    }
    // An original length below and above the captured one.
    for origlen in [59, 61] {
        let mut s = sample();
        s[1].origlen = origlen;
        let d = build(NS_LE, &s);
        let c = decode(&d).unwrap();
        assert_eq!((c.records.len(), c.truncated), (3, false));
    }
}

#[test]
fn record_of_no_bytes_is_read_and_the_next_follows_its_header() {
    let s = vec![rec(1, 0, &[]), rec(2, 0, F1)];
    let d = build(NS_LE, &s);
    let c = decode(&d).unwrap();
    assert!(!c.truncated);
    assert_eq!(plain(&c), stamped(&s, 1));
}

#[test]
fn file_cut_inside_a_record_header_keeps_the_records_before() {
    let s = sample();
    let full = build(NS_LE, &s);
    let second = 24 + 16 + 17;
    // One byte of the header, all but one, all of them without data.
    for more in [1, 15, 16] {
        let c = decode(&full[..second + more]).unwrap();
        assert_eq!(plain(&c), stamped(&s[..1], 1), "{more}");
        assert!(c.truncated, "{more}");
    }
    assert!(!decode(&full[..second]).unwrap().truncated);
}

#[test]
fn file_cut_inside_record_data_keeps_the_records_before() {
    let s = sample();
    let full = build(NS_LE, &s);
    let c = decode(&full[..full.len() - 1]).unwrap();
    assert_eq!(plain(&c), stamped(&s[..2], 1));
    assert!(c.truncated);
}

#[test]
fn huge_captured_length_in_a_short_file_is_truncation() {
    let mut r = rec(1, 0, &[0; 8]);
    r.caplen = u32::MAX;
    r.origlen = u32::MAX;
    for big in [false, true] {
        let d = build(Head { big, ..NS_LE }, std::slice::from_ref(&r));
        let c = decode(&d).unwrap();
        assert!(c.records.is_empty(), "{:?}", c.records);
        assert!(c.truncated);
    }
}

#[test]
fn a_stamp_fraction_of_a_whole_second_is_the_second_after() {
    for (magic, second) in [(0xA1B2_3C4D, 1_000_000_000), (0xA1B2_C3D4, 1_000_000)] {
        let d = build(Head { magic, ..NS_LE }, &[rec(3, second, F1)]);
        let c = decode(&d).unwrap();
        assert_eq!(c.records[0].stamp_ns, 4_000_000_000);
    }
}

#[test]
fn record_header_decodes_in_the_file_byte_order() {
    let head = decode_header(&build(Head { big: true, ..NS_LE }, &[])).unwrap();
    let b = [0, 0, 0, 1, 0, 0, 0, 2, 0, 0, 0, 3, 0, 0, 0, 4];
    let r = decode_record_header(&head, &b).unwrap();
    assert_eq!((r.sec, r.frac, r.caplen, r.origlen), (1, 2, 3, 4));
    assert_eq!(decode_record_header(&head, &b[..15]), None);
}
