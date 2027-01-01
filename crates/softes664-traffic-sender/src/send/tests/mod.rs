// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! Sendings on the simulated machine, with the rule that looks at its clocks beside them. Its time passes
//! as it waits, so nothing here takes the time that it tells of.

mod again;
mod counts;
mod cuts;
mod frames;

use std::fmt::Write as _;

use scope_file::traffic::{Frame, Traffic};

use super::*;
use crate::clocks::Keeper;
use crate::count::Reading;
use crate::sim::clock::SimClock;
use crate::sim::{Change, HeldUp, SimHost};

const MS: Duration = Duration::from_millis(1);
/// The time between two looks at the clocks and links.
const LOOK_EVERY: Duration = Duration::from_millis(100);
/// The time from the first turn to the beginning of the files.
const BEGIN: Duration = Duration::from_millis(400);
/// The longest time before its own at which a frame is handed over.
const LEAD: Duration = Duration::from_millis(400);

/// A file of `net` for its port, `tx1` or `tx2`, with a frame at each of `times`, in us.
fn file(net: Net, times: impl IntoIterator<Item = u64>) -> Outgoing {
    let frame = |(place, us): (u32, u64)| {
        let mut bytes = vec![0; 60];
        bytes[0] = if net == Net::A { 0xA } else { 0xB };
        bytes[1..5].copy_from_slice(&place.to_be_bytes());
        Frame {
            t_ns: us * 1_000,
            bytes,
            bad_fcs: false,
        }
    };
    let port = if net == Net::A { "tx1" } else { "tx2" };
    Outgoing {
        port: port.to_owned(),
        file_sha256: port.repeat(20),
        traffic: Traffic {
            net,
            speed_mbps: 100,
            periods: 1,
            tool: "scope-traffic 1".to_owned(),
            table_sha256: [1; 32],
            scenario_sha256: None,
            frames: (0..).zip(times).map(frame).collect(),
        },
    }
}

/// Both files with `count` frames, one every `every` us; those of B 300 us later.
fn both(count: u64, every: u64) -> Vec<Outgoing> {
    let a = (0..count).map(|n| n * every);
    vec![file(Net::A, a.clone()), file(Net::B, a.map(|us| us + 300))]
}

/// What happens to the machine at a time.
type Event = Box<dyn FnOnce(&mut SimHost)>;

/// A port that may send, whose clock is set to the raw one; its card is counted at each [`count`].
fn port_state(host: &mut SimHost, port: &str) -> PortState {
    let raw_ns = host.raw_ns();
    host.port(port).clock = SimClock::new(raw_ns, 0, 2);
    host.port(port).steer(0);
    let mut state = PortState {
        line: Some(Line::default()),
        parts: vec![Part::default()],
        ..PortState::default()
    };
    count(host, port, &mut state, 0);
    state.parts = vec![Part::new(state.parts[0].last)];
    state
}

/// The look with the number `look` finds the link of `port` there.
fn count(host: &mut SimHost, port: &str, state: &mut PortState, look: u64) {
    let now_ns = host.raw_ns();
    state.parts.last_mut().unwrap().last = Reading {
        look,
        before_ns: now_ns,
        after_ns: now_ns,
        sent: host.frames_sent(port).unwrap(),
    };
    state.clock_ns = Some(now_ns);
}

/// A sending on its machine.
struct Rig {
    host: SimHost,
    keeper: Keeper,
    /// The time to the next look.
    to_look: Duration,
    /// The frames have begun, for the keeper.
    begun: bool,
    files: Vec<Outgoing>,
    /// The time since the first turn, of the oscillator.
    passed: Duration,
    /// In the order of their times since the first turn.
    events: Vec<(Duration, Event)>,
    /// When the sending is stopped.
    stop_at: Option<Duration>,
    /// The first wait from this time on takes so much longer.
    stall: Option<(Duration, Duration)>,
    /// The first look from this time on is followed by the next one so much later.
    looks_stall: Option<(Duration, Duration)>,
    /// What each turn takes.
    turn_takes: Duration,
    /// How far from its time a frame may go out: by the noise of the readings, and what the rate of an
    /// oscillator wanders.
    most_off_ns: i64,
    /// How long before its time a frame has to be in the ring, by the clock of the card, which runs at another rate
    /// than the raw one.
    least_ns: i64,
}

/// A sending that is over.
struct Done {
    host: SimHost,
    sent: Vec<SentPort>,
    passed: Duration,
    troubles: Vec<String>,
}

impl Rig {
    /// The ports of `files` are set, their clocks known, and the first turn is `after` a look.
    fn new(files: Vec<Outgoing>, after: Duration) -> Rig {
        let mut host = SimHost::new();
        let ports: Vec<&str> = files.iter().map(|file| &*file.port).collect();
        for port in &ports {
            host.port(port).set_for_sending();
            host.port(port).wire.counted = 1_000;
        }
        let mut rig = Rig {
            keeper: Keeper::new(&ports),
            host,
            to_look: Duration::ZERO,
            begun: false,
            files,
            passed: Duration::ZERO,
            events: Vec::new(),
            stop_at: None,
            stall: None,
            looks_stall: None,
            turn_takes: Duration::ZERO,
            most_off_ns: 2_000,
            least_ns: LEAST_AHEAD_NS - 2_000,
        };
        while !rig.keeper.state().is_right {
            rig.look();
            rig.host.wait(LOOK_EVERY);
        }
        rig.look();
        rig.begun = true;
        rig.pass(after);
        rig.passed = Duration::ZERO;
        rig.host.changes.clear();
        rig
    }

    fn at(mut self, at: Duration, event: impl FnOnce(&mut SimHost) + 'static) -> Rig {
        self.events.push((at, Box::new(event)));
        self.events.sort_by_key(|(at, _)| *at);
        self
    }

    /// The keeper looks.
    fn look(&mut self) {
        let before_ns = self.host.system.raw_ns();
        let seen = self.keeper.look(&mut self.host);
        self.keeper.judge(seen, self.begun);
        let took_ns = self.host.system.raw_ns() - before_ns;
        self.to_look = LOOK_EVERY;
        if let Some((_, longer)) = self.looks_stall.take_if(|(at, _)| *at <= self.passed) {
            self.to_look += longer;
        }
        self.passed += Duration::from_nanos(took_ns.unsigned_abs());
    }

    /// `time` passes, a ms at a time at most.
    fn pass(&mut self, time: Duration) {
        let end = self.passed + time;
        while self.passed < end {
            let step = MS.min(end.saturating_sub(self.passed)).min(self.to_look);
            self.host.wait(step);
            self.has_passed(step);
        }
    }

    /// `time` has passed on the machine: what was to happen in it does so.
    fn has_passed(&mut self, time: Duration) {
        self.passed += time;
        self.to_look = self.to_look.saturating_sub(time);
        while self
            .events
            .first()
            .is_some_and(|(at, _)| *at <= self.passed)
        {
            self.events.remove(0).1(&mut self.host);
        }
        if self.to_look.is_zero() {
            self.look();
        }
    }

    /// The sending from its first turn to its end. Every frame that went out did so at its time.
    fn run(mut self) -> Done {
        let state = self.keeper.state();
        let mut sending = Sending::prepare(self.files.clone(), &mut self.host).unwrap();
        sending.begin(&state);
        let began_ns = self.host.raw_ns() + BEGIN_AFTER_NS;
        loop {
            let look = Look {
                stop: self.stop_at.is_some_and(|at| at <= self.passed),
                state: self.keeper.state(),
            };
            let before_ns = self.host.system.raw_ns();
            let wait = sending.turn(&look, &mut self.host);
            let inside_ns = self.host.system.raw_ns() - before_ns;
            self.has_passed(Duration::from_nanos(inside_ns.unsigned_abs()));
            let Some(mut wait) = wait else {
                break;
            };
            assert!(wait <= LONGEST_WAIT);
            if let Some((_, longer)) = self.stall.take_if(|(at, _)| *at <= self.passed + wait) {
                wait += longer;
            }
            wait += self.turn_takes;
            self.pass(wait);
            assert!(self.passed < Duration::from_secs(310), "it does not end");
        }
        assert_eq!(sending.begin_ns(), began_ns);
        assert!(sending.turn(&Look::default(), &mut self.host).is_none());
        for file in &self.files {
            assert_in_time(file, &mut self.host, self.least_ns);
            assert_right(file, &mut self.host, began_ns, self.most_off_ns);
        }
        Done {
            host: self.host,
            passed: self.passed,
            troubles: sending.troubles(),
            sent: sending.into_sent(),
        }
    }
}

/// Each frame of `file` that was handed over was in the ring at least `least_ns` before its time, and no sooner than
/// the lead.
#[track_caller]
fn assert_in_time(file: &Outgoing, host: &mut SimHost, least_ns: i64) {
    for before_ns in &host.port(&file.port).wire.taken {
        assert!(
            (least_ns..=LEAD_NS + LEAD_NS / 20_000).contains(before_ns),
            "{before_ns}"
        );
    }
}

/// Each frame of `file` that went out is that of the file, once, in order and at its time, by the raw clock from
/// `begin_ns` on.
#[track_caller]
fn assert_right(file: &Outgoing, host: &mut SimHost, begin_ns: i64, most_off_ns: i64) {
    let wire = &host.port(&file.port).wire;
    let mut frames = file.traffic.frames.iter();
    for out in &wire.out {
        let is_it = |frame: &&Frame| out.bytes.starts_with(&frame.bytes);
        let frame = frames.find(is_it).expect("in order");
        let mut bytes = frame.bytes.clone();
        if frame.bad_fcs {
            bytes.extend(wrong_fcs(&frame.bytes));
        }
        assert_eq!(out.bytes, bytes);
        // One from before a cut would be so by seconds.
        let late_ns = out.left_ns - begin_ns - i64::try_from(frame.t_ns).unwrap();
        assert!(late_ns.abs() < most_off_ns, "{late_ns} ns late");
    }
}

impl Done {
    /// What is said of each network, as `send` writes it.
    fn lines(&self) -> Vec<String> {
        let line = |port: &SentPort| {
            let faults: Vec<_> = port.faults.iter().map(Fault::to_string).collect();
            let sent = port
                .sent
                .map_or("unknown".to_owned(), |sent| sent.to_string());
            let mut line = format!("{:?} {sent} of {}", port.network, port.frames);
            if !faults.is_empty() {
                let _ = write!(line, " {}", faults.join(","));
            }
            if let Some(first) = port.first {
                let _ = write!(line, " first={first}");
            }
            if let Some(again) = port.again {
                let _ = write!(line, " again={again}");
            }
            line
        };
        self.sent.iter().map(line).collect()
    }

    /// The places of the frames that went out of `port`.
    fn out(&self, port: &str) -> Vec<u32> {
        let mut host = self.host.clone();
        let place = |out: &crate::sim::wire::Out| {
            u32::from_be_bytes(*out.bytes[1..].first_chunk().unwrap())
        };
        host.port(port).wire.out.iter().map(place).collect()
    }

    /// The least time by which a frame of each network was with its card before its launch time, in us.
    fn least_ahead_us(&self) -> Vec<Option<i64>> {
        self.sent.iter().map(|port| port.least_ahead_us).collect()
    }

    /// How often a frame was handed over to `port`, also in vain.
    fn tries(&self, port: &str) -> usize {
        self.host.clone().port(port).wire.handed.len()
    }

    /// How often the card of `port` was restarted by the program.
    fn restarts(&self, port: &str) -> usize {
        let of_port =
            |(name, change): &&(String, Change)| name == port && *change == Change::Restart;
        self.host.changes.iter().filter(of_port).count()
    }

    /// Nothing of the machine was changed.
    #[track_caller]
    fn assert_nothing_set(&self) {
        assert_eq!(self.host.changes, []);
    }
}
