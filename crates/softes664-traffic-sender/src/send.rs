// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The sending: which frame is handed over to which port at what time, and what is said of it in the
//! end (TOR-CAPAG-040, TOR-CAPAG-043, TOR-CAPAG-044).
//!
//! [`Sending`] is a rule without a thread or a clock of its own. The one that sends calls
//! [`Sending::turn`] with what is known at that moment, a [`Look`], and waits as long as it says:
//!
//! ```text
//! let mut sending = Sending::prepare(files, &mut host)?;
//! // `ready` is said here, and `begin` awaited
//! sending.begin(&clocks.state());
//! // The thread takes its real-time priority, and says `begun`.
//! while let Some(time) = sending.turn(&look(), &mut host) {
//!     host.wait(time);
//! }
//! let ports = sending.into_sent();
//! ```
//!
//! Both files have one beginning, 0.4 s after the first turn, which reads the clock for it. A frame is
//! handed over 0.4 s before its time, or as soon as the ring of the card has room for it; the card alone
//! waits for the time. All times are those of the raw clock of the machine, by which the times of a file count,
//! and each card is told them by its own clock ([`PortState::line`]). The raw clock is read before and after a
//! hand-over: that a frame was with the card in time is known of each one. One that is refused is tried again
//! until its time has come. A port whose link is lost gets no frame until its clock has a line again, and goes
//! on with the first one that is then due in 0.4 s or more. Frames that were refused because of the cut are no fault
//! beside `link`; one whose time came while the thread was held up is late, cut or not.
//!
//! The card counts what it sends. Each look at that ([`Part`]) is held against the frames that were handed over
//! until then: as many have to have left as had their time before it, and no more than were handed over. What is
//! sent of a port is the sum of its parts, each up to its last look.

use std::collections::BTreeSet;
use std::num::NonZeroU64;
use std::ops::RangeInclusive;
use std::time::Duration;

use scope_core::frame::Net;
use scope_file::traffic::{Frame, Traffic, wrong_fcs};

use crate::clocks::card::Line;
use crate::clocks::{PortState, State};
use crate::count::{COUNTED_AFTER_NS, Loss, Part, Tally, expected};
use crate::host::Host;
use crate::proto::{Fault, Network, SentPort};
use crate::refuse::{PortRefusal, Refusal};

/// How long before its time a frame is handed over at the earliest. The card takes one that is more than 0.5 s
/// away for one that has passed; the rest is for the clocks and the way there.
pub(crate) const LEAD_NS: i64 = 400_000_000;
/// The beginning of both files after the first turn, so that the first frame has its whole lead.
const BEGIN_AFTER_NS: i64 = LEAD_NS;
/// The most frames of a port in the ring of its card. Each takes two of the 4096 places, and the driver frees
/// them late.
pub(crate) const IN_CARD: usize = 1_900;
/// The least lead ([`lead_ns`]) that every frame of a file has to have: for so long the thread that sends may
/// be held up.
pub(crate) const LEAST_LEAD_NS: i64 = 62_000_000;
/// A frame whose time is nearer than this is not handed over any more, and one that was nearer when it was
/// with the card is told as late: the card may send it at a wrong time.
const LEAST_AHEAD_NS: i64 = 1_000_000;
/// After this time a refused frame is tried again. A full ring empties by itself.
const RETRY_NS: i64 = 1_000_000;
/// A frame that ran out of time so soon after a refusal did so because of it: until the next try, and as much for a
/// thread that comes a little late to it. Later the thread was held up.
const REFUSED_FOR_NS: i64 = 2 * RETRY_NS;
/// The longest wait: a command to stop is seen after it.
const LONGEST_WAIT: Duration = Duration::from_millis(100);
/// The time between two turns when all frames are with the cards and the last count is awaited.
const REST: Duration = Duration::from_millis(10);
/// After so many looks at the links all that was before is seen ([`State::looks`]).
const LOOKS_TO_SEE: u64 = 2;
/// The longest wait for the look that counts the last frames.
const LAST_LOOK_WITHIN_NS: i64 = 2_000_000_000;
/// The longest time between the last count and the look that finds the link lost. What was sent in it is not
/// known.
const UNCOUNTED_AT_MOST_NS: i64 = 500_000_000;

/// A traffic file and the port that it goes out of.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Outgoing {
    /// The name of its interface.
    pub port: String,
    /// The SHA-256 of the file, 64 lower case hex digits.
    pub file_sha256: String,
    /// What is in it.
    pub traffic: Traffic,
}

impl Outgoing {
    /// The network of the file.
    #[must_use]
    pub fn network(&self) -> Network {
        match self.traffic.net {
            Net::A => Network::A,
            Net::B => Network::B,
        }
    }
}

/// How long before its time the frame at `place` of `frames` is handed over, if nothing holds it up: when the
/// ring has room for it, which is when the frame [`IN_CARD`] places before it leaves.
///
/// Implements: TOR-CAPAG-040
pub(crate) fn lead_ns(frames: &[Frame], place: usize) -> i64 {
    let Some(before) = place.checked_sub(IN_CARD) else {
        return LEAD_NS;
    };
    let ns = frames[place].t_ns.saturating_sub(frames[before].t_ns);
    i64::try_from(ns).map_or(LEAD_NS, |ns| ns.min(LEAD_NS))
}

/// What is known at a turn.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Look {
    /// The sending is to end: the caller has said so or is gone, or the program is to end.
    pub stop: bool,
    /// The clocks and links ([`Clocks::state`](crate::clocks::Clocks::state)), the ports in the order
    /// of the files.
    pub state: State,
}

/// The sending of one or two files. Its times are those of [`Host::raw_ns`].
#[derive(Debug)]
pub struct Sending {
    /// The time 0 of both files, from the first turn on.
    begin_ns: i64,
    ports: Vec<Port>,
    phase: Phase,
}

/// How far the sending is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    /// There was no turn yet.
    New,
    /// The frames are handed over.
    Sending,
    /// The last ones go out and are counted.
    Resting,
    /// Everything is known.
    Over,
}

/// What has become of a frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Fate {
    /// Its time has not come.
    Open,
    /// It was handed over. Whether the driver has dropped it all the same, only the count shows.
    Handed,
    /// The same, but too near to its time.
    Late,
    /// Its time had come before it was handed over; until then it may have been refused.
    Lost,
    /// It was left out, as its port had no link or the sending was stopped. One that ran out of time while it was
    /// refused is `Lost` until a look tells that this was for want of the link.
    LeftOut,
}

/// A port with its file.
#[derive(Debug)]
struct Port {
    file: Outgoing,
    /// What has become of each frame of the file.
    fates: Vec<Fate>,
    /// The place of the next frame.
    next: usize,
    /// The part of its sending in which it gets frames, by its place in [`PortState::parts`]; `None` while its link
    /// is lost.
    part: Option<usize>,
    /// The frames that the card can have sent in it.
    tally: Tally,
    /// What the card has to count for the frames handed over in it.
    handed: u64,
    /// What the card has sent in the parts before.
    counted: u64,
    /// How many parts have ended.
    cuts: u64,
    /// The look whose count was judged last.
    judged: u64,
    /// A count that was not right.
    suspected: Option<Suspected>,
    /// The time by which everything has to be over that was done with a frame: the latest launch time of those
    /// that were handed over, and that of the last one that was dealt with.
    last_ns: i64,
    /// The port refuses its frames, since the last one that it took.
    held_back: Option<HeldBack>,
    /// The least time by which a frame was with the card before its launch time.
    least_ahead_ns: Option<i64>,
    /// Nothing about its frames is open any more.
    is_over: bool,
    /// What the card has sent, once it is over, if that is known.
    sent: Option<u64>,
    faults: BTreeSet<Fault>,
    /// The first thing that is told as a fault of its own, for people.
    trouble: Option<String>,
    /// The first one that belonged to a cut: said only when nothing else is.
    excused: Option<String>,
}

/// The frames from `place` on are not handed over, as that one is refused and holds up those behind it. Those before
/// the next frame have run out of time because of it. Whether that was for want of the link, the next looks tell.
#[derive(Debug)]
struct HeldBack {
    place: usize,
    /// The number of the last look before it was refused first.
    look: u64,
    /// When a frame was refused last.
    at_ns: i64,
    /// Why the first one was, for people.
    why: String,
}

/// Something that was not right, of which it is not known yet whether that was because of a lost link.
#[derive(Debug)]
struct Suspected {
    /// The number of the last look when it was found.
    look: u64,
    at_ns: i64,
    /// What was not right, for people.
    why: String,
}

impl Sending {
    /// Makes everything that sending `files` needs, on ports that are set: their sockets, and a place for each
    /// frame. Nothing of it is left to be made once the frames have begun.
    ///
    /// # Errors
    /// A socket cannot be opened.
    pub fn prepare(files: Vec<Outgoing>, host: &mut impl Host) -> Result<Sending, Refusal> {
        let mut ports = Vec::new();
        for file in files {
            let frames = &file.traffic.frames;
            let with_wrong_fcs = frames.iter().any(|frame| frame.bad_fcs);
            host.open_sockets(&file.port, with_wrong_fcs)
                .map_err(|why| Refusal::of_port(&file.port, PortRefusal::NotSet(why)))?;
            ports.push(Port {
                fates: vec![Fate::Open; frames.len()],
                next: 0,
                part: None,
                tally: Tally::from(0),
                handed: 0,
                counted: 0,
                cuts: 0,
                judged: 0,
                suspected: None,
                last_ns: 0,
                held_back: None,
                least_ahead_ns: None,
                is_over: false,
                sent: None,
                faults: BTreeSet::new(),
                trouble: None,
                excused: None,
                file,
            });
        }
        Ok(Sending {
            begin_ns: 0,
            ports,
            phase: Phase::New,
        })
    }

    /// Notes from where on is counted, by the present `state` of the ports, which was right when the frames were said
    /// to begin. No frame is handed over before the first [`Sending::turn`].
    pub fn begin(&mut self, state: &State) {
        for (port, state) in self.ports.iter_mut().zip(&state.ports) {
            port.part = state.parts.len().checked_sub(1);
        }
    }

    /// Does what is to be done now, by `look`, which was made right before; one frame is handed over at
    /// most. Gives the time to wait until the next turn, 100 ms at most; `None` when the sending is
    /// over.
    ///
    /// Implements: TOR-CAPAG-040
    pub fn turn(&mut self, look: &Look, host: &mut impl Host) -> Option<Duration> {
        if self.phase == Phase::Over {
            return None;
        }
        let state = &look.state;
        for (port, port_state) in self.ports.iter_mut().zip(&state.ports) {
            port.heed(port_state, state.looks, self.begin_ns);
        }
        let now_ns = host.raw_ns();
        if self.phase == Phase::New {
            self.begin_ns = now_ns.saturating_add(BEGIN_AFTER_NS);
            self.ports.iter_mut().for_each(|port| port.last_ns = now_ns);
        }
        let mut wait = REST;
        if self.phase != Phase::Resting {
            let more = self.send(look, now_ns, host);
            self.phase = more.map_or(Phase::Resting, |_| Phase::Sending);
            wait = more.unwrap_or(REST);
        }
        for (port, port_state) in self.ports.iter_mut().zip(&state.ports) {
            port.finish(port_state, now_ns, state.end_now);
        }
        if self.phase == Phase::Resting && self.ports.iter().all(|port| port.is_over) {
            for (port, port_state) in self.ports.iter_mut().zip(&state.ports) {
                port.faults.extend(&port_state.faults);
            }
            self.phase = Phase::Over;
            return None;
        }
        Some(wait.min(LONGEST_WAIT))
    }

    /// The time 0 of the files, once there was a turn.
    #[must_use]
    pub fn begin_ns(&self) -> i64 {
        self.begin_ns
    }

    /// What was sent on each port, in the order of the files, once [`Sending::turn`] has given `None`.
    ///
    /// Implements: TOR-CAPAG-043, TOR-CAPAG-044
    #[must_use]
    pub fn into_sent(self) -> Vec<SentPort> {
        self.ports.into_iter().map(Port::into_sent).collect()
    }

    /// What went wrong first on each network, for people: more than the words of the faults say.
    #[must_use]
    pub fn troubles(&self) -> Vec<String> {
        let trouble = |port: &Port| {
            let trouble = port.trouble.as_ref().or(port.excused.as_ref())?;
            Some(format!("network {:?}: {trouble}", port.file.network()))
        };
        self.ports.iter().filter_map(trouble).collect()
    }

    /// Hands the next frame over if it is time for it at `now_ns`, and gives the time to wait; `None` when there
    /// are no more frames, or no more may follow.
    fn send(&mut self, look: &Look, now_ns: i64, host: &mut impl Host) -> Option<Duration> {
        if self.ports.iter().all(Port::is_at_its_end) {
            return None;
        }
        if look.stop || look.state.end_now {
            for port in &mut self.ports {
                port.leave_out_the_rest();
                if look.stop {
                    port.faults.insert(Fault::Stopped);
                }
            }
            return None;
        }
        let begin_ns = self.begin_ns;
        let looks = look.state.looks;
        for (port, state) in self.ports.iter_mut().zip(&look.state.ports) {
            if port.part.is_none() && !port.is_at_its_end() {
                port.stay_away_or_return(begin_ns, now_ns, state);
            }
        }
        // The first of equal ones is taken: network by network.
        let next = |ports: &[Port]| {
            let ports = ports
                .iter()
                .enumerate()
                .filter(|(_, port)| port.part.is_some());
            let dues = ports.filter_map(|(at, port)| Some((port.due_ns(begin_ns)?, at)));
            dues.min()
        };
        if let Some((due_ns, at)) = next(&self.ports)
            && due_ns <= now_ns
            && let Some(launch_ns) = self.ports[at].launch_ns(begin_ns)
            && let Some(line) = &look.state.ports[at].line
        {
            self.ports[at].hand_over(launch_ns, line, now_ns, looks, host);
        }
        let Some((due_ns, _)) = next(&self.ports) else {
            // Nobody has frames but a port that is away.
            return Some(LONGEST_WAIT);
        };
        Some(until(due_ns, now_ns))
    }
}

/// The time from `now_ns` until `at_ns`; none when that has passed.
fn until(at_ns: i64, now_ns: i64) -> Duration {
    Duration::from_nanos(at_ns.saturating_sub(now_ns).max(0).cast_unsigned())
}

/// What is said of the frame at `place`, for people.
fn of_frame(place: usize, why: &str) -> String {
    format!("frame {}: {why}", place + 1)
}

impl Port {
    fn frames(&self) -> &[Frame] {
        &self.file.traffic.frames
    }

    fn is_at_its_end(&self) -> bool {
        self.next == self.fates.len()
    }

    /// The time of the next frame, when the time 0 of the files is `begin_ns`. One that is beyond all times gets
    /// the last one there is, which never comes.
    ///
    /// Implements: TOR-CAPAG-040
    fn launch_ns(&self, begin_ns: i64) -> Option<i64> {
        let frame = self.frames().get(self.next)?;
        let t_ns = i64::try_from(frame.t_ns).unwrap_or(i64::MAX);
        Some(begin_ns.saturating_add(t_ns))
    }

    /// When the next frame is to be handed over, or to be tried again.
    ///
    /// Implements: TOR-CAPAG-040
    fn due_ns(&self, begin_ns: i64) -> Option<i64> {
        let launch_ns = self.launch_ns(begin_ns)?;
        let due_ns = launch_ns.saturating_sub(lead_ns(self.frames(), self.next));
        let held_back = self.held_back.as_ref();
        Some(held_back.map_or(due_ns, |held| {
            due_ns.max(held.at_ns.saturating_add(RETRY_NS))
        }))
    }

    /// Goes on to the frame behind the next one, of which that has become what `fate` says.
    fn pass(&mut self, fate: Fate) {
        self.fates[self.next] = fate;
        self.next += 1;
    }

    /// The frame at `place` was lost or late, because of `why`: a fault of its own.
    fn missed(&mut self, place: usize, why: &str) {
        self.faults.insert(Fault::Late);
        self.trouble.get_or_insert_with(|| of_frame(place, why));
    }

    /// The time of the next frame, `launch_ns`, has come before it was handed over. When the port has refused it or
    /// those before it until then, the looks tell whether that was a cut; else the thread was held up, and nobody can
    /// say that the port would have refused it.
    fn run_out(&mut self, launch_ns: i64) {
        let until_ns = launch_ns.saturating_sub(LEAST_AHEAD_NS);
        let held_back = self.held_back.as_ref();
        if held_back.is_none_or(|held| until_ns > held.at_ns.saturating_add(REFUSED_FOR_NS)) {
            self.end_refusals();
            self.missed(self.next, "its time had come before it was handed over");
        }
        self.pass(Fate::Lost);
    }

    /// The port has not refused its frames for want of the link: those that ran out of time in it are late.
    fn end_refusals(&mut self) {
        if let Some(held) = self.held_back.take_if(|held| held.place < self.next) {
            self.missed(held.place, &held.why);
        }
        self.held_back = None;
    }

    /// Heeds the state of its link and the count of its card at the look with the number `looks`, until it is over.
    fn heed(&mut self, state: &PortState, looks: u64, begin_ns: i64) {
        let Some(part) = self.part.filter(|_| !self.is_over) else {
            return;
        };
        let part = &state.parts[part];
        if let Some(loss) = part.loss {
            self.end_part(part, loss, begin_ns);
            return;
        }
        self.judge(part, begin_ns);
        let is_seen = |at: u64| looks >= at + LOOKS_TO_SEE;
        if let Some(suspected) = self.suspected.take_if(|suspected| is_seen(suspected.look)) {
            self.miscounted(suspected.why);
        }
        let has_lost = |held: &HeldBack| held.place < self.next && is_seen(held.look);
        if self.held_back.as_ref().is_some_and(has_lost) {
            self.end_refusals();
        }
    }

    /// Leaves out the frames whose time to be handed over has passed, and goes on if it may.
    ///
    /// Implements: TOR-CAPAG-040
    fn stay_away_or_return(&mut self, begin_ns: i64, now_ns: i64, state: &PortState) {
        let soon_ns = now_ns.saturating_add(LEAD_NS);
        while self.launch_ns(begin_ns).is_some_and(|at| at < soon_ns) {
            self.pass(Fate::LeftOut);
        }
        if state.line.is_some() {
            self.part = state.parts.len().checked_sub(1);
            self.tally = Tally::from(self.next);
            self.handed = 0;
        }
    }

    /// Hands the next frame over, whose time is `launch_ns`, which its card is told by `line`, unless it is too
    /// late for that at `now_ns`. One that is refused stays the next one.
    ///
    /// Implements: TOR-CAPAG-040, TOR-CAPAG-044
    fn hand_over(
        &mut self,
        launch_ns: i64,
        line: &Line,
        now_ns: i64,
        looks: u64,
        host: &mut impl Host,
    ) {
        if launch_ns < now_ns.saturating_add(LEAST_AHEAD_NS) {
            self.last_ns = self.last_ns.max(now_ns);
            self.run_out(launch_ns);
            return;
        }
        let frame = &self.file.traffic.frames[self.next];
        let fcs = frame.bad_fcs.then(|| wrong_fcs(&frame.bytes));
        let card_ns = line.card_ns(launch_ns);
        if let Err(why) = host.hand_over(&self.file.port, &frame.bytes, fcs, card_ns) {
            let held_back = self.held_back.get_or_insert_with(|| HeldBack {
                place: self.next,
                look: looks,
                at_ns: now_ns,
                why: why.to_string(),
            });
            held_back.at_ns = now_ns;
            return;
        }
        // The card has it. Only the time now shows that it had it before the launch time.
        let returned_ns = host.raw_ns();
        self.last_ns = self.last_ns.max(launch_ns).max(returned_ns);
        self.handed += expected(frame);
        self.end_refusals();
        let ahead_ns = launch_ns.saturating_sub(returned_ns);
        let least_ns = self.least_ahead_ns.unwrap_or(ahead_ns);
        self.least_ahead_ns = Some(least_ns.min(ahead_ns));
        if ahead_ns < LEAST_AHEAD_NS {
            let us = ahead_ns.div_euclid(1_000);
            let why = format!("it was with the card only {us} us before its time");
            self.missed(self.next, &why);
            self.pass(Fate::Late);
        } else {
            self.pass(Fate::Handed);
        }
    }

    fn leave_out_the_rest(&mut self) {
        // The next one has not run out of time.
        self.held_back.take_if(|held| held.place == self.next);
        self.fates[self.next..].fill(Fate::LeftOut);
        self.next = self.fates.len();
    }

    /// Settles what the card has sent once every frame has been dealt with, at `now_ns`: the count is read 2 ms after
    /// the last of them, with the link there, and the clock after it as well, by which it went out. `nobody_looks`
    /// tells that no look is to come.
    ///
    /// Implements: TOR-CAPAG-043, TOR-CAPAG-044
    fn finish(&mut self, state: &PortState, now_ns: i64, nobody_looks: bool) {
        if self.is_over || !self.is_at_its_end() {
            return;
        }
        let Some(part) = self.part else {
            // Its link is lost, and what the card had sent until then is known.
            self.sent = Some(self.counted);
            self.is_over = true;
            return;
        };
        let part = &state.parts[part];
        let settled_ns = self.last_ns.saturating_add(COUNTED_AFTER_NS);
        let is_counted = part.last.before_ns >= settled_ns;
        let has_clock = state.clock_ns.is_some_and(|at_ns| at_ns >= self.last_ns);
        if is_counted && part.sent() != self.handed {
            self.suspect(part, self.handed..=self.handed);
        }
        let suspected_ns = self.suspected.as_ref().map(|suspected| suspected.at_ns);
        let since_ns = suspected_ns.map_or(self.last_ns, |at_ns| at_ns.max(self.last_ns));
        let waits = now_ns < since_ns.saturating_add(LAST_LOOK_WITHIN_NS) && !nobody_looks;
        if waits && (!is_counted || !has_clock || suspected_ns.is_some()) {
            return;
        }
        self.is_over = true;
        if let Some(suspected) = self.suspected.take() {
            self.miscounted(suspected.why);
        }
        self.end_refusals();
        if is_counted {
            self.sent = Some(self.counted + part.sent());
        } else {
            let handed = self.handed;
            self.miscounted(format!(
                "{handed} frames were handed over, and the count could not be read after them"
            ));
        }
        if !has_clock {
            self.faults.insert(Fault::Clock);
            let why = "the clock of the card could not be read after the last frame";
            self.trouble.get_or_insert_with(|| why.to_owned());
        }
    }

    /// Judges the last reading of `part`, once.
    ///
    /// Implements: TOR-CAPAG-044
    fn judge(&mut self, part: &Part, begin_ns: i64) {
        if part.last.look <= self.judged {
            return;
        }
        self.judged = part.last.look;
        let fates = &self.fates;
        let bounds = self.tally.bounds(
            &part.last,
            begin_ns,
            &self.file.traffic.frames[..self.next],
            |place| fates[place] == Fate::Handed,
            |place| matches!(fates[place], Fate::Handed | Fate::Late),
        );
        if !bounds.contains(&part.sent()) {
            self.suspect(part, bounds);
        }
    }

    /// The last count of `part` is outside of `bounds`. That is a fault unless the link is lost, which the driver
    /// can learn of later than the look; the two next ones tell.
    fn suspect(&mut self, part: &Part, bounds: RangeInclusive<u64>) {
        if self.suspected.is_some() || self.faults.contains(&Fault::Count) {
            return;
        }
        let (sent, least, most) = (part.sent(), bounds.start(), bounds.end());
        let right = if least == most {
            least.to_string()
        } else {
            format!("{least} to {most}")
        };
        self.suspected = Some(Suspected {
            look: part.last.look,
            at_ns: part.last.after_ns,
            why: format!("the card has counted {sent} frames, not {right}"),
        });
    }

    /// The count of the card is wrong or not known, because of `why`.
    fn miscounted(&mut self, why: String) {
        self.faults.insert(Fault::Count);
        self.trouble.get_or_insert(why);
    }

    /// The `part` in which it could send has ended with the loss of its link. Its frames count as sent up to its
    /// last reading.
    ///
    /// Implements: TOR-CAPAG-043, TOR-CAPAG-044
    fn end_part(&mut self, part: &Part, loss: Loss, begin_ns: i64) {
        self.judge(part, begin_ns);
        // Who asks late can hear of a loss that came long after what was found.
        let is_seen = |at: u64| loss.look > at + LOOKS_TO_SEE;
        if let Some(suspected) = self.suspected.take()
            && is_seen(suspected.look)
        {
            self.miscounted(suspected.why);
        }
        // A thread that hears of the loss after a hold-up has not tried the frames whose time came before it.
        let found_ns = loss.at_ns.saturating_add(LEAST_AHEAD_NS);
        while let Some(launch_ns) = self.launch_ns(begin_ns).filter(|at| *at < found_ns) {
            self.run_out(launch_ns);
        }
        let uncounted_ns = loss.at_ns.saturating_sub(part.last.before_ns);
        if uncounted_ns > UNCOUNTED_AT_MOST_NS {
            let ms = uncounted_ns / 1_000_000;
            self.miscounted(format!(
                "the count was last read {ms} ms before the link was lost"
            ));
        }
        if self
            .held_back
            .as_ref()
            .is_some_and(|held| is_seen(held.look))
        {
            self.end_refusals();
        }
        // Refused from the loss on, as far as the looks can tell. A count that was wrong had a cause of its own.
        if let Some(held) = self.held_back.take_if(|held| held.place < self.next) {
            self.excused
                .get_or_insert_with(|| of_frame(held.place, &held.why));
            if !self.faults.contains(&Fault::Count) {
                self.fates[held.place..self.next].fill(Fate::LeftOut);
            }
        }
        self.held_back = None;
        self.counted += part.sent();
        self.part = None;
        self.cuts += 1;
    }

    /// The place of the first frame that was handed over after the link was back, when those left out because of
    /// it are one gap and all others were handed over in time.
    ///
    /// Implements: TOR-CAPAG-043, TOR-CAPAG-044
    fn again(&self) -> Option<usize> {
        let is_left_out = |fate: &Fate| *fate == Fate::LeftOut;
        let first = self.fates.iter().position(is_left_out)?;
        let (before, behind) = self.fates.split_at(first);
        let gap = behind.iter().position(|fate| !is_left_out(fate))?;
        let mut others = before.iter().chain(&behind[gap..]);
        let is_one_cut = self.cuts == 1 && !self.faults.contains(&Fault::Stopped);
        (is_one_cut && others.all(|fate| *fate == Fate::Handed)).then_some(first + gap)
    }

    fn into_sent(self) -> SentPort {
        let number = |place| NonZeroU64::new(place as u64 + 1);
        let again = self.again().and_then(number);
        let is_wrong = |fate: &Fate| matches!(fate, Fate::Late | Fate::Lost | Fate::LeftOut);
        let first = self.fates.iter().position(is_wrong);
        SentPort {
            network: self.file.network(),
            port: self.file.port,
            file_sha256: self.file.file_sha256,
            frames: self.fates.len() as u64,
            sent: self.sent,
            least_ahead_us: self.least_ahead_ns.map(|ns| ns.div_euclid(1_000)),
            faults: self.faults,
            first: first.and_then(number),
            again,
        }
    }
}

#[cfg(test)]
mod tests;
