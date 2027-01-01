// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The clock blocks of a capture: their form (TOR-TXCAP-116), their place (004, 104), their
//! order, resolution and boot (131) and the rates of their clocks (128).

use super::*;
use crate::agent_capture::{BOOT, Statistics};
use crate::checks::testkit::Random;

/// The parts of a comment of the right form, one blank between them.
const PARTS: [&str; 5] = [
    "softes664-clock/1",
    "before_ns=5000",
    "after_ns=5300",
    "link=up",
    "boot=0b5c1f3e-9a27-4d10-8e6b-2f4a7c9d0e13",
];
/// Where each of [`PARTS`] begins in the comment.
const STARTS: [usize; 5] = [0, 18, 33, 47, 55];
/// The length of the comment.
const LEN: usize = 96;
/// What a defect of each of [`PARTS`] names.
const NAMES: [&str; 5] = ["softes664-clock/1", "before_ns", "after_ns", "link", "boot"];

/// The number of the clock block that [`clock`] puts into a sample.
const CLOCK: usize = 4;
/// Its stamp, above those of the packets.
const CLOCK_NS: u64 = 1_000_000_600;
/// Where the first option of a clock block begins.
const FIRST: usize = 20;
/// Where the value of its first option begins.
const TEXT: usize = 24;

/// A file of the capture recorder, the one its own test compares byte for byte.
const RECORDER: &[u8] = include_bytes!("../../../../../tests/data/recorder_adapter.pcapng");

/// Puts one clock block of the options `list` behind the packets of `c`.
fn clock(c: &mut AgentCapture, list: Vec<Opt>) {
    let mut block = Statistics::clock(CLOCK_NS, 0, 0);
    block.options = list;
    c.clocks = vec![(2, block)];
}

/// Clock blocks before the packets of the indices given, at the card times given, the clock of the
/// host in step with that of the card.
fn in_step(clocks: &[(usize, u64)]) -> Vec<(usize, Statistics)> {
    let clock = |&(at, card_ns): &(usize, u64)| (at, Statistics::clock(card_ns, card_ns, card_ns));
    clocks.iter().map(clock).collect()
}

/// Asserts that a clock block of the comment `text` is refused for `kind` at offset `at` of it.
fn refuses_text(text: &[u8], at: usize, kind: PcapngErrorKind) {
    let what = String::from_utf8_lossy(text);
    refuses(&what, (CLOCK, TEXT + at), kind, |c| {
        clock(c, vec![Opt::bytes(1, text), Opt::end()]);
    });
}

/// Asserts that a clock block whose part number `part` is `written` is refused at that part.
fn refuses_part(part: usize, written: &str) {
    let mut parts = PARTS;
    parts[part] = written;
    let kind = PcapngErrorKind::CommentField(NAMES[part]);
    refuses_text(parts.join(" ").as_bytes(), STARTS[part], kind);
}

/// The readings and the boot of `c`.
fn readings(c: &AgentCapture) -> Result<(Vec<Reading>, Option<String>), PcapngError> {
    decode(&c.bytes()).map(|c| (c.readings, c.boot.map(str::to_owned)))
}

/// The defect `kind` at offset `at` of block number `block` of `c`, in the packet `record`.
fn defect(
    c: &AgentCapture,
    (block, at): (usize, usize),
    record: Option<u64>,
    (kind, code): (PcapngErrorKind, Code),
) -> PcapngError {
    PcapngError {
        offset: blocks_of(c)[..block].concat().len() + at,
        record,
        kind,
        code,
    }
}

#[test]
fn the_parts_begin_where_the_tests_say() {
    let text = PARTS.join(" ");
    assert_eq!(text.len(), LEN);
    for (part, start) in PARTS.iter().zip(STARTS) {
        assert!(text[start..].starts_with(part), "{part}");
    }
}

#[test]
fn tor_txcap_116_clock_blocks_are_read_wherever_they_stand() {
    const T: u64 = 1_000_000_000;
    // Before the first packet, two in a row between the packets, behind the last.
    let blocks = [(0, T - 9), (1, T + 100), (1, T + 101), (2, T + 600)];
    // The host clock stood at 1000 when the card clock stood at T.
    let host = |card_ns: u64| card_ns + 1000 - T;
    let reading = |(_, card_ns): (usize, u64)| Reading {
        card_ns: i64::try_from(card_ns).unwrap(),
        before_ns: i64::try_from(host(card_ns)).unwrap(),
        after_ns: i64::try_from(host(card_ns) + 300).unwrap(),
        link_up: true,
    };
    for order in Order::BOTH {
        let without = sample(order);
        let file = without.bytes();
        let plain = decode(&file).unwrap();
        for kept in 1_u8..16 {
            let kept = |i: &usize| kept >> i & 1 == 1;
            let chosen: Vec<_> = (0..4).filter(kept).map(|i| blocks[i]).collect();
            let mut c = without.clone();
            let clock = |&(at, card_ns): &(usize, u64)| {
                let before = host(card_ns);
                (at, Statistics::clock(card_ns, before, before + 300))
            };
            c.clocks = chosen.iter().map(clock).collect();
            let file = c.bytes();
            let expected = Capture {
                readings: chosen.into_iter().map(reading).collect(),
                boot: Some(BOOT),
                ..plain.clone()
            };
            assert_eq!(decode(&file), Ok(expected), "{order:?}");
        }
    }
}

#[test]
fn tor_txcap_116_the_times_of_the_host_are_at_most_10000_ns_apart_and_below_2_to_the_63() {
    const MOST: u64 = 0x7FFF_FFFF_FFFF_FFFF;
    let text = |before: &str, after: &str| {
        format!("softes664-clock/1 before_ns={before} after_ns={after} link=up boot={BOOT}")
    };
    for (before, after) in [
        (0, 0),
        (0, 10_000),
        (5000, 5000),
        (5000, 15_000),
        (9, 10),
        (MOST - 10_000, MOST),
        (MOST, MOST),
    ] {
        for order in Order::BOTH {
            let mut c = sample(order);
            let text = text(&before.to_string(), &after.to_string());
            clock(&mut c, vec![Opt::bytes(1, text)]);
            let (got, _) = readings(&c).unwrap();
            let got: Vec<_> = got.iter().map(|r| (r.before_ns, r.after_ns)).collect();
            let expected = [before, after].map(|v| i64::try_from(v).unwrap());
            assert_eq!(got, [(expected[0], expected[1])], "{order:?}");
        }
    }
    let kind = PcapngErrorKind::CommentField("after_ns");
    for (before, after) in [
        ("5000", "4999"),
        ("5000", "15001"),
        ("0", "10001"),
        ("5000", "0"),
        ("9223372036854775807", "9223372036854775808"),
        ("9223372036854765808", "9223372036854775808"),
        // 2^64 + 5000, which is 5000 in 64 bits.
        ("5000", "18446744073709556616"),
    ] {
        let at = "softes664-clock/1 before_ns= ".len() + before.len();
        refuses_text(text(before, after).as_bytes(), at, kind);
    }
    let kind = PcapngErrorKind::CommentField("before_ns");
    for before in ["9223372036854775808", "18446744073709556616"] {
        refuses_text(text(before, "5300").as_bytes(), STARTS[1], kind);
        refuses_text(text(before, before).as_bytes(), STARTS[1], kind);
    }
}

#[test]
fn tor_txcap_116_the_link_is_up_or_down() {
    for order in Order::BOTH {
        for (link, up) in [("up", true), ("down", false)] {
            let mut c = sample(order);
            let text = PARTS.join(" ").replace("link=up", &format!("link={link}"));
            clock(&mut c, vec![Opt::bytes(1, text)]);
            let (got, _) = readings(&c).unwrap();
            let got: Vec<_> = got.iter().map(|r| r.link_up).collect();
            assert_eq!(got, [up], "{order:?}");
        }
    }
    for link in ["Up", "UP", "Down", "", "1", "upp", "u", "dow", "up\t"] {
        refuses_part(3, &format!("link={link}"));
    }
}

#[test]
fn tor_txcap_116_the_boot_is_five_groups_of_lower_case_hex_digits() {
    for boot in [
        "",
        "0B5C1F3E-9A27-4D10-8E6B-2F4A7C9D0E13",
        "0b5c1f3e-9a27-4d10-8e6b-2f4a7c9d0e1F",
        "0b5c1f3e-9a27-4d10-8e6b-2f4a7c9d0e1",
        "b5c1f3e-9a27-4d10-8e6b-2f4a7c9d0e13",
        "0b5c1f3e-9a27-4d10-8e6b-2f4a7c9d0e130",
        "0b5c1f3e9a274d108e6b2f4a7c9d0e13",
        "0b5c1f3e-9a27-4d10-8e6b2f4a7c9d0e13",
        // The digits of the right form with a hyphen at another place.
        "0b5c1f3-e9a27-4d10-8e6b-2f4a7c9d0e13",
        "0b5c1f3e-9a27-4d10-8e6b-2f4a7c9d0e13-",
        "0b5c1f3e-9a27-4d10-8e6b-2f4a7c9d0e1g",
        "{0b5c1f3e-9a27-4d10-8e6b-2f4a7c9d0e13}",
        "0b5c1f3e_9a27_4d10_8e6b_2f4a7c9d0e13",
        "0b5c1f3e-9a27-4d10-8e6b-2f4a7c9d0e13\n",
    ] {
        refuses_part(4, &format!("boot={boot}"));
    }
}

#[test]
fn tor_txcap_116_a_number_has_its_one_form() {
    for (part, key, number) in [(1, "before_ns", "5000"), (2, "after_ns", "5300")] {
        for written in [
            String::new(),
            format!("0{number}"),
            format!("+{number}"),
            format!("-{number}"),
            format!("{number}\n"),
            format!("{number}.0"),
            format!("{number}ns"),
            "00".to_owned(),
            "0x1388".to_owned(),
        ] {
            refuses_part(part, &format!("{key}={written}"));
        }
    }
}

#[test]
fn tor_txcap_116_the_comment_is_its_marker_and_four_fields_in_their_order() {
    let kind = |part: usize| PcapngErrorKind::CommentField(NAMES[part]);
    for marker in [
        "softes664-clock/2",
        "softes664-clock",
        "softes664-clock/1 ",
        "Softes664-clock/1",
        "softes664-link/1",
        "",
    ] {
        let mut parts = PARTS;
        parts[0] = marker;
        // A blank more is an empty field behind the marker.
        let (at, part) = if marker.ends_with(' ') {
            (18, 1)
        } else {
            (0, 0)
        };
        refuses_text(parts.join(" ").as_bytes(), at, kind(part));
    }
    for part in 0..PARTS.len() {
        let mut parts = PARTS.to_vec();
        parts.remove(part);
        let text = parts.join(" ");
        // Without the last part the text ends before the place of it.
        refuses_text(text.as_bytes(), STARTS[part].min(text.len()), kind(part));

        // Its key alone, and its key in upper case.
        if part > 0 {
            refuses_part(part, NAMES[part]);
            refuses_part(
                part,
                &PARTS[part].replace(NAMES[part], &NAMES[part].to_uppercase()),
            );
        }

        // Two blanks before it, or one before the marker.
        let mut parts = PARTS.map(str::to_owned);
        parts[part].insert(0, ' ');
        refuses_text(parts.join(" ").as_bytes(), STARTS[part], kind(part));
    }
    for (part, start) in STARTS[..4].iter().enumerate() {
        let mut parts = PARTS;
        parts.swap(part, part + 1);
        refuses_text(parts.join(" ").as_bytes(), *start, kind(part));
    }
    for more in [" ", " x=1", " boot=", "  "] {
        let text = PARTS.join(" ") + more;
        refuses_text(text.as_bytes(), LEN, PcapngErrorKind::AfterComment);
    }
    refuses_text(b"", 0, kind(0));
}

#[test]
fn tor_txcap_116_the_comment_is_the_only_option() {
    let comment = || Opt::bytes(1, PARTS.join(" "));
    takes("the comment alone", |c| clock(c, vec![comment()]));
    takes("with its end", |c| clock(c, vec![comment(), Opt::end()]));
    let kind = PcapngErrorKind::MissingOption("opt_comment");
    refuses("no option", (CLOCK, 0), kind, |c| clock(c, vec![]));
    refuses("no comment", (CLOCK, 0), kind, |c| {
        clock(c, vec![Opt::end()]);
    });
    // Behind the comment, which needs no padding.
    let behind = TEXT + LEN;
    for code in 2..=8 {
        let kind = PcapngErrorKind::UnknownOption(code);
        let other = || Opt::u64(code, 0);
        refuses("before it", (CLOCK, FIRST), kind, |c| {
            clock(c, vec![other(), comment(), Opt::end()]);
        });
        refuses("behind it", (CLOCK, behind), kind, |c| {
            clock(c, vec![comment(), other(), Opt::end()]);
        });
    }
    let kind = PcapngErrorKind::RepeatedOption("opt_comment");
    refuses("a second comment", (CLOCK, behind), kind, |c| {
        clock(c, vec![comment(), comment(), Opt::end()]);
    });
}

#[test]
fn tor_txcap_004_a_clock_block_is_of_interface_0() {
    for id in [1, 0x0100_0000, u32::MAX] {
        let kind = PcapngErrorKind::Interface(id);
        refuses("interface", (CLOCK, 8), kind, |c| {
            clock(c, vec![Opt::bytes(1, PARTS.join(" "))]);
            c.clocks[0].1.interface = id;
        });
    }
}

#[test]
fn tor_txcap_004_104_a_clock_block_stands_between_the_interface_and_the_closing_block() {
    for order in Order::BOTH {
        let mut c = sample(order);
        c.clocks = vec![(2, Statistics::clock(CLOCK_NS, 0, 0))];
        let blocks = blocks_of(&c);
        let clock = blocks[CLOCK].clone();
        let refuses = |file: &[Vec<u8>], (block, at): (usize, usize), kind| {
            let offset = file[..block].concat().len() + at;
            let e = refused(&file.concat(), "place");
            assert_eq!((e.offset, e.record, e.kind), (offset, None, kind));
        };
        // Before the interface.
        let mut file = blocks_of(&sample(order));
        file.insert(IDB, clock.clone());
        refuses(&file, (IDB, 0), PcapngErrorKind::BlockType(5));
        // Behind the closing block, which is then a clock block with another comment.
        let mut file = blocks_of(&sample(order));
        file.push(clock);
        let kind = PcapngErrorKind::CommentField("softes664-clock/1");
        refuses(&file, (ISB, TEXT), kind);
        // As the last block it is the closing block, without its totals and counters.
        let kind = PcapngErrorKind::CommentField("softes664-link/1");
        refuses(&blocks[..=CLOCK], (CLOCK, TEXT), kind);
    }
}

#[test]
fn tor_txcap_131_a_capture_with_clock_blocks_has_ns_stamps() {
    for tsresol in [None, Some(6)] {
        let set = |c: &mut AgentCapture| {
            c.interface.options.retain(|o| o.code != 9);
            let option = tsresol.map(|v| Opt::bytes(9, [v]));
            c.interface.options.splice(0..0, option);
        };
        takes("us without a clock block", set);
        let kind = PcapngErrorKind::ClockResolution;
        refuses("us with one", (CLOCK, 0), kind, |c| {
            set(c);
            c.clocks = vec![(2, Statistics::clock(CLOCK_NS, 0, 0))];
        });
    }
}

#[test]
fn tor_txcap_131_the_card_time_is_below_2_to_the_63() {
    const MOST: u64 = 0x7FFF_FFFF_FFFF_FFFF;
    let set = |card_ns: u64| {
        move |c: &mut AgentCapture| c.clocks = vec![(2, Statistics::clock(card_ns, 0, 0))]
    };
    takes("the most", set(MOST));
    for card_ns in [MOST + 1, u64::MAX] {
        let kind = PcapngErrorKind::Stamp(card_ns);
        refuses("2^63 and more", (CLOCK, 12), kind, set(card_ns));
    }
}

#[test]
fn tor_txcap_131_the_card_times_rise_strictly() {
    const T: u64 = 1_000_000_000;
    // The clock blocks, each before the packet of its index, and the number among all blocks of
    // the one refused, with the card time before it.
    type Case<'a> = (&'a [(usize, u64)], Option<(usize, i64)>);
    let cases: [Case<'_>; 9] = [
        (&[(2, T), (2, T + 1)], None),
        (&[(2, T), (2, T)], Some((5, 1_000_000_000))),
        (&[(2, T), (2, T - 1)], Some((5, 1_000_000_000))),
        (&[(2, 0)], None),
        (&[(2, 0), (2, 0)], Some((5, 0))),
        // With packets between them.
        (&[(0, T), (1, T + 1), (2, T + 2)], None),
        (&[(0, T), (2, T)], Some((5, 1_000_000_000))),
        // The one before counts, not the first.
        (&[(0, T - 9), (1, T), (2, T - 8)], Some((6, 1_000_000_000))),
        (&[(0, T - 9), (1, T), (2, T)], Some((6, 1_000_000_000))),
    ];
    for order in Order::BOTH {
        for (clocks, refused_at) in cases {
            let mut c = sample(order);
            c.clocks = in_step(clocks);
            let expected = match refused_at {
                None => Ok(clocks.len()),
                Some((block, before)) => {
                    let kind = (PcapngErrorKind::ClockOrder(before), Code::Clock015);
                    Err(defect(&c, (block, 12), None, kind))
                }
            };
            let got = readings(&c).map(|(readings, _)| readings.len());
            assert_eq!(got, expected, "{clocks:?}, {order:?}");
        }
    }
}

#[test]
fn tor_txcap_131_every_clock_block_is_of_one_boot() {
    let other = "0b5c1f3e-9a27-4d10-8e6b-2f4a7c9d0e14";
    for order in Order::BOTH {
        // The boot of each clock block; the numbers of the blocks are 4 to 6.
        for (boots, refused_at) in [
            ([BOOT, BOOT, BOOT], None),
            ([BOOT, BOOT, other], Some(6)),
            ([BOOT, other, BOOT], Some(5)),
            ([other, BOOT, BOOT], Some(5)),
            ([other, other, other], None),
        ] {
            let mut c = sample(order);
            let clock = |(i, boot): (u64, &str)| {
                let mut block = Statistics::clock(CLOCK_NS + i, 5000, 5300);
                block.options[0] = Opt::bytes(1, PARTS.join(" ").replace(BOOT, boot));
                (2, block)
            };
            c.clocks = (0..).zip(boots).map(clock).collect();
            let got = readings(&c).map(|(_, boot)| boot);
            let expected = match refused_at {
                None => Ok(Some(boots[0].to_owned())),
                Some(block) => {
                    let kind = (PcapngErrorKind::ClockBoot, Code::Clock016);
                    Err(defect(&c, (block, TEXT), None, kind))
                }
            };
            assert_eq!(got, expected, "{boots:?}, {order:?}");
        }
    }
}

/// Asserts what becomes of a capture of packets holding `data` at `stamps`, with the clock blocks
/// `clocks`, at an accuracy of `acc_ns`: taken, or the packet refused, by its number and that of
/// its block, for so many ns.
fn behind(
    acc_ns: u32,
    (stamps, data): (&[u64], &[u8]),
    clocks: &[(usize, u64)],
    refused: Option<(u64, usize, i64)>,
) {
    for order in Order::BOTH {
        let packets = stamps.iter().map(|s| Packet::at(*s, data)).collect();
        let mut c = AgentCapture::new(order, packets);
        let line = SETUP.replace("stamp_acc_ns=2000", &format!("stamp_acc_ns={acc_ns}"));
        put(&mut c, IDB, Opt::bytes(1, line));
        c.clocks = in_step(clocks);
        let expected = match refused {
            None => Ok(stamps.len()),
            Some((record, block, ns)) => {
                let kind = (PcapngErrorKind::BehindClock(ns), Code::Clock017);
                Err(defect(&c, (block, 12), Some(record), kind))
            }
        };
        let got = decode(&c.bytes()).map(|c| c.records.len());
        assert_eq!(got, expected, "{stamps:?}, {clocks:?}, {acc_ns}, {order:?}");
    }
}

#[test]
fn tor_txcap_131_a_record_behind_a_clock_block_is_not_stamped_before_it() {
    const T: u64 = 1_000_000_000;
    const C: u64 = T + 500_000;
    for acc_ns in [0, 1, 2000] {
        let least = C - u64::from(acc_ns);
        let ns = i64::from(acc_ns) + 1;
        behind(acc_ns, (&[T, least], &DATA), &[(1, C)], None);
        let late = Some((2, 4, ns));
        behind(acc_ns, (&[T, least - 1], &DATA), &[(1, C)], late);
        // The second record behind the block; at an accuracy of 0 its step back is refused first.
        behind(acc_ns, (&[T, least, least], &DATA), &[(1, C)], None);
        if acc_ns > 0 {
            let late = Some((3, 5, ns));
            behind(acc_ns, (&[T, least, least - 1], &DATA), &[(1, C)], late);
        }
        // Of two blocks the later one decides, with a record between them or not.
        behind(acc_ns, (&[T, least], &DATA), &[(0, T), (1, C)], None);
        let late = Some((2, 5, ns));
        behind(acc_ns, (&[T, least - 1], &DATA), &[(0, T), (1, C)], late);
        behind(acc_ns, (&[T, least - 1], &DATA), &[(1, T), (1, C)], late);
    }
}

#[test]
fn tor_txcap_131_every_record_counts_behind_a_clock_block() {
    const T: u64 = 1_000_000_000;
    // A frame of an End System, an ARP request of another station, a record without data.
    let mut es = [0x5A; 60];
    es[..14].copy_from_slice(&[3, 0, 0, 0, 0, 0x11, 2, 0, 0, 0, 1, 0x20, 8, 0]);
    let mut arp = [0; 60];
    arp[..6].fill(0xFF);
    arp[6..14].copy_from_slice(&[0x00, 0x1B, 0x21, 1, 2, 3, 8, 6]);
    for data in [&es[..], &arp, &[]] {
        behind(2000, (&[T - 2000], data), &[(0, T)], None);
        let late = Some((1, 3, 2001));
        behind(2000, (&[T - 2001], data), &[(0, T)], late);
    }
}

#[test]
fn tor_txcap_131_a_record_before_a_clock_block_has_any_stamp() {
    const T: u64 = 1_000_000_000;
    behind(2000, (&[T, T + 200_000_000], &DATA), &[(2, T)], None);
    behind(2000, (&[T, T + 200_000_000], &DATA), &[(2, 0)], None);
    behind(
        2000,
        (&[0, T], &DATA),
        &[(1, 5), (2, T + 200_000_000)],
        None,
    );
    // Near 0 the accuracy reaches below every stamp.
    behind(2000, (&[0], &DATA), &[(0, 2000)], None);
    behind(2000, (&[0], &DATA), &[(0, 2001)], Some((1, 3, 2001)));
}

/// e(D) of the requirement for `distance` ns of card time at the rate error `timebase_ppb`.
fn error(distance: i64, timebase_ppb: u32) -> i64 {
    let product = i128::from(distance) * i128::from(timebase_ppb + 50_000);
    let error = -(-product).div_euclid(i128::from(1_000_000_000 - timebase_ppb));
    i64::try_from(error).unwrap()
}

/// Asserts that a capture of the rate error `timebase_ppb` with the clock blocks `list`, each of a
/// card time and the two host times, is taken, or that the block of the index `refused_at` is
/// refused for its rates.
fn rates(order: Order, timebase_ppb: u32, list: &[(i64, i64, i64)], refused_at: Option<usize>) {
    let mut c = sample(order);
    let line = SETUP.replace("timebase_ppb=5000", &format!("timebase_ppb={timebase_ppb}"));
    put(&mut c, IDB, Opt::bytes(1, line));
    let clock = |&(card, before, after): &(i64, i64, i64)| {
        let [card, before, after] = [card, before, after].map(|v| u64::try_from(v).unwrap());
        (2, Statistics::clock(card, before, after))
    };
    c.clocks = list.iter().map(clock).collect();
    let expected = match refused_at {
        None => Ok(list.len()),
        Some(i) => {
            // The time of the host from some reading before on is too short for that of the card.
            let (card, _, after) = list[i];
            let is_fast = |&(first, before, _): &(i64, i64, i64)| {
                after - before < card - first - error(card - first, timebase_ppb)
            };
            let code = if list[..i].iter().any(is_fast) {
                Code::Clock011
            } else {
                Code::Clock012
            };
            let kind = (PcapngErrorKind::ClockRates, code);
            Err(defect(&c, (CLOCK + i, TEXT), None, kind))
        }
    };
    let got = readings(&c).map(|(readings, _)| readings.len());
    assert_eq!(got, expected, "{list:?}, {timebase_ppb}, {order:?}");
}

/// Asserts that of two clock blocks the second is taken at each limit of its host times and refused
/// 1 ns outside it, when `distance` ns of card time from `card_ns` on may be `error` ns more or
/// less by the host.
fn meets_limits(timebase_ppb: u32, card_ns: i64, distance: i64, error: i64) {
    let first = (card_ns, 1000, 1300);
    let second = card_ns + distance;
    // The time after the second reading, from the time before the first; the reverse.
    let least = 1000 + distance - error;
    let most = 1300 + distance + error;
    for order in Order::BOTH {
        for (before, after, fits) in [
            (least - 700, least, true),
            (least - 701, least - 1, false),
            (most, most + 700, true),
            (most + 1, most + 701, false),
        ] {
            let list = [first, (second, before, after)];
            rates(order, timebase_ppb, &list, (!fits).then_some(1));
        }
    }
}

#[test]
fn tor_txcap_128_two_readings_agree_to_the_rounded_up_error() {
    // The rate error, the card time between the two, its error: a whole number of ns, then not.
    for (timebase_ppb, distance, error) in [
        (0, 1_000_000_000, 50_000),
        (0, 1_000_000_001, 50_001),
        (0, 999_999_999, 50_000),
        (20_000, 999_980_000, 70_000),
        (20_000, 1_000_000_000, 70_002),
        (100_000, 999_900_000, 150_000),
        (100_000, 1_000_000_000, 150_016),
    ] {
        for card_ns in [0, 1, 1_000_000_600] {
            meets_limits(timebase_ppb, card_ns, distance, error);
        }
    }
}

#[test]
fn tor_txcap_128_the_card_times_reach_from_0_to_2_to_the_63() {
    const MOST: i64 = i64::MAX;
    const T: u32 = 100_000;
    // The longest distance, whose host time is below 2^63 on the short side alone.
    let least = MOST - error(MOST, T);
    for order in Order::BOTH {
        rates(order, T, &[(0, 0, 0), (MOST, least - 700, least)], None);
        rates(
            order,
            T,
            &[(0, 0, 0), (MOST, least - 701, least - 1)],
            Some(1),
        );
        rates(order, T, &[(0, 0, 0), (MOST, MOST, MOST)], None);
        // Two readings at one end of the card time.
        rates(order, T, &[(0, MOST, MOST), (1, MOST, MOST)], None);
        rates(order, T, &[(0, MOST, MOST), (20_000, MOST, MOST)], Some(1));
    }
    let distance = 9_220_000_000_000_000_000;
    for card_ns in [0, MOST - distance] {
        meets_limits(T, card_ns, distance, error(distance, T));
    }
    meets_limits(T, MOST - 1_000_000_000, 1_000_000_000, 150_016);
}

#[test]
fn tor_txcap_128_every_two_readings_agree_not_only_neighbours() {
    // Each reading is as late, or as early, as the one before it allows: 1 ns of error a step.
    let late = [
        (0, 0, 10_000),
        (1000, 11_001, 21_001),
        (2000, 22_002, 32_002),
    ];
    let early = [
        (0, 100_000, 110_000),
        (1000, 90_999, 100_999),
        (2000, 81_998, 91_998),
    ];
    for order in Order::BOTH {
        for list in [late, early] {
            rates(order, 0, &list[..2], None);
            rates(order, 0, &list[1..], None);
            rates(order, 0, &list, Some(2));
        }
    }
}

/// Whether the reading `second` agrees with the earlier one `first`, by the requirement.
fn agree(first: (i64, i64, i64), second: (i64, i64, i64), timebase_ppb: u32) -> bool {
    let ((c1, p1, q1), (c2, p2, q2)) = (first, second);
    let error = error(c2 - c1, timebase_ppb);
    q2 - p1 >= c2 - c1 - error && p2 - q1 <= c2 - c1 + error
}

/// Readings each at or near a limit of one before it.
fn near_limits(random: &mut Random, timebase_ppb: u32) -> Vec<(i64, i64, i64)> {
    const HOST_NS: i64 = 1_000_000_000_000_000;
    let up_to = |random: &mut Random, most: u32| i64::from(random.below(most + 1));
    let mut list = vec![(
        up_to(random, 1000),
        HOST_NS,
        HOST_NS + up_to(random, 10_000),
    )];
    for _ in 0..=random.below(5) {
        let (last, ..) = list[list.len() - 1];
        let most = [9, 30_000, 2_000_000_000][random.below(3) as usize];
        let card = last + 1 + up_to(random, most);
        let (c, p, q) = list[random.below(u32::try_from(list.len()).unwrap()) as usize];
        let error = error(card - c, timebase_ppb);
        let width = up_to(random, 10_000);
        // Mostly inside, so that long lists are taken too.
        let inside = [0, 1, 3000, 3000, 3000, -1][random.below(6) as usize];
        list.push(if random.below(2) == 0 {
            let before = q + card - c + error - inside;
            (card, before, before + width)
        } else {
            let after = p + card - c - error + inside;
            (card, after - width, after)
        });
    }
    list
}

#[test]
fn tor_txcap_128_random_readings_are_judged_as_every_two_of_them() {
    let (mut taken, mut refused, mut by_no_neighbour) = (0, 0, 0);
    for seed in 0..2000 {
        let mut random = Random(seed);
        let timebase_ppb = random.below(100_001);
        let list = near_limits(&mut random, timebase_ppb);
        let fits = |i: usize, j: usize| agree(list[i], list[j], timebase_ppb);
        let refused_at = (1..list.len()).find(|&j| !(0..j).all(|i| fits(i, j)));
        match refused_at {
            None if list.len() > 2 => taken += 1,
            None => {}
            Some(j) if fits(j - 1, j) => by_no_neighbour += 1,
            Some(_) => refused += 1,
        }
        let order = Order::BOTH[usize::from(seed % 2 == 1)];
        rates(order, timebase_ppb, &list, refused_at);
    }
    let counts = [taken, refused, by_no_neighbour];
    assert!(counts.iter().all(|n| *n > 200), "{counts:?}");
}

/// Verifies TOR-TXCAP-104, 108, 116, 128, 131.
#[test]
fn tor_txcap_116_a_file_of_the_recorder_is_taken() {
    let c = decode(RECORDER).unwrap();
    assert_eq!((c.setup.stamp_acc_ns, c.setup.timebase_ppb), (2000, 5000));
    assert!(c.setup.fields.starts_with("card=8086:1521 mode=adapter "));
    assert_eq!(c.records.len(), 40);
    assert!(c.records.iter().all(|r| r.data.len() == 60));
    let marks = c.records.iter().filter(|r| r.losses > 0);
    let marks: Vec<_> = marks.map(|r| (r.number, r.losses)).collect();
    assert_eq!((marks, c.losses, c.damaged), (vec![(21, 1)], 1, 0));
    assert_eq!(c.readings.len(), 10);
    let link_down = (1..).zip(&c.readings).filter(|(_, r)| !r.link_up);
    let link_down: Vec<i32> = link_down.map(|(n, _)| n).collect();
    assert_eq!(link_down, [8]);
    let first = &c.readings[0];
    let host = (first.before_ns, first.after_ns);
    assert_eq!(host, (5_001_000_105_992, 5_001_000_108_000));
    assert_eq!(c.boot, Some("0f1e2d3c-4b5a-6978-8796-a5b4c3d2e1f0"));
}
