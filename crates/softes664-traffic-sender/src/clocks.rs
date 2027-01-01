// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The clocks, links and counts of the ports during a sending. A frame has a time by the raw clock of the machine
//! (`CLOCK_MONOTONIC_RAW`), and its card waits for one by its own clock. So the clock of each card is read
//! against the raw one, again and again, and never set or steered ([`mod@card`]). The system time plays no
//! part.
//!
//! [`Clocks`] is a thread that looks at the clocks, the links and what the cards have sent every 100 ms. The one
//! that sends asks it for its [`State`] and judges the counts, as it knows the frames ([`mod@crate::send`]).

use std::collections::BTreeSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use softes664_capture_agent::ends::OsError;

use crate::count::{Loss, Part, Reading};
use crate::host::{ClockReading, Host};
use crate::proto::Fault;
use crate::refuse::{PortRefusal, Refusal};
use card::{Card, Line, SILENT_AT_MOST_NS};

pub mod card;

/// The time between two looks.
pub(crate) const LOOK_EVERY: Duration = Duration::from_millis(100);

/// What the clocks and links are like, by the last look at them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct State {
    /// Every port has its link and the line of its clock. Frames can be sent.
    pub is_right: bool,
    /// What could not be read before the frames began: there is no use in waiting any longer.
    pub unread: Option<Refusal>,
    /// Nobody looks any more: no frame may follow.
    pub end_now: bool,
    /// How many looks were made. What happens now is seen by the second look from here at the latest:
    /// the next one may have begun already.
    pub looks: u64,
    /// The ports, in the order in which they were given.
    pub ports: Vec<PortState>,
}

/// What a port is like.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PortState {
    /// The line of its clock, by which its card is told the time of a frame. `None` from a lost link until it
    /// is back and the clock has its line again: no frame may be handed to the port.
    pub line: Option<Line>,
    /// The raw time of the last good reading of its clock.
    pub clock_ns: Option<i64>,
    /// The times in which frames could be handed to it by a `line`, since the beginning; a lost link ends one. A
    /// port whose last part is another one than before has to be brought back to sending. Until the frames begin
    /// there is one at most, which begins anew with each look. Who asks less often than there are looks misses
    /// the readings between.
    pub parts: Vec<Part>,
    /// What went wrong since the frames began: `link`, `clock`.
    pub faults: BTreeSet<Fault>,
}

/// The thread that looks. It ends when this is dropped or [`Clocks::end`] is called, and has ended then;
/// what has changed is put back after that, not before, as the thread restarts a card after a cut.
#[derive(Debug)]
pub struct Clocks {
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
}

/// What the thread and the others have in common.
#[derive(Debug, Default)]
struct Shared {
    told: Mutex<Told>,
    end: AtomicBool,
}

/// What one tells the other.
#[derive(Debug, Default)]
struct Told {
    state: State,
    /// The frames have begun: from here on what is wrong is a fault.
    begun: bool,
}

impl Shared {
    fn told(&self) -> MutexGuard<'_, Told> {
        // What is in it is replaced as a whole.
        self.told.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Clocks {
    /// Begins to look at the clocks and links of `ports`, whose settings are made, on `host`.
    ///
    /// Implements: TOR-CAPAG-041
    #[must_use]
    pub fn start(ports: &[&str], mut host: impl Host + Send + 'static) -> Clocks {
        let (mut clocks, mut worker) = Clocks::without_a_thread(ports);
        clocks.thread = Some(thread::spawn(move || {
            while !worker.is_told_to_end() {
                worker.look(&mut host);
                host.wait(LOOK_EVERY);
            }
        }));
        clocks
    }

    /// The same without the thread: the work is done by whoever has the second one look every
    /// [`LOOK_EVERY`].
    pub(crate) fn without_a_thread(ports: &[&str]) -> (Clocks, Worker) {
        let keeper = Keeper::new(ports);
        let shared = Arc::new(Shared::default());
        shared.told().state = keeper.state();
        let clocks = Clocks {
            shared: Arc::clone(&shared),
            thread: None,
        };
        (clocks, Worker { keeper, shared })
    }

    /// What the clocks and links are like. A look is made every 100 ms.
    #[must_use]
    pub fn state(&self) -> State {
        let mut state = self.shared.told().state.clone();
        if self.thread.as_ref().is_some_and(JoinHandle::is_finished) {
            // It has failed: nobody knows how the clocks go on.
            state.is_right = false;
            state.end_now = true;
            for port in &mut state.ports {
                port.line = None;
                port.faults.insert(Fault::Clock);
            }
        }
        state
    }

    /// Says that the frames begin, if clocks and links are right at this moment, and whether they are.
    /// From here on what goes wrong is kept as a fault.
    #[must_use]
    pub fn begin(&self) -> bool {
        let mut told = self.shared.told();
        told.begun |= told.state.is_right;
        told.begun
    }

    /// Ends the thread and waits for its end, 100 ms and the time of a reading.
    pub fn end(self) {
        drop(self);
    }
}

impl Drop for Clocks {
    fn drop(&mut self) {
        self.shared.end.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            // One that has failed has ended as well.
            let _ = thread.join();
        }
    }
}

/// What the thread does, without the waiting.
#[derive(Debug)]
pub(crate) struct Worker {
    keeper: Keeper,
    shared: Arc<Shared>,
}

impl Worker {
    /// The [`Clocks`] are gone or were told to end: there may be no further look.
    pub(crate) fn is_told_to_end(&self) -> bool {
        self.shared.end.load(Ordering::Relaxed)
    }

    /// Looks once and tells what it has found.
    pub(crate) fn look(&mut self, host: &mut impl Host) {
        let seen = self.keeper.look(host);
        // Judged under the lock, so that what is seen after `begin` counts as after it.
        let mut told = self.shared.told();
        self.keeper.judge(seen, told.begun);
        told.state = self.keeper.state();
    }
}

/// The rule of the work: what is read, and what follows from it.
#[derive(Debug)]
pub(crate) struct Keeper {
    ports: Vec<Port>,
    /// All looks.
    made: u64,
    /// The frames had begun at the last look.
    begun: bool,
    unread: Option<Refusal>,
}

/// A port with what is known of it.
#[derive(Debug, Default)]
struct Port {
    name: String,
    card: Card,
    /// The link was there at the last look.
    linked: bool,
    /// When the first look began since which it was there before and behind each one: no restart that came with
    /// a loss is behind this time.
    well_since_ns: Option<i64>,
    /// How often the link has gone, by the last look.
    losses: Option<u32>,
    /// The times in which it could send, as in [`PortState::parts`].
    parts: Vec<Part>,
    /// The card was restarted since the link went, so that no frame is left in it.
    emptied: bool,
    /// Frames may be handed over by the line of its card.
    goes: bool,
    faults: BTreeSet<Fault>,
}

/// What is found of a port at a look.
pub(crate) struct Seen {
    /// The raw time before it.
    now_ns: i64,
    clock: Result<ClockReading, OsError>,
    count: Result<Counted, OsError>,
    /// Whether its link is there, and how often it has gone.
    link: Result<(bool, u32), OsError>,
}

/// What the card had sent at a look, and the raw times around the reading.
struct Counted {
    before_ns: i64,
    after_ns: i64,
    sent: u64,
}

impl Counted {
    fn read(port: &str, host: &mut impl Host) -> Result<Counted, OsError> {
        Ok(Counted {
            before_ns: host.raw_ns(),
            sent: host.frames_sent(port)?,
            after_ns: host.raw_ns(),
        })
    }
}

impl Keeper {
    pub(crate) fn new(ports: &[&str]) -> Keeper {
        let port = |name: &&str| Port {
            name: (*name).to_owned(),
            ..Port::default()
        };
        Keeper {
            ports: ports.iter().map(port).collect(),
            made: 0,
            begun: false,
            unread: None,
        }
    }

    /// Looks at each port.
    pub(crate) fn look(&mut self, host: &mut impl Host) -> Vec<Seen> {
        let begun = self.begun;
        let ports = self.ports.iter_mut();
        ports.map(|port| port.look(begun, host)).collect()
    }

    /// Draws the conclusions of a look; `begun` tells whether the frames have begun.
    pub(crate) fn judge(&mut self, seen: Vec<Seen>, begun: bool) {
        self.made += 1;
        self.begun = begun;
        for (port, seen) in self.ports.iter_mut().zip(seen) {
            if let Err(why) = port.judge(seen, self.made, begun)
                && !begun
            {
                let refusal = Refusal::of_port(&port.name, PortRefusal::Unread(why));
                self.unread.get_or_insert(refusal);
            }
        }
    }

    pub(crate) fn state(&self) -> State {
        let port_state = |port: &Port| PortState {
            line: port.card.line().filter(|_| port.goes),
            clock_ns: port.card.read_ns(),
            parts: port.parts.clone(),
            faults: port.faults.clone(),
        };
        State {
            is_right: self.unread.is_none() && self.ports.iter().all(|port| port.goes),
            unread: self.unread.clone(),
            end_now: false,
            looks: self.made,
            ports: self.ports.iter().map(port_state).collect(),
        }
    }
}

impl Port {
    /// Reads the clock and the count, and then looks at the link. The order counts: a restart of the card takes
    /// the link before it sets the clock and clears the count (`igb_watchdog_task`, `igb_reset`), so either is
    /// followed by a look that shows the loss.
    ///
    /// Implements: TOR-CAPAG-041, TOR-CAPAG-044
    fn look(&mut self, begun: bool, host: &mut impl Host) -> Seen {
        Seen {
            now_ns: host.raw_ns(),
            clock: host.read_clock(&self.name),
            count: Counted::read(&self.name, host),
            link: self.look_at_link(begun, host),
        }
    }

    /// Looks whether the link is there, and how often it has gone. When the frames have `begun` and it is
    /// still gone since the last look, the card is restarted, once.
    ///
    /// A card may have a frame in it whose time came without a link, and sends it when the link is
    /// back, however late that is. The driver restarts the card only when frames wait in its ring
    /// (`igb_watchdog_task`), and this one has left it. At the first look that finds the link gone it is
    /// too early: a frame that is just being handed over could get into the card after the restart. When the
    /// link is back by the second one, it is too late.
    ///
    /// Implements: TOR-CAPAG-040, TOR-CAPAG-045
    fn look_at_link(&mut self, begun: bool, host: &mut impl Host) -> Result<(bool, u32), OsError> {
        let link = (host.has_link(&self.name)?, host.link_losses(&self.name)?);
        if link.0 {
            self.emptied = false;
        } else if begun && !self.linked && !self.emptied {
            // One that fails is tried again with the next look.
            self.emptied = host.restart_card(&self.name).is_ok();
        }
        Ok(link)
    }

    /// Judges what was `seen` of it at the look with the number `look`.
    ///
    /// The clock has a line in use as long as the port goes on sending. From a loss on it has none until the link
    /// was there before and after a reading: whichever restart sets the clock meanwhile, the driver's or that
    /// of [`Port::look_at_link`], and how often, its line begins anew. A count is good under the same condition,
    /// and the port does not begin to send without one. When the link is there and the clock cannot be read for 1 s,
    /// that is a fault of the clock, whether the port sends or not.
    ///
    /// # Errors
    /// What could not be read. Once the frames have `begun` that alone is no fault.
    ///
    /// Implements: TOR-CAPAG-044, TOR-CAPAG-045
    fn judge(&mut self, seen: Seen, look: u64, begun: bool) -> Result<(), OsError> {
        let Seen {
            now_ns,
            clock,
            count,
            link,
        } = seen;
        // A link that cannot be looked at is as good as none.
        let (linked, losses) = match link {
            Ok((linked, losses)) => (linked, Some(losses)),
            Err(_) => (false, None),
        };
        let has_gone = !linked || self.losses.is_some_and(|before| Some(before) != losses);
        let was_linked = std::mem::replace(&mut self.linked, linked);
        self.losses = losses.or(self.losses);
        if has_gone && begun {
            self.faults.insert(Fault::Link);
        }
        let in_use = begun && self.goes && !has_gone;
        let reading = clock.as_ref().ok().copied();
        if !self.card.take(now_ns, reading, in_use) {
            self.faults.insert(Fault::Clock);
        }
        let is_well = was_linked && !has_gone;
        let since_ns = self.well_since_ns.unwrap_or(now_ns);
        self.well_since_ns = is_well.then_some(since_ns);
        let read_ns = self.card.read_ns().filter(|read_ns| *read_ns >= since_ns);
        if begun && is_well && now_ns - read_ns.unwrap_or(since_ns) > SILENT_AT_MOST_NS {
            self.faults.insert(Fault::Clock);
        }
        let reading = count.as_ref().ok().map(|counted| Reading {
            look,
            before_ns: counted.before_ns,
            after_ns: counted.after_ns,
            sent: counted.sent,
        });
        let has_base = self.goes || reading.is_some();
        let goes = is_well && read_ns.is_some() && self.card.line().is_some() && has_base;
        let went = std::mem::replace(&mut self.goes, goes);
        if !begun {
            self.parts.clear();
        }
        match (self.parts.last_mut(), reading) {
            (Some(part), Some(reading)) if went && goes => part.last = reading,
            (Some(part), _) if went && !goes => {
                let at_ns = now_ns;
                part.loss = Some(Loss { look, at_ns });
            }
            (_, Some(reading)) if goes => self.parts.push(Part::new(reading)),
            _ => {}
        }
        clock?;
        count?;
        link.map(|_| ())
    }
}

#[cfg(test)]
mod tests;
