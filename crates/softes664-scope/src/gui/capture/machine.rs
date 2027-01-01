// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! [`Machine`], the dialog without I/O: the form, what the agent listed and the [`Phase`]; the
//! [`Job`]s it sends the session thread and the [`Report`]s it applies.

use std::collections::BTreeMap;
use std::num::NonZeroU32;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use scope_file::capture::User;

use super::ChosenTable;
use super::commands;
use super::own::{Back, Found, Own, Remembered, Taken};
use super::steady::Steady;
use super::words::{self, Connect};
use crate::remote::address::Address;
use crate::remote::client::{self, CaptureTable, Place};
use crate::remote::proto::{Finished, Network, PortInfo, RefusedPort, Running, Start};

mod table;

/// How often the links and who uses the End Systems are read again while the dialog shows them.
const LINKS_EVERY: Duration = Duration::from_secs(1);

/// The most digits of a maximum size, so that every one is a number the agent takes.
const MAX_SIZE_DIGITS: usize = 7;

/// Where the dialog is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Phase {
    /// No agent session.
    Idle,
    Connecting,
    /// Connected; the form can be filled in.
    Ready,
    Starting,
    Running {
        /// Time since its start, by the agent's clock.
        elapsed: Duration,
    },
    Stopping {
        /// The time it ran, as last told.
        elapsed: Duration,
    },
    /// The recordings of the finished capture are copied to `files`; `size` is that of all, 0 when it
    /// is not known yet.
    Fetching {
        size: u64,
        files: Vec<PathBuf>,
    },
}

/// Work for the session's thread.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Job {
    /// Read the ports, their links and who uses the End Systems again.
    Links,
    /// Reserve the End System, start, follow the capture and, however it ends, fetch its files.
    Start(Box<Asked>),
    /// Stop the own capture, let go of its End System, fetch its files, delete the agent's copies,
    /// close.
    Stop,
    Disconnect,
}

/// What a Start asks for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Asked {
    pub end_system: String,
    /// In no reservation yet.
    pub start: Start,
    /// Where the files go; it holds the table and the note, which are written there after the start.
    pub place: Place,
    /// The command whose end the capture waits for.
    pub before: Option<String>,
    /// The command that runs when the capture has ended.
    pub after: Option<String>,
}

/// A Start that the agent refused because of a port.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refused {
    pub port: RefusedPort,
    /// The agent's reason.
    pub why: String,
    /// On the cards that were not put back.
    pub cards: Vec<Line>,
}

/// News from the session's thread.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Report {
    /// Connected: what the agent lists, who uses its End Systems, the maximum size in MB of a capture
    /// that asks for none, which stays the same as long as the agent runs, and what became of the own
    /// capture.
    Connected {
        ports: Vec<PortInfo>,
        taken: Vec<Taken>,
        max_capture_mb: u32,
        found: Found,
    },
    /// The ports and who uses the End Systems, read again.
    Links {
        ports: Vec<PortInfo>,
        taken: Vec<Taken>,
    },
    /// Who uses the End Systems, read again. After a refused start this comes before the refusal,
    /// which goes with the last word on who uses the chosen one.
    Taken(Vec<Taken>),
    /// The End System of `own` is reserved, asked for at `heard`, and the start is under way; its files
    /// will go to `place`.
    Reserved {
        own: Own,
        heard: Steady,
        place: Place,
    },
    /// The place of the own capture as it is now.
    Kept(Place),
    /// The agent has answered a command sent at this moment, which kept the own capture.
    Heard(Steady),
    /// The capture runs; the capture machine calls it `capture`.
    Started { capture: String },
    /// There is no capture: the agent refused the start, and why, or the first command failed or was
    /// cancelled. Nothing is reserved and the session is usable.
    Refused(Vec<Line>),
    /// As [`Self::Refused`], because of a port.
    PortRefused(Refused),
    /// The agent refused the stop, and why; the capture runs on.
    StopRefused(Vec<Line>),
    /// How the capture stands.
    Status(Running),
    /// The own capture has ended, by the agent's word; its files may be there.
    Ended,
    /// The own capture needs no coming back any more: there is none, or nothing of it to fetch.
    Over,
    /// How the own capture ended; without a word of any port when nobody knows.
    Stopped(Box<Finished>),
    /// See [`Phase::Fetching`].
    Fetching { size: u64, files: Vec<PathBuf> },
    /// The capture is here, its first recording at `path`, and the session over; `beside` is what there
    /// is to tell of it, if anything.
    Fetched { path: PathBuf, beside: Vec<Line> },
    /// The session is over, as after [`Self::Failed`], and the own capture is not here
    /// although the connection held.
    NotCopied(Vec<Line>),
    /// The session is over: why, for under the address; nothing when the user ended it. The
    /// connection was lost, or a recorder still runs, if a capture is under way and has not been said to
    /// be [`Self::Over`].
    Failed(Vec<Line>),
}

/// The colour of a [`Line`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    /// Weak: a technical reason, or what to do another time. What becomes of the own capture stands before it
    /// ([`Machine::lines`]).
    Note,
    /// The normal colour of a text.
    Good,
    Error,
    /// As an error, but in the size of the form and strong: what becomes of the own capture.
    Strong,
}

/// A line under what it is about.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line {
    pub tone: Tone,
    pub text: String,
}

impl Line {
    pub fn error(text: impl Into<String>) -> Self {
        Self {
            tone: Tone::Error,
            text: text.into(),
        }
    }

    pub fn good(text: impl Into<String>) -> Self {
        Self {
            tone: Tone::Good,
            text: text.into(),
        }
    }

    pub fn strong(text: impl Into<String>) -> Self {
        Self {
            tone: Tone::Strong,
            text: text.into(),
        }
    }

    pub fn note(text: impl Into<String>) -> Self {
        Self {
            tone: Tone::Note,
            text: text.into(),
        }
    }
}

/// An End System the agent captures from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EndSystem {
    pub name: String,
    /// Its channels, A before B.
    pub channels: Vec<Network>,
}

/// A channel of the chosen End System, as its row shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Channel {
    pub network: Network,
    pub port: String,
    pub link: bool,
    /// It is captured.
    pub ticked: bool,
}

/// The dialog's state, without I/O.
#[derive(Debug, Clone)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent facts; where the dialog is stands in `phase`"
)]
pub struct Machine {
    /// The agent's address as typed.
    pub address: String,
    /// The chosen End System.
    pub end_system: Option<String>,
    pub table: Option<ChosenTable>,
    /// What stands in the field of the table when it was typed and its file is not read yet.
    table_typed: Option<String>,
    pub note: String,
    /// The maximum size of a capture in MB as typed; empty for that of the capture machine.
    pub max_size: String,
    /// The command that runs before a capture, as typed.
    pub before: String,
    /// The command that runs when a capture has ended, as typed.
    pub after: String,
    /// The last Start has a command, whatever the fields say by now.
    with_command: bool,
    /// A command of the last capture is still to run or to end, renewed by [`Self::renew`].
    pub work: bool,
    /// The viewer was to be closed while a command was at work, and one still is.
    pub stays_open: bool,
    /// The maximum size in MB that the connected capture machine sets when none is typed.
    pub default_max_mb: Option<u32>,
    pub phase: Phase,
    /// Frames per port of the capture; `None`: they are not counted.
    pub frames: BTreeMap<String, Option<u64>>,
    pub size: u64,
    /// The maximum size in MB that the capture runs with, once a status has told it.
    pub max_mb: Option<u32>,
    /// Under the address, but for the line on an own capture ([`Self::lines`]).
    pub address_lines: Vec<Line>,
    /// Under the channels.
    pub channel_lines: Vec<Line>,
    /// Why the last Start or Stop was refused, for under the button ([`Self::under_button`]).
    pub refusal: Vec<Line>,
    /// The ports because of which a Start was refused in this session, no Start while the
    /// choice holds one.
    refused: Vec<Refused>,
    /// What there is to tell of the finished capture until its copy has ended: that it reached its maximum
    /// size, and its channels that failed.
    ended: Vec<Line>,
    ports: Vec<PortInfo>,
    /// The End Systems that somebody else uses.
    taken: Vec<Taken>,
    /// The address of the session, in one spelling.
    here: String,
    /// The own captures that run or whose files are still to be fetched, by the address of their
    /// agent: at most one for each, and each once. Kept as long as the program runs.
    own: BTreeMap<String, Remembered>,
    /// The channel that is not captured. At most one: the last ticked one stays.
    unticked: Option<Network>,
    /// The file chooser is open for a table of this computer, and its place is still there: the
    /// same session and End System, the form not closed, no capture started.
    table_here: bool,
    /// The links are being read again.
    links_asked: bool,
    links_at: Option<Instant>,
    /// Where finished captures go, or why there is no such place (`HOME` not set): then Start is
    /// refused, as `capture` without `-o` refuses, and no capture is taken up.
    out_dir: Result<PathBuf, String>,
    /// A copied recording for the main view, taken once.
    opened: Option<PathBuf>,
    /// The session ended while a capture was under way or its files were copied, with something to say
    /// that the window has not shown yet.
    pub untold: bool,
}

impl Machine {
    pub fn new(out_dir: Result<PathBuf, String>) -> Self {
        Self {
            address: String::new(),
            end_system: None,
            table: None,
            table_typed: None,
            note: String::new(),
            max_size: String::new(),
            before: String::new(),
            after: String::new(),
            with_command: false,
            work: false,
            stays_open: false,
            default_max_mb: None,
            phase: Phase::Idle,
            frames: BTreeMap::new(),
            size: 0,
            max_mb: None,
            address_lines: Vec::new(),
            channel_lines: Vec::new(),
            refusal: Vec::new(),
            refused: Vec::new(),
            ended: Vec::new(),
            ports: Vec::new(),
            taken: Vec::new(),
            here: String::new(),
            own: BTreeMap::new(),
            unticked: None,
            table_here: false,
            links_asked: false,
            links_at: None,
            out_dir,
            opened: None,
            untold: false,
        }
    }

    /// Waiting for the agent: the form is locked.
    pub fn busy(&self) -> bool {
        !matches!(self.phase, Phase::Idle | Phase::Ready)
    }

    /// An agent session is up.
    pub fn connected(&self) -> bool {
        !matches!(self.phase, Phase::Idle | Phase::Connecting)
    }

    /// A command of a capture is still to run or to end, from the press of Start on.
    pub fn at_work(&self) -> bool {
        self.work || (self.phase == Phase::Starting && self.with_command)
    }

    /// Takes whether a command is at work now.
    pub fn renew(&mut self, work: bool) {
        self.work = work;
        self.stays_open &= self.at_work();
    }

    // --- the session ---

    /// The address cannot be changed now.
    pub fn address_locked(&self) -> bool {
        self.phase != Phase::Idle || self.at_work()
    }

    /// Why the typed text is no address; `None` for an empty field too.
    pub fn address_error(&self) -> Option<String> {
        let text = self.address.trim();
        if text.is_empty() {
            return None;
        }
        Address::parse(text)
            .err()
            .map(|why| words::bad_address(text, &why))
    }

    /// The address to connect to; `None` when Connect is not possible now.
    pub fn target(&self) -> Option<Address> {
        if self.phase != Phase::Idle {
            return None;
        }
        Address::parse(self.address.trim()).ok()
    }

    /// Connect pressed: the address to connect to.
    pub fn connect(&mut self) -> Option<Address> {
        let address = self.target()?;
        self.address_lines.clear();
        self.here = address.to_string();
        self.phase = Phase::Connecting;
        Some(address)
    }

    /// What the session that connects has to come back to.
    pub fn back(&self) -> Back {
        let own = self.own.get(&self.here);
        let stopping = self.own.values().filter(|r| r.stopping);
        let places = self.own.values();
        Back {
            own: own.map(|r| r.own.clone()),
            end_expected: own.is_some_and(Remembered::end_expected),
            copy_failed: own.is_some_and(|r| r.copy_failed),
            stopping: stopping.map(|r| r.own.id.clone()).collect(),
            places: places
                .map(|r| (r.own.id.clone(), r.place.clone()))
                .collect(),
            dir: self.out_dir.clone().ok(),
        }
    }

    /// Disconnect is possible now.
    pub fn can_disconnect(&self) -> bool {
        matches!(self.phase, Phase::Ready | Phase::Running { .. })
    }

    /// Ends the session; a running capture goes on for a minute, in which a Connect takes it up
    /// again ([`Self::lines`] count it down). `false` when it cannot now.
    pub fn disconnect(&mut self) -> bool {
        if !self.can_disconnect() {
            return false;
        }
        self.end_session();
        self.address_lines.clear();
        true
    }

    /// The own capture that has no connection now, and the Connect that would come back to it: the
    /// one at the address in the field, else that of the last session.
    fn away(&self) -> Option<(&Remembered, Connect<'_>)> {
        let last = self.own.get(&self.here);
        match self.phase {
            Phase::Connecting => Some((last?, Connect::Now)),
            Phase::Idle => {
                let typed = Address::parse(self.address.trim()).ok();
                match typed.and_then(|a| self.own.get(&a.to_string())) {
                    Some(own) => Some((own, Connect::Here)),
                    None => Some((last?, Connect::To(&self.here))),
                }
            }
            _ => None,
        }
    }

    /// The lines under the address at `now`: why the typed text is none, or else the news of the
    /// connection; then what becomes of the own capture without one; last the technical reasons of
    /// the last news.
    pub fn lines(&self, now: Steady) -> Vec<Line> {
        let wrong = self.address_error().map(|why| vec![Line::error(why)]);
        let mut lines = wrong.unwrap_or_else(|| self.address_lines.clone());
        if let Some((own, connect)) = self.away() {
            let text = words::away(own.known(), own.left(now), connect);
            let at = lines.iter().rposition(|l| l.tone != Tone::Note);
            lines.insert(at.map_or(0, |at| at + 1), Line::strong(text));
        }
        lines
    }

    /// When [`Self::lines`] next change by the time alone, from `now` on; `None` while none counts.
    pub fn next_count(&self, now: Steady) -> Option<Duration> {
        let left = self.away()?.0.left(now)?;
        // just after the whole second, which still shows
        Some(Duration::from_nanos(left.subsec_nanos().into()) + Duration::from_millis(1))
    }

    /// The session is over. The End System, its channels and the table are kept for the next one.
    fn end_session(&mut self) {
        self.phase = Phase::Idle;
        self.ports.clear();
        self.taken.clear();
        self.default_max_mb = None;
        self.channel_lines.clear();
        self.refusal.clear();
        self.refused.clear();
        self.ended.clear();
        self.forget_table_here();
        self.links_asked = false;
        self.links_at = None;
    }

    /// The links and who uses the End Systems are to be read again, as the dialog shows them: the
    /// job for the worker.
    pub fn links_due(&mut self, now: Instant) -> Option<Job> {
        let shown = matches!(self.phase, Phase::Ready | Phase::Running { .. });
        let recent = |at: Instant| now.saturating_duration_since(at) < LINKS_EVERY;
        if !shown || self.links_asked || self.links_at.is_some_and(recent) {
            return None;
        }
        self.links_asked = true;
        self.links_at = Some(now);
        Some(Job::Links)
    }

    // --- the End System and its channels ---

    /// The End Systems of the agent's ports, in the order of its configuration.
    pub fn end_systems(&self) -> Vec<EndSystem> {
        let channels = |name| client::ports_of(&self.ports, name).into_iter();
        client::end_systems(&self.ports)
            .into_iter()
            .map(|name| EndSystem {
                name: name.to_owned(),
                channels: channels(name).map(|p| p.network).collect(),
            })
            .collect()
    }

    /// Chooses the End System `name` with all its channels. Another one loses the table, which
    /// was the former one's.
    pub fn choose_end_system(&mut self, name: &str) {
        if self.end_system.as_deref() == Some(name) {
            return;
        }
        self.end_system = Some(name.to_owned());
        self.unticked = None;
        self.put_table(None);
        self.forget_table_here();
        self.channel_lines.clear();
        self.refusal.clear();
    }

    /// Who else uses the chosen End System: then no capture of it can be started.
    pub fn taken(&self) -> Option<&Taken> {
        let name = self.end_system.as_ref()?;
        self.taken.iter().find(|t| &t.end_system == name)
    }

    /// The End Systems that somebody else uses are `taken`. A refusal said so of the chosen one and
    /// goes with the last word on it.
    fn set_taken(&mut self, taken: Vec<Taken>) {
        let was = self.taken().is_some();
        self.taken = taken;
        if was && self.taken().is_none() {
            self.refusal.clear();
        }
    }

    /// The channels of the chosen End System.
    pub fn channels(&self) -> Vec<Channel> {
        let Some(name) = &self.end_system else {
            return Vec::new();
        };
        client::ports_of(&self.ports, name)
            .into_iter()
            .map(|p| Channel {
                network: p.network,
                port: p.name.clone(),
                link: p.link,
                ticked: self.unticked != Some(p.network),
            })
            .collect()
    }

    /// Ticks or unticks a channel; the last ticked one stays.
    pub fn toggle(&mut self, network: Network) {
        if self.unticked == Some(network) {
            self.unticked = None;
        } else if self.unticked.is_none() && self.channels().len() > 1 {
            self.unticked = Some(network);
        }
    }

    // --- the capture ---

    /// The ticked channels on ports of [`Self::refused`], A before B.
    fn refused_channels(&self) -> Vec<(Network, &Refused)> {
        let ticked = self.channels().into_iter().filter(|c| c.ticked);
        let refused = |port: &str| self.refused.iter().find(|r| r.port.port == port);
        ticked
            .filter_map(|c| Some((c.network, refused(&c.port)?)))
            .collect()
    }

    /// The choice holds a port because of which a Start was refused.
    fn holds_refused(&self) -> bool {
        !self.refused_channels().is_empty()
    }

    /// The lines under the button: why no Start is possible with the ports of the choice and what
    /// to do, or else why the last Start or Stop was refused.
    pub fn under_button(&self) -> Vec<Line> {
        let refused = self.refused_channels();
        let Some((first, _)) = refused.first().filter(|_| self.phase == Phase::Ready) else {
            return self.refusal.clone();
        };
        let causes = refused.iter();
        let mut lines: Vec<Line> = causes
            .flat_map(|(network, r)| {
                let lines = words::port_refused(*network, &r.port, &r.why);
                [lines, r.cards.clone()].concat()
            })
            .collect();
        let ticked = self.channels().iter().filter(|c| c.ticked).count();
        let others = ticked > refused.len();
        lines.push(words::after_refusal(others.then_some(*first)));
        lines
    }

    /// Start is possible now: the form is complete, nobody else uses the End System and no command of the
    /// capture before is at work. A channel without link does not matter: a capture is normally started before
    /// the board is powered. Nor does a typed table whose file is not read yet: Start reads it.
    pub fn can_start(&self) -> bool {
        let table = self.speed_mbps().is_some() || self.typed_file().is_some();
        let ticked = self.channels().iter().any(|c| c.ticked);
        let free = self.taken().is_none() && !self.holds_refused();
        let relative = [&self.before, &self.after].map(|line| commands::is_relative(line));
        let commands = !self.at_work() && relative == [false; 2];
        self.phase == Phase::Ready && table && ticked && free && commands
    }

    /// Of what was typed as the maximum size only digits stay, at most [`MAX_SIZE_DIGITS`].
    pub fn tidy_max_size(&mut self) {
        self.max_size.retain(|c| c.is_ascii_digit());
        self.max_size.truncate(MAX_SIZE_DIGITS);
    }

    /// The ticked ports.
    fn ticked(&self) -> Vec<String> {
        let ticked = self.channels().into_iter().filter(|c| c.ticked);
        ticked.map(|c| c.port).collect()
    }

    /// A new place in `captures` for the files of a capture with `table`: it holds the table and the note
    /// of the form.
    fn new_place(&self, captures: &Path, table: &CaptureTable) -> Place {
        let note = self.note.trim();
        let user = User {
            note: Some(note.to_owned()).filter(|n| !n.is_empty()),
            ..User::default()
        };
        let mut place = Place::under(captures.into());
        place.hold(Some(table.bytes()), &user);
        place
    }

    /// Start pressed: the job for the worker. The file of the table is read again; when no capture can run
    /// with it any more, nothing starts and the table says why.
    pub fn start(&mut self) -> Option<Job> {
        if !self.can_start() {
            return None;
        }
        self.read_table();
        let table = self.table.clone()?;
        let table = table.good()?;
        let end_system = self.end_system.clone()?;
        let start = Start {
            ports: self.ticked(),
            speed_mbps: table.speed_mbps(),
            reservation: None,
            // 0 asks for none, as an empty field does
            max_mb: self.max_size.parse::<NonZeroU32>().ok(),
        };
        self.address_lines.clear();
        self.channel_lines.clear();
        self.refusal.clear();
        let place = match &self.out_dir {
            Ok(captures) => self.new_place(captures, table),
            Err(why) => {
                self.refusal = vec![Line::error(words::sentence(why))];
                return None;
            }
        };
        self.forget_table_here();
        self.frames = start.ports.iter().map(|p| (p.clone(), Some(0))).collect();
        self.size = 0;
        self.max_mb = None;
        self.phase = Phase::Starting;
        let typed = |line: &String| Some(line.clone()).filter(|l| !l.trim().is_empty());
        let (before, after) = (typed(&self.before), typed(&self.after));
        self.with_command = before.is_some() || after.is_some();
        Some(Job::Start(Box::new(Asked {
            end_system,
            start,
            place,
            before,
            after,
        })))
    }

    /// Stop pressed: the job for the worker.
    pub fn stop(&mut self) -> Option<Job> {
        let Phase::Running { elapsed } = self.phase else {
            return None;
        };
        self.refusal.clear();
        self.phase = Phase::Stopping { elapsed };
        Some(Job::Stop)
    }

    /// The copied recording for the main view, once.
    pub fn take_opened(&mut self) -> Option<PathBuf> {
        self.opened.take()
    }

    // --- news ---

    /// Applies news from the session's thread.
    pub fn on(&mut self, r: Report) {
        match r {
            Report::Connected {
                ports,
                taken,
                max_capture_mb,
                found,
            } => {
                self.ports = ports;
                self.taken = taken;
                self.default_max_mb = Some(max_capture_mb);
                self.on_connected(found);
            }
            Report::Links { ports, taken } => {
                self.links_asked = false;
                self.ports = ports;
                self.set_taken(taken);
            }
            Report::Taken(taken) => self.set_taken(taken),
            Report::Reserved { own, heard, place } => self.remember(own, place, heard),
            Report::Kept(place) => {
                if let Some(r) = self.own_here() {
                    r.place = place;
                }
            }
            Report::Heard(sent) => {
                if let Some(r) = self.own_here() {
                    r.heard(sent);
                }
            }
            Report::Ended => {
                // a refused Stop is of no interest any more
                self.refusal.clear();
                if let Some(r) = self.own_here() {
                    r.ended();
                }
            }
            Report::Started { capture } => {
                if let Some(r) = self.own_here() {
                    r.own.capture = Some(capture);
                }
                self.begin_running();
            }
            Report::Refused(why) => {
                self.refusal = why;
                self.phase = Phase::Ready;
            }
            Report::PortRefused(refused) => {
                self.refused.retain(|r| r.port.port != refused.port.port);
                self.refused.push(refused);
                self.phase = Phase::Ready;
            }
            Report::StopRefused(why) => {
                self.refusal = why;
                if let Phase::Stopping { elapsed } = self.phase {
                    self.phase = Phase::Running { elapsed };
                }
            }
            Report::Status(r) => self.on_status(r),
            Report::Over => self.forget(),
            Report::Stopped(finished) => self.on_finished(*finished),
            Report::Fetching { size, files } => self.phase = Phase::Fetching { size, files },
            Report::Fetched { path, beside } => {
                self.opened = Some(path);
                self.forget();
                let mut lines = std::mem::take(&mut self.ended);
                lines.extend(beside);
                self.end_session();
                if !lines.is_empty() {
                    lines.push(Line::good(words::SAVED));
                }
                self.address_lines = lines;
                self.untold |= !self.address_lines.is_empty();
            }
            Report::NotCopied(why) => {
                if let Some(r) = self.own_here() {
                    r.copy_failed = true;
                }
                self.session_failed(why);
            }
            Report::Failed(why) => self.session_failed(why),
        }
    }

    /// The session is over because of `why`.
    fn session_failed(&mut self, why: Vec<Line>) {
        let captures = !matches!(self.phase, Phase::Idle | Phase::Connecting | Phase::Ready);
        // how the capture ended while nobody was connected stays readable, unless its own line
        // says so
        let copying = matches!(self.phase, Phase::Fetching { .. });
        if !copying || self.own.contains_key(&self.here) {
            self.address_lines.clear();
        }
        if matches!(self.phase, Phase::Stopping { .. })
            && let Some(r) = self.own_here()
        {
            r.stopping = true;
        }
        let ended = std::mem::take(&mut self.ended);
        self.end_session();
        self.address_lines.extend(ended);
        self.address_lines.extend(why);
        self.untold |= captures && !self.address_lines.is_empty();
    }

    /// The own capture has ended as `finished` says. That it reached its maximum size, and the channels that
    /// failed, whose lost frames are not known or that have no recording, are told when its copy has ended;
    /// their names are known only while the session is up.
    fn on_finished(&mut self, finished: Finished) {
        let channel = |port: &str| {
            let port = self.ports.iter().find(|p| p.name == port)?;
            Some(port.network)
        };
        let mut ports: Vec<_> = finished
            .drops
            .iter()
            .map(|(p, d)| (channel(p), p, d))
            .collect();
        ports.sort_by_key(|(channel, ..)| match channel {
            Some(Network::A) => 0,
            Some(Network::B) => 1,
            None => 2,
        });
        let told =
            ports
                .into_iter()
                .flat_map(|(channel, port, drops)| match finished.failed.get(port) {
                    Some(why) if finished.failed_at_stop.contains(port) => {
                        words::losses_unknown(channel, port, why)
                    }
                    Some(why) => words::stopped_early(channel, port, why),
                    None if drops.is_none() => vec![words::not_counted(channel, port)],
                    None => Vec::new(),
                });
        let full = finished.reached_max_mb.map(words::at_maximum);
        self.ended = full.into_iter().flatten().chain(told).collect();
        let none = words::not_recorded(&finished, &self.ports);
        self.ended.extend(none);
        self.frames = finished.frames;
    }

    fn on_connected(&mut self, found: Found) {
        match found {
            Found::Nothing(lines) => {
                self.forget();
                self.address_lines = lines;
                self.choose_again();
                self.phase = Phase::Ready;
            }
            Found::Running {
                id,
                running,
                heard,
                stopping,
                place,
            } => {
                let own = Own {
                    id,
                    end_system: running.end_system.clone(),
                    capture: Some(running.capture.clone()),
                };
                self.take_up(own, &running.ports, place, heard);
                self.begin_running();
                self.on_status(*running);
                if stopping {
                    // the thread has its job already
                    let _ = self.stop();
                }
            }
            Found::Ended { line, size } => {
                if let Some(r) = self.own.get(&self.here) {
                    self.end_system = Some(r.own.end_system.clone());
                    self.unticked = r.unticked;
                    let table = r.table.clone();
                    self.put_table(table);
                }
                self.address_lines = vec![line];
                // the numbers of another capture are none of its own
                self.frames.clear();
                let files = Vec::new();
                self.phase = Phase::Fetching { size, files };
            }
        }
    }

    /// Keeps what was chosen in the former session as far as it still holds.
    fn choose_again(&mut self) {
        let all = self.end_systems();
        match &self.end_system {
            Some(chosen) if all.iter().any(|es| &es.name == chosen) => {}
            _ => {
                self.end_system = None;
                self.put_table(None);
                if let [only] = all.as_slice() {
                    self.choose_end_system(&only.name);
                }
            }
        }
        // the channels may be other ones than last time
        if self.channels().iter().all(|c| !c.ticked) {
            self.unticked = None;
        }
    }

    /// Chooses what the own capture on `ports` was started with. The table is known only when this
    /// run of the program started it.
    fn take_up(&mut self, own: Own, ports: &[String], place: Place, heard: Steady) {
        let known = self.own.values().find(|r| r.own.id == own.id);
        self.put_table(known.and_then(|r| r.table.clone()));
        self.end_system = Some(own.end_system.clone());
        self.unticked = None;
        let channels = self.channels();
        let left_out = channels.iter().find(|c| !ports.contains(&c.port));
        self.unticked = left_out.map(|c| c.network);
        self.remember(own, place, heard);
    }

    /// Remembers the capture `own` of the address of the session, with what is chosen now
    /// and the `place` of its files; the agent has answered a command sent at `heard`. Another spelling of the address no longer has
    /// it.
    fn remember(&mut self, own: Own, place: Place, heard: Steady) {
        self.own.retain(|_, r| r.own.id != own.id);
        let remembered = Remembered::new(own, self.unticked, self.table.clone(), place, heard);
        self.own.insert(self.here.clone(), remembered);
    }

    /// The own capture of the session's address.
    fn own_here(&mut self) -> Option<&mut Remembered> {
        self.own.get_mut(&self.here)
    }

    /// No capture of this address is remembered any more.
    fn forget(&mut self) {
        self.own.remove(&self.here);
    }

    fn begin_running(&mut self) {
        self.phase = Phase::Running {
            elapsed: Duration::ZERO,
        };
    }

    /// The numbers of the capture and its failures.
    fn on_status(&mut self, r: Running) {
        self.channel_lines = r
            .errors
            .iter()
            .map(|e| Line::error(words::sentence(e)))
            .collect();
        self.frames = r.frames;
        self.size = r.size;
        self.max_mb = Some(r.max_mb);
        if let Phase::Running { elapsed } | Phase::Stopping { elapsed } = &mut self.phase {
            *elapsed = Duration::from_millis(r.elapsed_ms);
        }
    }

    /// The session's thread ended without saying so.
    pub fn worker_gone(&mut self) {
        if self.phase != Phase::Idle {
            self.on(Report::Failed(vec![Line::error(words::CONNECTION_LOST)]));
        }
    }
}
