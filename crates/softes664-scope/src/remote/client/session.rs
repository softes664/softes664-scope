// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The session with an agent: its commands, the `fetch` exchange, and its end.

use std::fmt;
use std::fs::{self, File};
use std::io::{self, Write};
use std::net::Shutdown;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::thread;
use std::time::{Duration, Instant};

use sha2::{Digest, Sha256};

use super::io::{bare, bare_beside, bare_stored, read_events, rename_new, unexpected};
use super::{ABORT_CHECK, part_path};
use crate::remote::address::{Address, SshTarget};
use crate::remote::proto::{
    self, Event, FileInfo, Finished, Owed, PROTO, PortInfo, RefusedPort, Reservation, Reserve,
    Running, Start, Stopped, TableInfo,
};
use crate::remote::tunnel::{Ssh, Tunnel};

/// Chunks and events buffered between the reader thread and the session (4 MiB of payload).
const QUEUE: usize = 64;

/// How long a client waits for the answer to a command, at most. The agent runs one command at a
/// time, so a command may wait behind the starts and stops of others: this is more than one failed
/// start, one stop and one owed capture made up for of each of 4 End Systems take on a stalled disk
/// (`FAILED_START_S`, `STOP_S` and `SETTLE_S` in the agent's `capture/ends.rs`, which checks the sum
/// when it is compiled).
pub const ANSWER: Duration = Duration::from_secs(360);

/// How long the client waits.
#[derive(Debug, Clone, Copy)]
pub struct Timeouts {
    /// From the connection to the agent to its `hello`, which the agent gives at once.
    pub hello: Duration,
    /// For the answer to a command, [`ANSWER`] outside of tests.
    pub answer: Duration,
    /// In a payload, the longest wait for its next part; for a command line, the longest write
    /// without progress.
    pub payload: Duration,
    /// Through a tunnel, the pause between two questions of ssh to a silent machine, in whole
    /// seconds. ssh, and with it the session, ends one pause after the third without an answer: four
    /// pauses after the machine was last heard.
    pub alive: Duration,
}

impl Default for Timeouts {
    fn default() -> Self {
        Self {
            hello: Duration::from_secs(20),
            answer: ANSWER,
            payload: Duration::from_secs(30),
            alive: Duration::from_secs(15),
        }
    }
}

/// Why there is no connection to the agent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Unreached {
    /// No agent listens at this address on this machine; the system's error.
    NothingThere(String),
    /// The ssh of the tunnel ended; what it said last, or empty.
    SshEnded(String),
    /// No `hello` in time: a sentence that names the address itself.
    Silent(String),
    /// Anything else, as text.
    Other(String),
}

/// `text`, and after a colon what ssh `said`, if anything.
pub fn with_said(text: &str, said: &str) -> String {
    if said.is_empty() {
        text.to_owned()
    } else {
        format!("{text}: {said}")
    }
}

/// A client failure.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// No connection to the agent at `address`, or no `hello` within the timeout.
    Unreachable { address: String, why: Unreached },
    /// The connection to the agent at `address` ended; `said` is what the ssh of a tunnel said
    /// last, or empty.
    Closed { address: String, said: String },
    /// No answer to a command within the timeout.
    Timeout(String),
    /// The file to fetch is no longer on the agent.
    Gone(String),
    /// The agent answered `error`; `refused`: the port because of which it refused a start.
    Agent {
        cmd: String,
        msg: String,
        refused: Option<RefusedPort>,
    },
    /// The agent speaks another protocol, or sent something unexpected.
    Protocol(String),
    /// The configuration table cannot be used for a capture.
    Table(String),
    /// Something local failed: a file, a socket, or starting ssh.
    Io(String),
    /// The fetched bytes do not match the agent's sha256.
    Checksum { expected: String, got: String },
    /// A wait for the agent was cancelled (Ctrl-C, Cancel in the dialog).
    Aborted,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Unreachable { address, why } => match why {
                Unreached::SshEnded(said) => {
                    let ended = with_said("ssh ended", said);
                    write!(f, "unreachable: {address}: {ended}")
                }
                Unreached::Silent(m) => write!(f, "unreachable: {m}"),
                Unreached::NothingThere(m) | Unreached::Other(m) => {
                    write!(f, "unreachable: {address}: {m}")
                }
            },
            Error::Timeout(m) => write!(f, "timeout: {m}"),
            Error::Closed { address, said } => {
                write!(f, "connection closed: {}", with_said(address, said))
            }
            Error::Gone(file) => write!(
                f,
                "{file}: the file is no longer on the agent (another client fetched it)"
            ),
            Error::Agent { cmd, msg, .. } if cmd.is_empty() => write!(f, "agent: {msg}"),
            Error::Agent { cmd, msg, .. } => write!(f, "agent refused `{cmd}`: {msg}"),
            Error::Protocol(m) => write!(f, "protocol: {m}"),
            Error::Io(m) | Error::Table(m) => f.write_str(m),
            Error::Checksum { expected, got } => {
                write!(f, "sha256 mismatch: agent {expected}, received {got}")
            }
            Error::Aborted => f.write_str("aborted"),
        }
    }
}

impl std::error::Error for Error {}

/// A fetched file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fetched {
    pub path: PathBuf,
    pub size: u64,
    /// The verified sha256, lowercase hex.
    pub sha256: String,
}

/// What the agent reports of its captures.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Status {
    /// The running captures, one per End System.
    pub captures: Vec<Running>,
    /// The last capture of each End System that ended since the agent started.
    pub last: Vec<Finished>,
    /// The reservations, oldest first.
    pub reservations: Vec<Reservation>,
    /// The End Systems whose cards an ended capture has not put back yet.
    pub owed: Vec<Owed>,
}

/// From the reader thread.
pub(super) enum Item {
    Event(Event),
    /// Part of a payload (`fetch`, `table`).
    Chunk(Vec<u8>),
    /// Not a protocol line where one must be: the stream is unusable.
    Bad(String),
    /// The agent's output ended, also in the middle of a line or a payload.
    Eof,
}

/// Closes the connection of a [`Session`] from another thread.
#[cfg(any(feature = "gui", test))]
pub struct Closer(Arc<UnixStream>);

#[cfg(any(feature = "gui", test))]
impl Closer {
    /// Closes it: whatever the session waits for then fails at once, also a write that the agent
    /// does not take, and so does all that it asks after that.
    pub fn close(&self) {
        let _ = self.0.shutdown(Shutdown::Both);
    }
}

/// A session with an agent. Dropped, it ends: the connection is closed, then its tunnel; a running
/// capture goes on, unless it was started in a reservation that ends with the connection.
pub struct Session {
    stream: Arc<UnixStream>,
    /// The agent's address, for messages.
    name: String,
    /// The ssh that carries the connection; `None` without one and once it was ended.
    tunnel: Option<Tunnel>,
    rx: Receiver<Item>,
    version: String,
    t: Timeouts,
    /// The stream is out of step (an abort or error inside a payload, a timed-out answer): no
    /// further commands.
    broken: bool,
}

impl Session {
    /// Connects to the agent at `addr`, for `ssh://` through a tunnel, and waits for its
    /// `hello`; gives up with `Aborted` when `cancel` is set during the waits.
    ///
    /// # Errors
    /// No connection or no `hello` in time (with ssh's stderr tail), the agent's `error` in
    /// place of `hello`, a protocol mismatch, or [`Error::Aborted`].
    pub fn open(addr: &Address, t: Timeouts, cancel: &AtomicBool) -> Result<Session, Error> {
        match addr {
            Address::Unix(path) => {
                let stream = UnixStream::connect(path).map_err(|e| Error::Unreachable {
                    address: addr.to_string(),
                    why: match e.kind() {
                        io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused => {
                            Unreached::NothingThere(e.to_string())
                        }
                        _ => Unreached::Other(e.to_string()),
                    },
                })?;
                Self::over(stream, None, addr.to_string(), t, cancel)
            }
            Address::Ssh(target) => Self::open_ssh(target, &Ssh::from_env(), t, cancel),
        }
    }

    /// [`Session::open`] for `ssh://`, with the ssh to run.
    pub(in crate::remote) fn open_ssh(
        target: &SshTarget,
        ssh: &Ssh,
        t: Timeouts,
        cancel: &AtomicBool,
    ) -> Result<Session, Error> {
        let (tunnel, stream) = Tunnel::open(ssh, target, t.alive, cancel)?;
        Self::over(stream, Some(tunnel), target.to_string(), t, cancel)
    }

    /// A session over the connection `stream` to the agent called `name` in messages.
    pub(super) fn over(
        stream: UnixStream,
        tunnel: Option<Tunnel>,
        name: String,
        t: Timeouts,
        cancel: &AtomicBool,
    ) -> Result<Session, Error> {
        // An agent that stopped reading must not hold a command for ever. macOS refuses this
        // when the agent has closed the connection already: what it said is read all the same.
        let _ = stream.set_write_timeout(Some(t.payload));
        let from = stream.try_clone().map_err(|e| Error::Unreachable {
            address: name.clone(),
            why: Unreached::Other(e.to_string()),
        })?;
        let (tx, rx) = mpsc::sync_channel(QUEUE);
        thread::spawn(move || read_events(from, &tx));
        let mut s = Session {
            stream: Arc::new(stream),
            name,
            tunnel,
            rx,
            version: String::new(),
            t,
            broken: false,
        };
        s.version = s.hello(cancel)?;
        Ok(s)
    }

    fn hello(&mut self, cancel: &AtomicBool) -> Result<String, Error> {
        // An agent that refuses the connection may have closed it by now; its `error` can still
        // be read, and so can the end of the stream.
        let _ = self.write(&proto::Command::Hello);
        let first = self.next_or_abort(Instant::now() + self.t.hello, cancel)?;
        match first {
            None => {
                let text = format!(
                    "no answer from {} within {} s",
                    self.name,
                    self.t.hello.as_secs_f32()
                );
                let said = self.tunnel.as_ref().map_or_default(Tunnel::stderr_tail);
                Err(Error::Unreachable {
                    address: self.name.clone(),
                    why: Unreached::Silent(with_said(&text, &said)),
                })
            }
            Some(Item::Event(Event::Hello { version, proto })) if proto == PROTO => Ok(version),
            Some(Item::Event(Event::Hello { version, proto })) => Err(Error::Protocol(format!(
                "agent {version} speaks proto {proto}, this client proto {PROTO}"
            ))),
            Some(Item::Event(Event::Error { cmd, msg, refused })) => {
                Err(Error::Agent { cmd, msg, refused })
            }
            Some(_) => Err(Error::Protocol("no `hello` from the agent".into())),
        }
    }

    /// The agent's version from `hello`.
    #[must_use]
    pub fn version(&self) -> &str {
        &self.version
    }

    /// What closes the connection while the session waits (the capture dialog; absent without
    /// `gui`).
    #[cfg(any(feature = "gui", test))]
    #[must_use]
    pub fn closer(&self) -> Closer {
        Closer(Arc::clone(&self.stream))
    }

    /// Process id (and process group) of ssh.
    #[cfg(test)]
    pub fn pid(&self) -> u32 {
        self.tunnel.as_ref().expect("a tunnel").id()
    }

    /// The running captures and the last capture of each End System that ended; every file name is
    /// a bare capture file name. `abort` ends the wait.
    ///
    /// # Errors
    /// The agent's `error`, an unexpected answer or file name, [`Error::Aborted`], or a broken
    /// session.
    pub fn status(&mut self, abort: Option<&AtomicBool>) -> Result<Status, Error> {
        match self.request(&proto::Command::Status, abort)? {
            Event::Status {
                captures,
                last,
                reservations,
                owed,
            } => {
                let running = captures.iter().map(|c| &c.file);
                for file in running.chain(last.iter().map(|l| &l.file)) {
                    bare("status", file)?;
                }
                for l in &last {
                    bare_beside("status", l.outcome.totals(), l.outcome.recorded())?;
                }
                Ok(Status {
                    captures,
                    last,
                    reservations,
                    owed,
                })
            }
            ev => Err(unexpected("status", &ev)),
        }
    }

    /// The capture ports of the host. `abort` ends the wait.
    ///
    /// # Errors
    /// The agent's `error`, an unexpected answer, [`Error::Aborted`], or a broken session.
    pub fn list(&mut self, abort: Option<&AtomicBool>) -> Result<Vec<PortInfo>, Error> {
        match self.request(&proto::Command::List, abort)? {
            Event::Ports { ports } => Ok(ports),
            ev => Err(unexpected("list", &ev)),
        }
    }

    /// The configuration tables under the host's table roots, the newest first (of two with one
    /// time, the one with the greatest path). `abort` ends the wait.
    ///
    /// # Errors
    /// The agent's `error`, an unexpected answer, [`Error::Aborted`], or a broken session.
    pub fn tables(&mut self, abort: Option<&AtomicBool>) -> Result<Vec<TableInfo>, Error> {
        match self.request(&proto::Command::Tables, abort)? {
            Event::Tables { mut tables } => {
                tables.sort_by(|x, y| y.mtime.cmp(&x.mtime).then_with(|| y.path.cmp(&x.path)));
                Ok(tables)
            }
            ev => Err(unexpected("tables", &ev)),
        }
    }

    /// The capture files on the host and the files beside them, each by its bare name
    /// ([`proto::valid_stored_name`]). A client looks there for the files of its own capture when the
    /// agent no longer knows how that ended.
    ///
    /// # Errors
    /// The agent's `error`, an unexpected answer or file name, or a broken session.
    pub fn files(&mut self) -> Result<Vec<FileInfo>, Error> {
        match self.request(&proto::Command::Files, None)? {
            Event::Files { files } => {
                for f in &files {
                    bare_stored("files", &f.name)?;
                }
                Ok(files)
            }
            ev => Err(unexpected("files", &ev)),
        }
    }

    /// Starts a capture; returns its file name on the host (a bare capture file name). `abort` ends
    /// the wait, not the start: a capture that starts all the same lasts as after a lost connection.
    ///
    /// # Errors
    /// The agent's `error` (the start failed), an unexpected answer, [`Error::Aborted`], or a broken
    /// session.
    pub fn start(&mut self, s: Start, abort: Option<&AtomicBool>) -> Result<String, Error> {
        match self.request(&proto::Command::Start(s), abort)? {
            Event::Started { file } => bare("start", &file).map(|()| file),
            ev => Err(unexpected("start", &ev)),
        }
    }

    /// Stops the capture `file` as a client of the reservation `reservation` (`None`: of none); the
    /// file name in the answer is a bare capture file name.
    ///
    /// # Errors
    /// The agent's `error` (the stop failed, `file` is not a running capture, or another
    /// reservation holds its End System), an unexpected answer, or a broken session.
    pub fn stop(&mut self, file: &str, reservation: Option<&str>) -> Result<Stopped, Error> {
        let stop = proto::Command::Stop {
            file: file.into(),
            reservation: reservation.map(str::to_owned),
        };
        match self.request(&stop, None)? {
            Event::Stopped(st) => {
                bare("stop", &st.file)?;
                bare_beside("stop", Some(&st.totals), st.totals.recorded.as_deref()).map(|()| st)
            }
            ev => Err(unexpected("stop", &ev)),
        }
    }

    /// Reserves `end_systems` for this session's connection, for `who` because of `why`; gives the
    /// reservation's id. It ends with [`Session::release`], with the connection, and when the
    /// session sends no command for 60 s. A `resumable` one does not end with the connection:
    /// until the 60 s are over, another session takes it up with `Session::resume`. `abort` ends
    /// the wait.
    ///
    /// # Errors
    /// The agent's `error` (an End System is captured, reserved or unknown, or a text is not
    /// allowed), an unexpected answer, [`Error::Aborted`], or a broken session.
    pub fn reserve(
        &mut self,
        end_systems: &[String],
        who: &str,
        why: &str,
        resumable: bool,
        abort: Option<&AtomicBool>,
    ) -> Result<String, Error> {
        let reserve = proto::Command::Reserve(Reserve {
            end_systems: end_systems.to_vec(),
            who: who.into(),
            why: why.into(),
            resumable,
        });
        match self.request(&reserve, abort)? {
            Event::Reserved { id } => Ok(id),
            ev => Err(unexpected("reserve", &ev)),
        }
    }

    /// Moves the resumable reservation `id` to this session's connection, from one that has closed
    /// or is still open. `abort` ends the wait.
    ///
    /// # Errors
    /// The agent's `error` (`id` is not held or not resumable), an unexpected answer,
    /// [`Error::Aborted`], or a broken session.
    #[cfg(any(feature = "gui", test))]
    pub fn resume(&mut self, id: &str, abort: Option<&AtomicBool>) -> Result<(), Error> {
        match self.request(&proto::Command::Resume { id: id.into() }, abort)? {
            Event::Reserved { id: got } if got == id => Ok(()),
            ev => Err(unexpected("resume", &ev)),
        }
    }

    /// Ends the reservation `id`, and with it the captures started in it. `abort` ends the wait.
    ///
    /// # Errors
    /// The agent's `error` (`id` is not held), an unexpected answer, [`Error::Aborted`], or a
    /// broken session.
    pub fn release(&mut self, id: &str, abort: Option<&AtomicBool>) -> Result<(), Error> {
        match self.request(&proto::Command::Release { id: id.into() }, abort)? {
            Event::Released { id: got } if got == id => Ok(()),
            ev => Err(unexpected("release", &ev)),
        }
    }

    /// Waits, with no command out, until `until` or until `wake` is set (checked every
    /// [`ABORT_CHECK`]): a holder between two signs of life learns at once that its connection
    /// has ended.
    ///
    /// # Errors
    /// The connection ended, the agent sent a line nobody asked for, or a broken session.
    pub fn idle(&mut self, until: Instant, wake: &AtomicBool) -> Result<(), Error> {
        if self.broken {
            return Err(out_of_step());
        }
        loop {
            let now = Instant::now();
            if wake.load(Ordering::SeqCst) || now >= until {
                return Ok(());
            }
            if let Some(item) = self.next((now + ABORT_CHECK).min(until))? {
                self.broken = true;
                let what = match item {
                    Item::Event(ev) => format!("{ev:?}"),
                    _ => "payload bytes".into(),
                };
                return Err(Error::Protocol(format!(
                    "an unasked line from the agent: {what}"
                )));
            }
        }
    }

    /// Fetches `name` into `dest` (through `<dest>.part`) and verifies its sha256; a mismatch or
    /// an abort removes the partial file. `abort` is honoured until the file is published (also
    /// while waiting for `data`, for `done` and after it); the caller deletes the host copy only when
    /// `abort` is still clear after this returns. `dest` must not exist, and neither may `<dest>.part`:
    /// it is created new, so two fetches never share it. The verified file is renamed to `dest`
    /// without replacing a file that appeared meanwhile.
    ///
    /// # Errors
    /// `dest` or `<dest>.part` exists, [`Error::Gone`] or another `error` of the agent, writing the
    /// file, a sha256 mismatch, or [`Error::Aborted`].
    pub fn fetch(&mut self, name: &str, dest: &Path, abort: &AtomicBool) -> Result<Fetched, Error> {
        if dest.symlink_metadata().is_ok() {
            return Err(Error::Io(format!("{}: exists", dest.display())));
        }
        if let Some(dir) = dest.parent().filter(|d| !d.as_os_str().is_empty()) {
            fs::create_dir_all(dir).map_err(|e| Error::Io(format!("{}: {e}", dir.display())))?;
        }
        let part = part_path(dest);
        let mut f = File::create_new(&part).map_err(|e| {
            Error::Io(if e.kind() == io::ErrorKind::AlreadyExists {
                format!(
                    "{}: exists (another fetch writes it, or one left it: remove it)",
                    part.display()
                )
            } else {
                format!("{}: {e}", part.display())
            })
        })?;
        let shown = part.display().to_string();
        let cmd = proto::Command::Fetch { file: name.into() };
        let result = self
            .payload(&cmd, name, &mut f, &shown, abort)
            .map_err(|e| match e {
                Error::Agent { msg, .. } if msg == proto::no_such_file(name) => {
                    Error::Gone(name.into())
                }
                e => e,
            })
            .and_then(|got| {
                f.sync_all()
                    .map_err(|e| Error::Io(format!("{shown}: {e}")))
                    .map(|()| got)
            });
        drop(f);
        let fetched = result.and_then(|(size, sha256)| {
            if abort.load(Ordering::SeqCst) {
                // Not published: the session is in step, but the caller gives up anyway.
                return Err(Error::Aborted);
            }
            rename_new(&part, dest)
                .map_err(|e| {
                    Error::Io(if e.kind() == io::ErrorKind::AlreadyExists {
                        format!("{}: exists", dest.display())
                    } else {
                        format!("{}: {e}", dest.display())
                    })
                })
                .map(|()| Fetched {
                    path: dest.to_path_buf(),
                    size,
                    sha256,
                })
        });
        if fetched.is_err() {
            let _ = fs::remove_file(&part);
        }
        fetched
    }

    /// The exchange of `cmd`, whose answer is the file `name`: its payload goes into `sink`,
    /// called `shown` in messages, and is verified; returns size and sha256. `abort` ends it.
    ///
    /// # Errors
    /// The agent's `error`, writing `sink`, a sha256 mismatch, [`Error::Aborted`], or a broken
    /// session.
    pub(super) fn payload(
        &mut self,
        cmd: &proto::Command,
        name: &str,
        sink: &mut impl Write,
        shown: &str,
        abort: &AtomicBool,
    ) -> Result<(u64, String), Error> {
        let size = match self.request(cmd, Some(abort))? {
            Event::Data { size } => size,
            ev => return Err(unexpected(cmd.name(), &ev)),
        };
        let what = format!("{} {name}", cmd.name());
        let mut hasher = Sha256::new();
        let mut got = 0u64;
        while got < size {
            match self.next_or_abort(Instant::now() + self.t.payload, abort)? {
                Some(Item::Chunk(c)) => {
                    hasher.update(&c);
                    if let Err(e) = sink.write_all(&c) {
                        self.broken = true;
                        return Err(Error::Io(format!("{shown}: {e}")));
                    }
                    got += c.len() as u64;
                }
                None => {
                    self.broken = true;
                    return Err(Error::Timeout(format!(
                        "{what}: no data for {} s after {got} of {size} bytes",
                        self.t.payload.as_secs()
                    )));
                }
                Some(_) => {
                    self.broken = true;
                    return Err(Error::Protocol(format!(
                        "{what}: an event inside the payload"
                    )));
                }
            }
        }
        let done = self.next_or_abort(Instant::now() + self.t.payload, abort)?;
        let expected = match done {
            Some(Item::Event(Event::Done { sha256 })) => sha256,
            None => {
                self.broken = true;
                return Err(Error::Timeout(format!("{what}: no `done`")));
            }
            Some(_) => {
                self.broken = true;
                return Err(Error::Protocol(format!(
                    "{what}: no `done` after the payload"
                )));
            }
        };
        let sha256 = proto::hex(&hasher.finalize());
        if !sha256.eq_ignore_ascii_case(&expected) {
            return Err(Error::Checksum {
                expected,
                got: sha256,
            });
        }
        Ok((size, sha256))
    }

    /// Deletes `name` on the host; see [`Session::discard`].
    ///
    /// # Errors
    /// The agent's `error` (e.g. the file is in use), or a broken session.
    pub(super) fn delete(&mut self, name: &str) -> Result<(), Error> {
        match self.request(&proto::Command::Delete { file: name.into() }, None)? {
            Event::Deleted { .. } => Ok(()),
            ev => Err(unexpected("delete", &ev)),
        }
    }

    /// Writes one command line.
    fn write(&self, cmd: &proto::Command) -> io::Result<()> {
        proto::write_command(&mut &*self.stream, cmd)
    }

    /// Sends `cmd` and returns its answer; [`Error::Aborted`] once `abort` is set.
    fn request(
        &mut self,
        cmd: &proto::Command,
        abort: Option<&AtomicBool>,
    ) -> Result<Event, Error> {
        if self.broken {
            return Err(out_of_step());
        }
        self.write(cmd).map_err(|_| self.ended())?;
        let deadline = Instant::now() + self.t.answer;
        let answer = match abort {
            Some(flag) => self.next_or_abort(deadline, flag)?,
            None => self.next(deadline)?,
        };
        match answer {
            Some(Item::Event(Event::Error { cmd, msg, refused })) => {
                Err(Error::Agent { cmd, msg, refused })
            }
            Some(Item::Event(ev)) => Ok(ev),
            Some(_) => {
                self.broken = true;
                Err(Error::Protocol(format!(
                    "payload bytes in the answer to `{}`",
                    cmd.name()
                )))
            }
            None => {
                self.broken = true;
                Err(Error::Timeout(format!(
                    "no answer to `{}` within {} s",
                    cmd.name(),
                    self.t.answer.as_secs()
                )))
            }
        }
    }

    /// The next event or chunk before `deadline` (`None`: none came); the end of the stream or a
    /// bad line is an error.
    fn next(&mut self, deadline: Instant) -> Result<Option<Item>, Error> {
        let left = deadline.saturating_duration_since(Instant::now());
        match self.rx.recv_timeout(left) {
            Ok(Item::Bad(m)) => {
                self.broken = true;
                Err(Error::Protocol(m))
            }
            Ok(Item::Eof) | Err(RecvTimeoutError::Disconnected) => Err(self.ended()),
            Ok(item) => Ok(Some(item)),
            Err(RecvTimeoutError::Timeout) => Ok(None),
        }
    }

    /// [`Session::next`], but [`Error::Aborted`] within [`ABORT_CHECK`] once `flag` is set; the
    /// session is then out of step.
    fn next_or_abort(
        &mut self,
        deadline: Instant,
        flag: &AtomicBool,
    ) -> Result<Option<Item>, Error> {
        loop {
            if flag.load(Ordering::SeqCst) {
                self.broken = true;
                return Err(Error::Aborted);
            }
            match self.next((Instant::now() + ABORT_CHECK).min(deadline))? {
                None if Instant::now() < deadline => {}
                item => return Ok(item),
            }
        }
    }

    /// The error for a connection that ended, with ssh's stderr tail. A tunnel is ended for it:
    /// only then all that ssh wrote is there.
    fn ended(&mut self) -> Error {
        self.broken = true;
        Error::Closed {
            address: self.name.clone(),
            said: self.tunnel.take().map_or_default(Tunnel::end),
        }
    }
}

/// The error of a session that may not be used further.
fn out_of_step() -> Error {
    Error::Protocol("the session is out of step after an earlier failure".into())
}

impl Drop for Session {
    fn drop(&mut self) {
        // Also ends the reader thread.
        let _ = self.stream.shutdown(Shutdown::Both);
    }
}
