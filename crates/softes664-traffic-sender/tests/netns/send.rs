// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! A sending on ports with its qdiscs, past which its frames go. Without a card nothing holds them until
//! their times: they go out at once.

use scope_core::frame::Net;
use softes664_traffic_sender::host::Host as _;
use softes664_traffic_sender::sys::Linux;

use crate::files::{Listener, assert_both_arrive, frame};
use crate::{OWN, PEER, Pair};

const GROUP: &str = "send";

/// The pair with the qdiscs of a sending on both ends.
fn pair() -> (Pair, Linux) {
    let (pair, mut host) = Pair::new(GROUP);
    for name in [OWN, PEER] {
        host.set_on(name, false).unwrap();
        host.set_qdiscs(name).unwrap();
        host.set_on(name, true).unwrap();
    }
    (pair, host)
}

#[test]
#[ignore = "run by tools/test-traffic-netns.sh"]
fn two_files_arrive_whole() {
    let (_pair, mut host) = pair();
    assert_both_arrive(&mut host);
}

/// It would be refused by these qdiscs, or wait in them.
#[test]
#[ignore = "run by tools/test-traffic-netns.sh"]
fn a_frame_goes_past_the_qdiscs_whatever_its_time() {
    let (_pair, mut host) = pair();
    let mut ear = Listener::new(&mut host, PEER, Net::A);
    host.open_sockets(OWN, false).unwrap();
    let now_ns = host.raw_ns();
    let mut sent = Vec::new();
    for (place, ahead_ns) in [-1_000_000, 3_600_000_000_000].into_iter().enumerate() {
        let bytes = frame(Net::A, place);
        let launch_ns = now_ns + ahead_ns;
        assert_eq!(host.hand_over(OWN, &bytes, None, launch_ns), Ok(()));
        sent.push(bytes);
        ear.hear();
        assert_eq!(ear.heard, sent);
    }
}
