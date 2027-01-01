// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! Tests of the pcapng decoder on built captures; the builder and the numbers here come from
//! draft-ietf-opsawg-pcapng-06, not from the decoder's constants.

mod blocks;
mod clocks;
mod marks;
mod options;
mod setup;
mod stamps;

use super::*;
use crate::agent_capture::{AgentCapture, Opt, Order, Packet, SETUP};

/// The index of the Section Header Block in a sample.
const SHB: usize = 0;
/// The index of the Interface Description Block in a sample.
const IDB: usize = 1;
/// The index of the second Enhanced Packet Block in a sample.
const EPB: usize = 3;
/// The index of the Interface Statistics Block in a sample.
const ISB: usize = 4;

/// The data of the sample's second packet: no multiple of 4 bytes.
const DATA: [u8; 61] = [0xA5; 61];

/// A valid capture of two packets of 60 and 61 bytes, in ns. Its totals give one loss, so that a
/// packet may carry a mark.
fn sample(order: Order) -> AgentCapture {
    let packets = vec![
        Packet::at(1_000_000_000, &[0x5A; 60]),
        Packet::at(1_000_000_500, &DATA),
    ];
    let mut c = AgentCapture::new(order, packets);
    let totals = Opt::bytes(1, "softes664-link/1 losses=1 damaged=0");
    put(&mut c, ISB, totals);
    c
}

/// The options of block number `block` of a sample.
fn options(c: &mut AgentCapture, block: usize) -> &mut Vec<Opt> {
    match block {
        SHB => &mut c.section.options,
        IDB => &mut c.interface.options,
        EPB => &mut c.packets[1].options,
        _ => &mut c.statistics.options,
    }
}

/// Where the options begin in block number `block` of a sample: Figures 9, 10, 11 (with 61 bytes
/// of data) and 14.
fn options_at(block: usize) -> usize {
    match block {
        SHB => 24,
        IDB => 16,
        EPB => 28 + 64,
        _ => 20,
    }
}

/// The blocks of `c` in file order.
fn blocks_of(c: &AgentCapture) -> Vec<Vec<u8>> {
    c.blocks().collect()
}

/// Puts `option` in place of the one of its type, or before all others.
fn put(c: &mut AgentCapture, block: usize, option: Opt) {
    let list = options(c, block);
    list.retain(|o| o.code != option.code);
    list.insert(0, option);
}

/// The defect of `file`.
fn refused(file: &[u8], what: &str) -> PcapngError {
    match decode(file) {
        Ok(_) => panic!("{what}: taken"),
        Err(e) => e,
    }
}

/// Asserts that the sample is refused after `edit`, in both byte orders, for `kind` at byte `at`
/// of its block number `block` as it is then.
fn refuses(
    what: &str,
    (block, at): (usize, usize),
    kind: PcapngErrorKind,
    edit: impl Fn(&mut AgentCapture),
) {
    for order in Order::BOTH {
        let mut c = sample(order);
        edit(&mut c);
        let start: usize = blocks_of(&c)[..block].iter().map(Vec::len).sum();
        let got = refused(&c.bytes(), what);
        let expected = PcapngError {
            offset: start + at,
            record: (block == EPB).then_some(2),
            kind,
            // The codes have their own tests, by runs.
            code: got.code,
        };
        assert_eq!(got, expected, "{what}, {order:?}");
    }
}

/// Asserts that the sample is taken with its two records after `edit`, in both byte orders.
fn takes(what: &str, edit: impl Fn(&mut AgentCapture)) {
    for order in Order::BOTH {
        let mut c = sample(order);
        edit(&mut c);
        match decode(&c.bytes()) {
            Ok(got) => assert_eq!(got.records.len(), 2, "{what}, {order:?}"),
            Err(e) => panic!("{what}, {order:?}: {e:?}"),
        }
    }
}
