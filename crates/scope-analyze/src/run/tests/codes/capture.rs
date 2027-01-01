// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The codes of a capture that is wrong: a change of a right capture each, given in a run on one
//! capture and as either capture of a comparison, in either byte order.

use super::*;
use crate::agent_capture::{COMMENT, Opt, Packet, Statistics, set_comment};

/// A capture of two packets of 60 and 61 bytes with a clock block between them, whose totals give
/// one loss, so that a packet may carry a mark.
fn right(order: Order) -> AgentCapture {
    let packets = vec![
        Packet::at(1_000_000_000, &[0x5A; 60]),
        Packet::at(1_000_500_000, &[0xA5; 61]),
    ];
    let mut c = AgentCapture::new(order, packets);
    c.set_totals(1, 0);
    c.clocks = vec![(1, clock(0))];
    c
}

/// The clock block of the sample, `later_ns` later on the clocks of the card and of the host.
fn clock(later_ns: u64) -> Statistics {
    let host_ns = 7_000_000_000 + later_ns;
    Statistics::clock(1_000_400_000 + later_ns, host_ns, host_ns + 1000)
}

/// Runs of both kinds on the capture `bytes`, wrong for `code` with every table.
fn rows_of(code: Code, bytes: &[u8]) -> [Row; 3] {
    let good = right(Order::Little).bytes();
    let one = Setup::n().file("x.pcapng", bytes);
    let pair = super::super::comparison::right_pair().file("t.bin", TX100_TABLE);
    let pair = pair.file("a.pcapng", &good).file("b.pcapng", &good);
    let a = pair.clone().file("a.pcapng", bytes);
    let b = pair.file("b.pcapng", bytes);
    [("capture", one), ("capture-a", a), ("capture-b", b)].map(|(role, setup)| Row {
        code,
        rest: format!("file {role}"),
        setup,
    })
}

/// Leaves out the option `code` of `options`.
fn drop_option(options: &mut Vec<Opt>, code: u16) {
    options.retain(|o| o.code != code);
}

/// Puts `option` in place of the one of its type, or before all others.
fn put(options: &mut Vec<Opt>, option: Opt) {
    drop_option(options, option.code);
    options.insert(0, option);
}

/// Changes `from`, which the set-up line holds, to `to`.
fn setup_line(c: &mut AgentCapture, from: &str, to: &str) {
    assert!(SETUP.contains(from), "{from}");
    set_comment(&mut c.interface.options, &SETUP.replacen(from, to, 1));
}

/// Makes the text of the clock block `text`, with the boot of a right one after it.
fn reading(c: &mut AgentCapture, text: &str) {
    let text = format!(
        "softes664-clock/1 {text} boot={}",
        crate::agent_capture::BOOT
    );
    set_comment(&mut c.clocks[0].1.options, &text);
}

/// Puts a second clock block behind the packets, on the card `card_ns` and on the host `host_ns`
/// after the first.
fn later(c: &mut AgentCapture, card_ns: u64, host_ns: u64) {
    let host_ns = 7_000_000_000 + host_ns;
    let clock = Statistics::clock(1_000_400_000 + card_ns, host_ns, host_ns + 1000);
    c.clocks.push((2, clock));
}

type Edit = fn(&mut AgentCapture);

/// Changes of the blocks and their fields.
const BLOCKS: &[(Code, Edit)] = &[
    (Code::Cap001, |c| c.section.frame.kind = 1),
    (Code::Cap002, |c| c.packets[1].frame.kind = 0x0A0D_0D0A),
    (Code::Cap003, |c| c.section.magic = 0x1A2B_3C4E),
    (Code::Cap004, |c| c.section.major = 2),
    (Code::Cap004, |c| c.section.minor = 1),
    (Code::Cap005, |c| c.section.length = 0),
    (Code::Cap006, |c| c.interface.frame.kind = 6),
    (Code::Cap006, |c| c.interface.frame.kind = 0x0A0D_0D0A),
    (Code::Cap007, |c| c.packets[0].frame.kind = 1),
    (Code::Cap008, |c| c.interface.link_type = 0),
    (Code::Cap009, |c| c.interface.reserved = 1),
    // The largest lmax of the table is 1518.
    (Code::Cap010, |c| c.interface.snaplen = 1),
    (Code::Cap011, |c| c.packets[1].interface = 1),
    (Code::Cap012, |c| c.statistics.interface = 1),
    (Code::Cap012, |c| c.clocks[0].1.interface = 1),
    (Code::Cap013, |c| c.packets[1].frame.kind = 3),
    (Code::Cap014, |c| c.packets[1].original = Some(62)),
    (Code::Cap015, |c| {
        c.interface.snaplen = 2000;
        c.packets[1].data = vec![0; 2001];
    }),
    (Code::Cap017, |c| c.packets[0].frame.last_len = Some(100)),
    (Code::Cap018, |c| c.packets[0].frame.first_len = Some(101)),
    (Code::Cap019, |c| c.packets[0].frame.first_len = Some(4000)),
    (Code::Cap020, |c| c.packets[0].frame.first_len = Some(28)),
    (Code::Cap021, |c| c.packets[1].captured = Some(4000)),
    (Code::Cap047, |c| c.packets[1].stamp = 1 << 63),
    (Code::Cap048, |c| {
        c.clocks.clear();
        c.packets[1].stamp = 999_995_999;
    }),
];

/// Changes of the options, but for the texts of the agent.
const OPTIONS: &[(Code, Edit)] = &[
    (Code::Cap022, |c| {
        c.interface.options.pop();
        let mut last = Opt::bytes(2, "eth0");
        drop_option(&mut c.interface.options, 2);
        last.len = Some(400);
        c.interface.options.push(last);
    }),
    (Code::Cap023, |c| c.packets[1].options.push(Opt::end())),
    (Code::Cap024, |c| {
        c.packets[1].options.insert(0, Opt::u32(2, 1));
    }),
    (Code::Cap025, |c| {
        put(&mut c.packets[1].options, Opt::u64(2, 1));
    }),
    (Code::Cap025, |c| {
        put(&mut c.interface.options, Opt::bytes(13, [0, 0]));
    }),
    (Code::Cap025, |c| {
        c.packets[1].options.pop();
        c.packets[1].options.push(Opt::bytes(0, [0; 4]));
    }),
    (Code::Cap026, |c| drop_option(&mut c.section.options, 4)),
    (Code::Cap027, |c| {
        c.section.options.insert(0, Opt::bytes(1, "x"));
    }),
    (Code::Cap028, |c| {
        put(&mut c.section.options, Opt::bytes(4, "dumpcap 4"));
    }),
    (Code::Cap028, |c| {
        put(
            &mut c.section.options,
            Opt::bytes(4, "softes664-capture-agent "),
        );
    }),
    (Code::Cap029, |c| drop_option(&mut c.interface.options, 15)),
    (Code::Cap030, |c| {
        drop_option(&mut c.interface.options, COMMENT);
    }),
    (Code::Cap031, |c| {
        c.interface.options.insert(0, Opt::bytes(3, "x"));
    }),
    (Code::Cap032, |c| {
        put(&mut c.interface.options, Opt::bytes(9, [3]));
    }),
    (Code::Cap032, |c| {
        put(&mut c.interface.options, Opt::bytes(9, [9, 9]));
    }),
    (Code::Cap033, |c| {
        put(&mut c.interface.options, Opt::u64(14, 1));
    }),
    (Code::Cap034, |c| {
        put(&mut c.interface.options, Opt::bytes(13, [4]));
    }),
    (Code::Cap035, |c| {
        c.packets[1].options.insert(0, Opt::u32(5, 0));
    }),
    (Code::Cap036, |c| {
        put(&mut c.packets[1].options, Opt::u32(2, 2));
    }),
    (Code::Cap037, |c| {
        put(&mut c.packets[1].options, Opt::u32(2, 4 << 5));
    }),
    (Code::Cap038, |c| {
        put(&mut c.packets[1].options, Opt::u32(2, 1 << 11));
    }),
    (Code::Cap039, |c| {
        put(&mut c.packets[1].options, Opt::u32(2, 1 << 12));
    }),
    (Code::Cap039, |c| {
        put(&mut c.packets[1].options, Opt::u32(2, 1 << 31));
    }),
    (Code::Cap040, |c| {
        put(&mut c.packets[1].options, Opt::u64(4, 1));
    }),
    (Code::Cap041, |c| drop_option(&mut c.statistics.options, 5)),
    (Code::Cap042, |c| drop_option(&mut c.statistics.options, 7)),
    (Code::Cap043, |c| {
        drop_option(&mut c.statistics.options, COMMENT);
    }),
    (Code::Cap044, |c| {
        put(&mut c.statistics.options, Opt::u64(5, 1));
    }),
    (Code::Cap045, |c| {
        put(&mut c.statistics.options, Opt::u64(7, 1));
    }),
    (Code::Cap046, |c| {
        c.statistics.options.insert(0, Opt::u64(9, 0));
    }),
    (Code::Clock001, |c| {
        drop_option(&mut c.clocks[0].1.options, COMMENT);
    }),
    (Code::Clock002, |c| {
        c.clocks[0].1.options.insert(0, Opt::u64(5, 0));
    }),
];

/// Changes of the texts of the agent.
const TEXTS: &[(Code, Edit)] = &[
    (Code::Cap049, |c| mark(c, "softes664-link/1  losses=1")),
    (Code::Cap049, |c| mark(c, "softes664-link/1 losses=01")),
    (Code::Cap049, |c| mark(c, "softes664-link/1 losses=1 ")),
    (Code::Cap050, |c| c.packets[1].mark(0)),
    (Code::Cap051, |c| {
        mark(c, "softes664-link/1 losses=4294967296");
    }),
    (Code::Cap051, |c| {
        mark(c, "softes664-link/1 losses=99999999999999999999999");
    }),
    (Code::Cap052, |c| {
        totals(c, "softes664-link/1 losses=4294967296 damaged=0");
    }),
    (Code::Cap053, |c| {
        totals(c, "softes664-link/1 losses=1 damaged=4294967296");
    }),
    (Code::Cap054, |c| totals(c, "softes664-link/1 losses=1")),
    (Code::Cap054, |c| {
        totals(c, "softes664-link/1 losses=1 damaged=-1");
    }),
    (Code::Cap054, |c| {
        totals(c, "softes664-link/1 losses=1 damaged=0 x=1");
    }),
    (Code::Cap055, |c| c.packets[1].mark(2)),
    (Code::Setup001, |c| setup_line(c, "capture/1", "capture/2")),
    (Code::Setup001, |c| setup_line(c, " mode=", "  mode=")),
    (Code::Setup001, |c| {
        setup_line(c, " evidence=VP-TX/CAP-1/example", "");
    }),
    (Code::Setup001, |c| setup_line(c, "7988e", "7988e ")),
    (Code::Setup002, |c| {
        setup_line(c, "card=8086:150e", "card=8086:150E");
    }),
    (Code::Setup003, |c| {
        setup_line(c, "card=8086:150e", "card=8086:1521");
    }),
    (Code::Setup004, |c| {
        setup_line(c, "mode=adapter", "mode=host");
    }),
    (Code::Setup005, |c| {
        setup_line(c, "stamp_acc_ns=2000", "stamp_acc_ns=02000");
    }),
    (Code::Setup006, |c| {
        setup_line(c, "timebase_ppb=5000", "timebase_ppb=");
    }),
    (Code::Setup007, |c| {
        setup_line(c, "stamp_acc_ns=2000", "stamp_acc_ns=1000001");
    }),
    (Code::Setup008, |c| {
        setup_line(c, "timebase_ppb=5000", "timebase_ppb=100001");
    }),
    (Code::Setup009, |c| {
        setup_line(c, "VP-TX/CAP-1/example", "VP-TX,CAP-1");
    }),
    (Code::Setup009, |c| setup_line(c, "VP-TX/CAP-1/example", "")),
    (Code::Setup010, |c| {
        setup_line(c, "agent=0.3.1", "agent=0.3.2");
    }),
    (Code::Setup010, |c| setup_line(c, "agent=0.3.1", "agent=")),
    (Code::Setup011, |c| setup_line(c, "7988e", "7988")),
];

/// Changes of the clock block, whose host times are 7000000000 and 7000001000.
const CLOCKS: &[(Code, Edit)] = &[
    (Code::Clock003, |c| {
        reading(c, "after_ns=2 before_ns=1 link=up");
    }),
    (Code::Clock003, |c| {
        reading(c, "before_ns=1 after_ns=2 link=up  ");
    }),
    (Code::Clock003, |c| {
        reading(c, "before_ns=9223372036854775808 link=up");
    }),
    (Code::Clock004, |c| {
        reading(c, "before_ns=1ns after_ns=2 link=up");
    }),
    (Code::Clock005, |c| {
        reading(c, "before_ns=1 after_ns=02 link=up");
    }),
    (Code::Clock005, |c| {
        reading(c, "before_ns=9223372036854775808 after_ns= link=up");
    }),
    (Code::Clock006, |c| {
        reading(c, "before_ns=2 after_ns=1 link=up");
    }),
    (Code::Clock006, |c| {
        reading(
            c,
            "before_ns=9223372036854775808 after_ns=9223372036854775807 link=up",
        );
    }),
    (Code::Clock007, |c| {
        reading(c, "before_ns=1 after_ns=10002 link=up");
    }),
    (Code::Clock008, |c| {
        reading(
            c,
            "before_ns=9223372036854775807 after_ns=9223372036854775808 link=up",
        );
    }),
    (Code::Clock008, |c| {
        reading(
            c,
            "before_ns=9223372036854775808 after_ns=9223372036854775808 link=up",
        );
    }),
    (Code::Clock009, |c| {
        reading(c, "before_ns=1 after_ns=2 link=UP");
    }),
    (Code::Clock010, |c| {
        let text = "softes664-clock/1 before_ns=1 after_ns=2 link=up boot=0b5c1f3e";
        set_comment(&mut c.clocks[0].1.options, text);
    }),
    // 5000 ppb of a second are 5000 ns, the readings take 1000 ns each.
    (Code::Clock011, |c| later(c, 1_000_000_000, 999_900_000)),
    (Code::Clock012, |c| later(c, 1_000_000_000, 1_000_100_000)),
    (Code::Clock013, |c| {
        c.packets.truncate(1);
        put(&mut c.interface.options, Opt::bytes(9, [6]));
    }),
    (Code::Clock014, |c| c.clocks[0].1.stamp = 1 << 63),
    (Code::Clock015, |c| later(c, 0, 1_000_000)),
    (Code::Clock016, |c| {
        let mut other = clock(1_000_000);
        let boot = "0b5c1f3e-9a27-4d10-8e6b-2f4a7c9d0e14";
        let text = format!(
            "softes664-clock/1 before_ns=7001000000 after_ns=7001001000 link=up boot={boot}"
        );
        set_comment(&mut other.options, &text);
        c.clocks.push((2, other));
    }),
    // The packet behind the block is 2001 ns before it, and not more than 4000 ns before the
    // packet in front of it.
    (Code::Clock017, |c| {
        c.packets[1].stamp = 1_000_397_999;
    }),
];

/// Marks the text `text` on the second packet.
fn mark(c: &mut AgentCapture, text: &str) {
    c.packets[1].options.insert(0, Opt::bytes(COMMENT, text));
}

/// Makes `text` the totals of the link losses.
fn totals(c: &mut AgentCapture, text: &str) {
    set_comment(&mut c.statistics.options, text);
}

/// The number of bytes left of a file, by the lengths of its blocks.
type Left = fn(&[usize]) -> usize;

/// The files cut short.
const CUTS: &[(Code, Left)] = &[
    (Code::Cap001, |_| 0),
    (Code::Cap019, |_| 3),
    (Code::Cap019, |_| 10),
    (Code::Cap006, |b| b[0]),
    (Code::Cap019, |b| b[0] + 6),
    (Code::Cap016, |b| b[..2].iter().sum()),
    (Code::Cap016, |b| b[..5].iter().sum()),
    (Code::Cap019, |b| b.iter().sum::<usize>() - 1),
];

/// The rows of the captures.
pub(super) fn rows() -> Vec<Row> {
    let mut rows = Vec::new();
    for order in Order::BOTH {
        for (code, edit) in [BLOCKS, OPTIONS, TEXTS, CLOCKS].concat() {
            let mut capture = right(order);
            edit(&mut capture);
            rows.extend(rows_of(code, &capture.bytes()));
        }
        let whole = right(order);
        let lengths: Vec<usize> = whole.blocks().map(|b| b.len()).collect();
        for (code, left) in CUTS {
            rows.extend(rows_of(*code, &whole.bytes()[..left(&lengths)]));
        }
    }
    for (role, path) in [("capture", "x.pcapng"), ("table", "t.bin")] {
        rows.push(Row {
            code: Code::File001,
            rest: format!("file {role}"),
            setup: Setup::n().gone(path),
        });
    }
    rows
}

#[test]
fn tor_txcap_141_158_each_defect_of_a_capture_has_its_code_alone() {
    let rows = rows();
    assert_whole(&rows, |code| {
        ["CAP-", "SETUP-", "CLOCK-", "FILE-"]
            .iter()
            .any(|c| code.starts_with(c))
    });
    assert_only(&rows);
}

/// The capture the rows change is right by itself: a run on it gets past the files.
#[test]
fn the_capture_the_rows_change_has_no_defect() {
    for order in Order::BOTH {
        let bytes = right(order).bytes();
        assert!(crate::pcapng::decode(&bytes).is_ok());
    }
}

/// Of two wrong captures the one of network A is named.
#[test]
fn tor_txcap_158_the_first_wrong_capture_is_the_only_one_named() {
    let [_, a, b] = rows_of(Code::Cap001, b"");
    let setup = a.setup.file("b.pcapng", &b.setup.files["b.pcapng"]);
    assert_only(&[Row { setup, ..a }]);
}
