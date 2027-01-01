// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The simulated machine of the tests: two ports to send on, `tx1` and `tx2`, a third, `rx1`, and the
//! packet sockets of its programs. A test changes it beforehand and compares its ports afterwards.
//!
//! A port behaves as one of igb does. Switched on it restarts: its clock is set to the system time and loses its
//! rate, though the kernel still tells the old one, its ring is emptied, and the kernel learns how many
//! queues it has. Every setting of ethtool restarts a port that is on at once, and a qdisc with launch
//! times does so a little later. The link comes some time after the restart, and only with it the speed
//! is told. When the link goes, the driver sees it some ms later, and restarts the card if frames are in
//! its ring. While a card restarts, whatever wants the lock of the network settings waits, for any port.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::Duration;

use softes664_capture_agent::ends::OsError;
use softes664_capture_agent::system::PciIds;

use crate::host::{ClockReading, Host, PacketSocket, Qdisc};
use crate::kernel::{self, Part};

pub(crate) mod clock;
pub(crate) mod stage;
pub(crate) mod wire;

use clock::{SimClock, SimSystem};
use wire::{Ring, SimWire, Step};

/// The time from a restart to the link.
const LINK_AFTER: Duration = Duration::from_secs(3);
/// The least time from a restart to the link, as the card has to find it anew. An estimate, on which a sending
/// rests: were it shorter than the time between two looks, frames would go by the line of the clock before the restart.
const LINK_SOONEST: Duration = Duration::from_millis(100);
/// The time from the loss of a link until the driver sees it: an interrupt, a timer and a work item
/// (`igb_msix_other`, `igb_watchdog_task`). An I210 took up to 17 ms, those of the relay that cut it among
/// them.
pub(crate) const TOLD_AFTER: Duration = Duration::from_millis(15);
/// For so long a restart of a card holds the lock of the network settings (`igb_reset_task`): measured on an I210
/// at a cut, some 11 ms of it a sleep of `igb_down`.
const RESTART_TAKES: Duration = Duration::from_millis(48);
/// The time between two reads of the statistics that igb makes by itself (`igb_watchdog_task`).
const STATISTICS_EVERY: Duration = Duration::from_secs(2);
/// The clock rate the ports begin with.
const RATE: i64 = -77_000;

/// The machine.
#[expect(clippy::struct_excessive_bools, reason = "each is a fact of its own")]
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SimHost {
    ports: BTreeMap<&'static str, SimPort>,
    pub(crate) sockets: Vec<PacketSocket>,
    pub(crate) sockets_unread: bool,
    /// The program gets its real-time priority.
    pub(crate) real_time: bool,
    /// The program may lock its memory.
    pub(crate) may_lock: bool,
    pub(crate) system: SimSystem,
    /// The changes that were asked for, the port and what of it.
    pub(crate) changes: Vec<(String, Change)>,
    /// Where the end of the program comes: at the change with this number, from 0.
    pub(crate) end: Option<(usize, End)>,
    /// The program was killed: nothing it asks for happens any more.
    killed: bool,
    /// What the system refuses.
    pub(crate) broken: Option<(&'static str, Change)>,
    /// The folder in which a port has to be marked before it is changed.
    pub(crate) run: Option<PathBuf>,
    /// A hand-over in which the program is held up.
    pub(crate) held_up: Option<HeldUp>,
    /// How long a read of the count waits for the lock of the network settings, which something else on the
    /// machine holds, and how long the program is held up behind the read.
    pub(crate) count_waits: [Duration; 2],
    /// Right behind this read of the port its link is lost, and the driver restarts the card.
    pub(crate) lost_behind: Option<(&'static str, Unread)>,
}

/// A hand-over in whose call the program is held up: another thread has the processor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct HeldUp {
    pub(crate) port: &'static str,
    /// The frame, by its place among the different ones that are handed over to the port.
    pub(crate) place: usize,
    /// For so long before the frame is in the ring ...
    pub(crate) before: Duration,
    /// ... and behind that.
    pub(crate) behind: Duration,
}

/// What ends a program at a change.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum End {
    /// The change fails.
    Fault,
    /// The program is killed right after it.
    Kill,
}

/// What is changed of a port.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Change {
    On,
    Off,
    Ethtool(Part),
    Qdiscs,
    NoQdiscs,
    Rate,
    /// Of a card, to empty it.
    Restart,
}

/// A port of it.
#[expect(clippy::struct_excessive_bools, reason = "each is a fact of its own")]
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SimPort {
    /// `None`: the interface is not there.
    pub(crate) index: Option<u32>,
    pub(crate) card: Option<PciIds>,
    pub(crate) may_sleep: bool,
    pub(crate) recorded: bool,
    /// What tc prints of its qdiscs.
    pub(crate) qdiscs: String,
    /// The structures of ethtool; the speed in them is the one of a link.
    pub(crate) parts: BTreeMap<Part, Vec<u32>>,
    pub(crate) on: bool,
    /// The other side has the speed that is set here.
    pub(crate) cable: bool,
    /// The time until its restart is over, which holds the lock of the network settings.
    restarts_for: Duration,
    /// The time until the link comes on a port that is on.
    link_in: Duration,
    /// The driver says that there is a link. Without one it reads no register of the card (`link_speed` of
    /// `igb_update_stats`).
    carrier: bool,
    /// The time until it reads them by itself.
    statistics_in: Duration,
    /// The time until it sees that the link is gone, once that is so.
    told_in: Duration,
    /// How often it has seen the link go.
    losses: u32,
    /// The rate that the kernel tells, and the one the clock has.
    rate_told: i64,
    rate: i64,
    pub(crate) clock: SimClock,
    /// The queues the kernel knows of.
    queues_known: u32,
    /// A change of the qdiscs restarts it soon.
    restarts: bool,
    /// The frames on their way through it.
    pub(crate) wire: SimWire,
    /// What cannot be read of it.
    pub(crate) unread: Option<Unread>,
}

/// What is read of a port, a method of [`Host`] each.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Unread {
    Index,
    Card,
    MaySleep,
    IsRecorded,
    Qdiscs,
    Ethtool(Part),
    IsOn,
    HasLink,
    Rate,
    Clock,
    Losses,
    Count,
}

/// The error of whatever cannot be read or changed.
pub(crate) fn os_error() -> OsError {
    OsError {
        what: "read of FILE".to_owned(),
        why: "broken".to_owned(),
    }
}

/// What tc prints of the qdiscs that the kernel gives a port.
pub(crate) const OWN_QDISCS: &str = "\
qdisc mq 0: root \n\
qdisc fq_codel 0: parent :2 limit 10240p flows 1024 quantum 1514 target 5ms\n\
qdisc fq_codel 0: parent :1 limit 10240p flows 1024 quantum 1514 target 5ms\n";

/// What tc of iproute2-6.1.0 has printed on Linux 6.8 of the qdiscs of a sending, on a port without a
/// card.
pub(crate) const SENDING_QDISCS: &str = "\
qdisc mqprio 100: root tc 2 map 1 1 1 0 1 1 1 1 1 1 1 1 1 1 1 1 \n\
\x20            queues:(0:0) (1:1) \n\
\x20            mode:dcb\n\
\x20            shaper:dcb\n\
qdisc etf 800b: parent 100:1 clockid TAI delta 2000000 offload off deadline_mode off skip_sock_check off\n\
qdisc pfifo 800c: parent 100:2 limit 0p\n";

/// The same with a card. A guess: no output with the offload was seen yet.
fn sending_qdiscs() -> String {
    SENDING_QDISCS.replace("offload off", "offload on")
}

/// The structure of the link settings, with masks of a word each.
fn link(speed: u32, autoneg: bool) -> Vec<u32> {
    let mut words = vec![0; 15];
    words[0] = 0x4C;
    words[1] = speed;
    words[2] = u32::from_ne_bytes([1, 0, 1, autoneg.into()]);
    words[3] = u32::from_ne_bytes([0, 0, 0, 1]);
    words[12] = 0x2F;
    words
}

impl SimPort {
    /// An I210 with a link at 1000 Mb/s that both sides have agreed on.
    fn new(index: u32, clock: SimClock) -> SimPort {
        SimPort {
            index: Some(index),
            card: Some(PciIds {
                vendor: 0x8086,
                device: 0x1533,
            }),
            may_sleep: false,
            recorded: false,
            qdiscs: OWN_QDISCS.to_owned(),
            parts: [
                (Part::Channels, vec![0x3C, 0, 0, 1, 4, 0, 0, 1, 4]),
                (Part::Ring, vec![0x10, 4096, 0, 0, 4096, 256, 0, 0, 256]),
                (Part::Link, link(1000, true)),
                (Part::Pause, vec![0x12, 1, 1, 1]),
                (Part::Eee, vec![0x44, 0x28, 0x28, 0, 0, 1, 1, 0, 0, 0]),
            ]
            .into(),
            on: true,
            cable: true,
            restarts_for: Duration::ZERO,
            link_in: Duration::ZERO,
            carrier: true,
            statistics_in: STATISTICS_EVERY,
            told_in: TOLD_AFTER,
            losses: 0,
            rate_told: RATE,
            rate: RATE,
            clock,
            queues_known: 4,
            restarts: false,
            wire: SimWire::default(),
            unread: None,
        }
    }

    /// Its speed is fixed to `speed`.
    pub(crate) fn fix_speed(&mut self, speed: u32) {
        self.parts.insert(Part::Link, link(speed, false));
    }

    /// Its card can give it `most` queues, and it has `now`.
    pub(crate) fn set_queues(&mut self, most: u32, now: u32) {
        let channels = vec![0x3C, 0, 0, 1, most, 0, 0, 1, now];
        self.parts.insert(Part::Channels, channels);
        self.queues_known = now;
    }

    /// It has the settings of a sending at 100 Mb/s, and has had them for a while.
    pub(crate) fn set_for_sending(&mut self) {
        self.fix_speed(100);
        self.parts.get_mut(&Part::Ring).unwrap()[8] = 4096;
        self.qdiscs = sending_qdiscs();
    }

    /// Somebody steers its clock by `rate`, in 2^-16 ppm.
    pub(crate) fn steer(&mut self, rate: i64) {
        (self.rate_told, self.rate) = (rate, rate);
    }

    /// It has no cable, and has had none for a while.
    pub(crate) fn unplug(&mut self) {
        self.cable = false;
        self.carrier = false;
    }

    /// There is a link, whether the driver knows it already or not.
    fn is_linked(&self) -> bool {
        self.on && self.cable && self.link_in.is_zero()
    }

    /// Whether the driver says that there is a link.
    fn has_link(&self) -> bool {
        self.on && self.carrier
    }

    /// The driver reads what the card has counted, if it knows of a link.
    fn read_statistics(&mut self) {
        if self.has_link() {
            self.wire.read_register();
        }
    }

    /// The driver has the link go, if there is one for it.
    fn lose_link(&mut self) {
        self.losses += u32::from(self.has_link());
        self.carrier = false;
    }

    /// `ns` of the oscillator pass, up to its time `raw_ns` and the system time `system_ns`. The
    /// frames of this time go out, if there is a link at its end.
    fn pass(&mut self, ns: i64, system_ns: i64, raw_ns: i64) {
        let time = Duration::from_nanos(ns.unsigned_abs());
        self.clock.go_on(ns, self.rate);
        self.restarts_for = self.restarts_for.saturating_sub(time);
        if self.restarts {
            self.restart(system_ns);
        }
        self.link_in = self.link_in.saturating_sub(time);
        self.wire.pass(&Step {
            from_ns: raw_ns - ns,
            to_ns: raw_ns,
            card_ns: self.clock.ns(),
            is_linked: self.is_linked(),
            // `launchtime_enable`, which the offload of `etf` alone sets (`igb_offload_txtime`).
            has_launch_times: self.qdiscs.contains("offload on"),
            speed_mbps: self.parts[&Part::Link][1],
        });
        self.statistics_in = self.statistics_in.saturating_sub(time);
        if self.statistics_in.is_zero() {
            self.read_statistics();
            self.statistics_in = STATISTICS_EVERY;
        }
        if self.is_linked() {
            self.carrier = true;
            self.told_in = TOLD_AFTER;
            return;
        }
        self.told_in = self.told_in.saturating_sub(time);
        if self.told_in.is_zero() {
            self.see_loss(system_ns);
        }
    }

    /// The driver sees that the link is gone, if it has not yet, at the system time `system_ns`. The
    /// frames in the ring are never going to get done, so it restarts the card for them
    /// (`igb_watchdog_task`).
    fn see_loss(&mut self, system_ns: i64) {
        if self.has_link() && !self.is_linked() {
            self.lose_link();
            if !self.wire.is_empty() {
                self.restart(system_ns);
            }
        }
    }

    /// The card restarts, if it is on, at the system time `system_ns`. The driver reads the statistics before
    /// it, but not after a loss (`igb_down`).
    fn restart(&mut self, system_ns: i64) {
        self.restarts = false;
        self.read_statistics();
        self.wire.forget();
        if self.on {
            self.lose_link();
            self.restarts_for = RESTART_TAKES;
            self.link_in = LINK_AFTER;
            self.rate = 0;
            self.clock.restart(system_ns);
            self.queues_known = self.parts[&Part::Channels][8];
        }
    }

    fn change(&mut self, change: Change, system_ns: i64) {
        match change {
            Change::On if !self.on => {
                self.on = true;
                self.restart(system_ns);
            }
            Change::Off => {
                self.read_statistics();
                self.lose_link();
                self.on = false;
                self.wire.forget();
            }
            Change::Restart => self.restart(system_ns),
            Change::Qdiscs | Change::NoQdiscs => self.restarts = self.on,
            // The first restarts it once it has the new setting.
            Change::Ethtool(_) | Change::On | Change::Rate => {}
        }
    }
}

impl SimHost {
    /// A machine with nothing in the way of a sending: the ports have the indexes 2 to 4, an I210
    /// each and a link at 1000 Mb/s.
    pub(crate) fn new() -> SimHost {
        let system = SimSystem::new();
        let clock = |ahead_ns, ppb, seed| SimClock::new(system.ns() + ahead_ns, ppb, seed);
        SimHost {
            ports: [
                ("tx1", SimPort::new(2, clock(400_000_000, 32_000, 2))),
                ("tx2", SimPort::new(3, clock(-37_000_300_000, -19_000, 3))),
                ("rx1", SimPort::new(4, clock(0, 0, 4))),
            ]
            .into(),
            sockets: Vec::new(),
            sockets_unread: false,
            real_time: true,
            may_lock: true,
            system,
            changes: Vec::new(),
            end: None,
            killed: false,
            broken: None,
            run: None,
            held_up: None,
            count_waits: [Duration::ZERO; 2],
            lost_behind: None,
        }
    }

    /// The port `name`, to be changed by a test.
    pub(crate) fn port(&mut self, name: &str) -> &mut SimPort {
        self.ports.get_mut(name).expect("a port of the machine")
    }

    /// What the ports are like some time later, when what had to follow on the changes has come; their
    /// clocks, which go on, are left out, and the number of lost links and the frames.
    pub(crate) fn later(&self) -> BTreeMap<&'static str, SimPort> {
        let mut ports = self.ports.clone();
        for port in ports.values_mut() {
            if port.restarts {
                port.restart(0);
            }
            port.restarts_for = Duration::ZERO;
            port.link_in = Duration::ZERO;
            port.carrier = port.cable;
            port.statistics_in = STATISTICS_EVERY;
            port.told_in = TOLD_AFTER;
            port.clock = SimClock::new(0, 0, 0);
            port.losses = 0;
            port.wire = SimWire::default();
            if !port.on {
                // The kernel learns it when the port is switched on.
                port.queues_known = port.parts[&Part::Channels][8];
            }
        }
        ports
    }

    /// The cable of `name` is cut. The driver sees it after [`TOLD_AFTER`].
    pub(crate) fn cut(&mut self, name: &str) {
        self.port(name).cable = false;
    }

    /// The cable of `name` is joined again; the link comes some time later, so the driver has seen the cut.
    pub(crate) fn join(&mut self, name: &str) {
        self.join_seen(name);
        self.port(name).link_in = LINK_AFTER;
    }

    /// The same, but the link is there at once, or as soon as it can be after a restart.
    pub(crate) fn join_at_once(&mut self, name: &str) {
        self.join_seen(name);
        let port = self.port(name);
        let restarted = LINK_AFTER.saturating_sub(port.link_in);
        port.link_in = LINK_SOONEST.saturating_sub(restarted);
        port.carrier = port.is_linked();
    }

    /// The cable of `name` is joined, once the driver has seen the cut.
    fn join_seen(&mut self, name: &str) {
        let system_ns = self.system.ns();
        let port = self.port(name);
        port.see_loss(system_ns);
        port.cable = true;
    }

    /// Somebody switches `name` off.
    pub(crate) fn switch_off(&mut self, name: &str) {
        self.port(name).change(Change::Off, 0);
    }

    /// The card of `name` restarts, as after a change of its settings.
    pub(crate) fn restart(&mut self, name: &str) {
        let system_ns = self.system.ns();
        self.port(name).restart(system_ns);
    }

    /// Another program runs on the machine after the one that has ended.
    pub(crate) fn next_program(&mut self) {
        self.end = None;
        self.killed = false;
        self.changes.clear();
    }

    /// The port `name`, of which `what` is read.
    fn read(&self, name: &str, what: Unread) -> Result<&SimPort, OsError> {
        let port = self.ports.get(name).expect("a port of the machine");
        if port.unread == Some(what) || self.killed {
            return Err(os_error());
        }
        assert!(
            what == Unread::Index || port.index.is_some(),
            "{name}: gone"
        );
        Ok(port)
    }

    /// Waits for the lock of the network settings, until no card restarts any more.
    fn wait_for_lock(&mut self) {
        let restarts = self.ports.values().map(|port| port.restarts_for).max();
        self.wait(restarts.unwrap_or_default());
    }

    /// `what` of the port `name` was read.
    fn has_read(&mut self, name: &str, what: Unread) {
        if self.lost_behind.take_if(|at| *at == (name, what)).is_some() {
            let system_ns = self.system.ns();
            let port = self.port(name);
            port.cable = false;
            port.see_loss(system_ns);
            port.restart(system_ns);
        }
    }

    /// The port `name`, which is changed; its marks have to be there already.
    fn change(&mut self, name: &str, change: Change) -> Result<&mut SimPort, OsError> {
        if let Some(run) = self.run.as_ref().filter(|_| !self.killed) {
            let mark = run.join(format!("sending-{name}"));
            assert!(mark.exists(), "{name} is changed without its mark");
        }
        self.try_change(name, change)?;
        let system_ns = self.system.ns();
        let port = self.port(name);
        if port.index.is_none() {
            return Err(os_error());
        }
        port.change(change, system_ns);
        Ok(port)
    }

    /// Whether `change` of the port `name` happens.
    fn try_change(&mut self, name: &str, change: Change) -> Result<(), OsError> {
        if self.killed {
            return Err(os_error());
        }
        let count = self.changes.len();
        self.changes.push((name.to_owned(), change));
        let end = self.end.filter(|(at, _)| *at == count).map(|(_, end)| end);
        let is_broken = self.broken.is_some_and(|broken| broken == (name, change));
        if end == Some(End::Fault) || is_broken {
            return Err(os_error());
        }
        self.killed = end == Some(End::Kill);
        Ok(())
    }
}

impl Host for SimHost {
    fn index(&mut self, port: &str) -> Result<Option<u32>, OsError> {
        Ok(self.read(port, Unread::Index)?.index)
    }

    fn card(&mut self, port: &str) -> Result<Option<PciIds>, OsError> {
        Ok(self.read(port, Unread::Card)?.card)
    }

    fn may_sleep(&mut self, port: &str) -> Result<bool, OsError> {
        Ok(self.read(port, Unread::MaySleep)?.may_sleep)
    }

    fn is_recorded(&mut self, port: &str) -> Result<bool, OsError> {
        Ok(self.read(port, Unread::IsRecorded)?.recorded)
    }

    fn packet_sockets(&mut self) -> Result<Vec<PacketSocket>, OsError> {
        if self.sockets_unread {
            return Err(os_error());
        }
        Ok(self.sockets.clone())
    }

    fn qdiscs(&mut self, port: &str) -> Result<Vec<Qdisc>, OsError> {
        let text = &self.read(port, Unread::Qdiscs)?.qdiscs;
        kernel::qdiscs(text).map_err(|why| OsError {
            what: "tc qdisc show".to_owned(),
            why,
        })
    }

    fn ethtool(&mut self, port: &str, part: Part) -> Result<Vec<u32>, OsError> {
        let port = self.read(port, Unread::Ethtool(part))?;
        let mut words = port.parts[&part].clone();
        if part == Part::Link && !port.has_link() {
            let [_, connector, address, autoneg] = words[2].to_ne_bytes();
            words[1] = u32::MAX;
            words[2] = u32::from_ne_bytes([0xFF, connector, address, autoneg]);
        }
        Ok(words)
    }

    fn try_real_time(&mut self) -> Result<(), OsError> {
        self.real_time.then_some(()).ok_or_else(os_error)
    }

    fn lock_memory(&mut self) -> Result<(), OsError> {
        self.may_lock.then_some(()).ok_or_else(os_error)
    }

    fn is_on(&mut self, port: &str) -> Result<bool, OsError> {
        Ok(self.read(port, Unread::IsOn)?.on)
    }

    fn has_link(&mut self, port: &str) -> Result<bool, OsError> {
        // `carrier` of `/sys` waits for it, as was measured; `carrier_down_count` does not.
        self.wait_for_lock();
        let has_link = self.read(port, Unread::HasLink)?.has_link();
        self.has_read(port, Unread::HasLink);
        Ok(has_link)
    }

    fn clock_rate(&mut self, port: &str) -> Result<i64, OsError> {
        Ok(self.read(port, Unread::Rate)?.rate_told)
    }

    fn set_on(&mut self, port: &str, on: bool) -> Result<(), OsError> {
        let change = if on { Change::On } else { Change::Off };
        self.change(port, change).map(|_| ())
    }

    fn set_ethtool(&mut self, port: &str, part: Part, words: &[u32]) -> Result<(), OsError> {
        let system_ns = self.system.ns();
        let port = self.change(port, Change::Ethtool(part))?;
        let mut words = words.to_vec();
        if part == Part::Link && !kernel::link_settings(&words).fixed {
            // What is asked for beside auto-negotiation does not count: both sides agree again.
            words = link(1000, true);
        }
        port.parts.insert(part, words);
        port.restart(system_ns);
        Ok(())
    }

    fn set_qdiscs(&mut self, port: &str) -> Result<(), OsError> {
        let port = self.change(port, Change::Qdiscs)?;
        if port.queues_known < 2 {
            return Err(os_error());
        }
        port.qdiscs = sending_qdiscs();
        Ok(())
    }

    fn remove_qdiscs(&mut self, port: &str) -> Result<(), OsError> {
        self.change(port, Change::NoQdiscs)?.qdiscs = OWN_QDISCS.to_owned();
        Ok(())
    }

    fn set_clock_rate(&mut self, port: &str, rate: i64) -> Result<(), OsError> {
        let port = self.change(port, Change::Rate)?;
        if !SimClock::takes(rate) {
            return Err(os_error());
        }
        port.steer(rate);
        Ok(())
    }

    fn read_clock(&mut self, port: &str) -> Result<ClockReading, OsError> {
        self.read(port, Unread::Clock)?;
        let raw_ns = self.system.raw_ns();
        let reading = self.port(port).clock.read(raw_ns);
        self.has_read(port, Unread::Clock);
        Ok(reading)
    }

    fn link_losses(&mut self, port: &str) -> Result<u32, OsError> {
        let losses = self.read(port, Unread::Losses)?.losses;
        self.has_read(port, Unread::Losses);
        Ok(losses)
    }

    fn restart_card(&mut self, port: &str) -> Result<(), OsError> {
        // It returns when the restart is over (`dev_ethtool`, `igb_nway_reset`).
        self.wait_for_lock();
        self.change(port, Change::Restart)?;
        self.wait_for_lock();
        Ok(())
    }

    fn raw_ns(&mut self) -> i64 {
        self.system.raw_ns()
    }

    fn keep_to_one_core(&mut self) -> Result<(), OsError> {
        Ok(())
    }

    fn take_real_time(&mut self) -> Result<(), OsError> {
        self.try_real_time()
    }

    fn open_sockets(&mut self, port: &str, with_wrong_fcs: bool) -> Result<(), OsError> {
        self.port(port).wire.open(with_wrong_fcs)
    }

    fn hand_over(
        &mut self,
        port: &str,
        bytes: &[u8],
        wrong_fcs: Option<[u8; 4]>,
        launch_ns: i64,
    ) -> Result<(), OsError> {
        let called_ns = self.port(port).clock.ns();
        let place = self.port(port).wire.place_of(bytes);
        let is_held = |held: &mut HeldUp| held.port == port && held.place == place;
        let held = self.held_up.take_if(is_held);
        if let Some(HeldUp { before, .. }) = held {
            self.wait(before);
        }
        let port = self.port(port);
        let in_ring_ns = port.clock.ns();
        // `packet_snd` and `__dev_direct_xmit` refuse it without either.
        let ring = Ring {
            places: port.parts[&Part::Ring][8],
            is_open: port.has_link(),
            called_ns,
            in_ring_ns,
        };
        let taken = port.wire.take(bytes, wrong_fcs, launch_ns, ring);
        if let Some(HeldUp { behind, .. }) = held {
            self.wait(behind);
        }
        taken
    }

    fn frames_sent(&mut self, port: &str) -> Result<u64, OsError> {
        self.read(port, Unread::Count)?;
        let [before, behind] = self.count_waits;
        self.wait_for_lock();
        self.wait(before);
        self.port(port).read_statistics();
        let counted = self.port(port).wire.counted;
        self.has_read(port, Unread::Count);
        self.wait(behind);
        Ok(counted)
    }

    /// The time passes for every port.
    fn wait(&mut self, time: Duration) {
        let ns = i64::try_from(time.as_nanos()).unwrap();
        self.system.go_on(ns);
        let (system_ns, raw_ns) = (self.system.ns(), self.system.raw_ns());
        for port in self.ports.values_mut() {
            port.pass(ns, system_ns, raw_ns);
        }
    }
}
