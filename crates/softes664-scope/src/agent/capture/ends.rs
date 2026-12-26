// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The end of a capture: its recorders stopped, their files read to the end, its own files finished,
//! set aside or removed.

use std::collections::VecDeque;
use std::fs::File;
use std::io::{self, ErrorKind};
use std::sync::atomic::Ordering;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::thread;
use std::time::{Duration, Instant};

use scope_file::blocks::ClockOffsets;

use super::files::{self, ASIDE_LIMIT, Left, SetOp};
use super::port::{Live, When};
use super::writer::{ToWriter, Written};
use super::{Capture, REAP_LIMIT, START_LIMIT, now_ns};
use crate::agent::guard::KILL_AFTER;
use crate::agent::phc::{FIRST_LIMIT, PortClocks};
use crate::agent::{Msg, guard, store};
use crate::remote::client::ANSWER;
use crate::remote::proto::{FAILED_SUFFIX, FileInfo, Recorded, Stopped, Totals};

/// How long the reader of a port gets for the rest of its file, once the recorder has had
/// [`guard::kill_after`] to end.
const READ_LIMIT: Duration = Duration::from_secs(8);

/// How long the guards may take to exit after that, all together. Those that do not are killed, and
/// the readers of all ports get it once more for the rest of the files.
const EXIT_LIMIT: Duration = Duration::from_secs(2);

/// How long a stop waits for the writer to write what is queued, the stats block and sync the
/// file, once every port has ended. A writer stuck longer (a stalled disk) is given up: the stop
/// fails and the file is set aside.
pub(super) const FINISH_LIMIT: Duration = Duration::from_secs(8);

/// The longest the two ports of a capture take to end, in seconds: the waits of `end_ports`, and for
/// each port the one for a guard that has let go of its lock.
const PORTS_S: u64 = KILL_AFTER.as_secs()
    + READ_LIMIT.as_secs()
    + 2 * EXIT_LIMIT.as_secs()
    + 2 * REAP_LIMIT.as_secs();

/// The longest a stop takes: then the clocks, the files, and at last, with one limit for both, the set
/// aside and the recorders' files named or removed.
pub(super) const STOP_S: u64 =
    PORTS_S + FIRST_LIMIT.as_secs() + FINISH_LIMIT.as_secs() + ASIDE_LIMIT.as_secs();

/// The longest a start takes that fails: the wait for the recorders, their end, the files removed.
const FAILED_START_S: u64 = START_LIMIT.as_secs() + PORTS_S + ASIDE_LIMIT.as_secs();

/// The longest it takes to make up for an owed capture ([`Left::settle`]), before any command.
pub(super) const SETTLE_S: u64 = ASIDE_LIMIT.as_secs();

/// A command of a client waits behind those of the others, so a client has to wait longer than one
/// failed start, one stop and one owed capture of each of 4 End Systems take. Not covered: more End
/// Systems or more starts, and what has no limit here, calls into the kernel (cards, clocks) and making
/// the files of a capture with their first blocks.
const _: () = assert!(ANSWER.as_secs() > 4 * (FAILED_START_S + STOP_S + SETTLE_S));

/// Poll step of the waits.
pub(super) const POLL: Duration = Duration::from_millis(20);

/// Why a stop failed.
#[derive(Debug)]
pub(in crate::agent) struct StopFail {
    /// For the user.
    pub why: String,
    /// What is still to do for the capture, when a recorder of it may still run. Until then its
    /// cards must not be put back either.
    pub left: Option<Box<Left>>,
    /// What the result says of the recorders' files, when they were asked for.
    pub recorded: Option<Box<Recorded>>,
}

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
        for p in &mut self.ports {
            // the readers of the others go on until their file is read or the agent ends
            if p.ended()
                && let Some(reader) = p.reader.take()
            {
                let _ = reader.join();
            } else if !p.ended() {
                p.judge();
                elog!(
                    "agent: port {}: its recording is not at its end after the stop",
                    p.name
                );
            }
        }
    }

    /// Stops a capture that failed to start and removes its files. The writer is given up, not
    /// waited for: a reader that has not ended keeps its end of the queue, so the writer would not
    /// end, and a stalled disk could hold it; it ends by itself once `abandon` is set.
    ///
    /// Gives what is left to do when a recorder may still run.
    pub(super) fn abort(
        &mut self,
        rx: &Receiver<Msg>,
        pending: &mut VecDeque<Msg>,
    ) -> Option<Box<Left>> {
        self.to_writer = None;
        self.end_ports(rx, pending);
        self.give_up_writer();
        if let Some(left) = self.left(true) {
            return Some(left);
        }
        let mut names = self.set();
        names.extend(self.ports.iter().map(|p| p.recording.clone()));
        files::remove(&self.dir, &names, &self.locks);
        None
    }

    /// What is left to do for this capture, which has ended (`remove`: it never started), when the
    /// lock of one of its ports is still held.
    fn left(&mut self, remove: bool) -> Option<Box<Left>> {
        let held = self.ports.iter().filter(|p| !p.ended() && p.may_run());
        let held: Vec<_> = held.map(|p| (p.name.clone(), p.lock.clone())).collect();
        if held.is_empty() {
            return None;
        }
        let recordings = self.recordings(true);
        let guards = std::mem::take(&mut self.ports).into_iter();
        Some(Box::new(Left {
            held,
            guards: guards.map(|p| p.guard).collect(),
            dir: self.dir.clone(),
            set: self.set(),
            remove,
            recordings,
            locks: std::mem::take(&mut self.locks),
        }))
    }

    /// What went wrong at the ports that have ended or that nobody read any more, for people, each after
    /// a semicolon.
    fn port_failures(&self) -> String {
        let ports = self.ports.iter();
        let failed = ports.filter_map(|p| {
            let f = p.failed.as_ref()?;
            let told = p.ended() || f.when == When::Unread;
            told.then(|| format!("; port {}: {}", p.name, f.why))
        });
        failed.collect()
    }

    /// Names the recorders' files of a capture whose own file is not whole: no other file may hold
    /// their frames. Says where they are, for people, after a semicolon, and for the result.
    fn keep_recordings(&mut self, until: Instant) -> (String, Option<Box<Recorded>>) {
        let recordings = self.recordings(true);
        let mut asked = self.recorded.take();
        let mut own = Recorded::default();
        let recorded = asked.as_deref_mut().unwrap_or(&mut own);
        files::settle(store::give_name, &self.dir, &recordings, recorded, until);
        let said = files::whereabouts(recorded);
        let said = if said.is_empty() {
            said
        } else {
            format!("; {said}")
        };
        (said, asked)
    }

    /// What becomes of the recorders' files once the capture file is whole: all get their names when
    /// they were asked for, else that of a port alone whose frames are not all in the capture file,
    /// which its failure then says; the others go.
    fn settle_recordings(&mut self) -> Option<Box<Recorded>> {
        let recordings = self.recordings(self.recorded.is_some());
        let until = Instant::now() + ASIDE_LIMIT;
        let mut asked = self.recorded.take();
        let mut own = Recorded::default();
        let kept = asked.as_deref_mut().unwrap_or(&mut own);
        files::settle(store::give_name, &self.dir, &recordings, kept, until);
        if asked.is_some() {
            return asked;
        }
        for r in recordings.iter().filter(|r| r.keep) {
            let said = if let Some(why) = own.recording_missing.get(&r.port) {
                why.clone()
            } else {
                format!("the recorder's own file is kept as captures/{}", r.to)
            };
            let mut ports = self.ports.iter_mut();
            let port = ports.find(|p| p.name == r.port);
            if let Some(f) = port.and_then(|p| p.failed.as_mut()) {
                f.why = format!("{}; {said}", f.why);
            }
        }
        None
    }

    /// Stops every port, finishes the files (the capture file with the stats) and gives the result. The
    /// recorders' files are touched last, once it is known what the capture file holds.
    ///
    /// # Errors
    /// A recorder that may still run: nothing of the capture is touched then. A file that cannot be
    /// finished, or a port whose recording was not read to its end: the files are set aside then
    /// (while still locked), and those of the recorders get their names.
    pub fn stop(
        mut self,
        rx: &Receiver<Msg>,
        pending: &mut VecDeque<Msg>,
    ) -> Result<Stopped, StopFail> {
        self.end_ports(rx, pending);
        let failures = self.port_failures();
        if let Some(left) = self.left(false) {
            self.give_up_writer();
            return Err(StopFail {
                why: format!("{} is not finished{failures}", self.file),
                left: Some(left),
                recorded: self.recorded.take(),
            });
        }
        for p in &self.ports {
            if let Some(f) = p.failed.as_ref().filter(|f| f.when == When::AtStop) {
                elog!("agent: port {}: at the stop: {}", p.name, f.why);
            }
        }
        let clocks = self.clocks.take().and_then(PortClocks::into_offsets);
        let drops: Vec<Option<u64>> = self.ports.iter().map(Live::drops).collect();
        // The drops tag is positional: written only when every port's drops are known.
        let known: Option<Vec<u64>> = drops.iter().copied().collect();
        let written = match self.finish(known.unwrap_or_default(), clocks, FINISH_LIMIT) {
            Ok(written) => written,
            Err(e) => {
                let until = Instant::now() + ASIDE_LIMIT;
                let aside = self.set_aside(until);
                let (kept, recorded) = self.keep_recordings(until);
                return Err(StopFail {
                    why: format!("finishing {}: {e}{failures}; {aside}{kept}", self.file),
                    left: None,
                    recorded,
                });
            }
        };
        let recorded = self.settle_recordings();
        let names = self.ports.iter().map(|p| p.name.clone());
        let pcap = self.pcaps.iter().zip(written.pcap_sizes);
        let failed = self.ports.iter();
        let failed = failed.filter_map(|p| Some((p.name.clone(), p.failed.as_ref()?)));
        let at_stop = failed.clone().filter(|(_, f)| f.when == When::AtStop);
        Ok(Stopped {
            file: self.file.clone(),
            totals: Totals {
                frames: names.clone().zip(written.frames).collect(),
                drops: names.zip(drops).collect(),
                size: written.size,
                pcap: pcap
                    .map(|(name, size)| FileInfo {
                        name: name.clone(),
                        size,
                    })
                    .collect(),
                failed: failed.map(|(name, f)| (name, f.why.clone())).collect(),
                failed_at_stop: at_stop.map(|(name, _)| name).collect(),
                recorded,
            },
        })
    }

    /// Sets the files of a capture that could not be written in full aside ([`files::move_aside`])
    /// while the capture still holds their exclusive locks, so no `fetch` opens one meanwhile; says
    /// what was done.
    pub(super) fn set_aside(&self, until: Instant) -> String {
        let locks: &[File] = &self.locks;
        files::off_the_loop(self.aside_op(), &self.dir, &self.set(), locks, until).unwrap_or_else(
            || {
                format!(
                    "setting it aside as captures/{}{FAILED_SUFFIX} did not end within {} s (a \
                 stalled disk?); it stays locked until then",
                    self.file,
                    ASIDE_LIMIT.as_secs()
                )
            },
        )
    }

    /// The set-aside operation of this capture: [`files::move_aside`], or the test's stand-in.
    #[cfg(test)]
    fn aside_op(&self) -> SetOp {
        self.aside
    }

    #[expect(
        clippy::unused_self,
        reason = "same signature as the test variant, which reads `self.aside`"
    )]
    #[cfg(not(test))]
    fn aside_op(&self) -> SetOp {
        files::move_aside
    }

    /// Ends the writer thread. `Finish` goes only after every port's reader has sent its last
    /// frame (the port ended): the queue is in order, so then every frame is written before the
    /// stats block. When a file is not read to its end (a stalled disk holds its reader), its last
    /// frames could come after `Finish` and be lost: the capture file is given up instead, and the
    /// writer drops what comes and ends (not waited for, it may hang on the disk). The writer gets
    /// `limit` to queue `Finish` and answer it; a writer that does not (stuck on a stalled disk) is
    /// given up the same way. Replies what was written.
    pub(super) fn finish(
        &mut self,
        drops: Vec<u64>,
        clocks: Option<ClockOffsets>,
        limit: Duration,
    ) -> io::Result<Written> {
        let to_writer = self.to_writer.take();
        let open = self.ports.iter().filter(|p| !p.ended());
        let open: Vec<&str> = open.map(|p| p.name.as_str()).collect();
        if !open.is_empty() {
            let why = format!(
                "the recording of port {} was not read to its end in the time a stop has, so its \
                 last frames cannot be written",
                open.join(", ")
            );
            drop(to_writer);
            self.give_up_writer();
            return Err(io::Error::new(ErrorKind::TimedOut, why));
        }
        let deadline = Instant::now() + limit;
        let (reply, answer) = mpsc::channel();
        let Some(to_writer) = to_writer else {
            return Err(ErrorKind::BrokenPipe.into());
        };
        let mut finish = ToWriter::Finish {
            drops,
            clocks,
            stop_utc_ns: now_ns(),
            reply,
        };
        // The queue may be full behind a stalled writer: no blocking send.
        loop {
            match to_writer.try_send(finish) {
                Ok(()) => break,
                Err(mpsc::TrySendError::Full(m)) if Instant::now() < deadline => {
                    finish = m;
                    thread::sleep(POLL);
                }
                Err(mpsc::TrySendError::Full(_)) => return Err(self.stalled(limit)),
                Err(mpsc::TrySendError::Disconnected(_)) => {
                    return Err(ErrorKind::BrokenPipe.into());
                }
            }
        }
        drop(to_writer);
        let left = deadline.saturating_duration_since(Instant::now());
        let result = match answer.recv_timeout(left) {
            Ok(r) => r,
            Err(RecvTimeoutError::Timeout) => return Err(self.stalled(limit)),
            Err(RecvTimeoutError::Disconnected) => Err(ErrorKind::BrokenPipe.into()),
        };
        if let Some(w) = self.writer.take() {
            let _ = w.join();
        }
        result
    }

    /// Gives up a writer that did not finish within `limit`.
    fn stalled(&mut self, limit: Duration) -> io::Error {
        self.give_up_writer();
        io::Error::new(
            ErrorKind::TimedOut,
            format!(
                "the files were not written and synced within {} s of the stop (a stalled disk?)",
                limit.as_secs()
            ),
        )
    }

    /// Gives the writer up: not joined (it may hang on the disk); it ends at its next message or
    /// look, or after it is done with the file, which by then is set aside. Its descriptor keeps the
    /// file's lock until then.
    fn give_up_writer(&mut self) {
        self.abandon.store(true, Ordering::SeqCst);
        self.to_writer = None;
        self.writer = None;
    }
}
