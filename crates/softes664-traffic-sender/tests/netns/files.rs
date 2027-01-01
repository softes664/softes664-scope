// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! Two small files sent over the pair, a file from each end, and what arrives at the other one.

use std::collections::BTreeSet;
use std::fs::File;
use std::io::{ErrorKind, Read as _};
use std::time::Duration;

use scope_core::frame::Net;
use scope_file::traffic::{self, Frame, Traffic};
use softes664_traffic_sender::clocks::card::Line;
use softes664_traffic_sender::clocks::{PortState, State};
use softes664_traffic_sender::count::{Part, Reading};
use softes664_traffic_sender::host::Host as _;
use softes664_traffic_sender::proto::{Fault, SentPort};
use softes664_traffic_sender::send::{Look, Outgoing, Sending};
use softes664_traffic_sender::sys::Linux;

use crate::calls::listen;
use crate::{OWN, PEER};

/// The frames of each file, one a ms, but [`PAUSE_MS`] behind the one with a wrong FCS.
const COUNT: usize = 300;
/// The frame of B with a wrong FCS, by its place.
const WRONG: usize = 50;
/// A port without a card refuses that frame until its time, which holds up those behind it: for so long the thread
/// may be held up then before the next one is late.
const PAUSE_MS: usize = 100;

/// The `EtherType` of the frames of `net`, one of those for experiments.
fn kind(net: Net) -> u16 {
    if net == Net::A { 0x88B5 } else { 0x88B6 }
}

/// A frame of `net` that differs from every other one, in its length too.
pub fn frame(net: Net, place: usize) -> Vec<u8> {
    let mut bytes = vec![0xFF; 6];
    bytes.extend([2, 0, 0, 0, 0, 1]);
    bytes.extend(kind(net).to_be_bytes());
    bytes.extend(u32::try_from(place).unwrap().to_be_bytes());
    let length = 60 + place * 97 % 1455;
    bytes.extend((bytes.len()..length).map(|at| (at + place) as u8));
    bytes
}

/// The time of the frame at `place` in its file.
fn t_ns(place: usize) -> i64 {
    let ms = place + if place > WRONG { PAUSE_MS } else { 0 };
    i64::try_from(ms).unwrap() * 1_000_000
}

/// The file of `net`, written and read again.
fn file(net: Net) -> Outgoing {
    let frames = (0..COUNT).map(|place| Frame {
        t_ns: t_ns(place).unsigned_abs(),
        bytes: frame(net, place),
        bad_fcs: net == Net::B && place == WRONG,
    });
    let traffic = Traffic {
        net,
        speed_mbps: 100,
        periods: 1,
        tool: "scope-traffic 1".to_owned(),
        table_sha256: [1; 32],
        scenario_sha256: None,
        frames: frames.collect(),
    };
    Outgoing {
        port: if net == Net::A { OWN } else { PEER }.to_owned(),
        file_sha256: "0".repeat(64),
        traffic: traffic::read(&traffic::write(&traffic).unwrap()).unwrap(),
    }
}

/// One end of the pair, which hears the frames of one network.
pub struct Listener {
    socket: File,
    pub heard: Vec<Vec<u8>>,
}

impl Listener {
    /// Hears the frames of `net` on the interface `name`.
    pub fn new(host: &mut Linux, name: &str, net: Net) -> Listener {
        let index = host.index(name).unwrap().unwrap();
        Listener {
            socket: listen(index, kind(net)),
            heard: Vec::new(),
        }
    }

    /// Takes what has arrived.
    pub fn hear(&mut self) {
        let mut bytes = [0; 2048];
        loop {
            match self.socket.read(&mut bytes) {
                Ok(length) => self.heard.push(bytes[..length].to_vec()),
                Err(error) if error.kind() == ErrorKind::WouldBlock => return,
                Err(error) => panic!("read of a frame: {error}"),
            }
        }
    }

    /// The places of the frames of `net` that it has heard, each of which is whole.
    fn places(&self, net: Net) -> Vec<usize> {
        let place = |bytes: &Vec<u8>| {
            let place = u32::from_be_bytes(*bytes[14..].first_chunk().unwrap());
            let place = usize::try_from(place).unwrap();
            assert_eq!(*bytes, frame(net, place));
            place
        };
        self.heard.iter().map(place).collect()
    }
}

/// What `port` has sent now, at the look with the number `look`.
fn reading(host: &mut Linux, port: &str, look: u64) -> Reading {
    let before_ns = host.raw_ns();
    Reading {
        look,
        before_ns,
        sent: host.frames_sent(port).unwrap(),
        after_ns: host.raw_ns(),
    }
}

/// What is said of a network, and the places of its frames that have arrived.
type Arrived = (SentPort, Vec<usize>);

/// Sends both files, on ports whose links are said to be well. The thread stands still for `stall`, if any, once
/// 100 frames of A were handed over. Gives what has become of each network, and by the time of the files the
/// beginning and the end of each turn that handed over a frame of A, and behind them those of the last turn.
fn send(host: &mut Linux, mut stall: Option<Duration>) -> ([Arrived; 2], Vec<[i64; 2]>) {
    let mut ears =
        [(PEER, Net::A), (OWN, Net::B)].map(|(name, net)| Listener::new(host, name, net));
    let ports = [OWN, PEER].map(|name| PortState {
        // It has no clock, and nothing heeds the times: that of the machine does for it.
        line: Some(Line::default()),
        parts: vec![Part::new(reading(host, name, 0))],
        ..PortState::default()
    });
    let mut look = Look {
        stop: false,
        state: State {
            ports: ports.into(),
            ..State::default()
        },
    };
    let files = vec![file(Net::A), file(Net::B)];
    let mut sending = Sending::prepare(files, host).unwrap();
    sending.begin(&look.state);
    let sent_before = host.frames_sent(OWN).unwrap();
    let mut handed = Vec::new();
    let mut turns = 0;
    loop {
        let from_ns = host.raw_ns();
        let more = sending.turn(&look, host);
        let turn = [from_ns, host.raw_ns()];
        // A turn hands over one frame at most, and this port counts it in the call.
        let is_handed = host.frames_sent(OWN).unwrap() - sent_before > handed.len() as u64;
        if is_handed || more.is_none() {
            handed.push(turn);
        }
        let Some(time) = more else { break };
        host.wait(time);
        if let Some(stall) = stall.take_if(|_| handed.len() == 100) {
            host.wait(stall);
        }
        ears.iter_mut().for_each(Listener::hear);
        look.state.looks += 1;
        // The frames leave when they are handed over, not at their times: the count is right only behind them all.
        if host.raw_ns() > sending.begin_ns() + t_ns(COUNT - 1) {
            for (port, name) in look.state.ports.iter_mut().zip([OWN, PEER]) {
                port.parts[0].last = reading(host, name, look.state.looks);
                // It has none.
                port.clock_ns = Some(port.parts[0].last.after_ns);
            }
        }
        turns += 1;
        assert!(turns < 100_000, "it does not end");
    }
    ears.iter_mut().for_each(Listener::hear);
    let begin_ns = sending.begin_ns();
    let by_the_files = |turn: [i64; 2]| turn.map(|at_ns| at_ns - begin_ns);
    let handed = handed.into_iter().map(by_the_files).collect();
    let sent = <[SentPort; 2]>::try_from(sending.into_sent()).unwrap();
    let [a, b] = sent;
    let [of_a, of_b] = ears;
    let arrived = [(a, of_a.places(Net::A)), (b, of_b.places(Net::B))];
    (arrived, handed)
}

/// Everything arrives, in its order, but the frame with a wrong FCS: a port without a card does not take
/// it, and it is named.
pub fn assert_both_arrive(host: &mut Linux) {
    let ([(a, of_a), (b, of_b)], _) = send(host, None);
    assert_eq!(of_a, (0..COUNT).collect::<Vec<_>>());
    assert_eq!((a.sent, &a.faults, a.first), (Some(300), &[].into(), None));
    let but_one = (0..COUNT).filter(|place| *place != WRONG);
    assert_eq!(of_b, but_one.collect::<Vec<_>>());
    let late = BTreeSet::from([Fault::Late]);
    let first = b.first.map(|first| first.get() as usize);
    assert_eq!(
        (b.sent, b.faults, first),
        (Some(299), late, Some(WRONG + 1))
    );
}

/// The frames that have less than 1 ms left when their turn comes are left out, no others, and the first is named.
/// Which ones that are, the times of the turns tell: the machine can hold the thread up once more, at any place.
pub fn assert_late_ones_are_named(host: &mut Linux) {
    let ([(a, of_a), _], handed) = send(host, Some(Duration::from_millis(480)));
    let missing: Vec<usize> = (0..COUNT).filter(|place| !of_a.contains(place)).collect();
    assert!(of_a.is_sorted() && of_a.len() + missing.len() == COUNT);
    assert_eq!(handed.len(), of_a.len() + 1);
    for (place, [from_ns, _]) in of_a.iter().zip(&handed) {
        assert!(t_ns(*place) >= from_ns + 1_000_000, "{place} is too late");
    }
    // Its turn was over at the latest with that of the next one that was handed over.
    let was_late = |place: usize| {
        let [_, to_ns] = handed[of_a.partition_point(|at| *at < place)];
        t_ns(place) < to_ns + 1_000_000
    };
    for place in &missing {
        assert!(was_late(*place), "{place} had time");
    }
    // One that was held up on its way arrives, and is late as well.
    let first = a.first.expect("one is late").get() as usize - 1;
    assert!(first <= missing[0] && was_late(first), "{first} is named");
    assert_eq!(
        (a.sent, a.faults),
        (Some(of_a.len() as u64), [Fault::Late].into())
    );
}
