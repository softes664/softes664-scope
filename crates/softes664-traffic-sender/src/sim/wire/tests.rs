// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The simulated card by itself: what the sources and the data sheet say of it, which the tests of a sending
//! rest on.

use std::time::Duration;

use super::*;
use crate::host::Host as _;
use crate::sim::clock::SimClock;
use crate::sim::{SimHost, TOLD_AFTER};

const MS: i64 = 1_000_000;

/// A machine whose port `tx1` is set for a sending, its clock at the rate of the oscillator.
fn machine() -> SimHost {
    let mut host = SimHost::new();
    let system_ns = host.system.ns();
    let port = host.port("tx1");
    port.set_for_sending();
    port.rate = 0;
    port.clock = SimClock::new(system_ns, 0, 0);
    host.open_sockets("tx1", false).unwrap();
    host
}

/// Hands a frame of 60 bytes over, to go out `ahead_ns` from now.
fn hand(host: &mut SimHost, ahead_ns: i64) -> Result<(), OsError> {
    let launch_ns = host.port("tx1").clock.ns() + ahead_ns;
    host.hand_over("tx1", &[0; 60], None, launch_ns)
}

/// How long after the hand-over of all the frames `ahead_ns` leave, in ms.
fn leave(host: &mut SimHost, ahead_ns: &[i64]) -> Vec<i64> {
    let handed_ns = host.system.raw_ns();
    for ahead_ns in ahead_ns {
        hand(host, *ahead_ns).unwrap();
    }
    for _ in 0..2_000 {
        host.wait(Duration::from_millis(1));
    }
    let left = host.port("tx1").wire.out.iter();
    left.map(|out| (out.left_ns - handed_ns).div_euclid(MS))
        .collect()
}

#[test]
fn a_frame_leaves_at_its_time_which_counts_below_a_second() {
    for (ahead_ms, left_ms) in [
        (0, 0),
        (12, 12),
        (499, 499),
        // More than half a second away: one that has passed.
        (501, 0),
        (999, 0),
        (1_100, 100),
        (-1, 0),
        (-499, 0),
        (-501, 499),
    ] {
        // Clear of the steps of 32 ns.
        let ahead_ns = ahead_ms * MS + 100;
        let left = leave(&mut machine(), &[ahead_ns]);
        assert_eq!(left, [left_ms], "{ahead_ms} ms");
    }
}

#[test]
fn a_frame_waits_for_the_ones_before_it() {
    let ahead = [30 * MS + 100, 10 * MS, 40 * MS + 100];
    let mut host = machine();
    assert_eq!(leave(&mut host, &ahead), [30, 30, 40]);
    // One behind the other: 84 bytes at 100 Mb/s.
    let out = &host.port("tx1").wire.out;
    assert_eq!(out[1].left_ns - out[0].left_ns, 6_720);
}

#[test]
fn a_card_that_is_not_told_to_heeds_no_time() {
    let mut host = machine();
    let port = host.port("tx1");
    port.qdiscs = port.qdiscs.replace("offload on", "offload off");
    assert_eq!(leave(&mut host, &[30 * MS, 10 * MS]), [0, 0]);
}

/// 2038 frames leave 19 of the 4095 places, less than 21, and 42 are wanted then: those of 12 frames more.
#[test]
fn a_ring_is_full_until_places_are_freed() {
    let mut host = machine();
    let mut taken = 0;
    while hand(&mut host, 20 * MS + taken * 7_000).is_ok() {
        taken += 1;
    }
    assert_eq!(taken, 2_038);
    // Twelve have left, and their places are not free yet.
    host.wait(Duration::from_micros(20_080));
    assert_eq!(host.port("tx1").wire.out.len(), 12);
    assert!(hand(&mut host, 20 * MS).is_err());
    host.wait(Duration::from_micros(250));
    assert_eq!(hand(&mut host, 20 * MS), Ok(()));
}

#[test]
fn a_loss_is_told_late_and_the_card_restarts_for_what_is_in_its_ring() {
    for waits in [false, true] {
        let mut host = machine();
        if waits {
            hand(&mut host, 5 * MS).unwrap();
        }
        host.cut("tx1");
        let before = Duration::from_millis(1);
        host.wait(TOLD_AFTER.checked_sub(before).unwrap());
        assert_eq!(host.has_link("tx1"), Ok(true));
        assert_eq!(host.link_losses("tx1"), Ok(0));
        // Taken without an error, and never sent.
        hand(&mut host, 5 * MS).unwrap();
        host.wait(before);
        assert_eq!(host.has_link("tx1"), Ok(false));
        assert_eq!(host.link_losses("tx1"), Ok(1));
        assert!(hand(&mut host, 5 * MS).is_err());
        assert!(host.port("tx1").wire.is_empty());
        host.join("tx1");
        host.wait(Duration::from_secs(4));
        assert_eq!(host.has_link("tx1"), Ok(true));
        assert_eq!(host.port("tx1").wire.out, []);
    }
}

/// How many frames the driver tells `tx1` to have sent.
fn sent(host: &mut SimHost) -> u64 {
    host.frames_sent("tx1").unwrap()
}

/// At the end of a frame, 6.72 us behind its beginning at 100 Mb/s.
#[test]
fn a_frame_is_counted_when_it_has_left() {
    let mut host = machine();
    hand(&mut host, MS).unwrap();
    host.wait(Duration::from_micros(1_006));
    assert_eq!((host.port("tx1").wire.out.len(), sent(&mut host)), (1, 0));
    host.wait(Duration::from_micros(1));
    assert_eq!(sent(&mut host), 1);
}

/// The driver reads the register while it knows of a link, before a restart too. What the card has counted since
/// is lost with a restart in a cut, and is still there after a cut without one.
#[test]
fn what_was_not_read_before_a_loss_is_lost_with_a_restart() {
    let ms = Duration::from_millis;
    for restarts in [true, false] {
        let mut host = machine();
        for ahead_ms in [1, 5] {
            hand(&mut host, ahead_ms * MS).unwrap();
        }
        host.wait(ms(3));
        assert_eq!(sent(&mut host), 1);
        host.wait(ms(3));
        host.cut("tx1");
        host.wait(TOLD_AFTER);
        assert_eq!(host.has_link("tx1"), Ok(false));
        assert_eq!(sent(&mut host), 1, "it reads no register without a link");
        if restarts {
            host.restart("tx1");
        }
        host.join_at_once("tx1");
        host.wait(ms(100));
        assert_eq!(host.has_link("tx1"), Ok(true));
        let after = if restarts { 1 } else { 2 };
        assert_eq!(sent(&mut host), after, "{restarts}");
        hand(&mut host, MS).unwrap();
        host.wait(ms(3));
        // While there is a link nothing is lost, and the sum goes on.
        host.restart("tx1");
        assert_eq!(sent(&mut host), after + 1, "{restarts}");
    }
}

/// Every 2 s, whether somebody asks or not.
#[test]
fn the_driver_reads_the_register_by_itself() {
    let mut host = machine();
    hand(&mut host, MS).unwrap();
    host.wait(Duration::from_millis(1_999));
    assert_eq!(host.port("tx1").wire.counted, 0);
    host.wait(Duration::from_millis(1));
    assert_eq!(host.port("tx1").wire.counted, 1);
}
