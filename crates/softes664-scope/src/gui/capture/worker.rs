// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The session thread: [`Worker`] is the dialog's end of it, [`work`] runs the agent session,
//! [`greet()`] takes up the own capture, [`start`] makes one in a reservation of its own, [`serve`]
//! follows it and [`bring_home`] copies its files to this computer.

use std::fs;
use std::mem;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, TryRecvError};
use std::sync::{Arc, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

use scope_core::model::Net;
use scope_file::capture::{FAILED_SUFFIX, Note};

use super::commands::{Commands, InSession};
use super::machine::{Asked, Line, Refused};
use super::own::{Back, Own, WHY, in_use};
use super::steady::Steady;
use super::{Job, Report, words};
use crate::remote::address::Address;
use crate::remote::client::{
    self, Closer, Error, Fetched, Followed, Place, STATUS_EVERY, Session, Timeouts,
};
use crate::remote::proto::{Finished, Network, Start};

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

/// How often the session's thread looks whether the first command has ended.
const COMMAND_EVERY: Duration = Duration::from_millis(50);

/// The dialog's end of the session thread.
pub struct Worker {
    jobs: Sender<Job>,
    reports: Receiver<Report>,
    /// Set once there is a session.
    closer: Arc<OnceLock<Closer>>,
}

impl Worker {
    /// Starts the thread: it connects, takes up the own capture in `back`, lists, then runs jobs
    /// until the session ends. `cancel` ends the connecting or the copying of the files, never a
    /// start or a stop; `repaint` is called after each report, which `commands` gets first.
    pub fn spawn(
        connect: Connector,
        back: Back,
        cancel: Arc<AtomicBool>,
        repaint: Box<dyn Fn() + Send>,
        commands: Arc<Commands>,
    ) -> Self {
        let (jobs, job_rx) = mpsc::channel();
        let (tx, reports) = mpsc::channel();
        let closer = Arc::new(OnceLock::new());
        let slot = Arc::clone(&closer);
        let out = Out {
            tx,
            repaint,
            _session: commands.session(),
            commands,
        };
        thread::spawn(move || {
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
    fn close(&self) {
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
    /// The commands of the capture.
    commands: Arc<Commands>,
    _session: InSession,
}

impl Out {
    fn send(&self, r: Report) {
        self.commands.on(&r);
        let _ = self.tx.send(r);
        (self.repaint)();
    }
}

/// The own capture that runs.
struct Followee {
    capture: String,
    /// The reservation it runs in.
    id: String,
    /// Where its files go.
    place: Place,
}

/// The own capture that has ended.
struct Ended {
    capture: String,
    /// How; `None` when the agent no longer knows.
    finished: Option<Finished>,
    /// Where its files go.
    place: Place,
    /// An earlier copy failed although the connection held.
    failed_before: bool,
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
        Next::Bring(ended) => bring_home(&mut s, *ended, out, cancel),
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
            Ok(Job::Start(asked)) => {
                followed = start(s, *asked, jobs, out)?;
                status_at = Instant::now() + STATUS_EVERY;
                continue;
            }
        };
        status_at = Instant::now() + STATUS_EVERY;
        let Some(f) = &followed else { continue };
        if let Followed::Ended(finished) = follow(s, f, stop, out)? {
            return end(s, f, finished, out, cancel);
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

/// Reserves the End System, runs the first command and starts the capture in the reservation. `None` when
/// there is none: the agent refused one or the other, or the command failed or was cancelled. Then nothing
/// stays reserved.
fn start(
    s: &mut Session,
    asked: Asked,
    jobs: &Receiver<Job>,
    out: &Out,
) -> Result<Option<Followee>, Vec<Line>> {
    let Asked {
        end_system,
        start,
        mut place,
        before,
        after,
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
        capture: None,
    };
    out.send(Report::Reserved {
        own,
        heard,
        place: place.clone(),
    });
    out.commands.begin(before, after, place.commands_log());
    let ready = prepared(s, jobs, out);
    if !matches!(ready, Ok(true)) {
        out.commands.no_capture();
        // nothing to come back to
        out.send(Report::Over);
        ready?;
        s.end_reservation(&id, None).map_err(lost)?;
        out.send(Report::Refused(Vec::new()));
        return Ok(None);
    }
    let start = Start {
        reservation: Some(id.clone()),
        ..start
    };
    let sent = Steady::now();
    match s.start(start, None) {
        Ok(capture) => {
            out.send(Report::Heard(sent));
            // a fault here is met again, and told, on the way home
            let _ = place.ready(&capture);
            // before the user can let go of the capture
            out.send(Report::Kept(place.clone()));
            out.send(Report::Started {
                capture: capture.clone(),
            });
            Ok(Some(Followee { capture, id, place }))
        }
        Err(Error::Agent {
            msg,
            refused,
            cards,
            ..
        }) => {
            out.commands.no_capture();
            // known before the release, which the connection may not outlive
            out.send(Report::Over);
            s.end_reservation(&id, None).map_err(lost)?;
            let cards = cards.map_or_else(Vec::new, |cards| words::card_left(&cards));
            out.send(if let Some(port) = refused {
                Report::PortRefused(Refused {
                    port,
                    why: msg,
                    cards,
                })
            } else {
                let why = Line::error(words::sentence(&msg));
                Report::Refused([vec![why], cards].concat())
            });
            Ok(None)
        }
        Err(e) => Err(lost(e)),
    }
}

/// Waits for the end of the first command, if there is one, and keeps the reservation meanwhile; `false` when
/// no capture is to be made.
fn prepared(s: &mut Session, jobs: &Receiver<Job>, out: &Out) -> Result<bool, Vec<Line>> {
    let mut status_at = Instant::now() + STATUS_EVERY;
    loop {
        if let Some(ready) = out.commands.may_start() {
            return Ok(ready);
        }
        // the dialog gives no other job before the answer to the start
        match jobs.recv_timeout(COMMAND_EVERY) {
            Err(RecvTimeoutError::Disconnected) | Ok(Job::Disconnect) => return Ok(false),
            Err(RecvTimeoutError::Timeout) | Ok(_) => {}
        }
        if Instant::now() >= status_at {
            let sent = Steady::now();
            s.status(None).map_err(|e| words::lost(&e))?;
            out.send(Report::Heard(sent));
            status_at = Instant::now() + STATUS_EVERY;
        }
    }
}

/// Reports how the capture `f` stands and, with `stop`, stops it; gives where it stands then. It
/// may have ended without a Stop, too.
fn follow(s: &mut Session, f: &Followee, stop: bool, out: &Out) -> Result<Followed, Vec<Line>> {
    let lost = |e: Error| words::lost(&e);
    let sent = Steady::now();
    let stands = s.follow(&f.capture).map_err(lost)?;
    if let Followed::Running(r) = &stands {
        out.send(Report::Heard(sent));
        out.send(Report::Status(r.clone()));
        if stop {
            match s.finish(&f.capture, &f.id) {
                Ok(finished) => return Ok(Followed::Ended(finished)),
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

/// Lets go of the End System of the capture `f`, which has ended as `finished` says, and brings it here.
fn end(
    s: &mut Session,
    f: &Followee,
    finished: Option<Finished>,
    out: &Out,
    cancel: &AtomicBool,
) -> Result<(), Vec<Line>> {
    out.send(Report::Ended);
    s.end_reservation(&f.id, None)
        .map_err(|e| words::lost(&e))?;
    let ended = Ended {
        capture: f.capture.clone(),
        finished,
        place: f.place.clone(),
        failed_before: false,
    };
    bring_home(s, ended, out, cancel);
    Ok(())
}

/// What went wrong in a capture beside its ports, for beside its files: a recorder may still run, or a card
/// was not put back.
fn faults(finished: Option<&Finished>) -> Vec<Line> {
    let waits = finished.and_then(|f| f.waits.as_ref());
    let cards = finished.and_then(|f| f.cards.as_ref());
    let waits = waits.map(|why| words::capture_failed(why));
    let cards = cards.map(|cards| words::card_left(cards));
    waits.into_iter().chain(cards).flatten().collect()
}

/// What there is to tell of a capture without a result, as far as its `note` does: that it reached its
/// maximum size, the ports that failed, not when, and that a card was not put back.
fn noted(note: &Note) -> Vec<Line> {
    let failed = note.ports.iter().filter_map(|p| {
        let is_of = |net: &Network| Net::from(*net) == p.network;
        let channel = Network::ALL.into_iter().find(is_of);
        Some(words::losses_unknown(channel, &p.port, p.failed.as_ref()?))
    });
    let full = note.reached_max_mb.map(words::at_maximum);
    let told = full.into_iter().chain(failed);
    let mut lines: Vec<Line> = told.flatten().collect();
    if note.cards_back.is_none() {
        lines.push(Line::error(words::CARD_LEFT));
    }
    lines
}

/// No port has a recording, and none is still to come.
fn is_empty(finished: &Finished) -> bool {
    finished.recordings.is_empty() && finished.waits.is_none()
}

/// Brings the own capture `ended` here, whatever there is of it, and reports that it is here or why
/// not, with what there is to tell of it.
fn bring_home(s: &mut Session, ended: Ended, out: &Out, cancel: &AtomicBool) {
    let Ended {
        capture,
        finished,
        mut place,
        failed_before,
    } = ended;
    let at_the_stop = finished.clone();
    let finished = match s.settled(finished, cancel) {
        Ok(finished) => finished,
        Err(e) => {
            let beside = faults(at_the_stop.as_ref());
            // for the ports that failed
            out.send(Report::Stopped(Box::new(at_the_stop.unwrap_or_default())));
            return not_copied(&e, beside, place, failed_before, out);
        }
    };
    let finished = finished.as_ref();
    let mut beside = faults(finished);
    out.send(Report::Stopped(Box::new(
        finished.cloned().unwrap_or_default(),
    )));
    if finished.is_some_and(is_empty) {
        out.send(Report::Over);
        return out.send(Report::Failed(beside));
    }
    let mut copying = |files, size| out.send(Report::Fetching { size, files });
    let brought = s.bring(&capture, finished, &mut place, &mut copying, cancel);
    let brought = match brought {
        Ok(brought) => brought,
        Err(e) => return not_copied(&e, beside, place, failed_before, out),
    };
    let Some((_, first)) = brought.recordings.first() else {
        // the agent leaves out of its list what it cannot open now
        beside.extend(words::not_listed());
        return not_here(beside, !failed_before, true, place, out);
    };
    let path = first.path.clone();
    if finished.is_none() {
        // an agent that ends a capture itself writes the note
        let is_failed = |f: &Fetched| f.path.to_string_lossy().ends_with(FAILED_SUFFIX);
        let mut recordings = brought.recordings.iter();
        if brought.note.is_none() && recordings.any(|(_, f)| is_failed(f)) {
            beside.push(Line::error(words::CUT_SHORT));
        }
        beside.extend(brought.read_note().iter().flat_map(noted));
    }
    beside.extend(
        brought
            .missing
            .iter()
            .map(|&net| words::channel_missing(net)),
    );
    beside.extend(words::not_deleted(&brought.left));
    out.send(Report::Fetched { path, beside });
}

/// Reports that the own capture was not copied because of `e`, after what there is to tell of it (`beside`).
/// The capture stays remembered with its `place`, and the next Connect tries again, unless Cancel ended
/// the copy or somebody else took the files. After a failure with the connection in order it does so
/// once more only (`failed_before`): a fault that stays must not keep the form out of reach. A recorder
/// that still runs is no failed copy.
fn not_copied(e: &Error, beside: Vec<Line>, place: Place, failed_before: bool, out: &Out) {
    let (again, counts) = match e {
        Error::Aborted | Error::Gone(_) => (false, false),
        Error::Closed { .. } | Error::Timeout(_) | Error::StillRuns => (true, false),
        _ => (!failed_before, true),
    };
    let why = words::not_copied(e, beside, again);
    not_here(why, again, counts, place, out);
}

/// Reports `why` the own capture is not here. `again`: the next Connect tries to bring it to `place`;
/// `counts`: as a failed copy.
fn not_here(why: Vec<Line>, again: bool, counts: bool, place: Place, out: &Out) {
    out.send(if again {
        Report::Kept(place)
    } else {
        Report::Over
    });
    out.send(if counts {
        Report::NotCopied(why)
    } else {
        Report::Failed(why)
    });
}

/// How much of the file `dest` is here, copied or while it is.
pub(super) fn copied_len(dest: &Path) -> u64 {
    // in this order: it may get its name in between
    let len = fs::metadata(client::part_path(dest)).or_else(|_| fs::metadata(dest));
    len.map_or(0, |m| m.len())
}
