// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The qdiscs of a sending, without the clock of a card: they let nothing out, the frames of a sending go
//! past them, and they go again.

use std::fs;
use std::net::UdpSocket;

use softes664_traffic_sender::host::{Host as _, Qdisc};
use softes664_traffic_sender::port::has_our_qdisc;

use crate::calls::set_priority;
use crate::{OWN, Pair, ip};

const GROUP: &str = "qdisc";
/// The priority of the frames of a sending.
const PRIORITY: libc::c_int = 3;

/// How many frames have left the port.
fn sent() -> u64 {
    let text = fs::read_to_string("/proc/net/dev").unwrap();
    let own = |line: &str| {
        let counts = line.trim_start().strip_prefix(OWN)?.strip_prefix(':')?;
        // Eight counts of what was received, then the bytes and the frames sent.
        counts.split_ascii_whitespace().nth(9)?.parse().ok()
    };
    text.lines().find_map(own).expect("the counts of the port")
}

/// How many of three frames leave the port, which other programs send with `priority` and no time.
fn leaves(priority: libc::c_int) -> u64 {
    let socket = UdpSocket::bind("192.0.2.1:0").unwrap();
    // To all, so that no address has to be asked for.
    socket.set_broadcast(true).unwrap();
    set_priority(&socket, priority);
    let before = sent();
    for _ in 0..3 {
        // The kernel need not say that it has dropped one.
        let _ = socket.send_to(b"frame", "192.0.2.255:9");
    }
    sent() - before
}

#[test]
#[ignore = "run by tools/test-traffic-netns.sh"]
fn only_a_sending_gets_past_its_qdiscs() {
    let (_pair, mut host) = Pair::new(GROUP);
    ip(&format!("addr add 192.0.2.1/24 broadcast + dev {OWN}"));
    assert_eq!((leaves(0), leaves(PRIORITY)), (3, 3), "before");

    host.set_on(OWN, false).unwrap();
    host.set_qdiscs(OWN).unwrap();
    assert_eq!(has_our_qdisc(OWN, &mut host), Ok(true));
    let mut kinds: Vec<String> = host
        .qdiscs(OWN)
        .unwrap()
        .into_iter()
        .map(|q| q.kind)
        .collect();
    kinds.sort();
    assert_eq!(kinds, ["etf", "mqprio", "pfifo"]);
    host.set_on(OWN, true).unwrap();
    assert_eq!((leaves(0), leaves(PRIORITY)), (0, 0), "with them");

    host.open_sockets(OWN, false).unwrap();
    let before = sent();
    let launch_ns = host.raw_ns() + 10_000_000;
    let frame = [0xFF; 60];
    assert_eq!(host.hand_over(OWN, &frame, None, launch_ns), Ok(()));
    assert_eq!(sent() - before, 1, "one of a sending");

    host.set_on(OWN, false).unwrap();
    host.remove_qdiscs(OWN).unwrap();
    host.set_on(OWN, true).unwrap();
    let is_of_the_kernel = |qdisc: &Qdisc| qdisc.handle == Qdisc::OF_THE_KERNEL;
    assert!(host.qdiscs(OWN).unwrap().iter().all(is_of_the_kernel));
    assert_eq!((leaves(0), leaves(PRIORITY)), (3, 3), "after");
}
