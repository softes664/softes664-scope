// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The lookup of a driver by its name. The other facts about igb are held by the tests of
//! [`crate::ethtool`], whose requests and answers are written by hand.

use super::*;

/// Verifies: TOR-CAPAG-011 (holds)
#[test]
fn igb_is_found_by_its_name() {
    assert_eq!(KnownDriver::of("igb"), Some(KnownDriver::Igb));
    assert_eq!(KnownDriver::Igb.name(), "igb");
    assert_eq!(KnownDriver::names(), "igb");
}

/// Verifies: TOR-CAPAG-035 (holds)
#[test]
fn the_clock_of_a_card_of_igb_goes_in_steps_of_8_ns() {
    assert_eq!(KnownDriver::Igb.clock_step_ns(), 8);
}

/// Verifies: TOR-CAPAG-011 (fails)
#[test]
fn any_other_name_is_no_known_driver() {
    for name in [
        "", "IGB", "Igb", "igbvf", "igb ", " igb", "igb\0", "ig", "igc", "e1000e", "veth",
    ] {
        assert_eq!(KnownDriver::of(name), None, "{name:?}");
    }
}
