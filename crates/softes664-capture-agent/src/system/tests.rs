// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The name of a card and the judgement whether its counters are fresh.

use super::*;

/// Verifies: TOR-CAPAG-007 (holds)
#[test]
fn a_card_is_named_by_two_ids_of_four_lower_case_digits() {
    let named = |vendor, device| PciIds { vendor, device }.to_string();
    assert_eq!(named(0x8086, 0x1521), "8086:1521");
    assert_eq!(named(0x001C, 0xABCD), "001c:abcd");
}

fn link(count: u64, carrier: bool) -> LinkRead {
    LinkRead {
        count,
        carrier,
        before_ns: 0,
        after_ns: 0,
        carrier_after_ns: 0,
    }
}

/// Verifies: TOR-CAPAG-034 (holds)
#[test]
fn counters_are_fresh_with_the_carrier_the_same_count_and_a_known_speed() {
    let link = link(7, true);
    assert_eq!(Refresh::of(&link, &link, true), Ok(Refresh::Done));
}

/// Verifies: TOR-CAPAG-034 (fails)
#[test]
fn each_condition_alone_makes_the_counters_stale() {
    let present = link(7, true);
    let absent = link(7, false);
    let cases = [
        (absent, present, true, Refresh::NoCarrier),
        (present, absent, true, Refresh::NoCarrier),
        (present, link(8, true), true, Refresh::CountChanged),
        (present, present, false, Refresh::SpeedUnknown),
        // The absent carrier is named first: it is what the operator can see.
        (present, link(8, false), false, Refresh::NoCarrier),
    ];
    for (before, after, speed_known, expected) in cases {
        assert_eq!(
            Refresh::of(&before, &after, speed_known),
            Ok(expected),
            "{before:?} {after:?} {speed_known}"
        );
    }
}

/// Verifies: TOR-CAPAG-021 (fails)
#[test]
fn a_count_that_falls_within_one_read_is_an_error() {
    for carrier in [true, false] {
        let error = Refresh::of(&link(7, carrier), &link(6, carrier), true).unwrap_err();
        assert!(error.to_string().contains("from 7 to 6"), "{error}");
    }
}
