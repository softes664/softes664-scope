// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! `softes664-scope agent`: the capture agent on the capture host (`docs/agent-protocol.md`).
//!
//! A server on the unix socket of its configuration file (`server`): one JSON command per line, one
//! answer per command. The main thread runs the commands; a start and a stop block it until they
//! are done, and command lines that arrive meanwhile wait their turn. A capture has per port a guarded
//! recorder, a reader of its file and one of its stderr, and one file writer; there is one capture per
//! End System at a time.
//! A client may reserve End Systems (`reserve`); a capture started in a reservation ends with it.
//! SIGTERM, SIGINT or SIGHUP ends the agent, which finishes the running captures first (the files
//! are kept) and gives up a start in progress.
//!
//! The agent's own messages go to stderr with `elog!`, never `eprintln!`: whoever read stderr may
//! be gone, and a failed `eprintln!` panics before the capture is finished.

// Private unless the rest of the binary needs them: `main` runs the guard and names its
// subcommand, tests elsewhere use the programs of `test_bins`.
mod access;
mod capture;
mod captures;
mod config;
mod faults;
pub(crate) mod guard;
mod owed;
mod phc;
mod port_lock;
mod ports;
mod ready;
mod recorder;
mod reserve;
mod server;
mod speed;
mod start;
mod store;
#[cfg(test)]
pub(crate) mod test_bins;
#[cfg(test)]
mod test_group;

use std::collections::{HashMap, HashSet, VecDeque};
use std::ffi::OsString;
use std::fs::{self, File};
use std::io::{self, BufRead, Read, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

use self::capture::FileEnd;
use self::captures::Captures;
pub use self::config::Instead;
use self::config::{FileConfig, Loaded};
use self::owed::Owed;
use self::ports::Port;
use self::ready::Ready;
use self::reserve::Reservations;
use self::server::Link;
use self::speed::Cards;
use crate::remote::proto::{self, Command, Event, PROTO, PortInfo};

/// Longest command line; a longer one is refused and skipped.
const MAX_LINE: u64 = 64 << 20;

/// Buffer of a connection and of each port's reader (the client's `CHUNK`).
const PIPE_BUF: usize = 1 << 16;

/// To the main thread.
#[derive(Debug)]
pub(crate) enum Msg {
    /// A connection was accepted; its commands follow.
    Opened { conn: u64, link: Link },
    /// A command line of connection `conn` (without its newline), read at `at`. It gets exactly one
    /// answer.
    Line {
        conn: u64,
        at: Instant,
        line: String,
    },
    /// A command line longer than [`MAX_LINE`] was skipped on connection `conn` at `at`.
    TooLong { conn: u64, at: Instant },
    /// Connection `conn` ended.
    Closed { conn: u64 },
    /// Connection `conn` said `hello` at `at`, which its reader answered: a sign of life.
    Heard { conn: u64, at: Instant },
    /// A signal asks the agent to end.
    Shutdown,
    /// The recorder of a port records: its file has the first two blocks, read at `at_ns` since the Unix
    /// epoch, or the time of its [`Msg::PortEnded`] when it was gone before they were read.
    Started {
        run_id: u64,
        port: usize,
        at_ns: i64,
    },
    /// The recorder's file of a port cannot be read any more; the recorder goes on.
    ReadFailed {
        run_id: u64,
        port: usize,
        why: String,
    },
    /// Guard and recorder of a port are gone, seen at `at_ns` since the Unix epoch; its file is read to
    /// the `end`, and so is its stderr.
    PortEnded {
        run_id: u64,
        port: usize,
        at_ns: i64,
        end: FileEnd,
    },
    /// The capture file or a pcap cannot be written.
    WriteFailed { run_id: u64, msg: String },
}

impl Msg {
    /// It is applied as soon as it is taken in: what happened in a capture, or a sign of life.
    fn at_once(&self) -> bool {
        matches!(
            self,
            Msg::Started { .. }
                | Msg::ReadFailed { .. }
                | Msg::PortEnded { .. }
                | Msg::WriteFailed { .. }
                | Msg::Heard { .. }
        )
    }
}

/// Waits for `step` before the agent serves; true when a [`Msg::Shutdown`] from `rx` has ended the wait.
fn told_to_end(rx: &Receiver<Msg>, step: Duration) -> bool {
    match rx.recv_timeout(step) {
        Ok(Msg::Shutdown) => return true,
        // Nobody else sends before the agent serves.
        Ok(_) | Err(RecvTimeoutError::Timeout) => {}
        Err(RecvTimeoutError::Disconnected) => std::thread::sleep(step),
    }
    false
}

/// To the thread that writes a client's answers.
#[derive(Debug)]
enum Out {
    Event(Event),
    /// An answer to `fetch` or `table`: `data`, the file's bytes, `done` with their sha256. A
    /// capture file holds a shared lock until it is sent, so no `delete` takes it meanwhile.
    Data {
        file: File,
        size: u64,
    },
}

impl Out {
    /// Writes the answer and flushes `w`. A file's lock ends before its `done` goes out, so a
    /// client that has the whole answer can delete the file.
    fn write<W: Write>(self, w: &mut W) -> io::Result<()> {
        match self {
            Out::Event(ev) => proto::write_event(w, &ev),
            Out::Data { mut file, size } => proto::write_data(w, size, &mut file),
        }?;
        w.flush()
    }
}

/// What the agent runs with.
struct Config {
    /// Its configuration file.
    file: FileConfig,
    /// The sha256 of that file as it was read.
    file_sha256: String,
    /// Made-up readings of the port clocks ([`phc::FAKE_ENV`]).
    fake_phc: Option<OsString>,
    /// Our own binary, the guard.
    guard: PathBuf,
    /// The cards of the ports, read here once.
    cards: Cards,
    /// How long a holder of a reservation may be silent ([`proto::SILENCE`]).
    silence: Duration,
    /// The first part of the reservation ids ([`reserve::id_prefix`]).
    id_prefix: String,
}

impl Config {
    fn new(read: Loaded) -> Result<Self, String> {
        let Loaded { file, sha256 } = read;
        Ok(Self {
            cards: Cards::read(&file.sysfs, &file.ports),
            file,
            file_sha256: sha256,
            fake_phc: std::env::var_os(phc::FAKE_ENV),
            guard: own_binary()?,
            silence: crate::remote::test_ms(reserve::SILENCE_ENV, proto::SILENCE),
            id_prefix: reserve::id_prefix().map_err(|e| format!("/dev/urandom: {e}"))?,
        })
    }

    fn captures(&self) -> PathBuf {
        self.file.data_dir.join("captures")
    }

    fn roots(&self) -> Vec<PathBuf> {
        store::table_roots(&self.file.data_dir, &self.file.table_roots)
    }
}

fn own_binary() -> Result<PathBuf, String> {
    std::env::current_exe().map_err(|e| format!("own binary: {e}"))
}

/// Runs `agent` with the configuration file `config`, or with the one of the installed service:
/// serves until a signal, or, with `check`, only validates the file and prints its ports. Nothing
/// is touched, no socket, folder or card, before the recorder can record on the ports
/// ([`ready::wait`]). `instead` is for `check` alone, the command line refuses it without.
pub fn run(config: Option<&Path>, check: bool, instead: &Instead) -> ExitCode {
    let path = config.unwrap_or(Path::new(config::DEFAULT_PATH));
    if check {
        let (out, err) = (&mut io::stdout(), &mut io::stderr());
        return ExitCode::from(config::check(path, instead, out, err));
    }
    let read = match config::load(path) {
        Ok(read) => read,
        Err(e) => {
            elog!("agent: {e}");
            return ExitCode::from(crate::EXIT_USAGE);
        }
    };
    let (tx, rx) = mpsc::channel();
    let served =
        server::watch_signals(&tx).and_then(|()| match ready::wait(path, &read.file, &rx) {
            Ready::Yes => server::run(read, tx, rx).map(|()| ExitCode::SUCCESS),
            Ready::No => Ok(ExitCode::from(crate::EXIT_USAGE)),
            Ready::Ended => Ok(ExitCode::SUCCESS),
        });
    match served {
        Ok(status) => status,
        Err(e) => {
            elog!("agent: {e}");
            ExitCode::FAILURE
        }
    }
}

/// The answer to `hello`.
fn hello() -> Event {
    Event::Hello {
        version: env!("CARGO_PKG_VERSION").into(),
        proto: PROTO,
    }
}

/// What [`read_lines`] read.
enum Input {
    /// A line without its newline.
    Line(String),
    /// A line that was too long and is skipped.
    TooLong,
}

/// Gives the command lines of `r` to `take` until EOF or until `take` returns false: a trailing CR
/// is dropped, blank lines are skipped, a line of `max` bytes or more without its newline is
/// skipped as `TooLong`.
fn read_lines<R: BufRead>(mut r: R, max: u64, mut take: impl FnMut(Input) -> bool) {
    let mut buf = Vec::new();
    loop {
        buf.clear();
        // A connection may stay open for days: it does not keep the memory of a long line.
        buf.shrink_to(PIPE_BUF);
        let n = match r.by_ref().take(max).read_until(b'\n', &mut buf) {
            Ok(0) | Err(_) => break,
            Ok(n) => n,
        };
        let input = if buf.last() == Some(&b'\n') {
            buf.pop();
            if buf.last() == Some(&b'\r') {
                buf.pop();
            }
            if buf.iter().all(u8::is_ascii_whitespace) {
                continue;
            }
            Input::Line(String::from_utf8_lossy(&buf).into_owned())
        } else if n as u64 == max {
            // Skip the rest of the long line.
            let mut sink = Vec::new();
            loop {
                sink.clear();
                match r.by_ref().take(max).read_until(b'\n', &mut sink) {
                    Ok(0) | Err(_) => break,
                    Ok(_) if sink.last() == Some(&b'\n') => break,
                    Ok(_) => {}
                }
            }
            Input::TooLong
        } else {
            // A last line without its newline.
            Input::Line(String::from_utf8_lossy(&buf).into_owned())
        };
        if !take(input) {
            return;
        }
    }
}

struct Agent {
    cfg: Config,
    tx: Sender<Msg>,
    rx: Receiver<Msg>,
    /// The open connections.
    links: HashMap<u64, Link>,
    captures: Captures,
    /// What captures that have ended left to do.
    owed: Vec<Owed>,
    reservations: Reservations,
    /// The file names of all captures so far: a client may still ask for one whose file is gone.
    /// They need not outlive the agent, as every connection ends with it.
    given: HashSet<String>,
    /// Number of the last start (messages of earlier captures are ignored).
    run_id: u64,
    /// Messages that came while a start or stop ran.
    pending: VecDeque<Msg>,
}

impl Agent {
    fn new(cfg: Config, tx: Sender<Msg>, rx: Receiver<Msg>) -> Self {
        Self {
            reservations: Reservations::new(cfg.id_prefix.clone(), cfg.silence),
            cfg,
            tx,
            rx,
            links: HashMap::new(),
            captures: Captures::default(),
            owed: Vec::new(),
            given: HashSet::new(),
            run_id: 0,
            pending: VecDeque::new(),
        }
    }

    /// Queues the answer to a command of connection `conn`.
    fn answer(&mut self, conn: u64, item: Out) {
        if self.links.get(&conn).is_some_and(|l| !l.answer(item)) {
            elog!("agent: connection {conn}: answers not taken, closed");
            self.links.remove(&conn);
        }
    }

    /// Takes in all that has come. What happened in the capture is applied at once, so a stop waits
    /// only for what comes after it, and so is a sign of life ([`Msg::at_once`]). Everything else
    /// waits in `pending`, in order. True when a signal is there.
    fn take_in(&mut self) -> bool {
        let come = self.pending.drain(..).chain(self.rx.try_iter());
        let (news, waiting): (Vec<Msg>, _) = come.partition(Msg::at_once);
        self.pending = waiting.into();
        let signal = self.pending.iter().any(|m| matches!(m, Msg::Shutdown));
        if signal {
            self.captures.all_asked_to_end();
        }
        for msg in news {
            self.handle(msg);
        }
        signal
    }

    /// Runs commands until a signal; then finishes the running captures. Without a message it
    /// waits only until the next holder of a reservation could have been silent for too long.
    fn serve(&mut self) {
        loop {
            // A signal goes before the commands that wait.
            if self.take_in() {
                elog!("agent: ending at a signal");
                break;
            }
            // A stop of a silent holder's capture may have queued a signal.
            if self.look() {
                continue;
            }
            if let Some(msg) = self.pending.pop_front() {
                self.handle(msg);
                continue;
            }
            let next = match self.reservations.next_look() {
                None => self.rx.recv().ok(),
                Some(at) => match self
                    .rx
                    .recv_timeout(at.saturating_duration_since(Instant::now()))
                {
                    Ok(msg) => Some(msg),
                    Err(RecvTimeoutError::Timeout) => continue,
                    Err(RecvTimeoutError::Disconnected) => None,
                },
            };
            let Some(msg) = next else { break };
            self.pending.push_back(msg);
        }
        self.stop_all();
        self.leave_owed();
    }

    fn handle(&mut self, msg: Msg) {
        match msg {
            Msg::Opened { conn, link } => {
                self.links.insert(conn, link);
            }
            Msg::Line { conn, at, line } => {
                let answer = self.line(conn, &line);
                self.reservations.heard(conn, at, Instant::now());
                self.answer(conn, answer);
            }
            Msg::TooLong { conn, at } => {
                let msg = format!("command line longer than {MAX_LINE} bytes, skipped");
                self.reservations.heard(conn, at, Instant::now());
                self.answer(conn, Out::Event(Event::error("", msg)));
            }
            // A capture goes on, unless it was started in a reservation that ends with the
            // connection.
            Msg::Closed { conn } => {
                self.closed(conn);
                self.links.remove(&conn);
            }
            Msg::Heard { conn, at } => self.reservations.heard(conn, at, at),
            news @ (Msg::Started { .. }
            | Msg::ReadFailed { .. }
            | Msg::PortEnded { .. }
            | Msg::WriteFailed { .. }) => {
                self.captures.news(news);
            }
            // `serve` ends at a signal.
            Msg::Shutdown => {}
        }
    }

    /// Runs a command line of connection `conn` and gives its answer.
    fn line(&mut self, conn: u64, line: &str) -> Out {
        let cmd = match proto::parse_command(line) {
            Ok(c) => c,
            Err(ev) => return Out::Event(ev),
        };
        let name = cmd.name();
        self.make_up();
        let result = match cmd {
            // Only a `hello` that its reader did not take for one (see `server::is_hello`).
            Command::Hello => Ok(hello()),
            Command::List => Ok(self.list()),
            Command::Tables => Ok(Event::Tables {
                tables: store::list_tables(&self.cfg.roots()),
            }),
            Command::Table { path } => match store::open_table(&path, &self.cfg.roots()) {
                Ok((file, size)) => return Out::Data { file, size },
                Err(e) => Err(e),
            },
            Command::Start(s) => match self.start(&s) {
                Ok(started) => Ok(started),
                Err(e) => {
                    e.log();
                    return Out::Event(Event::Error {
                        cmd: name.into(),
                        msg: e.why,
                        refused: e.refused,
                    });
                }
            },
            Command::Status => Ok(Event::Status {
                captures: self.captures.running(),
                last: self.captures.last(),
                reservations: self.reservations.list(Instant::now()),
                owed: self.owed.iter().map(Owed::told).collect(),
            }),
            Command::Stop { file, reservation } => self.stop(&file, reservation.as_deref()),
            Command::Fetch { file } => match self.fetch(&file) {
                Ok(data) => return data,
                Err(e) => Err(e),
            },
            Command::Files => store::list_files(&self.cfg.captures())
                .map(|mut files| {
                    files.retain(|f| self.captures.withheld(&f.name).is_none());
                    Event::Files { files }
                })
                .map_err(|e| format!("{}: {e}", self.cfg.captures().display())),
            Command::Delete { file } => self.delete(&file),
            Command::Reserve(r) => self.reserve(conn, r),
            Command::Resume { id } => self.resume(conn, &id),
            Command::Release { id } => self.release(&id),
        };
        Out::Event(result.unwrap_or_else(|msg| Event::error(name, msg)))
    }

    fn list(&self) -> Event {
        let port = |p: &Port| PortInfo {
            name: p.name.clone(),
            end_system: p.end_system.clone(),
            network: p.network,
            link: ports::link(&self.cfg.file.sysfs, &p.name),
        };
        Event::Ports {
            ports: self.cfg.file.ports.iter().map(port).collect(),
        }
    }

    /// Refuses `name` when a running capture writes it, or when it is of a capture that was cut and
    /// could not be set aside.
    fn may_be_taken(&self, name: &str) -> Result<(), String> {
        if self.captures.writing(name).is_some() {
            return Err(format!("{name} is the running capture's file"));
        }
        self.captures
            .withheld(name)
            .map_or(Ok(()), |why| Err(why.to_owned()))
    }

    fn fetch(&self, name: &str) -> Result<Out, String> {
        self.may_be_taken(name)?;
        let file = store::open_capture(&self.cfg.captures(), name, false)?;
        let size = file.metadata().map_err(|e| format!("{name}: {e}"))?.len();
        Ok(Out::Data { file, size })
    }

    fn delete(&self, name: &str) -> Result<Event, String> {
        let path = store::capture_path(&self.cfg.captures(), name)?;
        self.may_be_taken(name)?;
        // Held until the file is gone; refused while a connection still sends it.
        let _lock = store::open_capture(&self.cfg.captures(), name, true)?;
        fs::remove_file(&path).map_err(|e| store::file_error(name, &e))?;
        Ok(Event::Deleted { file: name.into() })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What `read_lines` gives for `input`, with lines of `max` bytes or more refused.
    fn lines(input: &[u8], max: u64) -> Vec<String> {
        let mut seen = Vec::new();
        read_lines(input, max, |input| {
            seen.push(match input {
                Input::Line(l) => format!("line {l}"),
                Input::TooLong => "too long".into(),
            });
            true
        });
        seen
    }

    #[test]
    fn command_lines() {
        assert_eq!(
            lines(b"a\r\n\n  \r\nb\nlast", 64),
            ["line a", "line b", "line last"]
        );
    }

    #[test]
    fn a_long_line_is_skipped_and_the_next_is_served() {
        assert_eq!(
            lines(b"0123456789abcdef0123\nok\n", 8),
            ["too long", "line ok"]
        );
        // Exactly one byte short of the limit, with its newline: still a line.
        assert_eq!(lines(b"1234567\nx\n", 8), ["line 1234567", "line x"]);
        // A long last line without a newline.
        assert_eq!(lines(b"0123456789", 8), ["too long"]);
    }

    #[test]
    fn a_taker_that_refuses_ends_the_reading() {
        let mut n = 0;
        read_lines(&b"a\nb\n"[..], 64, |_| {
            n += 1;
            false
        });
        assert_eq!(n, 1);
    }
}
