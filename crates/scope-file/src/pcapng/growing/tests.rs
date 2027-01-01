// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
use softes664_capture_agent::clock::Reading;
use softes664_capture_agent::ends::PROGRAM;
use softes664_capture_agent::environment::BootId;
use softes664_capture_agent::pcapng::{
    ClockBlock, Packet, Section, Totals, clock_block, enhanced_packet, first_blocks, statistics,
};

use super::*;
use crate::pcapng::{self, BYTE_ORDER_MAGIC, EPB, IDB, SHB};

const SET_UP: &str = "softes664-capture/1 card=8086:1521 mode=adapter stamp_acc_ns=1 \
                      timebase_ppb=2 evidence=T agent=0 config_sha256=0";
/// An offset well above 32 bits, as the stamps have.
const T0: u64 = 1_766_000_000_123_456_789;

/// The recorder's first two blocks.
fn head() -> Vec<u8> {
    first_blocks(&Section {
        interface: "cap0",
        card: "8086:1521",
        system: "Linux 7.0; driver igb 7.0 firmware 1.6",
        set_up: SET_UP,
    })
    .unwrap()
}

/// The recorder's block of a frame of `len` bytes, `losses` of the link before it.
fn frame(number: u64, len: usize, losses: u32) -> Vec<u8> {
    let data: Vec<u8> = (0..len).map(|i| (i as u64 + number) as u8).collect();
    let mut block = Vec::new();
    enhanced_packet(
        &Packet {
            number,
            stamp_ns: T0 + number,
            tag: None,
            data: &data,
            losses,
        },
        &mut block,
    )
    .unwrap();
    block
}

/// The recorder's statistics block: 3 and 4 dropped, 2 losses with 5 damaged frames.
fn end() -> Vec<u8> {
    statistics(&Totals {
        stamp_ns: T0,
        card_drops: 3,
        socket_drops: 4,
        losses: 2,
        damaged: 5,
    })
    .unwrap()
}

/// The recorder's block of a reading of the clock of the card at `T0 + number`.
fn clock(number: u64) -> Vec<u8> {
    let boot = BootId::decode("0f1e2d3c-4b5a-6978-8796-a5b4c3d2e1f0").unwrap();
    let reading = Reading {
        card_ns: T0 + number,
        read_ns: number + 8,
        before_ns: number,
        after_ns: number + 2000,
    };
    clock_block(&ClockBlock {
        reading,
        link_down: number == 0,
        boot: &boot,
    })
    .unwrap()
}

/// A block of type `kind` with `body`, little endian.
fn block(kind: u32, body: &[u8]) -> Vec<u8> {
    let len = u32::try_from(body.len() + 12).unwrap().to_le_bytes();
    [&kind.to_le_bytes(), &len, body, &len].concat()
}

/// Every block of `bytes`, pushed in pieces of `step` bytes.
fn blocks_by(bytes: &[u8], step: usize) -> Result<(Vec<Block>, Growing), PcapngError> {
    let mut g = Growing::new();
    let mut found = Vec::new();
    for piece in bytes.chunks(step) {
        g.push(piece);
        while let Some(b) = g.next()? {
            found.push(b);
        }
    }
    Ok((found, g))
}

fn blocks(bytes: &[u8]) -> Result<(Vec<Block>, Growing), PcapngError> {
    blocks_by(bytes, usize::MAX)
}

fn error(bytes: &[u8]) -> PcapngError {
    blocks(bytes).expect_err("refused")
}

/// A whole file: frames of 60 to 63 bytes and a long one, the third with a mark.
fn whole() -> Vec<u8> {
    let mut file = head();
    for (n, len, losses) in [(1, 60, 0), (2, 61, 0), (3, 62, 2), (4, 63, 0), (5, 1518, 0)] {
        file.extend(frame(n, len, losses));
    }
    file.extend(end());
    file
}

#[test]
fn a_whole_file_gives_its_interface_frames_and_end() {
    let (found, g) = blocks(&whole()).unwrap();
    assert_eq!(found.len(), 7);
    assert_eq!(
        found[0],
        Block::Interface {
            name: "cap0".into(),
            card: Some("8086:1521".into()),
            comment: Some(SET_UP.into()),
        }
    );
    let mut lens = Vec::new();
    for (n, b) in (1u64..).zip(&found[1..6]) {
        let Block::Frame {
            stamp_ns,
            data,
            losses,
        } = b
        else {
            panic!("{b:?}");
        };
        assert_eq!(*stamp_ns, i64::try_from(T0 + n).unwrap());
        assert_eq!(*losses, (n == 3).then_some(2));
        assert!((0u64..).zip(data).all(|(i, d)| *d == (i + n) as u8));
        lens.push(data.len());
    }
    assert_eq!(lens, [60, 61, 62, 63, 1518]);
    assert_eq!(
        found[6],
        Block::End {
            ifdrop: Some(3),
            osdrop: Some(4),
            losses: Some(2),
            damaged: Some(5),
        }
    );
    assert!(g.is_whole());
}

#[test]
fn any_pieces_give_the_same_blocks() {
    let file = whole();
    let want = blocks(&file).unwrap().0;
    for step in [1, 2, 3, 7, 12, 100, 1000] {
        let (found, g) = blocks_by(&file, step).unwrap();
        assert_eq!(found, want, "pieces of {step}");
        assert!(g.is_whole());
    }
}

#[test]
fn a_cut_anywhere_gives_the_blocks_before_it_and_then_the_rest() {
    let file = whole();
    let want = blocks(&file).unwrap().0;
    for cut in 0..file.len() {
        let (mut found, mut g) = blocks(&file[..cut]).unwrap();
        assert!(want.starts_with(&found), "cut at {cut}");
        assert!(!g.is_whole(), "cut at {cut}");
        g.push(&file[cut..]);
        while let Some(b) = g.next().unwrap() {
            found.push(b);
        }
        assert_eq!(found, want, "cut at {cut}");
        assert!(g.is_whole(), "cut at {cut}");
    }
}

#[test]
fn a_file_without_a_frame_is_whole() {
    let end = statistics(&Totals {
        stamp_ns: 0,
        card_drops: 0,
        socket_drops: 0,
        losses: 0,
        damaged: 0,
    });
    let (found, g) = blocks(&[head(), end.unwrap()].concat()).unwrap();
    let zero = Some(0);
    assert_eq!(
        found[1..],
        [Block::End {
            ifdrop: zero,
            osdrop: zero,
            losses: zero,
            damaged: zero
        }]
    );
    assert!(g.is_whole());
}

#[test]
fn read_gives_the_same_frames() {
    let file = whole();
    let cap = pcapng::read(&file).unwrap();
    assert_eq!(cap.userappl.as_deref(), Some(PROGRAM));
    let c = &cap.channels[0];
    let read: Vec<(i64, &[u8])> = (c.stamps.iter().copied())
        .zip(c.ranges.iter().map(|r| &c.data[r.start..r.end]))
        .collect();
    let found = blocks(&file).unwrap().0;
    let frames: Vec<(i64, &[u8])> = found
        .iter()
        .filter_map(|b| match b {
            Block::Frame { stamp_ns, data, .. } => Some((*stamp_ns, data.as_slice())),
            _ => None,
        })
        .collect();
    assert_eq!(frames, read);
}

#[test]
fn blocks_of_another_kind_are_passed_over() {
    let file = [head(), block(0x0BAD, &[1, 2, 3, 4]), frame(1, 60, 0), end()].concat();
    let (found, g) = blocks(&file).unwrap();
    assert_eq!(found.len(), 3);
    assert!(g.is_whole());
}

#[test]
fn a_comment_of_another_form_is_no_mark() {
    for text in [
        "a note",
        "softes664-link/2 losses=1",
        "softes664-link/1 losses=",
        "softes664-link/1 losses=-1",
        "softes664-link/1",
        "softes664-link/1x losses=1",
    ] {
        let mut body = vec![0; 20];
        body.extend(1u16.to_le_bytes());
        body.extend(u16::try_from(text.len()).unwrap().to_le_bytes());
        body.extend(text.as_bytes());
        body.resize(body.len().next_multiple_of(4), 0);
        body.extend([0; 4]);
        let (found, _) = blocks(&[head(), block(EPB, &body)].concat()).unwrap();
        assert!(
            matches!(found[1], Block::Frame { losses: None, .. }),
            "{text}"
        );
    }
}

/// The recorder writes its readings of the clock among the frames: no reader here needs them.
#[test]
fn readings_of_the_clock_are_passed_over() {
    let pieces = [frame(1, 60, 0), frame(2, 61, 2), frame(3, 62, 0)];
    let without = [head(), pieces.concat(), end()].concat();
    let [one, two, three] = pieces;
    let with = [head(), clock(0), one, clock(1), two, clock(2), clock(3)];
    let with = [with.concat(), three, clock(4), end()].concat();
    let want = blocks(&without).unwrap().0;
    for step in [1, 7, 100, usize::MAX] {
        let (found, g) = blocks_by(&with, step).unwrap();
        assert_eq!(found, want, "pieces of {step}");
        assert!(g.is_whole());
    }
    let read = |file: &[u8]| {
        let capture = pcapng::read(file).unwrap();
        let channel = &capture.channels[0];
        (channel.stamps.clone(), channel.data.clone())
    };
    assert_eq!(read(&with), read(&without));
}

/// A recorder that gave up can leave a reading as its last block. It holds no count.
#[test]
fn a_file_that_ends_with_a_reading_is_not_whole() {
    let (found, mut g) = blocks(&[head(), frame(1, 60, 0), clock(1)].concat()).unwrap();
    assert_eq!(found.len(), 2);
    assert!(!g.is_whole());
    g.push(&end());
    assert!(matches!(g.next(), Ok(Some(Block::End { .. }))));
    assert!(g.is_whole());
}

#[test]
fn a_statistics_block_without_counts_gives_none() {
    let (found, g) = blocks(&[head(), block(ISB, &[0; 12])].concat()).unwrap();
    assert_eq!(
        found[1],
        Block::End {
            ifdrop: None,
            osdrop: None,
            losses: None,
            damaged: None
        }
    );
    assert!(g.is_whole());
}

#[test]
fn a_length_that_no_block_has_is_an_error() {
    let at = head().len() as u64;
    for len in [0u32, 8, 13, 0xFFFF_FFFC, MAX_BLOCK_BYTES + 4] {
        let start = [EPB.to_le_bytes(), len.to_le_bytes(), [0; 4]].concat();
        let e = error(&[head(), start].concat());
        assert_eq!(e, PcapngError::Length { at, len });
    }
}

#[test]
fn a_block_of_the_most_bytes_is_read() {
    let body = vec![0; MAX_BLOCK_BYTES as usize - 12];
    let (found, g) = blocks(&[head(), block(0x0BAD, &body), end()].concat()).unwrap();
    assert_eq!(found.len(), 2);
    assert!(g.is_whole());
}

#[test]
fn two_lengths_that_differ_are_an_error() {
    let mut file = [head(), frame(1, 60, 0)].concat();
    let last = file.len() - 4;
    file[last] ^= 4;
    let e = error(&file);
    let at = head().len() as u64;
    assert!(
        matches!(e, PcapngError::Lengths { at: a, .. } if a == at),
        "{e:?}"
    );
}

#[test]
fn an_error_stays() {
    let mut g = Growing::new();
    g.push(&[head(), block(EPB, &[0; 8]), end()].concat());
    assert!(matches!(g.next(), Ok(Some(Block::Interface { .. }))));
    let e = g.next().unwrap_err();
    assert_eq!(e, PcapngError::Epb(head().len() as u64));
    assert_eq!(g.next().unwrap_err(), e);
    assert!(!g.is_whole());
}

#[test]
fn a_section_that_is_not_read_is_an_error() {
    let mut other = head();
    other[..4].copy_from_slice(&[1, 2, 3, 4]);
    assert_eq!(error(&other), PcapngError::NotPcapng(0x0102_0304));

    let mut big = SHB.to_be_bytes().to_vec();
    big.extend(28u32.to_be_bytes());
    big.extend(BYTE_ORDER_MAGIC.to_be_bytes());
    big.extend([0; 16]);
    assert_eq!(error(&big), PcapngError::BigEndian);

    let mut version = head();
    version[12] = 2;
    assert_eq!(error(&version), PcapngError::Version(2, 0));

    assert_eq!(error(&[head(), head()].concat()), PcapngError::Sections);
}

#[test]
fn an_interface_that_is_not_read_is_an_error() {
    let section = {
        let mut b = BYTE_ORDER_MAGIC.to_le_bytes().to_vec();
        b.extend([1, 0, 0, 0]);
        b.extend([0xFF; 8]);
        block(SHB, &b)
    };
    let raw_ip = block(IDB, &[101, 0, 0, 0, 0, 0, 0, 0]);
    assert_eq!(
        error(&[section.clone(), raw_ip].concat()),
        PcapngError::LinkType {
            iface: 0,
            linktype: 101
        }
    );
    // frames and statistics before the description
    assert_eq!(
        error(&[section.clone(), frame(1, 60, 0)].concat()),
        PcapngError::Interface(0)
    );
    assert_eq!(error(&[section, end()].concat()), PcapngError::Interface(0));
    // and of an interface that has none
    let mut body = vec![0; 20];
    body[0] = 1;
    for kind in [EPB, ISB] {
        assert_eq!(
            error(&[head(), block(kind, &body)].concat()),
            PcapngError::Interface(1)
        );
    }
    let second = block(IDB, &[1, 0, 0, 0, 0, 0, 0, 0]);
    assert_eq!(error(&[head(), second].concat()), PcapngError::Interfaces);
}

#[test]
fn a_statistics_block_too_short_for_its_time_is_an_error() {
    let at = head().len() as u64;
    let e = error(&[head(), block(ISB, &[0; 8])].concat());
    assert_eq!(e, PcapngError::Statistics(at));
}

#[test]
fn whole_is_only_a_file_that_ends_with_its_statistics() {
    let (_, g) = blocks(&[head(), frame(1, 60, 0)].concat()).unwrap();
    assert!(!g.is_whole(), "no statistics block");
    let (_, g) = blocks(&whole()[..whole().len() - 1]).unwrap();
    assert!(!g.is_whole(), "cut in the statistics block");
    for (after, what) in [(frame(6, 60, 0), "a frame"), (vec![0], "one byte")] {
        let (found, g) = blocks(&[whole(), after].concat()).unwrap();
        assert!(found.len() >= 7);
        assert!(!g.is_whole(), "{what} after it");
    }
    assert!(!Growing::new().is_whole());
}

/// The recorder takes its statistics block back when its last sync fails. Who had read it already
/// is not told by the bytes pushed; the exit status of the recorder does that.
#[test]
fn a_statistics_block_taken_back_is_seen_by_a_new_reader_only() {
    let file = whole();
    let (found, g) = blocks(&file).unwrap();
    assert!(g.is_whole());
    let (again, g) = blocks(&file[..file.len() - end().len()]).unwrap();
    assert_eq!(again, found[..6]);
    assert!(!g.is_whole());
}
