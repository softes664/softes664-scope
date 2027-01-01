// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
use super::*;
use crate::sim::MS;

/// The clock of the host after the first reading of these tests.
const AFTER: u64 = 5_000_000 * MS;

fn boot() -> BootId {
    BootId::decode("0f1e2d3c-4b5a-6978-8796-a5b4c3d2e1f0").unwrap()
}

/// The reading that ended at `after_ns`.
fn ended(after_ns: u64) -> Reading {
    Reading {
        card_ns: after_ns + 7,
        read_ns: after_ns - 2_000,
        before_ns: after_ns - 2_008,
        after_ns,
    }
}

/// The readings due at `take_ns`, by their ends, with their links.
fn due(readings: &mut Readings, take_ns: u64) -> Vec<(u64, bool)> {
    let next = || {
        let block = readings.next_due(take_ns)?;
        assert_eq!(block.boot, &boot());
        assert_eq!(block.reading, ended(block.reading.after_ns));
        Some((block.reading.after_ns, block.link_down))
    };
    std::iter::from_fn(next).collect()
}

/// Verifies: TOR-CAPAG-036 (holds)
#[test]
fn a_reading_is_due_with_a_take_that_begins_100_ms_after_it() {
    let mut readings = Readings::new(boot(), false);
    readings.made(ended(AFTER));
    // The clock of the host cannot run back; if it did, nothing would be due.
    for early in [0, AFTER, AFTER + 100 * MS - 1] {
        assert_eq!(due(&mut readings, early), []);
        assert!(!readings.end_with(early));
    }
    assert!(readings.end_with(AFTER + 100 * MS));
    assert_eq!(due(&mut readings, AFTER + 100 * MS), [(AFTER, false)]);
    assert_eq!(due(&mut readings, u64::MAX), [], "each is given once");
}

/// Verifies: TOR-CAPAG-036 (holds)
#[test]
fn readings_that_wait_come_in_their_order_and_the_last_one_ends_the_window() {
    let mut readings = Readings::new(boot(), false);
    let [one, two, three] = [AFTER, AFTER + 10 * MS, AFTER + 20 * MS];
    for after_ns in [one, two, three] {
        readings.made(ended(after_ns));
    }
    assert_eq!(due(&mut readings, one + 99 * MS), []);
    let both = [(one, false), (two, false)];
    assert_eq!(due(&mut readings, two + 100 * MS), both);
    assert!(!readings.end_with(two + 100 * MS));
    assert_eq!(due(&mut readings, three + 100 * MS), [(three, false)]);
    // Whether it is written already or not.
    assert!(!readings.end_with(three + 99 * MS));
    assert!(readings.end_with(three + 100 * MS));
}

/// Verifies: TOR-CAPAG-036 (holds)
#[test]
fn without_a_reading_every_take_ends_the_window() {
    let mut readings = Readings::new(boot(), true);
    assert!(readings.end_with(0));
    assert_eq!(due(&mut readings, u64::MAX), []);
}

/// Verifies: TOR-CAPAG-035 (holds)
#[test]
fn an_absent_carrier_is_in_the_next_reading_alone() {
    let mut readings = Readings::new(boot(), true);
    readings.made(ended(AFTER));
    readings.made(ended(AFTER + 1));
    readings.carrier_absent();
    readings.carrier_absent();
    readings.made(ended(AFTER + 2));
    readings.made(ended(AFTER + 3));
    let links = due(&mut readings, u64::MAX);
    let links: Vec<bool> = links.into_iter().map(|(_, down)| down).collect();
    assert_eq!(links, [true, false, true, false]);
}
