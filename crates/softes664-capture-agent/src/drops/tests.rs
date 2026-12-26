// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The drops of the socket: their sum and the 60 s between two reads.

use super::*;

const SECOND_NS: u64 = 1_000_000_000;

/// Verifies: TOR-CAPAG-019 (holds)
#[test]
fn every_read_adds_to_the_sum() {
    let mut drops = Drops::new(0);
    assert_eq!(drops.sum(), 0);
    for (at_s, read) in [(10, 3), (20, 0), (30, 0x9000_0000), (40, u32::MAX)] {
        drops
            .read(read, at_s * SECOND_NS, at_s * SECOND_NS)
            .unwrap();
    }
    // 3 + 2415919104 + 4294967295
    assert_eq!(drops.sum(), 6_710_886_402);
}

/// Verifies: TOR-CAPAG-019 (holds)
#[test]
fn a_read_60_s_after_the_bind_or_the_read_before_counts() {
    // The bind at 5 s; each read takes 2 s, and the next one ends 60 s after it began.
    let mut drops = Drops::new(5 * SECOND_NS);
    drops.read(1, 63 * SECOND_NS, 65 * SECOND_NS).unwrap();
    drops.read(2, 121 * SECOND_NS, 123 * SECOND_NS).unwrap();
    assert_eq!(drops.sum(), 3);
}

/// Verifies: TOR-CAPAG-019 (fails)
#[test]
fn a_read_later_than_60_s_aborts() {
    let late = Err(Abort::DropsLate {
        elapsed_ns: 60_000_000_001,
    });
    let mut drops = Drops::new(5 * SECOND_NS);
    assert_eq!(
        drops.read(1, 65 * SECOND_NS, 65 * SECOND_NS + 1),
        late,
        "after the bind"
    );
    // From the begin of the read before, though that one ended 2 s later.
    let mut drops = Drops::new(5 * SECOND_NS);
    drops.read(1, 63 * SECOND_NS, 65 * SECOND_NS).unwrap();
    assert_eq!(
        drops.read(1, 65 * SECOND_NS, 123 * SECOND_NS + 1),
        late,
        "after the read before"
    );
}
