// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The end of a capture: its recorders stopped, their files read to the end, and what was counted.

use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};

use scope_file::capture::{Note, Port};

use super::files::{FILES_LIMIT, Left};
use super::port::{Live, When};
use super::{Capture, REAP_LIMIT, START_LIMIT};
use crate::agent::guard::KILL_AFTER;
use crate::agent::phc::{FIRST_LIMIT, PortClocks};
use crate::agent::port_lock::Watch;
use crate::agent::{Msg, guard};
use crate::remote::client::ANSWER;
use crate::remote::proto::Finished;

/// How long the reader of a port gets for the rest of its file, once the recorder has had
/// [`guard::kill_after`] to end.
const READ_LIMIT: Duration = Duration::from_secs(8);

/// How long the guards may take to exit after that, all together. Those that do not are killed, and
/// the readers of all ports get it once more for the rest of the files.
const EXIT_LIMIT: Duration = Duration::from_secs(2);

/// The longest the two ports of a capture take to end, in seconds: the waits of `end_ports`, and for
/// each port the one for a guard that has let go of its lock.
const PORTS_S: u64 = KILL_AFTER.as_secs()
    + READ_LIMIT.as_secs()
    + 2 * EXIT_LIMIT.as_secs()
    + 2 * REAP_LIMIT.as_secs();

/// The longest a stop takes: then the clocks, and at last, with one limit for both, the names of the
/// recordings and the note.
pub(super) const STOP_S: u64 = PORTS_S + FIRST_LIMIT.as_secs() + FILES_LIMIT.as_secs();

/// The longest a start takes that fails: the wait for the recorders, their end, the files removed.
const FAILED_START_S: u64 = START_LIMIT.as_secs() + PORTS_S + FILES_LIMIT.as_secs();

/// The longest it takes to make up for an owed capture ([`Left::settle`]), before any command.
pub(super) const SETTLE_S: u64 = FILES_LIMIT.as_secs();

/// A command of a client waits behind those of the others, so a client has to wait longer than one
/// failed start, one stop and one owed capture of each of 4 End Systems take. Not covered: more End
/// Systems or more starts, and what has no limit here, calls into the kernel (cards, clocks).
const _: () = assert!(ANSWER.as_secs() > 4 * (FAILED_START_S + STOP_S + SETTLE_S));

/// Poll step of the waits.
pub(super) const POLL: Duration = Duration::from_millis(20);

impl Capture {
    /// Applies the news of this capture that waits in `pending` (it came while another capture
    /// was started or stopped), so a port that ended then is not waited for.
    fn take_own_news(&mut self, pending: &mut VecDeque<Msg>) {
        let come = std::mem::take(pending).into_iter();
        *pending = come.filter_map(|msg| self.news(msg)).collect();
    }

    /// Waits up to `limit` until every port is `done`, taking in the news of this capture and asking
    /// recorders that have lost their guard to end; what comes of others goes to `pending`, for the
    /// main loop. False when a port is not done.
    fn wait_for_ports(
        &mut self,
        limit: Duration,
        done: fn(&mut Live) -> bool,
        rx: &Receiver<Msg>,
        pending: &mut VecDeque<Msg>,
    ) -> bool {
        let deadline = Instant::now() + limit;
        loop {
            if self.ports.iter_mut().all(done) {
                return true;
            }
            // a guard may be lost at any moment
            for p in &mut self.ports {
                p.interrupt();
            }
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return false;
            }
            match rx.recv_timeout(left.min(POLL)) {
                Ok(msg) => pending.extend(self.news(msg)),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return false,
            }
        }
    }

    /// Asks the recorder of every port still running to end, waits until each is gone and its file
    /// read, and kills one whose guard does not end. One that has lost its guard gets from here what
    /// its guard would have sent. What went wrong at the ports is kept in them.
    fn end_ports(&mut self, rx: &Receiver<Msg>, pending: &mut VecDeque<Msg>) {
        self.take_own_news(pending);
        for p in self.ports.iter_mut().filter(|p| !p.ended()) {
            // one that is gone already ended by itself, though its file is not read to the end yet
            p.asked |= !p.exited();
            if let Err(e) = guard::stop(&mut p.guard) {
                elog!("agent: stopping {}: {e}", p.name);
            }
        }
        let mut ended = self.wait_for_ports(guard::kill_after(), |p| p.ended(), rx, pending);
        if !ended {
            for p in &mut self.ports {
                p.kill_alone();
            }
            ended = self.wait_for_ports(READ_LIMIT, |p| p.ended(), rx, pending);
        }
        if !ended && !self.wait_for_ports(EXIT_LIMIT, Live::exited, rx, pending) {
            for p in &mut self.ports {
                p.kill();
            }
            // and the rest of the files of those that were killed read
            self.wait_for_ports(EXIT_LIMIT, |p| p.ended(), rx, pending);
        }
        // their readers go on until the file is read or the agent ends
        for p in self.ports.iter_mut().filter(|p| !p.ended()) {
            p.uncounted = true;
            p.judge();
            elog!(
                "agent: port {}: its recording is not at its end after the stop",
                p.name
            );
        }
    }

    /// Stops a capture that failed to start; gives what is left to do, its files being removed.
    pub(super) fn abort(&mut self, rx: &Receiver<Msg>, pending: &mut VecDeque<Msg>) -> Left {
        self.end_ports(rx, pending);
        self.left(None)
    }

    /// What is left to do for this capture, whose ports have ended or were given up, once every recorder
    /// is gone. `note`: `None` when it never started.
    fn left(&mut self, note: Option<Box<Note>>) -> Left {
        let recordings = self.recordings();
        let held = self.held();
        let guards = std::mem::take(&mut self.ports).into_iter();
        Left {
            held,
            guards: guards.map(|p| p.guard).collect(),
            dir: self.dir.clone(),
            recordings,
            note,
        }
    }

    /// The ports whose recorder may still run after [`Capture::end_ports`], and their locks.
    fn held(&self) -> Vec<(String, Arc<Watch>)> {
        let held = self.ports.iter().filter(|p| !p.ended() && p.may_run());
        held.map(|p| (p.name.clone(), p.lock.clone())).collect()
    }

    /// The note of this capture, whose ports have ended or were given up. The clocks are read here for
    /// the last time, unless a recorder may still run.
    fn noted(&mut self) -> Box<Note> {
        let mut note = self.note.clone();
        let ports = self.ports.iter().filter_map(|p| {
            Some(Port {
                network: p.network.into(),
                port: p.name.clone(),
                // there for each port of a capture that has started
                started: p.started.clone()?,
                ended: p.ended_at.clone(),
                failed: p.failed.as_ref().map(|f| f.why.clone()),
            })
        });
        note.ports = ports.collect();
        if self.held().is_empty() {
            note.clocks = self.clocks.take().and_then(PortClocks::into_offsets);
        }
        note
    }

    /// Stops every port; gives what is known of the capture then, and what is left to do for it.
    pub fn stop(mut self, rx: &Receiver<Msg>, pending: &mut VecDeque<Msg>) -> (Finished, Left) {
        self.end_ports(rx, pending);
        let mut finished = Finished {
            capture: self.name.clone(),
            end_system: self.end_system.clone(),
            frames: self.frames_now(),
            reached_max_mb: self.note.reached_max_mb,
            ..Finished::default()
        };
        for p in &self.ports {
            finished.drops.insert(p.name.clone(), p.drops());
            let Some(failed) = &p.failed else { continue };
            finished.failed.insert(p.name.clone(), failed.why.clone());
            if failed.when == When::AtStop {
                elog!("agent: port {}: at the stop: {}", p.name, failed.why);
                finished.failed_at_stop.push(p.name.clone());
            }
        }
        let note = self.noted();
        (finished, self.left(Some(note)))
    }
}
