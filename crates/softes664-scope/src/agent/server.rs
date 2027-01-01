// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The agent as a server on its unix socket.
//!
//! The main thread runs the commands of all connections (`Agent::serve`). One thread accepts;
//! each connection has a reader, which hands over one command at a time and waits until its
//! answer is written, and a writer, so a client that does not read stops only its own answers.
//! The reader answers `hello` itself: a new client is greeted also while a start or a stop holds
//! the main thread.

use std::fs::{self, File, Permissions};
use std::io::{self, BufReader, BufWriter};
use std::net::Shutdown;
use std::os::unix::fs::{FileTypeExt, MetadataExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, Sender, SyncSender, TrySendError};
use std::thread;
use std::time::{Duration, Instant};

use signal_hook::iterator::Signals;

use super::config::Loaded;
use super::{
    Agent, Config, Input, MAX_LINE, Msg, Out, PIPE_BUF, hello, port_lock, read_lines, store,
};
use crate::remote::proto::{self, Command, Event};
use crate::signals;

/// Environment variable with a shorter write timeout in ms (tests only).
const WRITE_TIMEOUT_ENV: &str = "SCOPE_TEST_WRITE_TIMEOUT_MS";

/// A connection that takes no data for this long while an answer is written is closed.
const WRITE_TIMEOUT: Duration = Duration::from_secs(60);

/// Most connections at once.
const MAX_CONNECTIONS: usize = 16;

/// Answers queued for a connection's writer. One command is in flight per connection, so the
/// queue never fills; if it does, the connection is closed.
const ANSWER_QUEUE: usize = 8;

/// How long the agent waits at its end for answers already given to be written.
const EXIT_FLUSH: Duration = Duration::from_secs(1);

/// Pause after a failed `accept` (out of descriptors, for example).
const ACCEPT_RETRY: Duration = Duration::from_millis(100);

/// Mode of the socket: its owner and group may connect.
const SOCKET_MODE: u32 = 0o660;

/// Serves with the configuration `file` until a [`Msg::Shutdown`] comes from `rx`, whose sender is
/// `tx` ([`watch_signals`]).
///
/// # Errors
/// Why the start is refused.
pub fn run(read: Loaded, tx: Sender<Msg>, rx: Receiver<Msg>) -> Result<(), String> {
    let (socket, data_dir) = (read.file.socket.clone(), read.file.data_dir.clone());
    let cfg = Config::new(read)?;
    let timeout = crate::remote::test_ms(WRITE_TIMEOUT_ENV, WRITE_TIMEOUT);
    let data = lock_data(&data_dir)?;
    if let Err(e) = port_lock::let_group_read(&data_dir) {
        elog!("agent: {e}; no traffic can be sent on such a port");
    }
    // Only now: another agent on this folder would be the one whose recorders run.
    if !port_lock::wait_for_former(&data_dir, &rx)? {
        return Ok(());
    }
    store::take_over(&cfg.captures());
    let (place, listener) = Place::take(&socket, data)?;
    let open = Arc::new(AtomicUsize::new(0));
    let accepting = {
        let (open, tx) = (Arc::clone(&open), tx.clone());
        thread::Builder::new().spawn(move || accept(&listener, &open, timeout, &tx))
    };
    if let Err(e) = accepting {
        place.leave();
        return Err(format!("accept thread: {e}"));
    }
    elog!("agent: serving on {}", socket.display());
    let mut agent = Agent::new(cfg, tx, rx);
    agent.serve();
    place.leave();
    // Without their senders the writers write what is queued, then close.
    drop(agent);
    let t0 = Instant::now();
    while open.load(Ordering::SeqCst) > 0 && t0.elapsed() < EXIT_FLUSH {
        thread::sleep(Duration::from_millis(10));
    }
    Ok(())
}

/// Sends [`Msg::Shutdown`] at every signal that ends the agent ([`signals::ending`]). To be called
/// before the socket exists: whoever sees it can also end the agent cleanly.
///
/// # Errors
/// The signals cannot be taken.
pub fn watch_signals(tx: &Sender<Msg>) -> Result<(), String> {
    let mut signals =
        Signals::new(signals::ending()).map_err(|e| format!("signal handler: {e}"))?;
    let tx = tx.clone();
    thread::spawn(move || {
        for _ in signals.forever() {
            let _ = tx.send(Msg::Shutdown);
        }
    });
    Ok(())
}

/// The server's place on this machine: its data folder and its socket, both locked as long as
/// this lives.
#[derive(Debug)]
struct Place {
    socket: PathBuf,
    /// Device and inode of the socket it bound.
    id: (u64, u64),
    _locks: [File; 2],
}

impl Place {
    /// Locks the path `socket`, removes a socket that an ended agent left there, and listens on a
    /// new one; `data` is the lock of the data folder.
    ///
    /// # Errors
    /// A message when another agent has the socket, or the path cannot be taken.
    fn take(socket: &Path, data: File) -> Result<(Self, UnixListener), String> {
        let shown = socket.display();
        let mut beside = socket.as_os_str().to_owned();
        beside.push(".lock");
        let path = lock_file(Path::new(&beside), &format!("the socket {shown}"))?;
        clear(socket)?;
        let listener = UnixListener::bind(socket).map_err(|e| format!("socket {shown}: {e}"))?;
        let id = fs::set_permissions(socket, Permissions::from_mode(SOCKET_MODE))
            .and_then(|()| file_id(socket))
            .map_err(|e| {
                let _ = fs::remove_file(socket);
                format!("socket {shown}: {e}")
            })?;
        let place = Self {
            socket: socket.to_path_buf(),
            id,
            _locks: [data, path],
        };
        Ok((place, listener))
    }

    /// Removes the socket, unless its path names another one by now.
    fn leave(&self) {
        if file_id(&self.socket).is_ok_and(|id| id == self.id)
            && let Err(e) = fs::remove_file(&self.socket)
        {
            elog!("agent: removing {}: {e}", self.socket.display());
        }
    }
}

/// Device and inode of what `path` names (a symlink itself, not its target).
fn file_id(path: &Path) -> io::Result<(u64, u64)> {
    fs::symlink_metadata(path).map(|m| (m.dev(), m.ino()))
}

/// Locks the data folder `data_dir` for this agent.
fn lock_data(data_dir: &Path) -> Result<File, String> {
    lock_file(
        &data_dir.join("agent.lock"),
        &format!("the data folder {}", data_dir.display()),
    )
}

/// Opens (creates) the lock file `path` and locks it; `what` names what the lock stands for.
fn lock_file(path: &Path, what: &str) -> Result<File, String> {
    let shown = path.display();
    let f = port_lock::open(path).map_err(|e| format!("lock file {shown}: {e}"))?;
    match store::try_lock(&f, true) {
        Ok(true) => Ok(f),
        Ok(false) => Err(format!("another agent serves {what} ({shown} is locked)")),
        Err(e) => Err(format!("lock file {shown}: {e}")),
    }
}

/// Makes the path `socket` free to bind: removes a socket that nobody listens on and refuses
/// everything else that is there.
fn clear(socket: &Path) -> Result<(), String> {
    let shown = socket.display();
    let found = match fs::symlink_metadata(socket) {
        Ok(m) => m,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(format!("socket {shown}: {e}")),
    };
    if !found.file_type().is_socket() {
        return Err(format!("socket {shown}: the path is taken, not a socket"));
    }
    match UnixStream::connect(socket) {
        Ok(_) => Err(format!("socket {shown}: another program listens there")),
        Err(e) if e.kind() == io::ErrorKind::ConnectionRefused => fs::remove_file(socket)
            .map_err(|e| format!("socket {shown}: removing the old one: {e}")),
        // A listener cannot be ruled out.
        Err(e) => Err(format!(
            "socket {shown}: a socket is there and connecting to it fails: {e}"
        )),
    }
}

/// Counts a connection in `open` as long as it lives.
struct Slot(Arc<AtomicUsize>);

impl Slot {
    fn take(open: &Arc<AtomicUsize>) -> Self {
        open.fetch_add(1, Ordering::SeqCst);
        Self(Arc::clone(open))
    }
}

impl Drop for Slot {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

/// The main thread's end of a connection.
#[derive(Debug)]
pub(crate) struct Link {
    answers: SyncSender<Out>,
    stream: Arc<UnixStream>,
}

impl Link {
    /// Queues an answer for the connection's writer, never waiting; false when the connection was
    /// closed instead because its queue is full.
    pub(super) fn answer(&self, item: Out) -> bool {
        match self.answers.try_send(item) {
            // A writer that ended has closed the connection; its reader reports that.
            Ok(()) | Err(TrySendError::Disconnected(_)) => true,
            Err(TrySendError::Full(_)) => {
                let _ = self.stream.shutdown(Shutdown::Both);
                false
            }
        }
    }
}

/// Accepts connections for as long as the agent runs; `open` counts them.
fn accept(
    listener: &UnixListener,
    open: &Arc<AtomicUsize>,
    write_timeout: Duration,
    main: &Sender<Msg>,
) {
    let mut conn = 0;
    loop {
        let stream = match listener.accept() {
            Ok((stream, _)) => stream,
            Err(e) => {
                elog!("agent: accept: {e}");
                thread::sleep(ACCEPT_RETRY);
                continue;
            }
        };
        conn += 1;
        // Fails on macOS when the client has already gone.
        let served = stream
            .set_write_timeout(Some(write_timeout))
            .and_then(|()| {
                // Only this thread adds to `open`.
                if open.load(Ordering::SeqCst) >= MAX_CONNECTIONS {
                    proto::write_event(&mut &stream, &Event::error("", "too many connections"))
                } else {
                    connection(conn, stream, &Arc::new(Slot::take(open)), main)
                }
            });
        if let Err(e) = served {
            elog!("agent: connection {conn}: {e}");
        }
    }
}

/// Starts the reader and the writer of connection `conn`; each holds `slot` until it ends.
fn connection(
    conn: u64,
    stream: UnixStream,
    slot: &Arc<Slot>,
    main: &Sender<Msg>,
) -> io::Result<()> {
    let stream = Arc::new(stream);
    let (answers, queued) = mpsc::sync_channel(ANSWER_QUEUE);
    let (written, answered) = mpsc::channel();
    {
        let (stream, slot) = (Arc::clone(&stream), Arc::clone(slot));
        thread::Builder::new().spawn(move || {
            if let Err(e) = write_answers(&queued, &stream, &written) {
                elog!("agent: connection {conn}: {e}");
            }
            drop(slot);
        })?;
    }
    let (main, slot) = (main.clone(), Arc::clone(slot));
    thread::Builder::new().spawn(move || {
        let link = Link {
            answers,
            stream: Arc::clone(&stream),
        };
        if main.send(Msg::Opened { conn, link }).is_ok() {
            let r = BufReader::with_capacity(PIPE_BUF, &*stream);
            read_lines(r, MAX_LINE, |input| {
                let at = Instant::now();
                match input {
                    // Written here: the writer is idle, as every answer before it has been written.
                    // (A copy of `answers` here would keep the writer alive after the agent's end.)
                    Input::Line(line) if is_hello(&line) => {
                        proto::write_event(&mut &*stream, &hello()).is_ok()
                            && main.send(Msg::Heard { conn, at }).is_ok()
                    }
                    Input::Line(line) => {
                        main.send(Msg::Line { conn, at, line }).is_ok() && answered.recv().is_ok()
                    }
                    Input::TooLong => {
                        main.send(Msg::TooLong { conn, at }).is_ok() && answered.recv().is_ok()
                    }
                }
            });
            let _ = main.send(Msg::Closed { conn });
        }
        drop(slot);
    })?;
    Ok(())
}

/// `line` is a `hello`; a long line is not looked at (one may have 64 KiB), the main thread answers
/// it.
fn is_hello(line: &str) -> bool {
    line.len() <= 64 && proto::parse_command(line) == Ok(Command::Hello)
}

/// Writes the answers of `queued` to `stream`, telling `written` after each one. Closes the
/// connection when the queue ends and at the first error.
fn write_answers(
    queued: &Receiver<Out>,
    stream: &UnixStream,
    written: &Sender<()>,
) -> io::Result<()> {
    let mut w = BufWriter::with_capacity(PIPE_BUF, stream);
    let result = queued.iter().try_for_each(|item| {
        item.write(&mut w)?;
        // A reader that ended needs no word.
        let _ = written.send(());
        Ok(())
    });
    // Before `w` is dropped, which would wait once more to write what is left in it.
    let _ = stream.shutdown(Shutdown::Both);
    result
}

#[cfg(test)]
mod tests;
