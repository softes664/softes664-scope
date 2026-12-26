// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The values of the run record on captures of the test kit: all of them in their order, which
//! records count as skipped, the set-up as given, how the losses divide at the first and the last
//! board frame, the limits.

use super::*;
use crate::agent_capture::{AgentCapture, Order, Packet, SETUP, set_comment};
use crate::checks::testkit::{self, Rec, T0_NS};

/// The greatest number of losses a mark or a total holds.
const MOST: u32 = 4_294_967_295;

/// Who sent a record.
#[derive(Debug, Clone, Copy)]
enum Sender {
    /// The End System, on network A.
    BoardA,
    /// The End System, with its address of network B.
    BoardB,
    /// The End System, to VL id 99, which no VL record of the table has.
    BoardNoVl,
    /// The End System, a frame cut to its two MAC addresses.
    BoardShort,
    /// Another station.
    Other,
}

use Sender::{BoardA, BoardB, BoardNoVl, BoardShort, Other};

/// A record: who sent it and the number marked on it (0: no mark).
type Marked = (Sender, u32);

/// A capture of `records` whose totals are `total` losses and `damaged` frames.
fn capture(records: &[Marked], total: u32, damaged: u32) -> AgentCapture {
    let sent = testkit::run(&testkit::sample(), 1);
    let packet = |&(from, mark): &Marked| {
        let mut data = sent[0].data.clone();
        // Bytes 4 and 5 are the VL id, 6 to 11 the source, whose last one names the network.
        match from {
            BoardA => {}
            BoardB => data[11] = 0x40,
            BoardNoVl => data[4..6].copy_from_slice(&[0, 99]),
            BoardShort => data.truncate(12),
            Other => data[6] = 0,
        }
        let mut p = Packet::at(1_000_000_000, &data);
        if mark != 0 {
            p.mark(mark);
        }
        p
    };
    let mut c = AgentCapture::new(Order::Little, records.iter().map(packet).collect());
    c.set_totals(total, damaged);
    c
}

/// The value lines on the kit's table and `capture`, without a placement.
fn lines(capture: &AgentCapture) -> Vec<String> {
    testkit::with_inputs(&testkit::sample(), &capture.bytes(), |i| {
        values(i).iter().map(ToString::to_string).collect()
    })
}

/// The line of the losses of `capture`.
fn losses(capture: &AgentCapture) -> String {
    let mut of = lines(capture);
    of.retain(|l| l.starts_with("value losses="));
    assert_eq!(of.len(), 1, "{of:?}");
    of.remove(0)
}

/// Verifies TOR-TXCAP-010, 107: nine kinds of values, two pauses and three VLs.
#[test]
fn tor_txcap_010_107_the_values_byte_for_byte_and_in_order() {
    let table = testkit::sample();
    // Three segments of frames on a clock 10 ppm slow, a frame of VL 18 late by 500 ns, and records
    // of another station before, in the first pause and after.
    let mut sent = testkit::recs(&testkit::run(&table, 7));
    for rec in &mut sent {
        rec.stamp_ns += (rec.stamp_ns - T0_NS) / 100_000;
    }
    sent[9].stamp_ns += 500;
    let other = |stamp_ns| {
        let mut data = sent[0].data.clone();
        data[6] = 0;
        Rec { stamp_ns, data }
    };
    let recs: Vec<Rec> = [
        &[other(T0_NS)][..],
        &sent[3..12],
        &[other(sent[11].stamp_ns)],
        &sent[16..20],
        &sent[22..26],
        &[other(sent[25].stamp_ns)],
    ]
    .concat();
    let mut c = testkit::agent_capture(&recs, true);
    for (record, losses) in [(0, 1), (10, 2), (11, 3), (15, 7), (19, 1)] {
        c.packets[record].mark(losses);
    }
    // One more after the last record.
    c.set_totals(15, 4);
    let lines: Vec<String> = testkit::with_placed(&table, &c.bytes(), |i| {
        values(i).iter().map(ToString::to_string).collect()
    });
    // Of the 23 entries from the first to the last, each period has VL 17, 18, 19, 19 at 1, 2, 3
    // and 67 ms, the first of them that at 67 ms. J of the table is 40 000 ns and the (148 + 84 +
    // 220) bytes of its three VLs at 80 ns; Ls is J, 1 (0.3808 rounded up) and twice 2000 ns. The
    // set-up line is the example of TOR-TXCAP-010 and 105.
    let want = [
        "value skipped=3",
        "value setup card=8086:150e mode=adapter stamp_acc_ns=2000 timebase_ppb=5000 \
         evidence=VP-TX/CAP-1/example agent=0.3.1 \
         config_sha256=cc2adcc1c90e4c19dacd06731cff26df7fc32a9bf66d556f6e4ef6125eb7988e",
        "value opening entry=4 time_us=67000",
        "value losses=15 first=1 last=2 damaged=4",
        "value pause before=10 after=12 losses=5 pause_ns=190001900 entries=4",
        "value pause before=15 after=16 losses=7 pause_ns=64000640 entries=2",
        "value vl vl_id=0x0011 frames=4 entries=6 spread_ns=0",
        "value vl vl_id=0x0012 frames=4 entries=6 spread_ns=500",
        "value vl vl_id=0x0013 frames=9 entries=11 spread_ns=0",
        "value rate_ppb=10000.00",
        "value j_ns=76160 limit_ns=80161",
        "value spread_ns=500",
    ];
    assert_eq!(lines, want);
}

#[test]
fn tor_txcap_010_the_losses_divide_at_the_first_and_the_last_board_frame() {
    // The records with their marks, K, and the losses before the first and after the last frame.
    let cases: [(&[Marked], u32, u32, u32); 16] = [
        (&[(BoardA, 0), (BoardA, 0)], 0, 0, 0),
        // A mark stands for losses between the record before and its own.
        (&[(Other, 2), (BoardA, 0), (BoardA, 0)], 2, 2, 0),
        (&[(BoardA, 3), (BoardA, 0)], 3, 3, 0),
        (&[(Other, 1), (BoardA, 2), (BoardA, 0)], 3, 3, 0),
        (&[(BoardA, 0), (Other, 5), (BoardA, 0)], 5, 0, 0),
        (&[(BoardA, 0), (BoardA, 4)], 4, 0, 0),
        (&[(BoardA, 0), (Other, 6)], 6, 0, 6),
        // K above the sum of the marks: losses after the last record.
        (&[(BoardA, 0), (BoardA, 1)], 4, 0, 3),
        (&[(BoardA, 0), (Other, 1), (Other, 0)], 4, 0, 4),
        // The first frame is the last one too.
        (&[(Other, 1), (BoardA, 2), (Other, 4)], 8, 3, 5),
        // A frame with the address of network B is a board frame.
        (&[(BoardB, 1), (BoardA, 2), (BoardB, 4)], 7, 1, 0),
        // A frame of the End System is a board frame whatever its VL and its length.
        (&[(BoardNoVl, 1), (BoardA, 2)], 3, 1, 0),
        (&[(BoardA, 1), (BoardNoVl, 2), (Other, 4)], 7, 1, 4),
        (&[(BoardShort, 1), (BoardA, 2), (BoardShort, 4)], 7, 1, 0),
        (&[(BoardA, MOST)], MOST, MOST, 0),
        (&[(BoardA, 0), (Other, MOST)], MOST, 0, MOST),
    ];
    for (records, total, first, last) in cases {
        assert_eq!(
            losses(&capture(records, total, 0)),
            format!("value losses={total} first={first} last={last} damaged=0"),
            "{records:?}"
        );
    }
}

#[test]
fn tor_txcap_010_without_a_board_frame_all_losses_are_before_the_first() {
    let cases: [(&[Marked], u32); 5] = [
        (&[], 0),
        (&[], 7),
        (&[(Other, 0)], 0),
        (&[(Other, 2), (Other, 1)], 3),
        (&[(Other, 2), (Other, 0)], 5),
    ];
    for (records, total) in cases {
        let c = capture(records, total, 9);
        assert_eq!(
            losses(&c),
            format!("value losses={total} first={total} last=0 damaged=9"),
            "{records:?}"
        );
        let skipped = format!("value skipped={}", records.len());
        assert_eq!(lines(&c)[0], skipped);
    }
}

#[test]
fn tor_txcap_010_the_set_up_is_printed_as_the_capture_gives_it() {
    // Letters of either case, every mark a name of the evidence may hold, the numbers 0.
    let line = SETUP
        .replace("VP-TX/CAP-1/example", "aZ/09._:-")
        .replace("stamp_acc_ns=2000", "stamp_acc_ns=0")
        .replace("timebase_ppb=5000", "timebase_ppb=0");
    let mut c = capture(&[(BoardA, 0)], 0, 0);
    set_comment(&mut c.interface.options, &line);
    let of = lines(&c);
    assert_eq!(
        of[1],
        "value setup card=8086:150e mode=adapter stamp_acc_ns=0 timebase_ppb=0 \
         evidence=aZ/09._:- agent=0.3.1 \
         config_sha256=cc2adcc1c90e4c19dacd06731cff26df7fc32a9bf66d556f6e4ef6125eb7988e"
    );
    // Without an error of the clock and the stamps Ls is J.
    assert!(of.contains(&"value j_ns=76160 limit_ns=76160".to_owned()));
}
