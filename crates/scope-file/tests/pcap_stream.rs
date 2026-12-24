// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! Streaming pcap reader: `tx_100` read in tiny pieces, header before records, error cases.

use std::io::{self, Read};
use std::path::PathBuf;

use scope_file::pcap::{
    self,
    stream::{Reader, Record, StreamError},
};

fn tx_100() -> Vec<u8> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/data/tx_100.pcap");
    std::fs::read(path).unwrap()
}

/// Gives 1, 2, ..., 7, 1, 2, ... bytes per read, with an `Interrupted` before every 5th read.
struct Trickle {
    data: Vec<u8>,
    pos: usize,
    calls: usize,
}

impl Trickle {
    fn new(data: Vec<u8>) -> Self {
        Self {
            data,
            pos: 0,
            calls: 0,
        }
    }
}

impl Read for Trickle {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.calls += 1;
        if self.calls.is_multiple_of(5) {
            return Err(io::ErrorKind::Interrupted.into());
        }
        let n = (self.calls % 7 + 1)
            .min(buf.len())
            .min(self.data.len() - self.pos);
        buf[..n].copy_from_slice(&self.data[self.pos..self.pos + n]);
        self.pos += n;
        Ok(n)
    }
}

/// Serves `data`, then panics if asked for more (proves nothing is read ahead).
struct NoReadAhead {
    data: Vec<u8>,
    pos: usize,
}

impl Read for NoReadAhead {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        assert!(self.pos < self.data.len(), "read past the available bytes");
        let n = buf.len().min(self.data.len() - self.pos);
        buf[..n].copy_from_slice(&self.data[self.pos..self.pos + n]);
        self.pos += n;
        Ok(n)
    }
}

/// Fails every read.
struct Broken;

impl Read for Broken {
    fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
        Err(io::Error::other("cable pulled"))
    }
}

fn all<R: Read>(r: &mut Reader<R>) -> Result<Vec<Record>, (Vec<Record>, StreamError)> {
    let mut out = Vec::new();
    loop {
        match r.next_record() {
            Ok(Some(rec)) => out.push(rec),
            Ok(None) => return Ok(out),
            Err(e) => return Err((out, e)),
        }
    }
}

/// A hand-built pcap: us or ns stamps, little- or big-endian, given link type. It feeds the
/// stream reader's own cases (records in either byte order, cuts, reader errors); the header
/// values are those of the decoder (`src/pcap/decode.rs`), tested there.
fn build(us: bool, big: bool, linktype: u32, recs: &[(i64, &[u8])]) -> Vec<u8> {
    let w32 = |out: &mut Vec<u8>, v: u32| {
        out.extend_from_slice(&if big {
            v.to_be_bytes()
        } else {
            v.to_le_bytes()
        });
    };
    let mut out = Vec::new();
    w32(&mut out, if us { 0xA1B2_C3D4 } else { 0xA1B2_3C4D });
    out.extend_from_slice(&if big { [0, 2, 0, 4] } else { [2, 0, 4, 0] });
    w32(&mut out, 0);
    w32(&mut out, 0);
    w32(&mut out, 262_144);
    w32(&mut out, linktype);
    for &(stamp, bytes) in recs {
        let sec = u32::try_from(stamp / 1_000_000_000).unwrap();
        let frac = u32::try_from(stamp % 1_000_000_000).unwrap();
        w32(&mut out, sec);
        w32(&mut out, if us { frac / 1000 } else { frac });
        let len = u32::try_from(bytes.len()).unwrap();
        w32(&mut out, len);
        w32(&mut out, len + 4);
        out.extend_from_slice(bytes);
    }
    out
}

const F1: &[u8] = &[1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17];
const F2: &[u8] = &[0xAA; 60];

#[test]
fn tx_100_in_tiny_reads_equals_the_file_reader() {
    let data = tx_100();
    let expected = pcap::read(&data).unwrap();
    let mut r = Reader::new(Trickle::new(data)).unwrap();
    let h = *r.header();
    assert!(h.nanos);
    assert!(!h.big_endian);
    assert_eq!(h.linktype, pcap::LINKTYPE_ETHERNET);
    assert_eq!(h.snaplen, 262_144);
    let recs = all(&mut r).unwrap();
    let c = &expected.channel;
    assert_eq!(recs.len(), c.stamps.len());
    assert!(
        !recs.is_empty(),
        "no records read from tx_100.pcap in tiny reads"
    );
    for (i, rec) in recs.iter().enumerate() {
        let range = &c.ranges[i];
        assert_eq!(rec.stamp_ns, c.stamps[i], "record {i}");
        assert_eq!(
            rec.data,
            &c.data[range.start as usize..range.end as usize],
            "record {i}"
        );
        assert_eq!(rec.orig_len as usize, rec.data.len(), "record {i}");
    }
    // The end stays the end.
    assert!(r.next_record().unwrap().is_none());
}

#[test]
fn header_is_available_before_any_record_bytes() {
    let head = tx_100()[..pcap::HEADER_LEN].to_vec();
    let r = Reader::new(NoReadAhead { data: head, pos: 0 }).unwrap();
    assert!(r.header().nanos);
    assert_eq!(r.header().linktype, 1);
}

#[test]
fn header_only_stream_has_no_records() {
    let data = build(false, false, 1, &[]);
    let mut r = Reader::new(data.as_slice()).unwrap();
    assert!(r.next_record().unwrap().is_none());
}

#[test]
fn eof_before_the_header_is_short() {
    for len in [0, 1, 23] {
        let data = tx_100()[..len].to_vec();
        match Reader::new(Trickle::new(data)) {
            Err(StreamError::Short) => {}
            Err(e) => panic!("{len} bytes: {e:?}"),
            Ok(_) => panic!("{len} bytes: accepted"),
        }
    }
}

#[test]
fn no_magic_is_refused() {
    let mut data = build(false, false, 1, &[]);
    data[..4].copy_from_slice(&[0x01, 0x02, 0x03, 0x04]);
    match Reader::new(data.as_slice()) {
        Err(StreamError::Magic(m)) => assert_eq!(m, 0x0102_0304),
        Err(e) => panic!("{e:?}"),
        Ok(_) => panic!("accepted"),
    }
}

#[test]
fn us_stamps_are_scaled() {
    for big in [false, true] {
        let data = build(true, big, 1, &[(1_500_000_123_000, F1)]);
        let mut r = Reader::new(Trickle::new(data)).unwrap();
        let recs = all(&mut r).unwrap();
        assert_eq!(recs.len(), 1);
        assert_eq!(recs[0].stamp_ns, 1_500_000_123_000);
        assert_eq!(recs[0].data, F1);
        assert_eq!(recs[0].orig_len, 21);
    }
}

#[test]
fn big_endian_ns_stream_reads() {
    let data = build(false, true, 1, &[(7_000_000_001, F1), (8_123_456_789, F2)]);
    let mut r = Reader::new(Trickle::new(data)).unwrap();
    let recs = all(&mut r).unwrap();
    let got: Vec<(i64, &[u8])> = recs.iter().map(|r| (r.stamp_ns, &r.data[..])).collect();
    assert_eq!(got, [(7_000_000_001, F1), (8_123_456_789, F2)]);
}

#[test]
fn record_cut_midway_gives_records_then_truncated() {
    let data = build(false, false, 1, &[(1, F1), (2, F2)]);
    let first_end = pcap::HEADER_LEN + pcap::RECORD_HEADER_LEN + F1.len();
    // Cut inside the second record header, and inside its data.
    for cut in [first_end + 1, first_end + pcap::RECORD_HEADER_LEN + 10] {
        let mut r = Reader::new(Trickle::new(data[..cut].to_vec())).unwrap();
        match all(&mut r) {
            Err((recs, StreamError::Truncated { records })) => {
                assert_eq!(recs.len(), 1, "cut {cut}");
                assert_eq!(recs[0].data, F1);
                assert_eq!(records, 1);
            }
            other => panic!("cut {cut}: {other:?}"),
        }
    }
}

#[test]
fn reader_failure_is_io() {
    assert!(matches!(Reader::new(Broken), Err(StreamError::Io(_))));
    let head = build(false, false, 1, &[]);
    let mut r = Reader::new(head.as_slice().chain(Broken)).unwrap();
    assert!(matches!(r.next_record(), Err(StreamError::Io(_))));
}

#[test]
fn errors_display() {
    assert!(StreamError::Short.to_string().contains("24"));
    assert!(
        StreamError::Magic(0x1234)
            .to_string()
            .contains("0x00001234")
    );
    assert!(
        StreamError::Truncated { records: 3 }
            .to_string()
            .contains('3')
    );
}
