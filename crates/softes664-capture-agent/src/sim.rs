// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The simulated host of the tests: one interface with its card, the packet socket, the output
//! file and a clock of its own, behind the traits `System` and `Output`.
//!
//! Input: a [`Host`] as the test sets it up, with a script of events, holds of the program and
//! troubles of single calls. Output: the answers a real host would give, a log of every call with
//! its time, and the file. It behaves as the kernel and igb do, not as the recorder needs it.
//!
//! Time passes only in a call: each takes [`STEP_NS`], a wait as long as it says. Whatever the
//! script has for that time happens meanwhile, so the kernel goes on while the program is held
//! or blocked. The clock `now_ns` costs nothing and is not logged; neither is `frame`.

mod file;
mod igb;
mod names;
mod socket;

use std::cell::{RefCell, RefMut};
use std::collections::BTreeMap;
use std::rc::Rc;

pub(crate) use file::{SimFile, There};
pub(crate) use igb::{Counts, FILTER_ALL, Igb};
use socket::{Slot, Socket};

use crate::card::{Access, Card};
use crate::driver::KnownDriver;
use crate::ends::OsError;
use crate::ethtool::Request;
use crate::request::Mode;
use crate::sysfs::Steering;
use crate::system::{
    BootId, CLOCK_SAMPLES, CardRead, ClockSample, Driver, Frame, LinkRead, LinkState, PciIds,
    Setting, System,
};

/// A millisecond.
pub(crate) const MS: u64 = 1_000_000;
/// What a call takes by itself.
pub(crate) const STEP_NS: u64 = 1_000;
/// What a change that restarts the port takes: `igb_down` alone sleeps 10 ms.
const RESTART_NS: u64 = 11 * MS;
/// From a cut to the driver's look at the link, then to the carrier taken away. Between the two the
/// driver prints a message (`igb_watchdog_task`).
const CUT_SEEN_NS: u64 = 2 * MS;
/// `CLOCK_MONOTONIC_RAW` when the clock of the program begins.
const RAW_BEGIN_NS: u64 = 5_000_000 * MS;
/// The boot id of the host, made up.
pub(crate) const BOOT_ID: &str = "0f1e2d3c-4b5a-6978-8796-a5b4c3d2e1f0";
/// The time of the system then.
pub(crate) const SYSTEM_BEGIN_NS: i64 = 1_780_000_000_000_000_000;

/// A call of the program, as the log shows it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Call {
    Sleep(u64),
    PciIds,
    LinkState,
    VirtualFunctions,
    Driver,
    OsRelease,
    KernelRelease,
    BootId,
    IsRight(Setting),
    Correct(Setting),
    SetStampFilterAll,
    StampFilterIsAll,
    OpenSocket,
    AskPromiscuous,
    AskStamps(Mode),
    MakeRing,
    IgnoreOutgoing,
    Bind,
    StopRequested,
    RawNs,
    Ready,
    Release(usize),
    Wait(u32),
    Drops,
    SocketError,
    Link,
    Card,
    TxTimeouts,
    Clock,
    Look,
    Create,
    Remove,
    Append(usize),
    Sync,
    CutBack(u64),
    Close,
}

impl Call {
    /// The call without its number, by which a trouble finds it.
    fn kind(self) -> Call {
        match self {
            Call::Sleep(_) => Call::Sleep(0),
            Call::Release(_) => Call::Release(0),
            Call::Wait(_) => Call::Wait(0),
            Call::Append(_) => Call::Append(0),
            Call::CutBack(_) => Call::CutBack(0),
            other => other,
        }
    }
}

/// What goes wrong with one call.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Trouble {
    /// It does nothing and gives an error.
    Fails,
    /// An append writes this many bytes and then gives an error.
    FailsAfter(usize),
    /// It takes this long and works.
    Takes(u64),
}

/// A part of the reads of the program that the system can refuse by itself. The host logs each that
/// it is asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Part {
    /// `carrier_down_count`.
    LossCount,
    /// `carrier`.
    Carrier,
    /// The statistics of the driver.
    Statistics,
    /// The register dump.
    Registers,
    /// The link settings, which hold the speed.
    Speed,
    /// The clock of the card.
    Clock,
    /// The state of the interface.
    State,
}

/// Something that happens to the host at a time of the script.
#[derive(Debug, Clone)]
pub(crate) enum Event {
    /// The stop request comes.
    Stop,
    /// A frame arrives whole at the card, with its tag, without its FCS.
    Frame(Vec<u8>),
    /// The same, but the socket gets it so many ns later than the card gives it its stamp.
    Late(Vec<u8>, u64),
    /// See [`Event::Late`]: the socket gets the frame, whose stamp of the card is this.
    Handed(Vec<u8>, Option<u64>),
    /// The host itself sends a frame on the interface.
    OwnFrame(Vec<u8>),
    /// The card counts frames instead of delivering them.
    Counted(Counts),
    /// The cable is cut. The driver sees it a little later: its link speed goes first, then the
    /// carrier.
    Cut,
    /// See [`Event::Cut`].
    SpeedGone,
    /// See [`Event::Cut`].
    CarrierGone,
    /// The cable is whole again; the link comes after [`Host::link_up_ns`].
    Plug,
    /// The link is there, when the cable is whole and the interface up.
    LinkUp,
    /// The clock of the card is moved by so many ns.
    ClockStep(i64),
    /// Somebody changes a setting that restarts the port, such as the size of the card's ring.
    Restart,
    /// The driver restarts the port since a frame was queued when the link went.
    TxTimeout,
    /// Somebody sets the receive stamp filter.
    StampFilter(i32),
    /// Somebody sets the interface down.
    SetDown,
    /// Somebody puts a file with these bytes at the output path, in place of what is there.
    FileAppears(Vec<u8>),
    /// Anything else, done to the host by this function.
    Change(fn(&mut Host)),
}

/// A time in which the system does not let the program run, or in which a lock is held.
#[derive(Debug, Clone, Copy)]
struct Hold {
    begin_ns: u64,
    ns: u64,
}

/// How long a part of a call waits for the lock of the kernel, in ns.
pub(crate) type LockWait = fn(&Host, Call) -> u64;

/// The simulated host. A test changes its fields before the run.
#[derive(Debug)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "facts that a test sets each by itself"
)]
pub(crate) struct Host {
    /// The clock of the program.
    pub(crate) now_ns: u64,
    /// Every call with the time it began.
    pub(crate) log: Vec<(u64, Call)>,
    /// What is still to happen, by its time and, at one time, in the order it was added.
    script: BTreeMap<(u64, usize), Event>,
    /// The events added so far.
    events: usize,
    holds: Vec<Hold>,
    /// The times in which another program holds the lock of the kernel, see [`Host::lock_wait_ns`].
    locks: Vec<Hold>,
    /// The call, how many of its kind go well before it, and what goes wrong then, once.
    troubles: Vec<(Call, usize, Trouble)>,
    /// What cannot be read.
    pub(crate) unreadable: Option<Part>,
    /// Every part asked for, in its order.
    pub(crate) asked: Vec<Part>,
    /// The part after whose next read the program is held, and for how long.
    pub(crate) held_after: Option<(Part, u64)>,
    /// How long a question to the driver, the read of the carrier and that of the state of the
    /// interface, a part of the call given, waits for the lock of the kernel that a change of any
    /// interface holds. The loss count and the clock of the card take no such lock
    /// (`net/core/net-sysfs.c`, `net/ethtool/ioctl.c`, `drivers/ptp/ptp_chardev.c`). The request for
    /// promiscuous mode takes it too (`packet_mc_add`) and does not wait here.
    pub(crate) lock_wait_ns: LockWait,
    /// Whether the stop request has come.
    pub(crate) stop: bool,
    /// Whether the program knows of it: a signal that is read ends no later wait.
    stop_told: bool,

    /// Whether the interface exists.
    pub(crate) exists: bool,
    /// The index of the interface that has the name.
    pub(crate) index: i32,
    /// Whether it is administratively up.
    pub(crate) up: bool,
    /// Whether its cable is whole.
    pub(crate) cable: bool,
    pub(crate) pci: Option<PciIds>,
    pub(crate) xdp: bool,
    pub(crate) virtual_functions: u32,
    pub(crate) os_release: Vec<u8>,
    pub(crate) kernel_release: String,
    /// What the file of the boot id holds.
    pub(crate) boot_id: &'static str,
    /// `rps_cpus` and `rps_flow_cnt` of each receive queue.
    pub(crate) steering: Vec<[u32; 2]>,
    /// `net.core.rps_default_mask`, the `rps_cpus` of a new queue.
    pub(crate) new_queue_cpus: u32,

    /// Whether the program has `CAP_NET_ADMIN`.
    pub(crate) net_admin: bool,
    /// Whether it may write the files of the packet steering, as only the superuser may.
    pub(crate) superuser: bool,
    /// The settings whose change is accepted and has no effect.
    pub(crate) not_kept: Vec<Setting>,
    /// Whether a request for promiscuous mode is accepted and has no effect.
    pub(crate) promiscuous_not_kept: bool,
    /// Whether the option to ignore outgoing frames is accepted and has no effect.
    pub(crate) outgoing_not_ignored: bool,

    /// The card with its driver.
    pub(crate) card: Igb,
    /// From a restart of the port or a new cable to the link.
    pub(crate) link_up_ns: u64,
    /// How many reads of the card's clock give no sample below 10 us.
    pub(crate) wide_clock_reads: usize,
    /// The slots of the ring that the socket gets.
    pub(crate) slots: usize,
    /// How long the kernel takes to begin its own stamps after they are asked for.
    pub(crate) kernel_stamps_after_ns: u64,
    pub(crate) socket: Option<Socket>,

    /// What is at the output path.
    pub(crate) there: There,
    /// Whether the folder of the output path exists.
    pub(crate) folder: bool,
    /// How many bytes the storage of the output file holds.
    pub(crate) room_bytes: usize,
    /// How long every write to the output file takes besides.
    pub(crate) write_ns: u64,
    file: file::Own,
}

/// The failure of `call` for the reason `why`.
fn failure(call: Call, why: &str) -> OsError {
    OsError {
        what: format!("simulated {call:?}"),
        why: why.to_owned(),
    }
}

impl Host {
    /// A host whose interface a recording can take as it is: an I350 with its link up.
    pub(crate) fn new() -> Host {
        Host {
            now_ns: 0,
            log: Vec::new(),
            script: BTreeMap::new(),
            events: 0,
            holds: Vec::new(),
            locks: Vec::new(),
            troubles: Vec::new(),
            unreadable: None,
            asked: Vec::new(),
            held_after: None,
            lock_wait_ns: |_, _| 0,
            stop: false,
            stop_told: false,
            exists: true,
            index: 7,
            up: true,
            cable: true,
            pci: Some(PciIds {
                vendor: 0x8086,
                device: 0x1521,
            }),
            xdp: false,
            virtual_functions: 0,
            os_release: b"NAME=\"Test Linux\"\nVERSION=\"26.04 LTS\"\n".to_vec(),
            kernel_release: "7.0.0-5-generic".to_owned(),
            boot_id: BOOT_ID,
            steering: vec![[0, 0]],
            new_queue_cpus: 0,
            net_admin: true,
            superuser: false,
            not_kept: Vec::new(),
            promiscuous_not_kept: false,
            outgoing_not_ignored: false,
            // 10 s ahead of the system, so that a restart shows.
            card: Igb::new(SYSTEM_BEGIN_NS + 10_000 * MS.cast_signed()),
            link_up_ns: 2_000 * MS,
            wide_clock_reads: 0,
            slots: 32_768,
            kernel_stamps_after_ns: 50 * MS,
            socket: None,
            there: There::Nothing,
            folder: true,
            room_bytes: usize::MAX,
            write_ns: 0,
            file: file::Own::default(),
        }
    }

    /// Lets `event` happen at `at_ns`. At the time a call begins it still falls into the one before.
    pub(crate) fn at(&mut self, at_ns: u64, event: Event) {
        self.script.insert((at_ns, self.events), event);
        self.events += 1;
    }

    /// Holds the program from `begin_ns` on for `ns`.
    pub(crate) fn hold(&mut self, begin_ns: u64, ns: u64) {
        self.holds.push(Hold { begin_ns, ns });
    }

    /// Lets another program hold the lock of the kernel from `begin_ns` on for `ns`: whatever needs
    /// it meanwhile waits until the end, as at the restart of another port (`igb_reset_task`).
    pub(crate) fn lock(&mut self, begin_ns: u64, ns: u64) {
        self.locks.push(Hold { begin_ns, ns });
    }

    /// Lets `trouble` befall the call `call` after `before` of its kind; a number in `call` does
    /// not count.
    pub(crate) fn trouble(&mut self, call: Call, before: usize, trouble: Trouble) {
        self.troubles.push((call.kind(), before, trouble));
    }

    /// Whether a trouble has not come: the run does not show then what the test wants of it.
    pub(crate) fn has_unused_troubles(&self) -> bool {
        !self.troubles.is_empty()
    }

    /// Runs the host: the system and the output file of the program, and the host itself to look
    /// at.
    pub(crate) fn run(self) -> (Sim, SimFile, Rc<RefCell<Host>>) {
        let host = Rc::new(RefCell::new(self));
        (Sim::of(&host), SimFile::of(&host), host)
    }

    /// The calls so far, without their times.
    pub(crate) fn calls(&self) -> Vec<Call> {
        self.log.iter().map(|(_, call)| *call).collect()
    }

    /// The bytes in the file the program made.
    pub(crate) fn written(&self) -> &[u8] {
        &self.file.bytes
    }

    /// The time of the system.
    fn system_time_ns(&self) -> i64 {
        SYSTEM_BEGIN_NS + self.now_ns.cast_signed()
    }

    /// Lets `ns` pass for the program, a hold that begins in them on top.
    fn pass(&mut self, ns: u64) {
        let mut until = self.now_ns + ns;
        while let Some(place) = self.holds.iter().position(|hold| hold.begin_ns <= until) {
            let hold = self.holds.remove(place);
            until = until.max(hold.begin_ns + hold.ns);
        }
        while let Some(next_ns) = self.next_event_ns()
            && next_ns <= until
        {
            let (_, event) = self.script.pop_first().unwrap();
            self.now_ns = self.now_ns.max(next_ns);
            self.happen(event);
        }
        self.now_ns = until;
    }

    /// When the next event of the script happens.
    fn next_event_ns(&self) -> Option<u64> {
        self.script.first_key_value().map(|((at_ns, _), _)| *at_ns)
    }

    fn happen(&mut self, event: Event) {
        match event {
            Event::Stop => self.stop = true,
            Event::Frame(bytes) if self.card.link => {
                self.arrive(&bytes, false, self.card_stamp_ns());
            }
            Event::Late(bytes, ns) if self.card.link => {
                let stamp_ns = self.card_stamp_ns();
                self.at(self.now_ns + ns, Event::Handed(bytes, stamp_ns));
            }
            Event::Handed(bytes, stamp_ns) => self.arrive(&bytes, false, stamp_ns),
            // The card gives a stamp only to a frame it receives.
            Event::OwnFrame(bytes) if self.card.link => self.arrive(&bytes, true, None),
            Event::Frame(_) | Event::Late(..) | Event::OwnFrame(_) => {}
            Event::Counted(counts) => self.card.waiting.add(counts),
            Event::Cut => {
                self.cable = false;
                self.card.link = false;
                self.at(self.now_ns + CUT_SEEN_NS, Event::SpeedGone);
            }
            Event::SpeedGone => {
                self.card.link_speed = 0;
                self.at(self.now_ns + MS, Event::CarrierGone);
            }
            Event::CarrierGone => self.card.carrier_off(),
            Event::Plug => {
                self.cable = true;
                self.at(self.now_ns + self.link_up_ns, Event::LinkUp);
            }
            Event::LinkUp => {
                if self.cable && self.up {
                    self.card.link = true;
                    self.card.link_speed = 1000;
                    self.card.carrier = true;
                }
            }
            Event::ClockStep(ns) => {
                let shown_ns = self.card.clock.at(self.now_ns);
                self.card.clock.set(shown_ns + ns, self.now_ns);
            }
            Event::Restart => {
                self.card.restart(self.system_time_ns(), self.now_ns);
                self.link_returns();
            }
            Event::TxTimeout => {
                self.card.tx_timeouts += 1;
                self.happen(Event::Restart);
            }
            Event::StampFilter(filter) => self.card.filter = filter,
            Event::SetDown => {
                self.up = false;
                self.card.restart(self.system_time_ns(), self.now_ns);
                if let Some(socket) = &mut self.socket {
                    socket.set_down();
                }
            }
            Event::FileAppears(bytes) => self.there = There::Other(bytes),
            Event::Change(change) => change(self),
        }
    }

    /// The port has restarted: its link comes back later.
    fn link_returns(&mut self) {
        self.at(self.now_ns + self.link_up_ns, Event::LinkUp);
    }

    /// The stamp that the card gives a frame now.
    fn card_stamp_ns(&self) -> Option<u64> {
        (self.card.filter == FILTER_ALL).then(|| self.card.clock.at(self.now_ns).cast_unsigned())
    }

    /// A frame passes the interface, sent by the host itself or not.
    fn arrive(&mut self, bytes: &[u8], outgoing: bool, card_stamp_ns: Option<u64>) {
        let state = socket::Moment {
            card_stamp_ns,
            system_time_ns: self.system_time_ns().cast_unsigned(),
            now_ns: self.now_ns,
        };
        if let Some(socket) = &mut self.socket {
            socket.arrive(bytes, outgoing, &state);
        }
    }

    /// Logs `call` and lets it take its time. Gives the trouble it has, but for a longer time.
    fn begin(&mut self, call: Call) -> Option<Trouble> {
        self.log.push((self.now_ns, call));
        let mut due = None;
        self.troubles.retain_mut(|(kind, before, trouble)| {
            if *kind != call.kind() {
                return true;
            }
            if *before == 0 && due.is_none() {
                due = Some(*trouble);
                return false;
            }
            *before = before.saturating_sub(1);
            true
        });
        self.pass(STEP_NS);
        if let Some(Trouble::Takes(ns)) = due {
            self.pass(ns);
            return None;
        }
        due
    }

    /// Begins `call`, which can fail.
    fn call(&mut self, call: Call) -> Result<(), OsError> {
        match self.begin(call) {
            None => Ok(()),
            Some(_) => Err(failure(call, "made to fail")),
        }
    }

    /// Begins `call`, which cannot fail.
    fn sure(&mut self, call: Call) {
        assert_eq!(self.begin(call), None, "{call:?} cannot fail");
    }

    /// Waits for the lock of the kernel as a part of the call `call`.
    fn wait_for_lock(&mut self, call: Call) {
        let ns = (self.lock_wait_ns)(self, call);
        self.pass(ns);
        let held = self
            .locks
            .iter()
            .filter(|lock| lock.begin_ns <= self.now_ns);
        let free_ns = held.map(|lock| lock.begin_ns + lock.ns).max();
        self.pass(free_ns.unwrap_or(0).saturating_sub(self.now_ns));
    }

    /// The driver's answer to `request`, a part of the call `call`.
    fn ask(&mut self, call: Call, mut request: Request) -> Result<Request, OsError> {
        self.pass(STEP_NS);
        self.wait_for_lock(call);
        // ETHTOOL_GSTATS, ETHTOOL_GREGS, ETHTOOL_GLINKSETTINGS.
        let part = match request.bytes().first() {
            Some(0x1D) => Some(Part::Statistics),
            Some(0x04) => Some(Part::Registers),
            Some(0x4C) => Some(Part::Speed),
            _ => None,
        };
        if let Some(part) = part {
            self.readable(call, part)?;
        }
        let restarts = self.card.restarts;
        let system_time_ns = self.system_time_ns();
        self.card
            .answer(&mut request, self.net_admin, system_time_ns, self.now_ns)
            .map_err(|why| failure(call, why))?;
        if self.card.restarts != restarts {
            self.pass(RESTART_NS);
            self.link_returns();
            // Queues that go take their files with them, new ones come with the default.
            let queues = usize::try_from(self.card.queues).unwrap();
            self.steering.resize(queues, [self.new_queue_cpus, 0]);
        }
        if let Some(part) = part {
            self.end_of(part);
        }
        Ok(request)
    }

    /// The read of `part` is over: the program is held if it is the one to be held after.
    fn end_of(&mut self, part: Part) {
        if let Some((held, ns)) = self.held_after
            && part == held
        {
            self.held_after = None;
            self.pass(ns);
        }
    }

    /// Logs the read of `part` by `call`; whether it can be read now.
    fn readable(&mut self, call: Call, part: Part) -> Result<(), OsError> {
        self.asked.push(part);
        if self.unreadable == Some(part) {
            return Err(failure(call, &format!("no read of {part:?}")));
        }
        Ok(())
    }

    /// Switches one kind of packet steering off, its files being written by the superuser alone.
    fn steer_nothing(&mut self, call: Call, file: usize) -> Result<(), OsError> {
        for queue in &mut self.steering {
            if queue[file] != 0 {
                if !self.superuser {
                    return Err(failure(call, "permission denied"));
                }
                queue[file] = 0;
            }
        }
        Ok(())
    }

    /// The socket, which has to be open.
    fn socket(&mut self) -> &mut Socket {
        self.socket.as_mut().expect("the socket is open")
    }
}

/// The answers of the host to the questions of one call. The call begins with the first of them.
struct Answers {
    host: Rc<RefCell<Host>>,
    call: Call,
    begun: bool,
}

/// Which of the two files of a receive queue `steering` has.
fn file_of(steering: Steering) -> usize {
    match steering {
        Steering::Cpus => 0,
        Steering::Flows => 1,
    }
}

impl Answers {
    /// The host for the next question.
    fn host(&mut self) -> Result<RefMut<'_, Host>, OsError> {
        let mut host = self.host.borrow_mut();
        if !std::mem::replace(&mut self.begun, true) {
            host.call(self.call)?;
        }
        Ok(host)
    }
}

impl Access for Answers {
    fn now_ns(&self) -> u64 {
        self.host.borrow().now_ns
    }

    fn ask(&mut self, _: &str, request: Request) -> Result<Request, OsError> {
        let call = self.call;
        self.host()?.ask(call, request)
    }

    fn state(&mut self) -> Result<Option<LinkState>, OsError> {
        let call = self.call;
        let mut host = self.host()?;
        host.wait_for_lock(call);
        host.readable(call, Part::State)?;
        let asked = host
            .socket
            .as_ref()
            .is_some_and(|socket| socket.promiscuous);
        Ok(host.exists.then(|| LinkState {
            index: host.index,
            up: host.up,
            promiscuity: u32::from(asked && !host.promiscuous_not_kept),
            xdp: host.xdp,
        }))
    }

    fn loss_count(&mut self) -> Result<u64, OsError> {
        let call = self.call;
        let mut host = self.host()?;
        host.pass(STEP_NS);
        host.readable(call, Part::LossCount)?;
        let count = host.card.losses;
        host.end_of(Part::LossCount);
        Ok(count)
    }

    fn carrier(&mut self) -> Result<bool, OsError> {
        let call = self.call;
        let mut host = self.host()?;
        host.pass(STEP_NS);
        host.wait_for_lock(call);
        host.readable(call, Part::Carrier)?;
        if !host.up {
            return Err(failure(call, "invalid argument"));
        }
        let carrier = host.card.carrier;
        host.end_of(Part::Carrier);
        Ok(carrier)
    }

    fn steering_is_off(&mut self, steering: Steering) -> Result<bool, OsError> {
        let file = file_of(steering);
        Ok(self.host()?.steering.iter().all(|queue| queue[file] == 0))
    }

    fn switch_steering_off(&mut self, steering: Steering) -> Result<(), OsError> {
        let call = self.call;
        self.host()?.steer_nothing(call, file_of(steering))
    }

    fn read_clock(&mut self, index: u32) -> Result<[ClockSample; CLOCK_SAMPLES], OsError> {
        let call = self.call;
        let mut host = self.host()?;
        host.readable(call, Part::Clock)?;
        assert_eq!(i64::from(index), i64::from(host.card.clock_index));
        // Half of a sample on either side of the card's own time.
        let half_ns = if host.wide_clock_reads > 0 {
            host.wide_clock_reads -= 1;
            6_000
        } else {
            1_000
        };
        let mut is_none = false;
        let samples = std::array::from_fn(|_| {
            let host_before_ns = RAW_BEGIN_NS + host.now_ns;
            host.pass(half_ns);
            let card_ns = host.card.clock.at(host.now_ns);
            host.pass(half_ns);
            is_none |= card_ns < 0;
            ClockSample {
                host_before_ns,
                card_ns: card_ns.max(0).cast_unsigned(),
                host_after_ns: RAW_BEGIN_NS + host.now_ns,
            }
        });
        if is_none {
            return Err(failure(call, "a clock of the card below 0"));
        }
        Ok(samples)
    }
}

/// The system of the simulated host. The card is asked by the program's own [`Card`].
#[derive(Debug)]
pub(crate) struct Sim {
    host: Rc<RefCell<Host>>,
    /// The frames that `ready` counted, less those released.
    taken: Vec<Slot>,
    pub(crate) card: Card,
}

impl Sim {
    fn of(host: &Rc<RefCell<Host>>) -> Sim {
        Sim {
            host: Rc::clone(host),
            taken: Vec::new(),
            card: Card::default(),
        }
    }

    fn call(&self, call: Call) -> Result<(), OsError> {
        self.host.borrow_mut().call(call)
    }

    /// The answers to the questions of `call`.
    fn answers(&self, call: Call) -> Answers {
        Answers {
            host: Rc::clone(&self.host),
            call,
            begun: false,
        }
    }
}

impl System for Sim {
    fn now_ns(&self) -> u64 {
        self.host.borrow().now_ns
    }

    fn raw_ns(&mut self) -> Result<u64, OsError> {
        self.call(Call::RawNs)?;
        Ok(RAW_BEGIN_NS + self.host.borrow().now_ns)
    }

    fn sleep_ns(&mut self, ns: u64) {
        let mut host = self.host.borrow_mut();
        host.sure(Call::Sleep(ns));
        host.pass(ns);
    }

    fn pci_ids(&mut self) -> Result<Option<PciIds>, OsError> {
        self.call(Call::PciIds)?;
        Ok(self.host.borrow().pci)
    }

    fn link_state(&mut self) -> Result<Option<LinkState>, OsError> {
        self.card.state(&mut self.answers(Call::LinkState))
    }

    fn virtual_functions(&mut self) -> Result<u32, OsError> {
        self.call(Call::VirtualFunctions)?;
        Ok(self.host.borrow().virtual_functions)
    }

    fn driver(&mut self) -> Result<Driver, OsError> {
        Card::driver(&mut self.answers(Call::Driver))
    }

    fn os_release(&mut self) -> Result<Vec<u8>, OsError> {
        self.call(Call::OsRelease)?;
        Ok(self.host.borrow().os_release.clone())
    }

    fn kernel_release(&mut self) -> Result<String, OsError> {
        self.call(Call::KernelRelease)?;
        Ok(self.host.borrow().kernel_release.clone())
    }

    fn boot_id(&mut self) -> Result<BootId, OsError> {
        self.call(Call::BootId)?;
        let text = self.host.borrow().boot_id;
        BootId::decode(text).ok_or_else(|| failure(Call::BootId, text))
    }

    fn is_right(&mut self, setting: Setting) -> Result<bool, OsError> {
        Card::is_right(&mut self.answers(Call::IsRight(setting)), setting)
    }

    fn correct(&mut self, driver: KnownDriver, setting: Setting) -> Result<(), OsError> {
        let mut answers = self.answers(Call::Correct(setting));
        if answers.host()?.not_kept.contains(&setting) {
            return Ok(());
        }
        Card::correct(&mut answers, driver, setting)
    }

    fn set_stamp_filter_all(&mut self) -> Result<(), OsError> {
        Card::set_stamp_filter_all(&mut self.answers(Call::SetStampFilterAll))
    }

    fn stamp_filter_is_all(&mut self) -> Result<bool, OsError> {
        Card::stamp_filter_is_all(&mut self.answers(Call::StampFilterIsAll))
    }

    fn open_socket(&mut self) -> Result<(), OsError> {
        self.call(Call::OpenSocket)?;
        self.host.borrow_mut().socket = Some(Socket::default());
        Ok(())
    }

    fn ask_promiscuous(&mut self) -> Result<(), OsError> {
        self.call(Call::AskPromiscuous)?;
        self.host.borrow_mut().socket().promiscuous = true;
        Ok(())
    }

    fn ask_stamps(&mut self, mode: Mode) -> Result<(), OsError> {
        self.call(Call::AskStamps(mode))?;
        let mut host = self.host.borrow_mut();
        let from_ns = match mode {
            Mode::Adapter => host.now_ns,
            Mode::Host => host.now_ns + host.kernel_stamps_after_ns,
        };
        host.socket().stamps = Some((mode, from_ns));
        Ok(())
    }

    fn make_ring(&mut self) -> Result<(), OsError> {
        self.call(Call::MakeRing)?;
        let mut host = self.host.borrow_mut();
        host.socket().slots = host.slots;
        Ok(())
    }

    fn ignore_outgoing(&mut self) -> Result<bool, OsError> {
        self.call(Call::IgnoreOutgoing)?;
        let mut host = self.host.borrow_mut();
        let ignores = !host.outgoing_not_ignored;
        host.socket().ignores_outgoing = ignores;
        Ok(ignores)
    }

    fn bind(&mut self) -> Result<(), OsError> {
        self.call(Call::Bind)?;
        let mut host = self.host.borrow_mut();
        let up = host.up;
        host.socket().bind(up);
        Ok(())
    }

    fn stop_requested(&mut self) -> Result<bool, OsError> {
        self.call(Call::StopRequested)?;
        let mut host = self.host.borrow_mut();
        host.stop_told = host.stop;
        Ok(host.stop)
    }

    fn ready(&mut self) -> usize {
        let mut host = self.host.borrow_mut();
        host.sure(Call::Ready);
        self.taken = host.socket().ring.iter().cloned().collect();
        self.taken.len()
    }

    fn frame(&self, place: usize) -> Result<Frame<'_>, OsError> {
        let slot = self.taken.get(place).expect("a frame that `ready` counted");
        slot.frame()
    }

    fn release(&mut self, count: usize) {
        let mut host = self.host.borrow_mut();
        host.sure(Call::Release(count));
        self.taken.drain(..count);
        host.socket().ring.drain(..count);
    }

    fn wait(&mut self, ms: u32) -> Result<(), OsError> {
        let call = Call::Wait(ms);
        self.call(call)?;
        let mut host = self.host.borrow_mut();
        let until_ns = host.now_ns + u64::from(ms) * MS;
        while host.now_ns < until_ns
            && (!host.stop || host.stop_told)
            && !host.socket().is_readable()
        {
            let next_ns = host.next_event_ns().unwrap_or(until_ns).min(until_ns);
            let ns = next_ns - host.now_ns;
            host.pass(ns);
        }
        host.socket().take_error(call)
    }

    fn drops(&mut self) -> Result<u32, OsError> {
        self.call(Call::Drops)?;
        Ok(std::mem::take(&mut self.host.borrow_mut().socket().drops))
    }

    fn socket_error(&mut self) -> Result<(), OsError> {
        self.call(Call::SocketError)?;
        self.host
            .borrow_mut()
            .socket()
            .take_error(Call::SocketError)
    }

    fn link(&mut self) -> Result<LinkRead, OsError> {
        Card::link(&mut self.answers(Call::Link))
    }

    fn card(&mut self, driver: KnownDriver) -> Result<CardRead, OsError> {
        self.card.read(&mut self.answers(Call::Card), driver)
    }

    fn tx_timeouts(&mut self, driver: KnownDriver) -> Result<u64, OsError> {
        self.card
            .tx_timeouts(&mut self.answers(Call::TxTimeouts), driver)
    }

    fn clock(&mut self) -> Result<[ClockSample; CLOCK_SAMPLES], OsError> {
        self.card.clock(&mut self.answers(Call::Clock))
    }
}

#[cfg(test)]
mod tests;
