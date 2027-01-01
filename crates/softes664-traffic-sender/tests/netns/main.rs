// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! What the sender asks of a real kernel, on one end of a veth pair in a network namespace of its own.
//!
//! `tools/test-traffic-netns.sh` makes the namespace and runs the groups, a module each. An
//! interface or a qdisc of a kind that the kernel does not have loaded would make it load a module,
//! for the whole machine: the script looks for that first, and each test ends at once when it was
//! not started by the script for its group.
#![cfg(target_os = "linux")]

mod calls;
mod files;
mod port;
mod qdisc;
mod send;
mod socket;

use std::fs;
use std::path::PathBuf;
use std::process::Command;

use softes664_traffic_sender::sys::Linux;

/// The interface that sends.
const OWN: &str = "tx0";
/// The other end of its cable.
const PEER: &str = "tx1";

/// Ends the test unless the script runs `group` in a namespace that it made.
fn assert_started_by_the_script(group: &str) {
    let named = std::env::var("TRAFFIC_NETNS_GROUP").unwrap_or_default();
    assert_eq!(named, group, "run by tools/test-traffic-netns.sh alone");
    let outside = std::env::var("TRAFFIC_OUTSIDE_NETNS").expect("the namespace of the script");
    let own = fs::read_link("/proc/self/ns/net").expect("read of /proc/self/ns/net");
    assert_ne!(own.to_string_lossy(), outside, "not in a namespace");
}

/// Runs `ip` with `arguments`, none of which holds a blank; it has to work.
fn ip(arguments: &str) {
    let output = Command::new("ip")
        .args(arguments.split(' '))
        .output()
        .expect("start of ip");
    let said = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "ip {arguments}: {said}");
}

/// The two interfaces of a cable with two queues each, both up. Without an IPv6 address the kernel
/// sends nothing by itself.
struct Pair;

impl Pair {
    /// The pair for a test of `group`, and the system as the sender sees it.
    fn new(group: &str) -> (Pair, Linux) {
        assert_started_by_the_script(group);
        let queues = "numtxqueues 2 numrxqueues 2";
        ip(&format!(
            "link add {OWN} {queues} type veth peer name {PEER} {queues}"
        ));
        let pair = Pair;
        for name in [OWN, PEER] {
            if fs::exists("/proc/net/if_inet6").unwrap_or(false) {
                ip(&format!("link set {name} addrgenmode none"));
            }
            ip(&format!("link set {name} up"));
        }
        (pair, Linux::without_cards(PathBuf::new()))
    }
}

impl Drop for Pair {
    /// Removes the pair for the next test. The namespace takes with it what is left.
    fn drop(&mut self) {
        let _ = Command::new("ip").args(["link", "del", OWN]).output();
    }
}
