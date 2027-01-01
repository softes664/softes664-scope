// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The rules on the table of `tx_100`: one break of each group with its place, their order, and the
//! distances of the entries of a VL.
//!
//! VL 0 (BAG 8 ms) has the entries 3 (at 2000 us), 15 (10 000 us) and so on; entry 1, at 500 us, is
//! an RX entry after a TX entry at 0.

use super::*;
use crate::table::{ACT_RX, ACT_TX, Entry, NO_VL, decode};

const TX100: &[u8] = include_bytes!("../../../../tests/data/tx_100.table.bin");

/// The diagnostics of `tx_100`'s table after `edit`.
fn after(edit: impl FnOnce(&mut Table)) -> Vec<RuleDiagnostic> {
    let mut t = decode(TX100).unwrap().table;
    edit(&mut t);
    rules(&t)
}

fn diag(place: TablePlace, kind: RuleKind) -> RuleDiagnostic {
    RuleDiagnostic { place, kind }
}

/// Entry 15 when entry 3 lies 1 us late.
const LATE: RuleDiagnostic = RuleDiagnostic {
    place: TablePlace::Entry(15),
    kind: RuleKind::EntryGap {
        gap_us: 7999,
        bag_us: 8000,
    },
};

#[test]
fn tx100_breaks_no_rule() {
    assert_eq!(after(|_| {}), []);
}

#[test]
fn a_broken_rule_of_each_group_has_its_place() {
    let repeated = RuleKind::VlIdRepeated { other: 0 };
    let got = after(|t| t.vls[2].vl_id = t.vls[0].vl_id);
    assert_eq!(got, [diag(TablePlace::Vl(2), repeated)]);

    let partition = RuleKind::PortPartition {
        partition: 2,
        src_partition: 1,
    };
    let got = after(|t| t.ports[1].partition = 2);
    assert_eq!(got, [diag(TablePlace::Port(1), partition)]);

    let order = RuleKind::EntryOrder {
        time_us: 0,
        before_us: 0,
    };
    let got = after(|t| t.entries[1].time_us = 0);
    assert_eq!(got, [diag(TablePlace::Entry(1), order)]);

    assert_eq!(after(|t| t.entries[3].time_us = 2001), [LATE]);
}

#[test]
fn broken_rules_come_in_the_order_of_their_groups() {
    let got = after(|t| {
        t.entries[3].time_us = 2001;
        t.vls[2].vl_id = t.vls[0].vl_id;
    });
    let repeated = RuleKind::VlIdRepeated { other: 0 };
    assert_eq!(got, [diag(TablePlace::Vl(2), repeated), LATE]);
}

#[test]
fn entry_gaps_go_over_the_end_of_the_period() {
    let entry = |time_us, vl, action| Entry {
        time_us,
        vl,
        action,
    };
    let mut t = decode(TX100).unwrap().table;
    t.entries = vec![
        entry(0, NO_VL, ACT_RX),
        entry(1000, 0, ACT_TX),
        entry(2000, 1, ACT_TX),
        entry(65_001, 0, ACT_TX),
    ];
    let gap = |entry, vl, gap_us| EntryGap { entry, vl, gap_us };
    // The first entry of VL 0 after its last one, taken a period earlier; the one of VL 1 after
    // itself.
    let want = [gap(1, 0, 63_999), gap(2, 1, 128_000), gap(3, 0, 64_001)];
    assert_eq!(entry_gaps(&t), want);
}
