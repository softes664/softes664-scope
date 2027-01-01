// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! Our pcapng: write then read back, custom blocks, skipping unknown parts, cut and bad files.

use scope_core::model::{Fact, FactKind, LbSource, Meta, Net, RawChannel};
use scope_file::blocks::{self, KIND_META, KIND_STATS, Stats, Tlv};
use scope_file::pcapng::{self, PcapngError, Writer};

/// A meta with every field set.
fn full_meta() -> Meta {
    Meta {
        start_utc_ns: Some(1_796_919_295_000_000_123),
        board: Some("es-2 (bench)".into()),
        note: Some("tx_100, cable A only".into()),
        tpm: Some(3000),
        lb_a_ns: Some(195_000),
        lb_b_ns: Some(38_000),
        lb_source: Some(LbSource::Console),
        late_max_a_ns: Some(9_666),
        late_max_b_ns: Some(-9_666),
        periods: Some(40),
        speed_mbps: Some(100),
        from_trio: true,
    }
}

/// A table-like blob of `n` bytes.
fn table(n: usize) -> Vec<u8> {
    (0..n).map(|i| (i * 7 + i / 251) as u8).collect()
}

/// (interface, stamp ns, bytes); odd lengths exercise the padding.
fn frames() -> Vec<(u32, i64, Vec<u8>)> {
    vec![
        (0, 1_796_919_295_070_274_123, vec![0x03; 60]),
        (1, 1_796_919_295_070_274_500, vec![0x11; 61]),
        (0, 1_796_919_295_072_273_001, vec![0x22; 1]),
        (1, 1_796_919_295_072_273_999, vec![0x33; 1518]),
        (0, 1_796_919_296_000_000_000, vec![0x44; 63]),
        (0, 1_796_919_296_000_000_001, vec![0x55; 2]),
    ]
}

fn stats() -> Stats {
    Stats {
        frames: vec![4, 2],
        drops: vec![0, 7],
        stop_utc_ns: Some(1_796_919_297_000_000_000),
        clocks: None,
    }
}

const NETS: [Option<Net>; 2] = [Some(Net::A), Some(Net::B)];

/// A file: meta, table, 2 IDBs, the frames, stats when `finish`.
fn write(meta: &Meta, table: Option<&[u8]>, recs: &[(u32, i64, Vec<u8>)], finish: bool) -> Vec<u8> {
    let mut out = Vec::new();
    let mut w = Writer::new(&mut out, meta, &NETS, table).unwrap();
    assert_eq!(w.add_interface("enp1s0f0").unwrap(), 0);
    assert_eq!(w.add_interface("enp1s0f1").unwrap(), 1);
    for (i, s, b) in recs {
        w.write_frame(*i, *s, b).unwrap();
    }
    if finish {
        w.finish(&stats()).unwrap();
    }
    out
}

/// Frames of a channel as (stamp, bytes).
fn records(c: &RawChannel) -> Vec<(i64, Vec<u8>)> {
    assert_eq!(c.stamps.len(), c.ranges.len());
    c.stamps
        .iter()
        .zip(&c.ranges)
        .map(|(&s, r)| (s, c.data[r.clone()].to_vec()))
        .collect()
}

/// Expected frames of interface `iface`.
fn expected(recs: &[(u32, i64, Vec<u8>)], iface: u32) -> Vec<(i64, Vec<u8>)> {
    recs.iter()
        .filter(|r| r.0 == iface)
        .map(|r| (r.1, r.2.clone()))
        .collect()
}

fn le32(d: &[u8], p: usize) -> usize {
    u32::from_le_bytes(d[p..p + 4].try_into().unwrap()) as usize
}

/// Offset and length of the block after the SHB (our `meta`).
fn meta_block(d: &[u8]) -> (usize, usize) {
    let shb = le32(d, 4);
    (shb, le32(d, shb + 4))
}

#[test]
fn a_cut_frame_keeps_its_original_length() {
    let mut out = Vec::new();
    let mut w = Writer::new(&mut out, &full_meta(), &[Some(Net::A)], None).unwrap();
    w.add_interface("cap0").unwrap();
    // cut, whole, and an original length below that of the bytes
    for original in [1518, 61, 5] {
        w.write_cut_frame(0, 7, &[0x11; 61], original).unwrap();
    }
    w.write_frame(0, 7, &[0x11; 61]).unwrap();
    let e = w.write_cut_frame(1, 7, &[1], 2).unwrap_err();
    assert_eq!(e.kind(), std::io::ErrorKind::InvalidInput);
    w.finish(&Stats::default()).unwrap();
    let read = pcapng::read(&out).unwrap();
    let ch = &read.channels[0];
    assert_eq!(records(ch), vec![(7, vec![0x11; 61]); 4]);
    assert_eq!(ch.cut, [(0, 1518)].into());
}

#[test]
fn full_file_round_trips_field_by_field() {
    let t = table(4000);
    let recs = frames();
    let d = write(&full_meta(), Some(&t), &recs, true);
    let c = pcapng::read(&d).unwrap();
    assert!(
        c.userappl
            .as_deref()
            .unwrap()
            .starts_with("softes664-scope "),
        "{:?}",
        c.userappl
    );
    assert_eq!(c.meta, Some(full_meta()));
    assert_eq!(c.table.as_deref(), Some(&t[..]));
    assert_eq!(c.channels.len(), 2);
    assert_eq!(c.channels[0].iface, "enp1s0f0");
    assert_eq!(c.channels[1].iface, "enp1s0f1");
    assert_eq!(c.channels[0].net, Some(Net::A));
    assert_eq!(c.channels[1].net, Some(Net::B));
    assert_eq!(records(&c.channels[0]), expected(&recs, 0));
    assert_eq!(records(&c.channels[1]), expected(&recs, 1));
    assert_eq!(c.stats, Some(stats()));
    assert!(c.facts.is_empty(), "{:?}", c.facts);
}

#[test]
fn writer_counts_frames_per_interface() {
    let mut w = Writer::new(Vec::new(), &Meta::default(), &NETS, None).unwrap();
    w.add_interface("a").unwrap();
    w.add_interface("b").unwrap();
    for (i, s, b) in frames() {
        w.write_frame(i, s, &b).unwrap();
    }
    assert_eq!(w.frames(), &[4, 2]);
}

#[test]
fn rewriting_a_read_file_gives_the_same_bytes() {
    // Interface 0 first, then 1: the reader's per-channel order is the file order.
    let mut recs = frames();
    recs.sort_by_key(|r| r.0);
    let t = table(999);
    let d = write(&full_meta(), Some(&t), &recs, true);
    let c = pcapng::read(&d).unwrap();
    let nets: Vec<Option<Net>> = c.channels.iter().map(|ch| ch.net).collect();
    let mut w = Writer::new(
        Vec::new(),
        c.meta.as_ref().unwrap(),
        &nets,
        c.table.as_deref(),
    )
    .unwrap();
    for (i, ch) in c.channels.iter().enumerate() {
        assert_eq!(w.add_interface(&ch.iface).unwrap() as usize, i);
    }
    for (i, ch) in c.channels.iter().enumerate() {
        for (s, b) in records(ch) {
            w.write_frame(i as u32, s, &b).unwrap();
        }
    }
    assert_eq!(w.finish(c.stats.as_ref().unwrap()).unwrap(), d);
}

#[test]
fn table_larger_than_64k_round_trips() {
    let t = table(150_000);
    let d = write(&full_meta(), Some(&t), &frames(), true);
    let c = pcapng::read(&d).unwrap();
    assert_eq!(c.table.as_deref(), Some(&t[..]));
    assert_eq!(c.channels[1].stamps.len(), 2);
}

#[test]
fn meta_periods_and_speed_round_trip_and_absent_tags_stay_unknown() {
    let m = Meta {
        periods: Some(40),
        speed_mbps: Some(1000),
        ..Meta::default()
    };
    let d = write(&m, None, &frames(), true);
    let c = pcapng::read(&d).unwrap();
    assert_eq!(c.meta, Some(m));
    assert_eq!(c.table, None);
}

#[test]
fn manual_lb_source_round_trips() {
    let m = Meta {
        lb_a_ns: Some(1),
        lb_source: Some(LbSource::Manual),
        ..Meta::default()
    };
    let c = pcapng::read(&write(&m, None, &[], true)).unwrap();
    assert_eq!(c.meta, Some(m));
}

#[test]
fn unknown_network_of_an_interface_round_trips() {
    let mut w = Writer::new(Vec::new(), &Meta::default(), &[None, Some(Net::B)], None).unwrap();
    w.add_interface("x").unwrap();
    w.add_interface("y").unwrap();
    // A third interface beyond the networks given at create: network unknown.
    w.add_interface("z").unwrap();
    let c = pcapng::read(&w.finish(&Stats::default()).unwrap()).unwrap();
    let nets: Vec<_> = c.channels.iter().map(|ch| ch.net).collect();
    assert_eq!(nets, vec![None, Some(Net::B), None]);
}

#[test]
fn unknown_tlv_tag_is_skipped() {
    let d = write(&full_meta(), None, &frames(), true);
    let (at, len) = meta_block(&d);
    let mut tlvs = blocks::meta_tlvs(&full_meta(), &NETS);
    tlvs.insert(3, Tlv::new(99, vec![1, 2, 3]));
    tlvs.push(Tlv::new(0xFFFF, vec![9; 70_000]));
    let mut e = d[..at].to_vec();
    e.extend_from_slice(&blocks::block(KIND_META, &tlvs));
    e.extend_from_slice(&d[at + len..]);
    assert_eq!(pcapng::read(&e).unwrap(), pcapng::read(&d).unwrap());
}

#[test]
fn unknown_custom_kind_and_other_pen_are_skipped() {
    let d = write(&full_meta(), Some(&table(100)), &frames(), true);
    let (at, len) = meta_block(&d);
    let mut e = d[..at + len].to_vec();
    e.extend_from_slice(&blocks::block(77, &[Tlv::new(1, vec![5; 13])]));
    // A custom block of another enterprise: PEN 32473, any payload.
    let other: [u8; 20] = [
        0xAD, 0x0B, 0, 0, 20, 0, 0, 0, 0x59, 0x7E, 0, 0, 0xFF, 0xFF, 0xFF, 0xFF, 20, 0, 0, 0,
    ];
    e.extend_from_slice(&other);
    // An unknown standard block type (Name Resolution Block, empty).
    e.extend_from_slice(&[4, 0, 0, 0, 16, 0, 0, 0, 0, 0, 0, 0, 16, 0, 0, 0]);
    e.extend_from_slice(&d[at + len..]);
    assert_eq!(pcapng::read(&e).unwrap(), pcapng::read(&d).unwrap());
}

#[test]
fn custom_block_layout_matches_the_spec() {
    let b = blocks::block(KIND_META, &[Tlv::new(4, b"abcde".to_vec())]);
    // type, total length, PEN, kind, reserved, TLV (tag, flags, len, value, pad), length.
    let want: Vec<u8> = [
        &[0xAD, 0x0B, 0, 0][..],
        &[36, 0, 0, 0],
        &[0, 0, 0, 0],
        &[1, 0, 0, 0],
        &[4, 0, 0, 0, 5, 0, 0, 0],
        b"abcde\0\0\0",
        &[36, 0, 0, 0],
    ]
    .concat();
    assert_eq!(b, want);
}

#[test]
fn file_written_by_create_reads_back() {
    let path =
        std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("roundtrip_create.scope.pcapng");
    let mut w = Writer::create(&path, &full_meta(), &NETS, None).unwrap();
    w.add_interface("cap0").unwrap();
    w.write_frame(0, 5, &[1, 2, 3]).unwrap();
    // Readable before finish: every block is flushed.
    let c = pcapng::read(&std::fs::read(&path).unwrap()).unwrap();
    assert_eq!(c.channels[0].stamps, vec![5]);
    assert_eq!(c.stats, None);
    w.finish(&stats()).unwrap();
    let c = pcapng::read(&std::fs::read(&path).unwrap()).unwrap();
    assert_eq!(c.stats, Some(stats()));
    std::fs::remove_file(&path).unwrap();
}

// ---- error cases ----

#[test]
fn file_cut_in_an_epb_gives_the_frames_before_it() {
    let recs = frames();
    let before = write(&full_meta(), None, &recs[..3], false).len();
    let d = write(&full_meta(), None, &recs, true);
    for cut in [before + 4, before + 30, before + 8 + 20 + 1 + 3] {
        let c = pcapng::read(&d[..cut]).unwrap();
        assert_eq!(
            records(&c.channels[0]),
            expected(&recs[..3], 0),
            "cut {cut}"
        );
        assert_eq!(
            records(&c.channels[1]),
            expected(&recs[..3], 1),
            "cut {cut}"
        );
        assert_eq!(c.stats, None);
        assert_eq!(
            c.facts,
            vec![Fact::of_run(FactKind::FileTruncated { frames: 3 })],
            "cut {cut}"
        );
    }
}

#[test]
fn no_stats_block_is_no_error() {
    let recs = frames();
    let d = write(&full_meta(), Some(&table(10)), &recs, false);
    let c = pcapng::read(&d).unwrap();
    assert_eq!(c.stats, None);
    assert!(c.facts.is_empty(), "{:?}", c.facts);
    assert_eq!(c.meta, Some(full_meta()));
    assert_eq!(records(&c.channels[1]), expected(&recs, 1));
}

#[test]
fn bad_shb_magic_is_an_error() {
    let mut d = write(&full_meta(), None, &frames(), true);
    d[..4].copy_from_slice(&[0xD4, 0xC3, 0xB2, 0xA1]); // classic pcap
    let e = pcapng::read(&d).unwrap_err();
    assert_eq!(e, PcapngError::NotPcapng(0xD4C3_B2A1));
    assert!(e.to_string().contains("not a pcapng"), "{e}");
}

#[test]
fn big_endian_section_is_an_error() {
    let mut d = vec![
        0x0A, 0x0D, 0x0D, 0x0A, 0, 0, 0, 28, 0x1A, 0x2B, 0x3C, 0x4D, 0, 1, 0, 0,
    ];
    d.extend_from_slice(&[0xFF; 8]);
    d.extend_from_slice(&[0, 0, 0, 28]);
    let e = pcapng::read(&d).unwrap_err();
    assert_eq!(e, PcapngError::BigEndian);
    assert!(e.to_string().contains("big-endian"), "{e}");
}

#[test]
fn bad_byte_order_magic_and_version_are_errors() {
    let d = write(&Meta::default(), None, &[], true);
    let mut e = d.clone();
    e[8..12].copy_from_slice(&[1, 2, 3, 4]);
    assert_eq!(
        pcapng::read(&e).unwrap_err(),
        PcapngError::ByteOrder(0x0403_0201)
    );
    let mut e = d.clone();
    e[12..14].copy_from_slice(&[2, 0]);
    let err = pcapng::read(&e).unwrap_err();
    assert_eq!(err, PcapngError::Version(2, 0));
    assert!(err.to_string().contains("version 2.0"), "{err}");
}

#[test]
fn file_shorter_than_its_section_header_is_an_error() {
    let d = write(&Meta::default(), None, &[], true);
    assert_eq!(pcapng::read(&[]).unwrap_err(), PcapngError::Short);
    assert_eq!(pcapng::read(&d[..11]).unwrap_err(), PcapngError::Short);
    let shb = le32(&d, 4);
    assert_eq!(pcapng::read(&d[..shb - 1]).unwrap_err(), PcapngError::Short);
}

#[test]
fn newer_format_version_is_an_error() {
    let d = write(&full_meta(), None, &[], true);
    let (at, len) = meta_block(&d);
    let mut tlvs = blocks::meta_tlvs(&full_meta(), &NETS);
    tlvs[0] = Tlv::new(1, 2u16.to_le_bytes().to_vec());
    let mut e = d[..at].to_vec();
    e.extend_from_slice(&blocks::block(KIND_META, &tlvs));
    e.extend_from_slice(&d[at + len..]);
    let err = pcapng::read(&e).unwrap_err();
    assert_eq!(err, PcapngError::Block(blocks::BlockError::Version(2)));
    assert!(err.to_string().contains("format version 2"), "{err}");
}

#[test]
fn known_tag_with_a_wrong_length_is_an_error() {
    let d = write(&full_meta(), None, &[], true);
    let (at, len) = meta_block(&d);
    let mut e = d[..at].to_vec();
    e.extend_from_slice(&blocks::block(KIND_META, &[Tlv::new(7, vec![0; 4])]));
    e.extend_from_slice(&d[at + len..]);
    let err = pcapng::read(&e).unwrap_err();
    assert_eq!(
        err,
        PcapngError::Block(blocks::BlockError::Tlv {
            kind: KIND_META,
            tag: 7
        })
    );
}

/// `d` with its meta block replaced by one of `tlvs`.
fn with_meta(d: &[u8], tlvs: &[Tlv]) -> Vec<u8> {
    let (at, len) = meta_block(d);
    let mut e = d[..at].to_vec();
    e.extend_from_slice(&blocks::block(KIND_META, tlvs));
    e.extend_from_slice(&d[at + len..]);
    e
}

#[test]
fn origin_tag_reads_capture_trio_and_rejects_other_values() {
    let d = write(&full_meta(), None, &[], true);
    // explicit 0: captured, as an absent tag
    let c = pcapng::read(&with_meta(&d, &[Tlv::new(14, [0])])).unwrap();
    assert!(!c.meta.unwrap().from_trio);
    let c = pcapng::read(&with_meta(&d, &[Tlv::new(14, [1])])).unwrap();
    assert!(c.meta.unwrap().from_trio);
    for bad in [Tlv::new(14, [2]), Tlv::new(14, [0, 0])] {
        assert_eq!(
            pcapng::read(&with_meta(&d, &[bad])).unwrap_err(),
            PcapngError::Block(blocks::BlockError::Tlv {
                kind: KIND_META,
                tag: 14
            })
        );
    }
}

/// `meta` tag 15: 0 (the cards) reads as an absent tag, 1 (the computer) is refused with its own
/// error, which says why, and another value or length is a bad tag. The writer never writes it.
#[test]
fn stamps_tag_of_the_computer_is_refused() {
    let written = blocks::meta_tlvs(&full_meta(), &NETS);
    assert!(written.iter().all(|t| t.tag != 15), "{written:?}");
    let d = write(&full_meta(), None, &[], true);
    let with = |value: &[u8]| {
        let mut tlvs = written.clone();
        tlvs.push(Tlv::new(15, value));
        pcapng::read(&with_meta(&d, &tlvs))
    };
    assert_eq!(with(&[0]).unwrap(), pcapng::read(&d).unwrap());
    let e = with(&[1]).unwrap_err();
    assert_eq!(e, PcapngError::Block(blocks::BlockError::ComputerStamps));
    assert_eq!(
        e.to_string(),
        "the computer stamped these frames, not a capture card: their times are too coarse to judge \
         the schedule by, so the file is not opened (any program that reads pcapng shows its frames)"
    );
    for bad in [&[2][..], &[1, 0], &[]] {
        let e = with(bad).unwrap_err();
        assert_eq!(
            e,
            PcapngError::Block(blocks::BlockError::Tlv {
                kind: KIND_META,
                tag: 15
            })
        );
        let text = "custom block meta: tag 15 has a bad length or value";
        assert_eq!(e.to_string(), text);
    }
}

#[test]
fn stats_tags_with_a_wrong_length_are_errors() {
    // the file without its stats block, then a stats block with one bad tag
    let d = write(&full_meta(), None, &frames(), false);
    for (tag, len) in [(1, 7), (2, 12), (3, 4)] {
        let mut e = d.clone();
        e.extend_from_slice(&blocks::block(KIND_STATS, &[Tlv::new(tag, vec![0; len])]));
        assert_eq!(
            pcapng::read(&e).unwrap_err(),
            PcapngError::Block(blocks::BlockError::Tlv {
                kind: KIND_STATS,
                tag
            }),
            "tag {tag}"
        );
    }
    // the right lengths read
    let mut e = d;
    e.extend_from_slice(&blocks::block(
        KIND_STATS,
        &[
            Tlv::new(1, vec![0; 16]),
            Tlv::new(2, vec![0; 16]),
            Tlv::new(3, vec![0; 8]),
        ],
    ));
    assert_eq!(
        pcapng::read(&e).unwrap().stats,
        Some(Stats {
            frames: vec![0, 0],
            drops: vec![0, 0],
            stop_utc_ns: Some(0),
            clocks: None,
        })
    );
}

#[test]
fn frame_of_an_unknown_interface_is_refused_by_the_writer() {
    let mut w = Writer::new(Vec::new(), &Meta::default(), &NETS, None).unwrap();
    w.add_interface("a").unwrap();
    let e = w.write_frame(1, 0, &[1]).unwrap_err();
    assert_eq!(e.kind(), std::io::ErrorKind::InvalidInput);
    let e = w.write_frame(0, -1, &[1]).unwrap_err();
    assert_eq!(e.kind(), std::io::ErrorKind::InvalidInput);
}

#[test]
fn epb_before_its_idb_is_an_error() {
    // SHB, then an EPB of interface 0 without an IDB.
    let d = write(&Meta::default(), None, &[], false);
    let shb = le32(&d, 4);
    let mut e = d[..shb].to_vec();
    let mut epb = vec![6, 0, 0, 0, 36, 0, 0, 0];
    epb.extend_from_slice(&[0; 12]); // iface 0, stamp 0
    epb.extend_from_slice(&[1, 0, 0, 0, 1, 0, 0, 0, 0xAB, 0, 0, 0, 36, 0, 0, 0]);
    e.extend_from_slice(&epb);
    assert_eq!(pcapng::read(&e).unwrap_err(), PcapngError::Interface(0));
}

/// Two files joined, an interface that is no Ethernet, a frame longer than its block.
#[test]
fn a_file_that_would_be_misread_is_an_error() {
    let d = write(&Meta::default(), None, &frames(), false);
    let at = d.len() as u64;
    let mut wifi = [0; 12];
    wifi[0] = 105;
    let mut long = [0; 24];
    long[12] = 5; // 5 bytes captured, 4 in the block
    for (tail, error, text) in [
        (
            d.clone(),
            PcapngError::Sections,
            "pcapng file with more than one section".to_owned(),
        ),
        (
            blocks::wrap(pcapng::IDB, &wifi),
            PcapngError::LinkType {
                iface: 2,
                linktype: 105,
            },
            "pcapng interface 2: link type 105, expected Ethernet (1)".to_owned(),
        ),
        (
            blocks::wrap(pcapng::EPB, &long),
            PcapngError::Epb(at),
            format!("pcapng frame block at byte {at}: captured length runs past the block"),
        ),
        (
            blocks::wrap(pcapng::EPB, &[0; 16]),
            PcapngError::Epb(at),
            format!("pcapng frame block at byte {at}: captured length runs past the block"),
        ),
    ] {
        let err = pcapng::read(&[&d[..], &tail].concat()).expect_err(&text);
        assert_eq!((err, err.to_string()), (error, text));
    }
}

/// The two other blocks that hold frames: the file is refused, not shown without them.
#[test]
fn frames_in_other_blocks_are_an_error_naming_the_type() {
    let d = write(&Meta::default(), None, &frames(), false);
    let texts = [
        "frames in a block type that is not read (2); save the capture as pcap",
        "frames in a block type that is not read (3); save the capture as pcap",
    ];
    for (block_type, text) in [pcapng::PB, pcapng::SPB].into_iter().zip(texts) {
        let mut e = d.clone();
        e.extend_from_slice(&blocks::wrap(block_type, &[0; 24]));
        let Err(err) = pcapng::read(&e) else {
            panic!("read: {text}")
        };
        assert_eq!(err, PcapngError::PacketBlock(block_type));
        assert_eq!(err.to_string(), text);
    }
}

/// A block of ours of any kind marks the file, also a `table` block without its tag; one of
/// another enterprise does not.
#[test]
fn a_file_with_any_block_of_ours_is_ours() {
    let d = write(&Meta::default(), None, &[], false);
    let (meta, len) = meta_block(&d);
    let plain = [&d[..meta], &d[meta + len..]].concat();
    let other = blocks::wrap(blocks::BLOCK_TYPE, &32473u32.to_le_bytes());
    let ours = |block: &[u8]| {
        let file = [&plain[..meta], block, &plain[meta..]].concat();
        pcapng::read(&file).unwrap().ours
    };
    assert!(!ours(&[]));
    assert!(!ours(&other));
    let table = Tlv::new(blocks::TABLE_TAG, table(100));
    for (name, block) in [
        ("meta", d[meta..meta + len].to_vec()),
        ("table", blocks::block(blocks::KIND_TABLE, &[table])),
        ("table, no tag", blocks::block(blocks::KIND_TABLE, &[])),
        ("stats", blocks::block(KIND_STATS, &[])),
        ("unknown kind", blocks::block(77, &[])),
    ] {
        assert!(ours(&block), "{name}");
    }
}

#[test]
fn interface_mac_option_roundtrips_and_is_optional() {
    // `if_MACaddr` (code 6) of interface 0 is read back; interface 1 has none.
    let mac = [0x00, 0x1b, 0x21, 0x3c, 0x4d, 0x5e];
    let mut w = Writer::new(Vec::new(), &Meta::default(), &NETS, None).unwrap();
    w.add_interface_with_mac("eth0", Some(mac)).unwrap();
    w.add_interface("eth1").unwrap();
    w.write_frame(0, 1_000, &[0x03; 60]).unwrap();
    let bytes = w.finish(&stats()).unwrap();
    let cap = pcapng::read(&bytes).unwrap();
    assert_eq!(cap.channels[0].mac, Some(mac));
    assert_eq!(cap.channels[1].mac, None);
    assert_eq!(cap.channels[0].iface, "eth0");
    assert_eq!(cap.channels[0].stamps, vec![1_000]);
}

/// An IDB without a name whose `if_MACaddr` option holds `mac` (any length).
fn idb_with_mac(mac: &[u8]) -> Vec<u8> {
    let mut body = Vec::new();
    body.extend_from_slice(&1u16.to_le_bytes()); // Ethernet
    body.extend_from_slice(&0u16.to_le_bytes());
    body.extend_from_slice(&262_144u32.to_le_bytes());
    body.extend_from_slice(&6u16.to_le_bytes()); // if_MACaddr
    body.extend_from_slice(&(mac.len() as u16).to_le_bytes());
    body.extend_from_slice(mac);
    body.resize(body.len() + (4 - mac.len() % 4) % 4, 0);
    body.extend_from_slice(&[0; 4]); // opt_endofopt
    blocks::wrap(pcapng::IDB, &body)
}

#[test]
fn malformed_mac_option_gives_no_mac_and_no_error() {
    // SHB and meta, then IDBs whose if_MACaddr is 0, 4 or 7 bytes, then one with 6 bytes.
    let mut head = Vec::new();
    Writer::new(&mut head, &Meta::default(), &[], None).unwrap();
    for bad in [&[][..], &[1, 2, 3, 4], &[1, 2, 3, 4, 5, 6, 7]] {
        let mut short = head.clone();
        short.extend(idb_with_mac(bad));
        let cap = pcapng::read(&short).unwrap();
        assert_eq!(cap.channels.len(), 1, "{} bytes", bad.len());
        assert_eq!(cap.channels[0].mac, None, "{} bytes", bad.len());
    }

    let mut good = head;
    good.extend(idb_with_mac(&[0, 1, 2, 3, 4, 5]));
    let cap = pcapng::read(&good).unwrap();
    assert_eq!(cap.channels[0].mac, Some([0, 1, 2, 3, 4, 5]));
}
