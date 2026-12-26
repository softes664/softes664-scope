// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The recorder on a real kernel: its system layer `sys::Linux`, whole recordings and the program
//! itself, on one end of a veth pair in a network namespace of its own.
//!
//! `tools/test-recorder-netns.sh` makes the namespace and runs the groups, one after the other:
//! `socket`, `files` and `recording` (need the `/sys` of the namespace), `refusal` and `change`
//! (need the superuser of the host). A plain `cargo test` leaves them out, and each test ends at
//! once when it finds itself in the namespace it was started from.
#![cfg(target_os = "linux")]

mod calls;
#[path = "../common/mod.rs"]
mod common;
mod files;
mod recording;
mod socket;
mod steering;

use std::fs;
use std::thread;
use std::time::{Duration, Instant};

use softes664_capture_agent::ends::OsError;
use softes664_capture_agent::pcapng::Tag;
use softes664_capture_agent::request::Mode;
use softes664_capture_agent::sys::{Linux, StopRequest};
use softes664_capture_agent::system::{Stamp, System};

/// The interface that records.
const OWN: &str = "cap0";
/// The other end of its cable.
const PEER: &str = "cap1";
/// How long the frames sent may take to arrive.
const ARRIVAL: Duration = Duration::from_secs(5);
/// How long the kernel gets for what must not happen: a frame that arrives all the same.
const NOTHING: Duration = Duration::from_millis(100);
/// The type of the frames of these tests (IEEE 802 local experimental).
const ETHER_TYPE: [u8; 2] = [0x88, 0xB5];
/// The bytes of a frame before its number.
const HEAD_BYTES: usize = 14;

/// Ends the test when it runs outside the namespace that the script made for it.
#[expect(
    clippy::disallowed_methods,
    reason = "the script names the namespace it was started in"
)]
fn assert_own_namespace() {
    let outside = std::env::var("RECORDER_OUTSIDE_NETNS")
        .expect("run by tools/test-recorder-netns.sh, which sets RECORDER_OUTSIDE_NETNS");
    let own = fs::read_link("/proc/self/ns/net").expect("read of /proc/self/ns/net");
    assert_ne!(
        own.to_string_lossy(),
        outside,
        "these tests change interfaces: expected a network namespace of their own"
    );
}

/// Runs `ip` with `arguments`, which has to work.
fn ip(arguments: &str) {
    run_program("ip", arguments);
}

/// Runs `program` with `arguments`, none of which holds a blank; it has to work.
#[expect(
    clippy::disallowed_types,
    reason = "the tests make their interfaces and storages with ip(8) and mount(8)"
)]
fn run_program(program: &str, arguments: &str) {
    let output = std::process::Command::new(program)
        .args(arguments.split_whitespace())
        .output()
        .unwrap_or_else(|error| panic!("start of {program}: {error}"));
    assert!(
        output.status.success(),
        "{program} {arguments}: expected status 0, got {}: {}",
        output.status,
        String::from_utf8_lossy(&output.stderr)
    );
}

/// The two interfaces of a cable, both up and silent: without an IPv6 address the kernel sends
/// nothing by itself.
struct Pair;

impl Pair {
    fn new() -> Pair {
        Pair::with("")
    }

    /// The pair with more `options` of `ip link add` for the interface that records.
    fn with(options: &str) -> Pair {
        assert_own_namespace();
        ip(&format!(
            "link add {OWN} {options} type veth peer name {PEER}"
        ));
        let has_ipv6 = fs::exists("/proc/net/if_inet6").unwrap_or(false);
        for name in [OWN, PEER] {
            if has_ipv6 {
                ip(&format!("link set {name} addrgenmode none"));
            }
            ip(&format!("link set {name} up"));
        }
        Pair
    }
}

impl Drop for Pair {
    /// Removes the pair for the next test, whose `ip link add` fails where this did not work. The
    /// namespace takes with it what is left.
    #[expect(
        clippy::disallowed_types,
        reason = "the tests make their interfaces with ip(8)"
    )]
    fn drop(&mut self) {
        let _ = std::process::Command::new("ip")
            .args(["link", "del", OWN])
            .output();
    }
}

/// `answer`, which has to be no error.
fn worked<T>(what: &str, answer: Result<T, OsError>) -> T {
    match answer {
        Ok(value) => value,
        Err(error) => panic!("{what}: expected no error, got: {error}"),
    }
}

/// Asserts that `answer` is the error `errno` of the system.
fn assert_errno<T: std::fmt::Debug>(what: &str, answer: Result<T, OsError>, errno: i32) {
    let expected = std::io::Error::from_raw_os_error(errno).to_string();
    match answer {
        Err(error) => assert_eq!(error.why, expected, "{what}: {error}"),
        Ok(value) => panic!("{what}: expected {expected:?}, got the answer {value:?}"),
    }
}

/// The system for the interface that records.
fn system() -> Linux {
    let stop = worked("watch for the stop", StopRequest::watch());
    let mut system = worked("open the system", Linux::new(OWN, stop));
    // It gives the socket the index of the interface.
    worked("state", system.link_state());
    system
}

/// The socket set up in the order of a recording, not yet bound.
fn unbound(mode: Mode) -> Linux {
    let mut system = system();
    worked("socket", system.open_socket());
    worked("promiscuous mode", system.ask_promiscuous());
    worked("stamps", system.ask_stamps(mode));
    worked("ring", system.make_ring());
    let ignores = worked("ignore outgoing", system.ignore_outgoing());
    assert!(
        ignores,
        "PACKET_IGNORE_OUTGOING read back: expected 1, got 0"
    );
    system
}

/// The socket as [`unbound`] has it, bound; in mode host the kernel stamps by now.
fn bound(mode: Mode) -> Linux {
    let mut system = unbound(mode);
    if mode == Mode::Host {
        system.sleep_ns(100_000_000);
    }
    worked("bind", system.bind());
    system
}

/// The frame `number` with `bytes` bytes, every byte behind the number of its own place.
fn frame(number: u32, bytes: usize) -> Vec<u8> {
    let mut frame = vec![0x03, 0, 0, 0, 0, 0x11, 0x02, 0, 0, 0, 0, 0x20];
    frame.extend(ETHER_TYPE);
    frame.extend(number.to_be_bytes());
    let head = u8::try_from(frame.len()).unwrap();
    frame.extend(
        (head..=u8::MAX)
            .chain(0..head)
            .cycle()
            .take(bytes - frame.len()),
    );
    assert_eq!(frame.len(), bytes);
    frame
}

/// A frame received, copied out of its slot.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Got {
    data: Vec<u8>,
    wire_bytes: usize,
    tag: Option<Tag>,
    stamp: Stamp,
}

impl Got {
    /// Its number, `None` for a frame that is not of these tests.
    fn number(&self) -> Option<u32> {
        let number = self.data.get(HEAD_BYTES..)?.first_chunk()?;
        (self.data[12..HEAD_BYTES] == ETHER_TYPE).then(|| u32::from_be_bytes(*number))
    }
}

/// Takes and releases what waits in the ring.
fn take(system: &mut Linux) -> Vec<Got> {
    let ready = system.ready();
    let got = (0..ready)
        .map(|i| {
            let frame = worked("frame", system.frame(i));
            Got {
                data: frame.data.to_vec(),
                wire_bytes: usize::try_from(frame.wire_bytes).unwrap(),
                tag: frame.tag,
                stamp: frame.stamp,
            }
        })
        .collect();
    system.release(ready);
    got
}

/// Waits for `count` frames and takes them, by the calls of a recording.
fn receive(system: &mut Linux, count: usize) -> Vec<Got> {
    let begin = Instant::now();
    let mut got = Vec::new();
    while got.len() < count {
        assert!(
            begin.elapsed() < ARRIVAL,
            "expected {count} frames within {ARRIVAL:?}, got {}: {:?}; drops {:?}, socket {:?}",
            got.len(),
            got.iter().map(Got::number).collect::<Vec<_>>(),
            system.drops(),
            system.socket_error()
        );
        worked("wait", system.wait(4));
        got.extend(take(system));
    }
    got
}

/// Asserts that no frame arrives.
fn assert_nothing(system: &mut Linux, why: &str) {
    thread::sleep(NOTHING);
    let got = take(system);
    assert!(
        got.is_empty(),
        "{why}: expected no frame, got {} frames, the first {:?}",
        got.len(),
        got.first()
    );
}
