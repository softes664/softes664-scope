// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The five blocks, byte for byte by the draft and by the tests' own block walk.

use super::walk::{Block, walk};
use super::*;
use crate::ends;

/// Bytes written as hex digits, blanks between them left out.
fn hex(text: &str) -> Vec<u8> {
    let digits: Vec<char> = text.chars().filter(|c| !c.is_whitespace()).collect();
    digits
        .chunks(2)
        .map(|pair| u8::from_str_radix(&pair.iter().collect::<String>(), 16).unwrap())
        .collect()
}

/// A frame of `bytes` bytes, each byte its own place.
fn frame_of(bytes: usize) -> Vec<u8> {
    (0..bytes).map(|n| u8::try_from(n % 256).unwrap()).collect()
}

fn packet(data: &[u8]) -> Packet<'_> {
    Packet {
        number: 7,
        stamp_ns: 0x0123_4567_89ab_cdef,
        tag: None,
        data,
        losses: 0,
    }
}

/// The one block that `packet` gives.
fn block_of(packet: &Packet) -> Block {
    let mut file = Vec::new();
    enhanced_packet(packet, &mut file).unwrap();
    let mut blocks = walk(&file).unwrap();
    assert_eq!(blocks.len(), 1);
    blocks.remove(0)
}

fn totals() -> Totals {
    Totals {
        stamp_ns: 0x0123_4567_89ab_cdef,
        card_drops: 0x1_0000_0002,
        socket_drops: 3,
        losses: 0,
        damaged: 0,
    }
}

/// Verifies: TOR-CAPAG-012 (holds)
#[test]
fn the_first_two_blocks_hold_what_the_analyzer_reads() {
    let section = Section {
        interface: "eth0",
        card: "8086:1521",
        system: "TVP Linux; Linux 7.0.0",
        set_up: "softes664-capture/1 card=8086:1521",
    };
    let blocks = walk(&first_blocks(&section).unwrap()).unwrap();
    let [shb, idb] = blocks.as_slice() else {
        panic!("{blocks:?}");
    };
    // Byte-order magic 0x1A2B3C4D, version 1.0, section length -1 (draft 4.1).
    assert_eq!(shb.kind, 0x0A0D_0D0A);
    assert_eq!(shb.fixed, hex("4d3c2b1a 0100 0000 ffffffffffffffff"));
    assert_eq!(shb.codes(), [4, 3]);
    assert_eq!(
        shb.text(4),
        format!("softes664-capture-agent {}", env!("CARGO_PKG_VERSION"))
    );
    assert_eq!(
        shb.text(4),
        format!("softes664-capture-agent {}", ends::VERSION)
    );
    assert_eq!(shb.text(3), section.system);
    // Link type 1, reserved 0, snaplen 0 (draft 4.2); no if_filter, code 11.
    assert_eq!(idb.kind, 1);
    assert_eq!(idb.fixed, hex("0100 0000 00000000"));
    assert_eq!(idb.codes(), [2, 15, 9, 1]);
    assert_eq!(idb.text(2), "eth0");
    assert_eq!(idb.text(15), "8086:1521");
    assert_eq!(idb.options[2].1, [9]);
    assert_eq!(idb.text(1), section.set_up);
    assert!(shb.list_ended && idb.list_ended);
}

/// Verifies: TOR-CAPAG-012 (holds)
#[test]
fn the_interface_block_byte_for_byte() {
    let section = Section {
        interface: "p1",
        card: "8086:1521",
        system: "Linux 7",
        set_up: "abc",
    };
    let file = first_blocks(&section).unwrap();
    // The layout of the draft, 3.1, 3.5 and 4.2, by hand.
    let expected = hex("01000000 40000000 0100 0000 00000000
         0200 0200 70310000
         0f00 0900 383038363a31353231 000000
         0900 0100 09000000
         0100 0300 61626300
         0000 0000 40000000");
    assert_eq!(expected.len(), 0x40);
    assert_eq!(file[file.len() - expected.len()..], expected);
}

/// Verifies: TOR-CAPAG-012 (fails)
#[test]
fn a_text_longer_than_an_option_is_refused() {
    let longest = "x".repeat(65535);
    let section = Section {
        interface: "eth0",
        card: "8086:1521",
        system: &longest,
        set_up: "",
    };
    let blocks = walk(&first_blocks(&section).unwrap()).unwrap();
    assert_eq!(blocks[0].text(3), longest);
    let longer = "x".repeat(65536);
    let refusal = first_blocks(&Section {
        system: &longer,
        ..section
    })
    .unwrap_err();
    let line = refusal.to_string();
    assert!(line.contains("shb_os") && line.contains("65536"), "{line}");
}

/// Verifies: TOR-CAPAG-012 (holds), TOR-CAPAG-022 (holds), TOR-CAPAG-029 (holds)
#[test]
fn a_frame_without_and_with_a_mark_byte_for_byte() {
    // The layout of the draft, 3.1, 3.5 and 4.3, by hand; the upper half of the stamp first.
    let mut file = Vec::new();
    enhanced_packet(&packet(&[1, 2, 3, 4, 5]), &mut file).unwrap();
    assert_eq!(
        file,
        hex(
            "06000000 28000000 00000000 67452301 efcdab89 05000000 05000000
             0102030405 000000 28000000"
        )
    );
    // The next block goes behind the first one.
    let marked = Packet {
        losses: 1,
        ..packet(&[1, 2, 3, 4])
    };
    enhanced_packet(&marked, &mut file).unwrap();
    assert_eq!(
        file[0x28..],
        // softes664-link/1 losses=1: 25 bytes, 3 of padding.
        hex(
            "06000000 48000000 00000000 67452301 efcdab89 04000000 04000000 01020304
             0100 1900 736f667465733636342d6c696e6b2f31206c6f737365733d31 000000
             0000 0000 48000000"
        )
    );
}

/// Verifies: TOR-CAPAG-012 (holds), TOR-CAPAG-022 (holds)
#[test]
fn a_frame_of_any_length_is_whole_and_padded() {
    for bytes in (60..=63).chain([0, 1, 14, 1514, 1518, 1982]) {
        let frame = frame_of(bytes);
        let block = block_of(&packet(&frame));
        assert_eq!(block.kind, 6);
        assert_eq!(block.word(0), 0, "the interface");
        assert_eq!(block.stamp(4), 0x0123_4567_89ab_cdef);
        assert_eq!(block.word(12) as usize, bytes, "the captured length");
        assert_eq!(block.word(16) as usize, bytes, "the original length");
        assert_eq!(block.data, frame);
        assert_eq!(block.options, []);
        assert!(!block.list_ended);
    }
}

/// Verifies: TOR-CAPAG-026 (holds)
#[test]
fn a_tag_is_put_back_after_the_source_address() {
    // The tags 0x8100 and 0x88A8, a tag whose TPID the kernel did not give, and a frame that
    // ends with its addresses.
    for (tci, tpid, bytes, expected) in [
        (0xa005, Some(0x8100), 1514, [0x81, 0x00, 0xa0, 0x05]),
        (0x6006, Some(0x88a8), 60, [0x88, 0xa8, 0x60, 0x06]),
        (0x0fff, None, 61, [0x81, 0x00, 0x0f, 0xff]),
        (0, Some(0x8100), 12, [0x81, 0x00, 0, 0]),
    ] {
        let frame = frame_of(bytes);
        let block = block_of(&Packet {
            tag: Some(Tag::of_socket(tci, tpid)),
            ..packet(&frame)
        });
        assert_eq!(block.word(12) as usize, bytes + 4);
        assert_eq!(block.word(16) as usize, bytes + 4);
        assert_eq!(block.data, [&frame[..12], &expected, &frame[12..]].concat());
    }
}

/// Verifies: TOR-CAPAG-026 (fails), TOR-CAPAG-004 (holds)
#[test]
fn a_tagged_frame_shorter_than_its_addresses_is_an_abort() {
    for bytes in 0..12 {
        let frame = frame_of(bytes);
        let mut file = vec![0xee];
        let tagged = Packet {
            tag: Some(Tag::of_socket(5, None)),
            ..packet(&frame)
        };
        assert_eq!(
            enhanced_packet(&tagged, &mut file),
            Err(Abort::TagWithoutAddresses {
                frame: 7,
                frame_bytes: u32::try_from(bytes).unwrap(),
            })
        );
        assert_eq!(file, [0xee], "nothing of the frame is written");
    }
}

/// Verifies: TOR-CAPAG-029 (holds)
#[test]
fn a_mark_gives_the_losses_before_its_frame() {
    let frame = frame_of(60);
    for (losses, text) in [
        (1, "softes664-link/1 losses=1"),
        (10, "softes664-link/1 losses=10"),
        (u32::MAX, "softes664-link/1 losses=4294967295"),
    ] {
        let block = block_of(&Packet {
            losses,
            ..packet(&frame)
        });
        assert_eq!(block.codes(), [1]);
        assert_eq!(block.text(1), text);
        assert_eq!(block.data, frame);
        assert!(block.list_ended);
    }
}

/// Verifies: TOR-CAPAG-029 (holds)
#[test]
fn a_frame_without_a_loss_has_no_mark() {
    assert_eq!(block_of(&packet(&frame_of(60))).options, []);
}

/// Verifies: TOR-CAPAG-012 (holds), TOR-CAPAG-030 (holds)
#[test]
fn the_statistics_block_holds_the_drops_and_the_totals() {
    for (losses, damaged, text) in [
        (0, 0, "softes664-link/1 losses=0 damaged=0"),
        (3, 6, "softes664-link/1 losses=3 damaged=6"),
        (0, 2, "softes664-link/1 losses=0 damaged=2"),
        (
            u32::MAX,
            u32::MAX,
            "softes664-link/1 losses=4294967295 damaged=4294967295",
        ),
    ] {
        let file = statistics(&Totals {
            losses,
            damaged,
            ..totals()
        })
        .unwrap();
        let blocks = walk(&file).unwrap();
        let [isb] = blocks.as_slice() else {
            panic!("{blocks:?}");
        };
        assert_eq!(isb.kind, 5);
        assert_eq!(isb.word(0), 0, "the interface");
        assert_eq!(isb.stamp(4), 0x0123_4567_89ab_cdef);
        assert_eq!(isb.codes(), [5, 7, 1]);
        assert_eq!(isb.number(5), Some(0x1_0000_0002), "isb_ifdrop");
        assert_eq!(isb.number(7), Some(3), "isb_osdrop");
        assert_eq!(isb.text(1), text);
        assert!(isb.list_ended);
    }
}

/// Verifies: TOR-CAPAG-012 (holds)
#[test]
fn the_statistics_block_byte_for_byte() {
    // The layout of the draft, 4.6, by hand: softes664-link/1 losses=0 damaged=0 has 35 bytes.
    let expected = hex("05000000 5c000000 00000000 67452301 efcdab89
         0500 0800 0200000001000000
         0700 0800 0300000000000000
         0100 2300
         736f667465733636342d6c696e6b2f31 206c6f737365733d30 2064616d616765643d30 00
         0000 0000 5c000000");
    assert_eq!(expected.len(), 0x5c);
    assert_eq!(statistics(&totals()).unwrap(), expected);
}

/// Verifies: TOR-CAPAG-035 (holds), TOR-CAPAG-012 (holds)
#[test]
fn a_clock_block_holds_one_reading_and_no_counter() {
    let boot = BootId::decode("0f1e2d3c-4b5a-6978-8796-a5b4c3d2e1f0").unwrap();
    for (link_down, link) in [(false, "up"), (true, "down")] {
        let reading = Reading {
            card_ns: 0x0123_4567_89ab_cdef,
            read_ns: 5_000_000_000_008,
            before_ns: 5_000_000_000_000,
            after_ns: 5_000_000_001_908,
        };
        let block = ClockBlock {
            reading,
            link_down,
            boot: &boot,
        };
        let blocks = walk(&clock_block(&block).unwrap()).unwrap();
        let [isb] = blocks.as_slice() else {
            panic!("{blocks:?}");
        };
        assert_eq!(isb.kind, 5);
        assert_eq!(isb.word(0), 0, "the interface");
        assert_eq!(isb.stamp(4), reading.card_ns);
        assert_eq!(isb.codes(), [1]);
        assert!(isb.list_ended);
        assert_eq!(
            isb.text(1),
            format!(
                "softes664-clock/1 before_ns=5000000000000 after_ns=5000000001908 link={link} \
                 boot=0f1e2d3c-4b5a-6978-8796-a5b4c3d2e1f0"
            )
        );
    }
}
