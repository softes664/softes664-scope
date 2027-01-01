// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The packet sockets of a sending on a port without its qdiscs. Without a card nothing holds the frames
//! until their times: they go out at once.

use scope_core::frame::Net;
use softes664_traffic_sender::host::Host as _;
use softes664_traffic_sender::sys::Linux;

use crate::files::{assert_both_arrive, assert_late_ones_are_named, frame};
use crate::{OWN, PEER, Pair};

const GROUP: &str = "socket";

#[test]
#[ignore = "run by tools/test-traffic-netns.sh"]
fn two_files_arrive_whole() {
    let (_pair, mut host) = Pair::new(GROUP);
    assert_both_arrive(&mut host);
}

#[test]
#[ignore = "run by tools/test-traffic-netns.sh"]
fn frames_that_come_too_late_are_named() {
    let (_pair, mut host) = Pair::new(GROUP);
    assert_late_ones_are_named(&mut host);
}

/// The driver is asked in the call itself. A qdisc would take the frame without a word and drop it.
#[test]
#[ignore = "run by tools/test-traffic-netns.sh"]
fn a_port_without_a_link_or_switched_off_refuses() {
    let (_pair, mut host) = Pair::new(GROUP);
    host.open_sockets(OWN, false).unwrap();
    let now_ns = host.raw_ns();
    let hand_over = |host: &mut Linux| host.hand_over(OWN, &frame(Net::A, 0), None, now_ns);
    assert_eq!(hand_over(&mut host), Ok(()));
    for (off, what) in [(PEER, "no link"), (OWN, "switched off")] {
        host.set_on(off, false).unwrap();
        assert!(hand_over(&mut host).is_err(), "{what}");
        host.set_on(off, true).unwrap();
        assert_eq!(hand_over(&mut host), Ok(()), "{what}, and on again");
    }
}
