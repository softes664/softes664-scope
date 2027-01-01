// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The marks of the link losses on the packets and their totals (TOR-TXCAP-108).

use super::*;

const MARKER: &str = "softes664-link/1";
/// Where `losses` begins in a mark and in the totals.
const AT_LOSSES: usize = 17;

/// The number marked on a packet; `None` without a mark.
type Mark = Option<u32>;

/// What a capture says of the link losses.
#[derive(Debug, PartialEq, Eq)]
struct Losses {
    /// Those of its records.
    records: Vec<u32>,
    total: u32,
    damaged: u32,
}

/// A capture of one packet per item of `marks`, with that number as its mark, and with `totals`
/// as losses and damaged frames.
fn marked(order: Order, marks: &[Mark], totals: (u32, u32)) -> AgentCapture {
    let packet = |mark: &Mark| {
        let mut p = Packet::at(1_000_000_000, &DATA);
        if let Some(n) = mark {
            let comment = Opt::bytes(1, format!("{MARKER} losses={n}"));
            p.options.insert(1, comment);
        }
        p
    };
    let mut c = AgentCapture::new(order, marks.iter().map(packet).collect());
    let (total, damaged) = totals;
    let text = format!("{MARKER} losses={total} damaged={damaged}");
    put(&mut c, ISB, Opt::bytes(1, text));
    c
}

fn losses(c: &AgentCapture) -> Result<Losses, PcapngError> {
    decode(&c.bytes()).map(|c| Losses {
        records: c.records.iter().map(|r| r.losses).collect(),
        total: c.losses,
        damaged: c.damaged,
    })
}

#[test]
fn tor_txcap_108_the_marks_and_the_totals_are_read() {
    const MOST: u32 = 4_294_967_295;
    let cases: [(&[Mark], (u32, u32)); 9] = [
        (&[], (0, 0)),
        (&[], (3, 7)),
        (&[None, None], (0, 0)),
        (&[None, Some(1), None], (1, 0)),
        (&[Some(1), Some(10), None, Some(2)], (13, 1)),
        // Losses after the last record are in the totals alone.
        (&[Some(1), None], (2, 0)),
        (&[Some(MOST)], (MOST, MOST)),
        (&[Some(MOST - 1), Some(1)], (MOST, 0)),
        (&[None], (0, MOST)),
    ];
    for order in Order::BOTH {
        for (marks, totals) in cases {
            let expected = Losses {
                records: marks.iter().map(|m| m.unwrap_or(0)).collect(),
                total: totals.0,
                damaged: totals.1,
            };
            assert_eq!(losses(&marked(order, marks, totals)), Ok(expected));
        }
    }
}

#[test]
fn tor_txcap_108_the_marks_give_no_more_losses_than_the_totals() {
    const MOST: u32 = 4_294_967_295;
    // The marks, the totals (losses and damaged frames) and the sum of the marks.
    let cases: [(&[Mark], (u32, u32), u64); 10] = [
        (&[Some(1)], (0, 0), 1),
        (&[Some(1), Some(10), None, Some(2)], (12, 0), 13),
        (&[Some(MOST)], (MOST - 1, 0), 4_294_967_295),
        // Sums that wrap to 0 or below the totals in 32 bits.
        (&[Some(MOST), Some(1)], (MOST, 0), 4_294_967_296),
        (&[Some(MOST), Some(1)], (0, 0), 4_294_967_296),
        (&[Some(MOST), None, Some(MOST)], (MOST, 0), 8_589_934_590),
        // Damaged frames, as many as the marks give losses or more, are no losses.
        (&[Some(1)], (0, 1), 1),
        (&[Some(1), Some(10), None, Some(2)], (12, 13), 13),
        (&[Some(1), Some(10), None, Some(2)], (12, 14), 13),
        (&[Some(MOST)], (MOST - 1, MOST), 4_294_967_295),
    ];
    for order in Order::BOTH {
        for (marks, totals, sum) in cases {
            let c = marked(order, marks, totals);
            let blocks = blocks_of(&c);
            let expected = PcapngError {
                // The totals are the first option of the statistics.
                offset: blocks[..blocks.len() - 1].concat().len() + 24,
                record: None,
                kind: PcapngErrorKind::MarkedLosses {
                    marked: sum,
                    total: totals.0,
                },
                code: Code::Cap055,
            };
            assert_eq!(losses(&c), Err(expected), "{order:?}");
        }
    }
}

#[test]
fn tor_txcap_108_a_mark_has_its_one_form() {
    let at = |at: usize| (EPB, options_at(EPB) + 4 + at);
    let mark = |text: &[u8]| {
        let option = Opt::bytes(1, text);
        move |c: &mut AgentCapture| put(c, EPB, option.clone())
    };
    let kind = PcapngErrorKind::CommentField(MARKER);
    for text in [
        "",
        " ",
        "losses=1",
        "softes664-link/2 losses=1",
        "softes664-link/11 losses=1",
        "softes664-link losses=1",
        "Softes664-link/1 losses=1",
        " softes664-link/1 losses=1",
        "softes664-link/1\tlosses=1",
        "softes664-link/1\nlosses=1",
        "softes664-link/1losses=1",
        "softes664-capture/1 losses=1",
    ] {
        refuses(text, at(0), kind, mark(text.as_bytes()));
    }
    let kind = PcapngErrorKind::CommentField("losses");
    refuses("the marker alone", at(16), kind, mark(MARKER.as_bytes()));
    for rest in [
        "",
        " losses=1",
        "Losses=1",
        "losses",
        "losses1",
        "losses:1",
        "losses =1",
        "losses==1",
        "loss=1",
        "damaged=1",
    ] {
        let text = format!("{MARKER} {rest}");
        refuses(&text, at(AT_LOSSES), kind, mark(text.as_bytes()));
    }
    for number in WRONG_NUMBERS.into_iter().chain(["0"]) {
        let text = format!("{MARKER} losses={number}");
        refuses(&text, at(AT_LOSSES), kind, mark(text.as_bytes()));
    }
    let good = format!("{MARKER} losses=1");
    let not_utf8 = [good.as_bytes(), b"\xFF"].concat();
    refuses("not UTF-8", at(AT_LOSSES), kind, mark(&not_utf8));
    for after in [" ", " \n", " damaged=0", " losses=1"] {
        let text = [&good, after].concat();
        let kind = PcapngErrorKind::AfterComment;
        refuses(&text, at(good.len()), kind, mark(text.as_bytes()));
    }
}

/// What is no number of the capture agent, 0 aside.
const WRONG_NUMBERS: [&str; 18] = [
    "",
    "00",
    "01",
    "-1",
    "-0",
    "+1",
    "1.0",
    "0x1",
    "1a",
    "1\n",
    "1\0",
    "1,000",
    "\u{0661}",
    "4294967296",
    "4294967297",
    "18446744073709551617",
    "00000000000000000000000000000000000000001",
    "99999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999",
];

#[test]
fn tor_txcap_108_the_totals_have_their_one_form() {
    let at = |at: usize| (ISB, options_at(ISB) + 4 + at);
    let totals = |text: &str| {
        let option = Opt::bytes(1, text);
        move |c: &mut AgentCapture| put(c, ISB, option.clone())
    };
    let kind = PcapngErrorKind::CommentField(MARKER);
    for text in [
        "",
        "losses=1 damaged=0",
        "softes664-link/2 losses=1 damaged=0",
        "Softes664-link/1 losses=1 damaged=0",
        " softes664-link/1 losses=1 damaged=0",
    ] {
        refuses(text, at(0), kind, totals(text));
    }
    let kind = PcapngErrorKind::CommentField("losses");
    refuses("the marker alone", at(16), kind, totals(MARKER));
    for rest in [
        "damaged=0 losses=1",
        " losses=1 damaged=0",
        "Losses=1 damaged=0",
    ] {
        let text = format!("{MARKER} {rest}");
        refuses(&text, at(AT_LOSSES), kind, totals(&text));
    }
    for number in WRONG_NUMBERS {
        let text = format!("{MARKER} losses={number} damaged=0");
        refuses(&text, at(AT_LOSSES), kind, totals(&text));
    }
    let good = format!("{MARKER} losses=1");
    let kind = PcapngErrorKind::CommentField("damaged");
    refuses("a mark", at(good.len()), kind, totals(&good));
    let at_damaged = good.len() + 1;
    for rest in ["", " damaged=0", "Damaged=0", "damaged", "losses=1"] {
        let text = format!("{good} {rest}");
        refuses(&text, at(at_damaged), kind, totals(&text));
    }
    for number in WRONG_NUMBERS {
        let text = format!("{good} damaged={number}");
        refuses(&text, at(at_damaged), kind, totals(&text));
    }
    let whole = format!("{good} damaged=0");
    for after in [" ", " \n", " damaged=0", " x"] {
        let text = [&whole, after].concat();
        let kind = PcapngErrorKind::AfterComment;
        refuses(&text, at(whole.len()), kind, totals(&text));
    }
}

#[test]
fn tor_txcap_011_totals_with_bytes_behind_them_are_not_held_against_the_marks() {
    let c = marked(Order::Little, &[Some(1)], (0, 0));
    let file = [c.bytes(), vec![0; 4]].concat();
    let kind = refused(&file, "two defects").kind;
    // Their block does not end the file, so it is no closing block but a wrong clock block.
    assert_eq!(kind, PcapngErrorKind::CommentField("softes664-clock/1"));
}
