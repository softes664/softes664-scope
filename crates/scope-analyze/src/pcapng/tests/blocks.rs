// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The blocks of a capture: their order, lengths and fixed fields (TOR-TXCAP-004, 102).

use super::*;
use crate::agent_capture::Frame;

/// Sets the type and length fields of block number `block` of a sample.
fn frame(c: &mut AgentCapture, block: usize) -> &mut Frame {
    match block {
        SHB => &mut c.section.frame,
        IDB => &mut c.interface.frame,
        EPB => &mut c.packets[1].frame,
        _ => &mut c.statistics.frame,
    }
}

/// The real length of block number `block` of a sample.
fn length(c: &AgentCapture, block: usize) -> u32 {
    u32::try_from(blocks_of(c)[block].len()).unwrap()
}

#[test]
fn tor_txcap_004_a_capture_of_the_agent_is_read_in_either_byte_order() {
    for order in Order::BOTH {
        let mut c = sample(order);
        c.interface.snaplen = 0x0102_0304;
        let expected = Capture {
            resolution: Resolution::Nanos,
            snaplen: 0x0102_0304,
            setup: Setup {
                fields: SETUP.strip_prefix("softes664-capture/1 ").unwrap(),
                stamp_acc_ns: 2000,
                timebase_ppb: 5000,
            },
            records: vec![
                Record {
                    number: 1,
                    stamp_ns: 1_000_000_000,
                    losses: 0,
                    data: &[0x5A; 60],
                },
                Record {
                    number: 2,
                    stamp_ns: 1_000_000_500,
                    losses: 0,
                    data: &DATA,
                },
            ],
            losses: 1,
            damaged: 0,
            readings: vec![],
            boot: None,
        };
        assert_eq!(decode(&c.bytes()), Ok(expected), "{order:?}");
    }
}

#[test]
fn tor_txcap_004_a_capture_without_a_packet_is_read() {
    for order in Order::BOTH {
        let file = AgentCapture::new(order, vec![]).bytes();
        let got = decode(&file).map(|c| (c.resolution, c.records.len()));
        assert_eq!(got, Ok((Resolution::Nanos, 0)), "{order:?}");
    }
}

#[test]
fn tor_txcap_102_a_packet_without_options_or_data_is_read() {
    for order in Order::BOTH {
        for len in 0..=5 {
            let mut c = AgentCapture::new(order, vec![Packet::at(7, &DATA[..len])]);
            c.packets[0].options.clear();
            let file = c.bytes();
            let expected = vec![Record {
                number: 1,
                stamp_ns: 7,
                losses: 0,
                data: &DATA[..len],
            }];
            assert_eq!(decode(&file).map(|c| c.records), Ok(expected), "{len}");
        }
    }
}

#[test]
fn tor_txcap_004_the_section_length_is_unknown_or_the_rest_of_the_file() {
    takes("-1", |c| c.section.length = -1);
    let rest = |c: &AgentCapture| i64::try_from(blocks_of(c)[1..].concat().len()).unwrap();
    takes("the rest of the file", |c| c.section.length = rest(c));
    let file = i64::try_from(sample(Order::Big).bytes().len()).unwrap();
    let exact = rest(&sample(Order::Big));
    for length in [exact + 4, exact - 4, file, 0, 1, -2, i64::MIN, i64::MAX] {
        let kind = PcapngErrorKind::SectionLength(length.cast_unsigned());
        refuses("section length", (SHB, 16), kind, |c| {
            c.section.length = length;
        });
    }
}

#[test]
fn tor_txcap_004_only_a_section_header_begins_a_capture() {
    let kind = PcapngErrorKind::BlockType(0x0A0D_0D0B);
    for order in Order::BOTH {
        let mut file = sample(order).bytes();
        file[3] = 0x0B;
        let e = refused(&file, "another type");
        assert_eq!((e.offset, e.record, e.kind), (0, None, kind), "{order:?}");
    }
    // The magic of a classic pcap file with us stamps, little-endian.
    let e = refused(&[0xD4, 0xC3, 0xB2, 0xA1, 2, 0, 4, 0], "classic pcap");
    assert_eq!(
        (e.offset, e.kind),
        (0, PcapngErrorKind::BlockType(0xD4C3_B2A1))
    );
    let e = refused(&[], "empty file");
    assert_eq!((e.offset, e.kind), (0, PcapngErrorKind::MissingBlock));
}

#[test]
fn tor_txcap_004_the_byte_order_magic_is_known() {
    for order in Order::BOTH {
        let mut file = sample(order).bytes();
        file[8..12].copy_from_slice(&[0x1A, 0x2B, 0x3C, 0x4E]);
        let e = refused(&file, "magic");
        let kind = PcapngErrorKind::ByteOrderMagic(0x1A2B_3C4E);
        assert_eq!((e.offset, e.record, e.kind), (8, None, kind), "{order:?}");
    }
}

#[test]
fn tor_txcap_004_the_version_is_1_0() {
    for (major, minor) in [(1, 2), (1, 1), (0, 0), (2, 0), (0, 1), (256, 0)] {
        let kind = PcapngErrorKind::Version { major, minor };
        refuses("version", (SHB, 12), kind, |c| {
            (c.section.major, c.section.minor) = (major, minor);
        });
    }
}

#[test]
fn tor_txcap_004_the_interface_is_ethernet_with_a_reserved_field_of_0() {
    for v in [0, 2, 113, 256, u16::MAX] {
        refuses("link type", (IDB, 8), PcapngErrorKind::LinkType(v), |c| {
            c.interface.link_type = v;
        });
    }
    for v in [1, 256, u16::MAX] {
        refuses("reserved", (IDB, 10), PcapngErrorKind::Reserved(v), |c| {
            c.interface.reserved = v;
        });
    }
}

#[test]
fn tor_txcap_004_any_snap_length_is_returned() {
    for v in [0, 1, 1535, 1536, u32::MAX] {
        for order in Order::BOTH {
            let mut c = sample(order);
            c.interface.snaplen = v;
            assert_eq!(decode(&c.bytes()).map(|c| c.snaplen), Ok(v), "{order:?}");
        }
    }
}

#[test]
fn tor_txcap_004_packets_and_statistics_are_of_interface_0() {
    for v in [1, 0x0100_0000, u32::MAX] {
        let kind = PcapngErrorKind::Interface(v);
        refuses("packet", (EPB, 8), kind, |c| c.packets[1].interface = v);
        refuses("statistics", (ISB, 8), kind, |c| c.statistics.interface = v);
    }
}

#[test]
fn tor_txcap_004_the_captured_length_is_the_original_length() {
    for original in [60, 62, 0, u32::MAX] {
        let kind = PcapngErrorKind::PacketLengths {
            captured: 61,
            original,
        };
        refuses("original length", (EPB, 24), kind, |c| {
            c.packets[1].original = Some(original);
        });
    }
}

#[test]
fn tor_txcap_102_the_packet_data_fit_in_the_block() {
    // 61 bytes take 64, so 64 without an option are the most.
    let set = |c: &mut AgentCapture, len: u32| {
        let p = &mut c.packets[1];
        p.options.clear();
        (p.captured, p.original) = (Some(len), Some(len));
    };
    for len in [61, 64] {
        takes("data to the end of the block", |c| set(c, len));
    }
    for len in [65, 68, 0x0100_0000, u32::MAX - 3, u32::MAX] {
        let kind = PcapngErrorKind::PacketData(len);
        refuses("captured length", (EPB, 20), kind, |c| set(c, len));
    }
}

#[test]
fn tor_txcap_102_the_block_total_length_is_a_multiple_of_4() {
    for block in [SHB, IDB, EPB, ISB] {
        for more in [1, 2, 3] {
            for order in Order::BOTH {
                let mut c = sample(order);
                let len = length(&c, block) - 4 + more;
                *frame(&mut c, block) = Frame {
                    first_len: Some(len),
                    last_len: Some(len),
                    ..*frame(&mut c, block)
                };
                let start: usize = blocks_of(&c)[..block].iter().map(Vec::len).sum();
                let e = refused(&c.bytes(), "length");
                let kind = PcapngErrorKind::BlockLength(len);
                assert_eq!((e.offset, e.kind), (start + 4, kind), "block {block}");
            }
        }
    }
}

#[test]
fn tor_txcap_102_the_two_block_total_lengths_are_equal() {
    for block in [SHB, IDB, EPB, ISB] {
        let first = length(&sample(Order::Big), block);
        for last in [first + 4, first - 4, first + 1, 0, first.swap_bytes()] {
            let kind = PcapngErrorKind::BlockLengths { first, last };
            refuses("last length", (block, 4), kind, |c| {
                frame(c, block).last_len = Some(last);
            });
        }
    }
}

#[test]
fn tor_txcap_102_a_block_lies_within_the_file() {
    for block in [SHB, IDB, EPB, ISB] {
        for order in Order::BOTH {
            let c = sample(order);
            let start: usize = blocks_of(&c)[..block].iter().map(Vec::len).sum();
            let rest = u32::try_from(c.bytes().len() - start).unwrap();
            for len in [rest + 4, 0x8000_0000, u32::MAX - 3] {
                let mut c = c.clone();
                frame(&mut c, block).first_len = Some(len);
                let e = refused(&c.bytes(), "past the end");
                assert_eq!((e.offset, e.kind), (start, PcapngErrorKind::CutBlock));
            }
        }
    }
}

#[test]
fn tor_txcap_102_the_fixed_fields_fit_in_the_block() {
    // The bytes of the fixed fields after the first length: Figures 9, 10, 11 and 14.
    for (block, fixed) in [(SHB, 16), (IDB, 8), (EPB, 20), (ISB, 12)] {
        for order in Order::BOTH {
            let c = sample(order);
            let mut blocks = blocks_of(&c);
            let start: usize = blocks[..block].iter().map(Vec::len).sum();
            let kind = [0x0A0D_0D0A, 1, 6, 6, 5][block];
            let whole = blocks[block].clone();
            for len in (0..fixed).step_by(4) {
                blocks[block] = Frame::of(kind).around(order, &whole[8..8 + len]);
                let e = refused(&blocks.concat(), "fields");
                let total = u32::try_from(len + 12).unwrap();
                // A header block of 12 bytes has its last length where the magic belongs.
                let expected = if block == SHB && len == 0 {
                    (8, PcapngErrorKind::ByteOrderMagic(magic_at_8(order)))
                } else {
                    (start + 4, PcapngErrorKind::BlockLength(total))
                };
                assert_eq!((e.offset, e.kind), expected, "block {block}, {len} bytes");
            }
            // The fixed fields alone fit: the options are what is missing next.
            blocks[block] = Frame::of(kind).around(order, &whole[8..8 + fixed]);
            let got = refused(&blocks.concat(), "no options").kind;
            let next = match block {
                SHB => PcapngErrorKind::MissingOption("shb_userappl"),
                EPB => PcapngErrorKind::PacketData(61),
                _ => PcapngErrorKind::MissingOption("opt_comment"),
            };
            assert_eq!(got, next, "block {block}");
        }
    }
    for len in [0, 4, 8] {
        for block in [SHB, IDB, EPB, ISB] {
            let kind = PcapngErrorKind::BlockLength(len);
            refuses("length below 12", (block, 4), kind, |c| {
                let f = frame(c, block);
                (f.first_len, f.last_len) = (Some(len), Some(len));
            });
        }
    }
}

/// The number 12 written in `order`, read big-endian.
fn magic_at_8(order: Order) -> u32 {
    match order {
        Order::Big => 12,
        Order::Little => 0x0C00_0000,
    }
}

#[test]
fn tor_txcap_004_the_blocks_stand_in_their_order() {
    const SECTION: u32 = 0x0A0D_0D0A;
    // The blocks of a sample by number, the number and type of the one refused.
    let cases: [(&str, &[usize], usize, u32); 9] = [
        ("no section", &[IDB, 2, EPB, ISB], 0, 1),
        ("no interface", &[SHB, 2, EPB, ISB], 1, 6),
        ("no interface, no packet", &[SHB, ISB], 1, 5),
        ("two interfaces", &[SHB, IDB, IDB, 2, ISB], 2, 1),
        (
            "an interface after a packet",
            &[SHB, IDB, 2, IDB, ISB],
            3,
            1,
        ),
        ("two sections", &[SHB, SHB, IDB, ISB], 1, SECTION),
        (
            "a section after the interface",
            &[SHB, IDB, SHB, ISB],
            2,
            SECTION,
        ),
        (
            "a section after a packet",
            &[SHB, IDB, 2, SHB, IDB, ISB],
            3,
            SECTION,
        ),
        ("the section last", &[IDB, 2, ISB, SHB], 0, 1),
    ];
    for (what, order_of, place, found) in cases {
        for order in Order::BOTH {
            let blocks = blocks_of(&sample(order));
            let file: Vec<Vec<u8>> = order_of.iter().map(|&i| blocks[i].clone()).collect();
            let start: usize = file[..place].iter().map(Vec::len).sum();
            let e = refused(&file.concat(), what);
            // Before the byte order is known a type is read big-endian.
            let found = match (place, order) {
                (0, Order::Little) => found.swap_bytes(),
                _ => found,
            };
            let expected = PcapngError {
                offset: start,
                record: None,
                kind: PcapngErrorKind::BlockType(found),
                code: misplaced(place, found),
            };
            assert_eq!(e, expected, "{what}, {order:?}");
        }
    }
}

/// The code of a block of the type `kind` that cannot be the one of index `place`.
fn misplaced(place: usize, kind: u32) -> Code {
    match (place, kind) {
        (0, _) => Code::Cap001,
        (1, _) => Code::Cap006,
        (_, 0x0A0D_0D0A) => Code::Cap002,
        (_, 1) => Code::Cap007,
        _ => Code::Cap013,
    }
}

#[test]
fn tor_txcap_004_a_block_of_another_type_is_refused() {
    // Packet, Simple Packet, Name Resolution, Decryption Secrets, Custom, reserved, local.
    for kind in [2, 3, 4, 0x0A, 0x0BAD, 0x4000_0BAD, 0, 0x8000_0001] {
        for place in 1..=4 {
            for order in Order::BOTH {
                let mut blocks = blocks_of(&sample(order));
                let start: usize = blocks[..place].iter().map(Vec::len).sum();
                blocks.insert(place, Frame::of(kind).around(order, &[0; 8]));
                let e = refused(&blocks.concat(), "unknown block");
                let expected = PcapngError {
                    offset: start,
                    record: None,
                    kind: PcapngErrorKind::BlockType(kind),
                    code: misplaced(place, kind),
                };
                assert_eq!(e, expected, "type {kind:#x} at {place}, {order:?}");
            }
        }
    }
}

#[test]
fn tor_txcap_004_the_statistics_end_the_file() {
    for order in Order::BOTH {
        let blocks = blocks_of(&sample(order));
        // With bytes behind it the block is a clock block, whose comment is another one. The
        // comment is its first option.
        let comment = blocks[..ISB].concat().len() + 24;
        let kind = PcapngErrorKind::CommentField("softes664-clock/1");
        let after = |more: &[u8]| {
            let e = refused(&[blocks.concat().as_slice(), more].concat(), "bytes after");
            assert_eq!((e.offset, e.record, e.kind), (comment, None, kind));
        };
        // A packet, a second statistics block, a section, zeros.
        for more in [&blocks[EPB], &blocks[ISB], &blocks[SHB]] {
            after(more);
        }
        after(&[0]);
        after(&[0; 4]);

        let without = blocks[..ISB].concat();
        let e = refused(&without, "no statistics");
        assert_eq!(
            (e.offset, e.record, e.kind),
            (without.len(), None, PcapngErrorKind::MissingBlock)
        );
    }
}

#[test]
fn tor_txcap_102_a_capture_cut_at_any_byte_is_refused() {
    for order in Order::BOTH {
        let c = sample(order);
        let file = c.bytes();
        let mut starts = vec![];
        let mut end = 0;
        for b in blocks_of(&c) {
            starts.push(end);
            end += b.len();
        }
        assert!(decode(&file).is_ok_and(|c| c.records.len() == 2));
        for len in 0..file.len() {
            let e = refused(&file[..len], "cut");
            let start = *starts.iter().rfind(|s| **s <= len).unwrap();
            let kind = if start == len {
                PcapngErrorKind::MissingBlock
            } else {
                PcapngErrorKind::CutBlock
            };
            assert_eq!((e.offset, e.kind), (start, kind), "cut at {len}, {order:?}");
        }
    }
}

#[test]
fn tor_txcap_102_the_values_of_padding_bytes_are_not_judged() {
    takes("padding of 0xFF", |c| c.style.pad = 0xFF);
}

#[test]
fn tor_txcap_011_the_first_defect_in_file_order_is_the_one_given() {
    refuses(
        "a field before an option",
        (EPB, 8),
        PcapngErrorKind::Interface(1),
        |c| {
            c.packets[1].interface = 1;
            c.packets[1].original = Some(1);
            c.packets[1].options.insert(0, Opt::bytes(3, [0; 5]));
            c.statistics.interface = 1;
        },
    );
    refuses(
        "a packet before the statistics",
        (EPB, 24),
        PcapngErrorKind::PacketLengths {
            captured: 61,
            original: 1,
        },
        |c| {
            c.packets[1].original = Some(1);
            c.statistics.interface = 1;
        },
    );
}
