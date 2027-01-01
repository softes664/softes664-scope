// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! Runs on one capture with clock blocks.

use super::*;
use crate::agent_capture::Statistics;

/// Puts a clock block before every 100th packet of `capture` and two behind the last.
fn put_clocks(capture: &mut AgentCapture) {
    let clock = |card_ns: u64| Statistics::clock(card_ns, card_ns, card_ns + 300);
    let packets = capture.packets.iter().enumerate().step_by(100);
    let mut clocks: Vec<_> = packets.map(|(i, p)| (i, clock(p.stamp))).collect();
    let (count, last) = (capture.packets.len(), capture.packets.last().unwrap().stamp);
    clocks.extend([(count, clock(last + 1)), (count, clock(last + 1_000_000))]);
    capture.clocks = clocks;
}

/// Verifies TOR-TXCAP-010, 116: clock blocks change no line of a run on one capture.
#[test]
fn tor_txcap_010_clock_blocks_change_no_line() {
    let right = AgentCapture::of_classic(Order::Little, TX100_PCAP);
    let mut wrong = right.clone();
    *wrong.packets[100].data.last_mut().unwrap() ^= 0x80;
    for (mut capture, status) in [(right, 0), (wrong, 1)] {
        let without = Setup::n().capture(&capture.bytes()).run();
        assert_eq!(without.1, status, "{:?}", without.0);
        put_clocks(&mut capture);
        assert_eq!(Setup::n().capture(&capture.bytes()).run(), without);
    }
}

/// Verifies TOR-TXCAP-011, 116, 131: a wrong clock block is an input error of a run on one capture.
#[test]
fn tor_txcap_011_a_wrong_clock_block_is_an_input_error() {
    let mut capture = AgentCapture::of_classic(Order::Little, TX100_PCAP);
    put_clocks(&mut capture);
    // More than 10 000 ns between the two times of the host.
    let mut wide = capture.clone();
    wide.clocks[3].1 = Statistics::clock(capture.clocks[3].1.stamp, 0, 10_001);
    // A reading that stands still.
    let mut still = capture.clone();
    still.clocks[3].1.stamp = capture.clocks[2].1.stamp;
    for (capture, word) in [(wide, "after_ns"), (still, "clock")] {
        let error = Setup::n().capture(&capture.bytes()).error();
        assert!(names(&error, word), "{error}");
    }
}
