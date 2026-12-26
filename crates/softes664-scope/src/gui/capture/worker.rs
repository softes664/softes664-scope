// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The session thread: [`Worker`] is the dialog's end of it, [`work`] runs the agent session,
//! [`greet()`] takes up the own capture, [`start`] makes one in a reservation of its own, [`serve`]
//! follows it and [`bring_home`] copies its file to this computer.

use std::fs;
use std::mem;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, TryRecvError};
use std::sync::{Arc, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

use super::machine::{Asked, Line};
use super::own::{Back, Own, WHY, in_use};
use super::steady::Steady;
use super::{Job, Report, words};
use crate::remote::address::Address;
use crate::remote::client::{
    self, CaptureTable, Closer, Error, Fetched, Followed, STATUS_EVERY, Session, Timeouts,
};
use crate::remote::proto::{Outcome, Start, Totals};

mod greet;

use greet::{Next, greet};

/// Opens an agent session; called on the worker thread with the cancel flag.
pub type Connector = Box<dyn FnOnce(&AtomicBool) -> Result<Session, Error> + Send>;

/// The limits of the dialog's session: a silent machine is given up while most of the minute is
/// left in which a Connect takes the capture up again.
pub(super) fn timeouts() -> Timeouts {
    Timeouts {
        alive: Duration::from_secs(5),
        ..Timeouts::default()
    }
}

/// The connector for the agent at `address`.
pub(super) fn connector(address: Address) -> Connector {
    Box::new(move |cancel| Session::open(&address, timeouts(), cancel))
}

/// After the connection was closed, the longest wait for the thread to end: more than its tunnel
/// waits for the last words of ssh.
const CLOSE_WAIT: Duration = Duration::from_secs(3);

/// The dialog's end of the session thread.
pub struct Worker {
    jobs: Sender<Job>,
    reports: Receiver<Report>,
    /// Set once there is a session.
    closer: Arc<OnceLock<Closer>>,
}

impl Worker {
    /// Starts the thread: it connects, takes up the own capture in `back`, lists, then runs jobs
    /// until the session ends. `cancel` ends the connecting, the reading of a table or the copying
    /// of the file, never a start or a stop; `repaint` is called after each report.
    pub fn spawn(
        connect: Connector,
        back: Back,
        cancel: Arc<AtomicBool>,
        repaint: Box<dyn Fn() + Send>,
    ) -> Self {
        let (jobs, job_rx) = mpsc::channel();
        let (tx, reports) = mpsc::channel();
        let closer = Arc::new(OnceLock::new());
        let slot = Arc::clone(&closer);
        thread::spawn(move || {
            let out = Out { tx, repaint };
            work(connect, &back, &slot, &job_rx, &out, &cancel);
        });
        Self {
            jobs,
            reports,
            closer,
        }
    }

    pub fn send(&self, job: Job) {
        let _ = self.jobs.send(job);
    }

    /// The next report; `Err(Disconnected)` once the thread has ended and all are read.
    pub fn try_recv(&self) -> Result<Report, TryRecvError> {
        self.reports.try_recv()
    }

    /// Ends the connected session at once, whatever it waits for; the thread then closes it, with
    /// its ssh. What the agent has been asked to do it does all the same.
    pub fn leave(&self) {
        // for a thread that waits for a job
        self.send(Job::Disconnect);
        self.close();
    }

    /// The thread has ended (its reports are dropped).
    pub fn ended(&self) -> bool {
        self.ends_by(Instant::now())
    }

    /// Takes no more jobs and waits for the thread to close the session, with its ssh. One that
    /// has not done so within `limit` gets its connection closed. `false` when the thread still
    /// runs all the same.
    pub fn finish(mut self, limit: Duration) -> bool {
        self.jobs = mpsc::channel().0;
        self.ends_by(Instant::now() + limit) || {
            self.close();
            self.ends_by(Instant::now() + CLOSE_WAIT)
        }
    }

    /// Closes the connection, if there is one: whatever the thread waits for fails at once. (Before
    /// that only the cancel flag counts.)
    pub fn close(&self) {
        if let Some(closer) = self.closer.get() {
            closer.close();
        }
    }

    /// Waits until `deadline` for the end of the thread; drops its reports.
    fn ends_by(&self, deadline: Instant) -> bool {
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            match self.reports.recv_timeout(left) {
                Ok(_) => {}
                Err(RecvTimeoutError::Disconnected) => return true,
                Err(RecvTimeoutError::Timeout) => return false,
            }
        }
    }

    /// The next report, waiting up to `wait` (tests).
    #[cfg(test)]
    pub fn recv_timeout(&self, wait: Duration) -> Result<Report, RecvTimeoutError> {
        self.reports.recv_timeout(wait)
    }
}

struct Out {
    tx: Sender<Report>,
    repaint: Box<dyn Fn() + Send>,
}

impl Out {
    fn send(&self, r: Report) {
        let _ = self.tx.send(r);
        (self.repaint)();
    }
}

/// The own capture that runs.
struct Followee {
    file: String,
    /// The reservation it runs in.
    id: String,
    /// Where its file goes.
    dir: PathBuf,
}

/// A file of the capture machine and its place here.
struct Copying {
    file: String,
    dest: PathBuf,
    /// The card that was not put back after its capture, if any.
    card: Vec<Line>,
    /// An earlier copy failed although the connection held.
    failed_before: bool,
    /// What the fetch gave that [`look_up`] has made already.
    fetched: Option<Result<Fetched, Error>>,
}

/// The session thread; the session, whose closer goes into `closer`, is closed when it returns. The
/// own capture in `back` is taken up.
fn work(
    connect: Connector,
    back: &Back,
    closer: &OnceLock<Closer>,
    jobs: &Receiver<Job>,
    out: &Out,
    cancel: &AtomicBool,
) {
    // Cancel counts until the dialog is ready: it ends the session.
    let greeted = connect(cancel).and_then(|mut s| {
        let _ = closer.set(s.closer());
        let greeted = greet(&mut s, back, out, cancel)?;
        Ok((s, greeted))
    });
    let cancelled = cancel.load(Ordering::SeqCst);
    let (mut s, (report, next)) = match greeted {
        Ok(greeted) if !cancelled => greeted,
        Err(e) if !cancelled => {
            return out.send(Report::Failed(words::not_connected(&e)));
        }
        _ => return out.send(Report::Failed(Vec::new())),
    };
    out.send(report);
    match next {
        Next::Serve { followed, stop } => {
            if let Err(why) = serve(&mut s, followed, stop, jobs, out, cancel) {
                out.send(Report::Failed(why));
            }
        }
        Next::Copy(copying) => copy_home(&mut s, copying, out, cancel),
    }
}

/// Runs jobs and follows the running capture until the session is to be closed; an error is a
/// failure that ends it. `stop_first`: a Stop from before the connection comes before the jobs.
fn serve(
    s: &mut Session,
    mut followed: Option<Followee>,
    mut stop_first: bool,
    jobs: &Receiver<Job>,
    out: &Out,
    cancel: &AtomicBool,
) -> Result<(), Vec<Line>> {
    let mut status_at = Instant::now() + STATUS_EVERY;
    loop {
        let job = match followed {
            _ if mem::take(&mut stop_first) => Ok(Job::Stop),
            Some(_) => jobs.recv_timeout(status_at.saturating_duration_since(Instant::now())),
            None => jobs.recv().map_err(|_| RecvTimeoutError::Disconnected),
        };
        let stop = match job {
            // only the status is due
            Err(RecvTimeoutError::Timeout) => false,
            Ok(Job::Stop) => true,
            Err(RecvTimeoutError::Disconnected) | Ok(Job::Disconnect) => return Ok(()),
            Ok(Job::Links) => {
                let look = look(s, followed.is_some()).map_err(|e| words::lost(&e))?;
                out.send(look);
                continue;
            }
            Ok(Job::Table { path }) => {
                let read = match s.table_bytes(&path, cancel) {
                    Ok(bytes) => CaptureTable::decode(bytes).map_err(words::bad_table),
                    Err(Error::Agent { msg, .. }) => Err(words::unreadable(&msg)),
                    Err(e) => return Err(words::lost(&e)),
                };
                out.send(Report::Table {
                    path,
                    read: read.map(Box::new),
                });
                continue;
            }
            Ok(Job::Start(asked)) => {
                followed = start(s, *asked, out)?;
                status_at = Instant::now() + STATUS_EVERY;
                continue;
            }
        };
        status_at = Instant::now() + STATUS_EVERY;
        if let Some(f) = &followed
            && let Followed::Ended(outcome) = follow(s, f, stop, out)?
        {
            return bring_home(s, f, outcome.as_ref(), out, cancel);
        }
    }
}

/// The links and, unless a capture of its own runs, the End Systems that somebody else uses.
fn look(s: &mut Session, capturing: bool) -> Result<Report, Error> {
    let ports = s.list(None)?;
    let taken = if capturing {
        Vec::new()
    } else {
        in_use(&s.status(None)?, &[])
    };
    Ok(Report::Links { ports, taken })
}

/// Reserves the End System and starts the capture in the reservation. `None` when the agent refused
/// one or the other: then nothing stays reserved.
fn start(s: &mut Session, asked: Asked, out: &Out) -> Result<Option<Followee>, Vec<Line>> {
    let Asked {
        end_system,
        request,
        table,
        dir,
    } = asked;
    let lost = |e: Error| words::lost(&e);
    let names = [end_system.clone()];
    let heard = Steady::now();
    let id = match s.reserve(&names, &client::default_who(), WHY, true, None) {
        Ok(id) => id,
        Err(Error::Agent { msg, .. }) => {
            let taken = in_use(&s.status(None).map_err(lost)?, &[]);
            let by_somebody = taken.iter().any(|t| t.end_system == end_system);
            let why = words::not_reserved(&msg, by_somebody);
            out.send(Report::Taken(taken));
            out.send(Report::Refused(why));
            return Ok(None);
        }
        Err(e) => return Err(lost(e)),
    };
    let own = Own {
        id: id.clone(),
        end_system,
        file: None,
    };
    out.send(Report::Reserved { own, heard });
    let start = Start {
        reservation: Some(id.clone()),
        ..request.with(&table)
    };
    let sent = Steady::now();
    match s.start(start, None) {
        Ok(file) => {
            out.send(Report::Heard(sent));
            out.send(Report::Started { file: file.clone() });
            Ok(Some(Followee { file, id, dir }))
        }
        Err(Error::Agent { msg, refused, .. }) => {
            // known before the release, which the connection may not outlive
            out.send(Report::Over);
            s.end_reservation(&id, None).map_err(lost)?;
            out.send(match refused {
                Some(refused) => Report::PortRefused { refused, why: msg },
                None => Report::Refused(words::start_failed(&msg)),
            });
            Ok(None)
        }
        Err(e) => Err(lost(e)),
    }
}

/// Reports how the capture `f` stands and, with `stop`, stops it; gives where it stands then. It
/// may have ended without a Stop, too.
fn follow(s: &mut Session, f: &Followee, stop: bool, out: &Out) -> Result<Followed, Vec<Line>> {
    let lost = |e: Error| words::lost(&e);
    let sent = Steady::now();
    let stands = s.follow(&f.file).map_err(lost)?;
    if let Followed::Running(r) = &stands {
        out.send(Report::Heard(sent));
        out.send(Report::Status(r.clone()));
        if stop {
            match s.finish(&f.file, &f.id) {
                Ok(outcome) => return Ok(Followed::Ended(outcome)),
                // `finish` also asks the status, whose failure is no refusal
                Err(Error::Agent { cmd, msg, .. }) if cmd == "stop" => {
                    out.send(Report::StopRefused(words::not_stopped(&msg)));
                }
                Err(e) => return Err(lost(e)),
            }
        }
    }
    Ok(stands)
}

/// Deletes the agent's `file`, whose copy here is verified. One that Cancel met too late, or that
/// the agent cannot delete, stays there as well.
pub(super) fn discard_copied(s: &mut Session, file: &str, cancel: &AtomicBool) {
    if !cancel.load(Ordering::SeqCst) {
        let _ = s.discard(file);
    }
}

/// How a capture ended whose file can be fetched.
struct Ending {
    /// What the file holds; `None` when the agent no longer knows.
    totals: Option<Totals>,
    /// The card that was not put back, if any.
    card: Vec<Line>,
}

/// What `outcome` says of the capture `file` that ended with it (`None`: another capture has ended
/// since). An error says why there is no file to fetch.
fn ending(file: &str, outcome: Option<&Outcome>) -> Result<Ending, Vec<Line>> {
    let totals = outcome.and_then(Outcome::totals).cloned();
    let card = match outcome {
        Some(Outcome::Failed { error, .. }) if totals.is_some() => words::card_left(file, error),
        // The agent's message says what became of the file (set aside, not fetchable).
        Some(Outcome::Failed { error, .. }) => return Err(words::capture_failed(error)),
        Some(Outcome::Done(_)) | None => Vec::new(),
    };
    Ok(Ending { totals, card })
}

/// Lets go of the End System of the capture `f`, which ended with `outcome`, then brings its file
/// here under a free name; an error says why there is none to bring. A card that was not put back
/// does not lose it, and is named either way.
fn bring_home(
    s: &mut Session,
    f: &Followee,
    outcome: Option<&Outcome>,
    out: &Out,
    cancel: &AtomicBool,
) -> Result<(), Vec<Line>> {
    out.send(Report::Ended);
    s.end_reservation(&f.id, None)
        .map_err(|e| words::lost(&e))?;
    let Ending { totals, card } = ending(&f.file, outcome).inspect_err(|_| {
        out.send(Report::Over);
    })?;
    let dest = client::free_set(&f.dir, &f.file, &[]);
    let sought = match totals {
        Some(totals) => {
            let size = totals.size;
            out.send(Report::Stopped(totals));
            Sought::Listed(size)
        }
        None => look_up(s, &f.file, &dest, cancel),
    };
    let fetched = match sought {
        Sought::Listed(size) => {
            let dest = dest.clone();
            out.send(Report::Fetching { size, dest });
            None
        }
        Sought::Fetched(fetched) => Some(fetched),
    };
    let copying = Copying {
        file: f.file.clone(),
        dest,
        card,
        failed_before: false,
        fetched,
    };
    copy_home(s, copying, out, cancel);
    Ok(())
}

/// Copies the file `c` of the own capture, which has ended, verified, and deletes the agent's copy;
/// reports that it is here or why not.
fn copy_home(s: &mut Session, mut c: Copying, out: &Out, cancel: &AtomicBool) {
    let fetched = c.fetched.take();
    match fetched.unwrap_or_else(|| s.fetch(&c.file, &c.dest, cancel)) {
        Ok(Fetched { path, .. }) => {
            discard_copied(s, &c.file, cancel);
            out.send(Report::Fetched { path, card: c.card });
        }
        Err(e) => not_copied(&e, c, out),
    }
}

/// Reports that the file `c` was not copied because of `e`. The capture stays remembered, and the
/// next Connect tries again, unless Cancel ended the copy or the file is gone. After a failure with
/// the connection in order it does so once more only: a fault that stays must not keep the form out
/// of reach.
fn not_copied(e: &Error, c: Copying, out: &Out) {
    let (again, held) = match e {
        Error::Aborted | Error::Gone(_) => (false, false),
        e if is_loss(e) => (true, false),
        _ => (!c.failed_before, true),
    };
    if !again {
        out.send(Report::Over);
    }
    let why = words::not_copied(e, c.card, again);
    out.send(if held {
        Report::NotCopied(why)
    } else {
        Report::Failed(why)
    });
}

/// `e` says that the connection is lost.
fn is_loss(e: &Error) -> bool {
    matches!(e, Error::Closed { .. } | Error::Timeout(_))
}

/// What the agent says of a file to copy ([`look_up`]).
enum Sought {
    /// It is there and has this size.
    Listed(u64),
    /// The list does not tell; a fetch of the file has ended so.
    Fetched(Result<Fetched, Error>),
}

/// Asks for the agent's `file`, which will go to `dest`. The agent leaves a file out of `files` that
/// it cannot open now, and may fail to make the list: only the refusal of a fetch says that the file
/// is gone, so the file is then fetched here.
fn look_up(s: &mut Session, file: &str, dest: &Path, cancel: &AtomicBool) -> Sought {
    match s.files() {
        Ok(files) => {
            if let Some(f) = files.iter().find(|f| f.name == file) {
                return Sought::Listed(f.size);
            }
        }
        Err(Error::Agent { .. }) => {}
        Err(e) => return Sought::Fetched(Err(e)),
    }
    Sought::Fetched(s.fetch(file, dest, cancel))
}

/// Bytes of a fetch written so far (the size of `<dest>.part`).
pub(super) fn part_len(dest: &Path) -> u64 {
    fs::metadata(client::part_path(dest)).map_or(0, |m| m.len())
}
