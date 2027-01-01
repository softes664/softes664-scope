// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! Every ground on the simulated machine: what is named, and that the machine is as it was.

mod files;

use super::*;
use crate::kernel::Part;
use crate::sim::{SENDING_QDISCS, SimHost, Unread, os_error};

const CONFIG: &str = "\
card=8086:1521 mode=adapter stamp_acc_ns=2000 timebase_ppb=5000 evidence=test
card=8086:1533 send=launchtime evidence=test
card=8086:1521 send=none evidence=test
";

fn installed() -> Vec<String> {
    ["tx1", "tx2"].map(str::to_owned).to_vec()
}

/// Looks at `host` for a request; nothing of it may be changed. Its time may have passed.
fn look_with(speed_mbps: u32, ports: &[&str], config: &str, host: &SimHost) -> Result<(), Refusal> {
    let config = Config::decode(config.as_bytes()).unwrap();
    let mut looked_at = host.clone();
    let asked = Asked { speed_mbps, ports };
    let found = look(asked, &installed(), &config, &mut looked_at);
    assert_eq!(looked_at.changes, host.changes);
    assert_eq!(looked_at.later(), host.later());
    found
}

/// Looks for both ports at 100 Mb/s on a machine that `change` has changed.
fn look_at(change: impl FnOnce(&mut SimHost)) -> Result<(), Refusal> {
    let mut host = SimHost::new();
    change(&mut host);
    look_with(100, &["tx1", "tx2"], CONFIG, &host)
}

/// Asserts that a machine that `change` has changed is refused because of its port `tx2`.
#[track_caller]
fn assert_refused(change: impl FnOnce(&mut SimHost), why: PortRefusal) {
    let port = "tx2".to_owned();
    assert_eq!(look_at(change), Err(Refusal::Port { port, why }));
}

fn card(device: u16) -> PciIds {
    PciIds {
        vendor: 0x8086,
        device,
    }
}

#[test]
fn a_machine_with_nothing_in_the_way_is_taken() {
    assert_eq!(look_at(|_| ()), Ok(()));
    let host = SimHost::new();
    for port in ["tx1", "tx2"] {
        for speed in SPEEDS_MBPS {
            assert_eq!(look_with(speed, &[port], CONFIG, &host), Ok(()));
        }
    }
}

/// What looks like a ground and is none.
#[test]
fn a_port_in_ordinary_use_is_taken() {
    let taken = look_at(|host| {
        host.sockets = vec![
            // Of every frame on another port, and of one protocol on this one and on all.
            PacketSocket {
                protocol: PacketSocket::ALL,
                interface: 9,
            },
            PacketSocket {
                protocol: 0x88CC,
                interface: 3,
            },
            PacketSocket {
                protocol: 0x88CC,
                interface: 0,
            },
        ];
        host.port("rx1").recorded = true;
        // Without a link, but its speed is negotiated.
        host.port("tx2").unplug();
        host.port("tx1").fix_speed(100);
        host.port("tx2").set_queues(QUEUES_NEEDED, 1);
    });
    assert_eq!(taken, Ok(()));
}

#[test]
fn another_speed_is_refused() {
    for speed in [0, 1, 99, 1000, u32::MAX] {
        let found = look_with(speed, &["tx1"], CONFIG, &SimHost::new());
        assert_eq!(found, Err(Refusal::Speed(speed)));
    }
}

#[test]
fn no_port_and_three_ports_are_refused() {
    for ports in [&[][..], &["tx1", "tx2", "rx1"]] {
        let found = look_with(100, ports, CONFIG, &SimHost::new());
        assert_eq!(found, Err(Refusal::PortCount(ports.len())));
    }
}

#[test]
fn a_port_named_twice_is_refused() {
    let found = look_with(100, &["tx1", "tx1"], CONFIG, &SimHost::new());
    assert_eq!(found, Err(Refusal::Twice("tx1".to_owned())));
}

/// Also one that is there and whose card could send.
#[test]
fn a_port_the_installation_does_not_name_is_refused() {
    for port in ["rx1", "../tx1", ""] {
        let found = look_with(100, &["tx1", port], CONFIG, &SimHost::new());
        let why = PortRefusal::NotInstalled(installed());
        let port = port.to_owned();
        assert_eq!(found, Err(Refusal::Port { port, why }));
    }
}

#[test]
fn a_port_that_is_not_there_is_refused() {
    assert_refused(|host| host.port("tx2").index = None, PortRefusal::Absent);
}

#[test]
fn a_port_without_a_card_is_refused() {
    assert_refused(|host| host.port("tx2").card = None, PortRefusal::NoCard);
}

/// A line for recording alone does not do.
#[test]
fn a_card_without_a_line_for_sending_is_refused() {
    let no_line = PortRefusal::NoLine(card(0x150E));
    assert_refused(|host| host.port("tx2").card = Some(card(0x150E)), no_line);
    let recording = "card=8086:1533 mode=adapter stamp_acc_ns=1 timebase_ppb=1 evidence=test\n";
    for config in [recording, ""] {
        let found = look_with(100, &["tx1"], config, &SimHost::new());
        let port = "tx1".to_owned();
        let why = PortRefusal::NoLine(card(0x1533));
        assert_eq!(found, Err(Refusal::Port { port, why }));
    }
}

#[test]
fn a_card_that_cannot_send_at_given_times_is_refused() {
    let cannot = PortRefusal::CannotSend(card(0x1521));
    assert_refused(|host| host.port("tx2").card = Some(card(0x1521)), cannot);
}

#[test]
fn a_port_that_may_go_to_sleep_is_refused() {
    assert_refused(
        |host| host.port("tx2").may_sleep = true,
        PortRefusal::MaySleep,
    );
}

#[test]
fn a_port_the_agent_may_be_recording_on_is_refused() {
    assert_refused(
        |host| host.port("tx2").recorded = true,
        PortRefusal::Recorded,
    );
}

/// Bound to this port, whose index is 3.
#[test]
fn a_port_whose_frames_another_program_takes_is_refused() {
    let socket = PacketSocket {
        protocol: PacketSocket::ALL,
        interface: 3,
    };
    assert_refused(|host| host.sockets = vec![socket], PortRefusal::Watched);
}

/// Bound to none it takes the frames of every port, so the first one is named.
#[test]
fn a_program_that_takes_the_frames_of_all_ports_refuses() {
    let found = look_at(|host| {
        host.sockets = vec![PacketSocket {
            protocol: PacketSocket::ALL,
            interface: 0,
        }];
    });
    let port = "tx1".to_owned();
    let why = PortRefusal::Watched;
    assert_eq!(found, Err(Refusal::Port { port, why }));
}

/// The first of its qdiscs that is not of the kernel is named.
#[test]
fn a_port_with_a_qdisc_that_somebody_has_set_is_refused() {
    let qdisc = |kind: &str, handle: &str| Qdisc {
        kind: kind.to_owned(),
        handle: handle.to_owned(),
    };
    let some =
        "qdisc mq 0: root \nqdisc fq 8001: parent :1 limit 10000p \nqdisc etf 9: parent :2 \n";
    let on_several_lines = SENDING_QDISCS.replace("100:", "8009:");
    for (text, set) in [
        (some, qdisc("fq", "8001:")),
        (&*on_several_lines, qdisc("mqprio", "8009:")),
    ] {
        assert_refused(
            |host| text.clone_into(&mut host.port("tx2").qdiscs),
            PortRefusal::OtherQdisc(set),
        );
    }
}

#[test]
fn a_card_with_too_few_queues_is_refused() {
    let too_few = PortRefusal::TooFewQueues(1);
    assert_refused(|host| host.port("tx2").set_queues(1, 1), too_few);
}

#[test]
fn a_fixed_speed_that_is_not_told_is_refused() {
    let without_link = |host: &mut SimHost| {
        host.port("tx2").fix_speed(100);
        host.port("tx2").unplug();
    };
    assert_refused(without_link, PortRefusal::SpeedNotTold);
    let off = |host: &mut SimHost| {
        host.port("tx2").fix_speed(100);
        host.port("tx2").on = false;
    };
    assert_refused(off, PortRefusal::SwitchedOff);
}

/// As right after the sending before: its put-back does not wait for the link.
#[test]
fn a_fixed_speed_is_waited_for_until_the_link_is_back() {
    let taken = look_at(|host| {
        host.port("tx2").fix_speed(100);
        host.restart("tx2");
        assert_eq!(host.has_link("tx2"), Ok(false));
    });
    assert_eq!(taken, Ok(()));
}

#[test]
fn what_cannot_be_read_of_a_port_refuses() {
    for unread in [
        Unread::Index,
        Unread::Card,
        Unread::MaySleep,
        Unread::IsRecorded,
        Unread::Qdiscs,
        Unread::Ethtool(Part::Channels),
        Unread::Ethtool(Part::Link),
        Unread::Count,
    ] {
        assert_refused(
            |host| host.port("tx2").unread = Some(unread),
            PortRefusal::Unread(os_error()),
        );
    }
}

#[test]
fn sockets_that_cannot_be_read_refuse() {
    let found = look_at(|host| host.sockets_unread = true);
    assert_eq!(found, Err(Refusal::SocketsUnread(os_error())));
}

#[test]
fn a_program_without_a_real_time_priority_is_refused() {
    let found = look_at(|host| host.real_time = false);
    assert_eq!(found, Err(Refusal::NoRealTime(os_error())));
}

#[test]
fn a_program_that_cannot_lock_its_memory_is_refused() {
    let found = look_at(|host| host.may_lock = false);
    assert_eq!(found, Err(Refusal::MemoryNotLocked(os_error())));
}

/// A person who reads the cause knows the port and the thing.
#[test]
fn a_cause_names_its_port() {
    let cause = |why| {
        let port = "tx2".to_owned();
        Refusal::Port { port, why }.to_string()
    };
    for (cause, words) in [
        (
            cause(PortRefusal::NotInstalled(installed())),
            ["tx2", "tx1 and tx2"],
        ),
        (
            cause(PortRefusal::NoLine(card(0x1533))),
            ["tx2", "8086:1533"],
        ),
        (
            cause(PortRefusal::CannotSend(card(0x1521))),
            ["tx2", "8086:1521"],
        ),
        (cause(PortRefusal::Unread(os_error())), ["tx2", "FILE"]),
        (cause(PortRefusal::NotTaken("EEE")), ["tx2", "EEE"]),
        (cause(PortRefusal::NoLink(10)), ["tx2", "10 Mb/s"]),
        (
            Refusal::NotPutBack(vec!["port tx1: speed".to_owned()]).to_string(),
            ["put back", "port tx1: speed"],
        ),
        (Refusal::Speed(1000).to_string(), ["1000", "10 or 100"]),
    ] {
        for word in words {
            assert!(cause.contains(word), "{word:?}: {cause}");
        }
    }
}
