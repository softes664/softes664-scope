// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The requests of the recorder to its card and their order, against the simulated driver.

use std::cell::RefCell;
use std::rc::Rc;

use super::*;
use crate::sim::{Counts, Event, Host, MS, Part, Sim};
use crate::system::System;

const SOME: Counts = Counts {
    missed: 1,
    errors: 2,
    rfc: 3,
    rjc: 4,
};

/// A host whose program has read the card once, so that it knows the names and the masks.
fn known() -> (Sim, Rc<RefCell<Host>>) {
    let (mut sim, _, host) = Host::new().run();
    sim.link_state().unwrap();
    sim.card(KnownDriver::Igb).unwrap();
    sim.clock().unwrap();
    host.borrow_mut().asked.clear();
    (sim, host)
}

/// Verifies: TOR-CAPAG-020 (holds), TOR-CAPAG-034 (holds)
#[test]
fn the_link_is_read_around_the_counters_and_the_speed_after_them() {
    let link = [Part::LossCount, Part::Carrier];
    let (mut sim, host) = known();
    sim.card(KnownDriver::Igb).unwrap();
    let mut wanted = link.to_vec();
    wanted.extend([Part::Statistics, Part::Registers]);
    wanted.extend(link);
    wanted.extend([Part::Speed, Part::State]);
    assert_eq!(host.borrow().asked, wanted);
}

/// The dump has the values of the last read of the statistics, so it comes after it.
///
/// Verifies: TOR-CAPAG-020 (holds)
#[test]
fn the_registers_are_as_new_as_the_statistics() {
    let (mut sim, host) = known();
    host.borrow_mut().card.waiting = SOME;
    let read = sim.card(KnownDriver::Igb).unwrap();
    assert_eq!(read.refresh, Refresh::Done);
    assert_eq!((read.missed, read.errors, read.rfc, read.rjc), (1, 2, 3, 4));
}

/// The program is held after each part of the read while the link goes, or goes and comes back.
/// The driver has then stopped to read the card in some cases and not in others.
///
/// Verifies: TOR-CAPAG-034 (holds), TOR-CAPAG-034 (fails)
#[test]
fn a_read_is_fresh_only_when_it_holds_all_that_the_card_had_counted() {
    /// The driver has seen the link go when the read begins; the carrier follows, all comes back.
    fn back(host: &mut Host) {
        (host.card.link, host.card.link_speed) = (false, 0);
        host.at(host.now_ns + MS, Event::CarrierGone);
        host.at(host.now_ns + 5 * MS, Event::LinkUp);
    }
    /// The cable is cut a little after the read has begun.
    fn cut(host: &mut Host) {
        host.at(host.now_ns + MS, Event::Cut);
    }
    let mut fresh = Vec::new();
    for (change, held_ns) in [(back as fn(&mut Host), 10 * MS), (cut, 3 * MS + MS / 2)] {
        for part in [
            Part::LossCount,
            Part::Carrier,
            Part::Statistics,
            Part::Registers,
            Part::Speed,
        ] {
            let (mut sim, host) = known();
            host.borrow_mut().card.waiting = SOME;
            host.borrow_mut().held_after = Some((part, held_ns));
            change(&mut host.borrow_mut());
            let read = sim.card(KnownDriver::Igb).unwrap();
            if read.refresh == Refresh::Done {
                assert_eq!((read.missed, read.rjc), (1, 4), "{part:?}, {held_ns} ns");
                fresh.push((part, held_ns));
            }
        }
    }
    // The one that is read last comes too late to spoil the counters.
    assert_eq!(fresh, [(Part::Speed, 3 * MS + MS / 2)]);
}

/// Verifies: TOR-CAPAG-034 (fails)
#[test]
fn a_driver_that_takes_no_size_of_the_masks_gives_no_speed() {
    let (mut sim, _, host) = Host::new().run();
    sim.link_state().unwrap();
    host.borrow_mut().card.takes_mode_words = None;
    let error = sim.card(KnownDriver::Igb).unwrap_err();
    assert!(error.to_string().contains("masks"), "{error}");
}

/// The driver is asked by the name of the interface, which can go to another one.
///
/// Verifies: TOR-CAPAG-020 (fails), TOR-CAPAG-021 (fails), TOR-CAPAG-032 (fails)
#[test]
fn no_counter_is_taken_from_another_interface_with_the_name() {
    for (change, why) in [
        (
            (|host| host.index = 8) as fn(&mut Host),
            "another interface",
        ),
        (|host| host.exists = false, "no interface"),
    ] {
        let (mut sim, host) = known();
        change(&mut host.borrow_mut());
        for error in [
            sim.card(KnownDriver::Igb).unwrap_err(),
            sim.tx_timeouts(KnownDriver::Igb).unwrap_err(),
        ] {
            assert!(error.to_string().contains(why), "{error}");
        }
    }
}

#[test]
fn an_interface_whose_state_was_not_read_has_no_index() {
    let (mut sim, _, _) = Host::new().run();
    sim.card.index().unwrap_err();
    sim.link_state().unwrap();
    assert_eq!(sim.card.index(), Ok(7));
}
