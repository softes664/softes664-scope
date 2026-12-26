// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! [`Machine`], the dialog without I/O: the form, what the agent listed and the [`Phase`]; the
//! [`Job`]s it sends the session thread and the [`Report`]s it applies.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use super::own::{Back, Found, Own, Remembered, Taken};
use super::steady::Steady;
use super::words::{self, Connect};
use super::{ChosenTable, Origin};
use crate::remote::address::Address;
use crate::remote::client::{self, CaptureTable, Request};
use crate::remote::proto::{Network, PortInfo, RefusedPort, Running, TableInfo, Totals};

/// How often the links and who uses the End Systems are read again while the dialog shows them.
const LINKS_EVERY: Duration = Duration::from_secs(1);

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
    /// The finished file is copied to `dest`.
    Fetching {
        size: u64,
        dest: PathBuf,
    },
}

/// Work for the session's thread.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Job {
    /// Read the ports, their links and who uses the End Systems again.
    Links,
    /// Read the table at `path` of the capture machine.
    Table {
        path: String,
    },
    /// Reserve the End System, start, follow the capture and, however it ends, fetch its file.
    Start(Box<Asked>),
    /// Stop the own capture, let go of its End System, fetch its file, delete the agent's copy,
    /// close.
    Stop,
    Disconnect,
}

/// What a Start asks for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Asked {
    pub end_system: String,
    pub request: Request,
    pub table: CaptureTable,
    /// Where the file goes, under a free name.
    pub dir: PathBuf,
}

/// News from the session's thread.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Report {
    /// Connected: what the agent lists, who uses its End Systems and what became of the own
    /// capture.
    Connected {
        ports: Vec<PortInfo>,
        tables: Vec<TableInfo>,
        taken: Vec<Taken>,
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
    /// The table at `path` of the capture machine, or why no capture can run with it.
    Table {
        path: String,
        read: Result<Box<CaptureTable>, Vec<Line>>,
    },
    /// The End System of `own` is reserved, asked for at `heard`, and the start is under way.
    Reserved {
        own: Own,
        heard: Steady,
    },
    /// The agent has answered a command sent at this moment, which kept the own capture.
    Heard(Steady),
    /// The capture runs; `file` is its name on the capture machine.
    Started {
        file: String,
    },
    /// The agent refused the start, and why; nothing is reserved and the session is usable.
    Refused(Vec<Line>),
    /// As [`Self::Refused`], because of the port `refused`; `why` is the agent's reason.
    PortRefused {
        refused: RefusedPort,
        why: String,
    },
    /// The agent refused the stop, and why; the capture runs on.
    StopRefused(Vec<Line>),
    /// How the capture stands.
    Status(Running),
    /// The own capture has ended, by the agent's word; its file may be there.
    Ended,
    /// The own capture needs no coming back any more: there is none, or no file of it to fetch.
    Over,
    /// What the file of the finished capture holds, and which ports failed.
    Stopped(Totals),
    Fetching {
        size: u64,
        dest: PathBuf,
    },
    /// The file is here, at `path`, and the session over; `card` says which card was not put back,
    /// if any.
    Fetched {
        path: PathBuf,
        card: Vec<Line>,
    },
    /// The session is over, as after [`Self::Failed`], and the file of the own capture is not here
    /// although the connection held.
    NotCopied(Vec<Line>),
    /// The session is over: why, for under the address; nothing when the user ended it. The
    /// connection was lost if a capture is under way and has not been said to be [`Self::Over`].
    Failed(Vec<Line>),
}

/// The colour of a [`Line`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    /// Weak: a technical reason. What becomes of the own capture stands before it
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
pub struct Machine {
    /// The agent's address as typed.
    pub address: String,
    pub tables: Vec<TableInfo>,
    /// The chosen End System.
    pub end_system: Option<String>,
    pub table: Option<ChosenTable>,
    pub note: String,
    pub phase: Phase,
    /// Frames per port of the capture.
    pub frames: BTreeMap<String, u64>,
    pub bytes: u64,
    /// Under the address, but for the line on an own capture ([`Self::lines`]).
    pub address_lines: Vec<Line>,
    /// Under the channels.
    pub channel_lines: Vec<Line>,
    /// Why the last Start or Stop was refused, for under the button ([`Self::under_button`]).
    pub refusal: Vec<Line>,
    /// The ports because of which a Start was refused in this session, each with the agent's reason:
    /// no Start while the choice holds one.
    refused: Vec<(RefusedPort, String)>,
    /// The channels of the finished capture that failed, until the copy of its file has ended.
    failed: Vec<Line>,
    ports: Vec<PortInfo>,
    /// The End Systems that somebody else uses.
    taken: Vec<Taken>,
    /// The address of the session, in one spelling.
    here: String,
    /// The own captures that run or whose file is still to be fetched, by the address of their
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
    /// A copied file for the main view, taken once.
    opened: Option<PathBuf>,
    /// The connection was lost while a capture was under way or its file was copied, and the window
    /// has not shown it yet.
    pub lost: bool,
}

impl Machine {
    pub fn new(out_dir: Result<PathBuf, String>) -> Self {
        Self {
            address: String::new(),
            tables: Vec::new(),
            end_system: None,
            table: None,
            note: String::new(),
            phase: Phase::Idle,
            frames: BTreeMap::new(),
            bytes: 0,
            address_lines: Vec::new(),
            channel_lines: Vec::new(),
            refusal: Vec::new(),
            refused: Vec::new(),
            failed: Vec::new(),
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
            lost: false,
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

    // --- the session ---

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
        Back {
            own: own.map(|r| r.own.clone()),
            end_expected: own.is_some_and(Remembered::end_expected),
            copy_failed: own.is_some_and(|r| r.copy_failed),
            stopping: stopping.map(|r| r.own.id.clone()).collect(),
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

    /// The session is over. The End System, its channels and a table of this computer are kept
    /// for the next one; a table of the capture machine goes.
    fn end_session(&mut self) {
        self.phase = Phase::Idle;
        self.ports.clear();
        self.taken.clear();
        self.tables.clear();
        self.channel_lines.clear();
        self.refusal.clear();
        self.refused.clear();
        self.failed.clear();
        self.forget_table_here();
        self.links_asked = false;
        self.links_at = None;
        if matches!(&self.table, Some(t) if t.origin != Origin::Here) {
            self.table = None;
        }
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
        self.table = None;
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

    // --- the configuration table ---

    /// A table of the capture machine is chosen: the job that reads it.
    pub fn choose_table(&mut self, path: &str) -> Job {
        self.set_table(ChosenTable::on_machine(path));
        Job::Table { path: path.into() }
    }

    /// The table of the capture.
    pub fn set_table(&mut self, table: ChosenTable) {
        self.table = Some(table);
        self.refusal.clear();
    }

    /// The file chooser opens for a table of this computer.
    pub fn ask_table_here(&mut self) {
        self.table_here = true;
    }

    /// The table asked for has no place any more: [`Self::table_here`] will drop it.
    pub fn forget_table_here(&mut self) {
        self.table_here = false;
    }

    /// The file chooser's answer, `None` for a cancel, which changes nothing.
    pub fn table_here(&mut self, file: Option<&Path>) {
        if std::mem::take(&mut self.table_here)
            && let Some(path) = file
        {
            self.set_table(ChosenTable::here(path));
        }
    }

    /// The speed of the chosen table in Mb/s, once it is read.
    pub fn speed_mbps(&self) -> Option<u32> {
        Some(self.table.as_ref()?.good()?.speed_mbps())
    }

    // --- the capture ---

    /// The table of a Start; `None` while the form is not complete or somebody else uses the End
    /// System. A channel without link does not matter: a capture is normally started before the
    /// board is powered.
    fn complete(&self) -> Option<&CaptureTable> {
        let table = self.table.as_ref()?.good()?;
        let ticked = self.channels().iter().any(|c| c.ticked);
        let free = self.taken().is_none() && !self.holds_refused();
        (self.phase == Phase::Ready && ticked && free).then_some(table)
    }

    /// The ticked channels on ports of [`Self::refused`], A before B.
    fn refused_channels(&self) -> Vec<(Network, &(RefusedPort, String))> {
        let ticked = self.channels().into_iter().filter(|c| c.ticked);
        let refused = |port: &str| self.refused.iter().find(|(r, _)| r.port == port);
        ticked
            .filter_map(|c| Some((c.network, refused(&c.port)?)))
            .collect()
    }

    /// The choice holds a port because of which a Start was refused.
    pub fn holds_refused(&self) -> bool {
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
            .flat_map(|(network, (port, why))| words::port_refused(*network, port, why))
            .collect();
        let ticked = self.channels().iter().filter(|c| c.ticked).count();
        let others = ticked > refused.len();
        lines.push(words::after_refusal(others.then_some(*first)));
        lines
    }

    /// Start is possible now.
    pub fn can_start(&self) -> bool {
        self.complete().is_some()
    }

    /// What a Start asks for, the table aside.
    fn request(&self) -> Request {
        let note = self.note.trim();
        let ticked = self.channels().into_iter().filter(|c| c.ticked);
        Request {
            ports: ticked.map(|c| c.port).collect(),
            note: Some(note.to_owned()).filter(|n| !n.is_empty()),
            ..Request::default()
        }
    }

    /// Start pressed: the job for the worker.
    pub fn start(&mut self) -> Option<Job> {
        let table = self.complete()?.clone();
        let end_system = self.end_system.clone()?;
        let request = self.request();
        self.address_lines.clear();
        self.channel_lines.clear();
        self.refusal.clear();
        let dir = match &self.out_dir {
            Ok(dir) => dir.clone(),
            Err(why) => {
                self.refusal = vec![Line::error(words::sentence(why))];
                return None;
            }
        };
        self.forget_table_here();
        self.frames = request.ports.iter().map(|p| (p.clone(), 0)).collect();
        self.bytes = 0;
        self.phase = Phase::Starting;
        Some(Job::Start(Box::new(Asked {
            end_system,
            request,
            table,
            dir,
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

    /// The copied file for the main view, once.
    pub fn take_opened(&mut self) -> Option<PathBuf> {
        self.opened.take()
    }

    // --- news ---

    /// Applies news from the session's thread.
    pub fn on(&mut self, r: Report) {
        match r {
            Report::Connected {
                ports,
                tables,
                taken,
                found,
            } => {
                self.ports = ports;
                self.tables = tables;
                self.taken = taken;
                self.on_connected(found);
            }
            Report::Links { ports, taken } => {
                self.links_asked = false;
                self.ports = ports;
                self.set_taken(taken);
            }
            Report::Taken(taken) => self.set_taken(taken),
            Report::Table { path, read } => {
                if let Some(t) = &mut self.table
                    && t.origin == Origin::Machine(path)
                {
                    t.state = read.into();
                }
            }
            Report::Reserved { own, heard } => self.remember(own, heard),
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
            Report::Started { file } => {
                if let Some(r) = self.own_here() {
                    r.own.file = Some(file);
                }
                self.begin_running();
            }
            Report::Refused(why) => {
                self.refusal = why;
                self.phase = Phase::Ready;
            }
            Report::PortRefused { refused, why } => {
                self.refused.retain(|(r, _)| r.port != refused.port);
                self.refused.push((refused, why));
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
            Report::Stopped(totals) => self.on_totals(totals),
            Report::Fetching { size, dest } => self.phase = Phase::Fetching { size, dest },
            Report::Fetched { path, card } => {
                self.opened = Some(path);
                self.forget();
                let mut lines = std::mem::take(&mut self.failed);
                lines.extend(card);
                self.end_session();
                if !lines.is_empty() {
                    lines.push(Line::good(words::SAVED));
                }
                self.address_lines = lines;
            }
            Report::NotCopied(why) => {
                if let Some(r) = self.own_here() {
                    r.copy_failed = true;
                }
                self.session_failed(why);
            }
            Report::Failed(why) => {
                self.lost |= match self.phase {
                    Phase::Idle | Phase::Connecting | Phase::Ready => false,
                    // its reservation may have had no answer yet
                    Phase::Starting => true,
                    Phase::Running { .. } | Phase::Stopping { .. } | Phase::Fetching { .. } => {
                        self.own.contains_key(&self.here)
                    }
                };
                self.session_failed(why);
            }
        }
    }

    /// The session is over because of `why`.
    fn session_failed(&mut self, why: Vec<Line>) {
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
        let failed = std::mem::take(&mut self.failed);
        self.end_session();
        self.address_lines.extend(failed);
        self.address_lines.extend(why);
    }

    /// The own capture has ended with `totals`. The channels that failed are told when the copy of
    /// its file has ended; their names are known only while the session is up.
    fn on_totals(&mut self, totals: Totals) {
        self.frames = totals.frames;
        let channel = |port: &str| {
            let port = self.ports.iter().find(|p| p.name == port)?;
            Some(port.network)
        };
        let failed = totals.failed.iter();
        let mut failed: Vec<_> = failed
            .map(|(port, why)| (channel(port), port, why))
            .collect();
        failed.sort_by_key(|(channel, ..)| match channel {
            Some(Network::A) => 0,
            Some(Network::B) => 1,
            None => 2,
        });
        let told = failed.into_iter();
        let told = told.flat_map(|(channel, port, why)| {
            if totals.failed_at_stop.contains(port) {
                words::losses_unknown(channel, port, why)
            } else {
                words::stopped_early(channel, port, why)
            }
        });
        self.failed = told.collect();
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
            } => {
                let own = Own {
                    id,
                    end_system: running.end_system.clone(),
                    file: Some(running.file.clone()),
                };
                self.take_up(own, &running.ports, heard);
                self.begin_running();
                self.on_status(running);
                if stopping {
                    // the thread has its job already
                    let _ = self.stop();
                }
            }
            Found::Ended {
                line,
                size,
                dest,
                totals,
            } => {
                if let Some(r) = self.own.get(&self.here) {
                    self.end_system = Some(r.own.end_system.clone());
                    self.unticked = r.unticked;
                    self.table = r.table.clone();
                }
                self.address_lines = vec![line];
                self.on_totals(totals.unwrap_or_default());
                self.phase = Phase::Fetching { size, dest };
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
                self.table = None;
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
    fn take_up(&mut self, own: Own, ports: &[String], heard: Steady) {
        let known = self.own.values().find(|r| r.own.id == own.id);
        self.table = known.and_then(|r| r.table.clone());
        self.end_system = Some(own.end_system.clone());
        self.unticked = None;
        let channels = self.channels();
        let left_out = channels.iter().find(|c| !ports.contains(&c.port));
        self.unticked = left_out.map(|c| c.network);
        self.remember(own, heard);
    }

    /// Remembers the capture `own` of the address of the session, with what is chosen now; the
    /// agent has answered a command sent at `heard`. Another spelling of the address no longer has
    /// it.
    fn remember(&mut self, own: Own, heard: Steady) {
        self.own.retain(|_, r| r.own.id != own.id);
        let remembered = Remembered::new(own, self.unticked, self.table.clone(), heard);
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
        self.bytes = r.bytes;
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
