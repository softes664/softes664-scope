// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! One port of a capture: its guard with the recorder, what they say on stderr, and how the port
//! ended.

use std::collections::VecDeque;
use std::io::{BufRead, BufReader};
use std::process::{Child, ChildStderr, ExitStatus};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;

use super::recording::FileEnd;
use crate::agent::guard::PID_LINE;
use crate::agent::port_lock::Watch;
use crate::agent::ports::Network;
use crate::agent::recorder::{self, Fault};

/// stderr lines kept per port.
const LOG_LINES: usize = 200;

/// stderr lines quoted in an error.
const TAIL_LINES: usize = 4;

/// One capture port.
pub(super) struct Live {
    pub name: String,
    /// The guard running the recorder.
    pub guard: Child,
    pub log: Arc<Mutex<ErrLog>>,
    pub reader: Option<JoinHandle<()>>,
    /// The lock of the port, held as long as guard or recorder runs.
    pub lock: Arc<Watch>,
    pub network: Network,
    /// The bare name of the recorder's file while it is written.
    pub recording: String,
    /// Its file has its first two blocks: it records.
    pub started: bool,
    /// Its recorder was asked to end while it still ran, or the agent itself has got its signal.
    pub asked: bool,
    /// Its recorder, which has lost its guard, got its SIGINT ([`Live::interrupt`]).
    pub interrupted: bool,
    /// Guard and recorder are gone and the file is read to its end.
    pub end: Option<FileEnd>,
    /// The guard's status once reaped.
    pub status: Option<ExitStatus>,
    pub failed: Option<Failure>,
}

/// Why a port failed, and when.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Failure {
    pub when: When,
    /// For the user, without the port.
    pub why: String,
}

/// When a port failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum When {
    /// Before it recorded: the recorder refused it.
    Refused,
    /// The recorder ended by itself, before it recorded or while it did.
    Early,
    /// It recorded until the stop and failed then.
    AtStop,
    /// Its recorder went on, but from then on no frame was taken from its file.
    Unread,
}

impl Live {
    /// Guard and recorder are gone, and all of the file is read.
    pub fn ended(&self) -> bool {
        self.end.is_some()
    }

    /// The guard has exited; its status is kept.
    pub fn exited(&mut self) -> bool {
        if self.status.is_none() {
            match self.guard.try_wait() {
                Ok(status) => self.status = status,
                Err(e) => {
                    elog!("agent: {}: wait: {e}", self.name);
                    return true;
                }
            }
        }
        self.status.is_some()
    }

    /// The recorder has ended with exit status 0, the one end after which its file counts as whole.
    pub fn ended_with_0(&self) -> bool {
        self.status.and_then(|s| s.code()) == Some(0)
    }

    /// The guard or the recorder may still run.
    pub fn may_run(&self) -> bool {
        !self.lock.is_free()
    }

    /// Asks a recorder that has lost its guard to end, once: SIGINT, as its guard would have done.
    pub fn interrupt(&mut self) {
        if !self.interrupted && !self.ended() && self.exited() {
            self.interrupted = self.signal_alone(libc::SIGINT);
        }
    }

    /// Kills a recorder that has lost its guard.
    pub fn kill_alone(&mut self) {
        if !self.ended() && self.exited() {
            self.signal_alone(libc::SIGKILL);
        }
    }

    /// Sends `signal` to the recorder of a guard that has exited. Its pid, which that guard told, may be
    /// another process's once the recorder is gone, so it counts only while the lock of the port is
    /// held, which by then the recorder alone can do. False when nothing was sent.
    #[expect(
        unsafe_code,
        reason = "libc FFI (kill), each block with its SAFETY comment"
    )]
    fn signal_alone(&self, signal: libc::c_int) -> bool {
        let Some(pid) = lock(&self.log).recorder_pid.filter(|_| self.may_run()) else {
            return false;
        };
        elog!(
            "agent: {}: the guard is gone, signal {signal} to the recorder",
            self.name
        );
        // SAFETY: kill(2) on the recorder, which runs, as it holds the lock.
        unsafe { libc::kill(pid, signal) == 0 }
    }

    /// Kills a guard that does not end: the recorder first (its pid from the guard's stderr), as it
    /// does not die with its guard.
    #[expect(
        unsafe_code,
        reason = "libc FFI (kill), each block with its SAFETY comment"
    )]
    pub fn kill(&mut self) {
        if self.exited() {
            self.kill_alone();
            return;
        }
        elog!(
            "agent: {}: guard did not exit, killing it and the recorder",
            self.name
        );
        // The guard is not reaped, and as long as it lives it has not reaped the recorder: the pid
        // is still the recorder's.
        if let Some(pid) = lock(&self.log).recorder_pid {
            // SAFETY: kill(2) on the guard's unreaped child.
            unsafe { libc::kill(pid, libc::SIGKILL) };
        }
        let _ = self.guard.kill();
    }

    /// The capture file misses frames, or may miss some, that the recorder's own file holds. It misses
    /// none when the recorder gave up: every frame that such a file still got was read.
    pub fn lost_frames(&self) -> bool {
        let unread = self.failed.as_ref().is_some_and(|f| f.when == When::Unread);
        unread || (self.ended_with_0() && self.end == Some(FileEnd::Cut))
    }

    /// Judges the end of the port, whose guard was given time to exit. An earlier failure stays; when it
    /// was one of reading the file, what the recorder itself failed of is added to it.
    pub fn judge(&mut self) {
        self.exited();
        let fault = recorder::fault(self.status, self.asked, &lock(&self.log).tail());
        if let Some(earlier) = &mut self.failed {
            if let Some(Fault { why, .. }) = fault.filter(|_| earlier.when == When::Unread) {
                earlier.why = format!("{}; {why}", earlier.why);
            }
            return;
        }
        let when = match &fault {
            Some(Fault { refused: true, .. }) if !self.started => When::Refused,
            _ if self.asked => When::AtStop,
            _ => When::Early,
        };
        self.failed = match (fault, self.end) {
            (Some(Fault { why, .. }), _) => Some(Failure { when, why }),
            (None, Some(FileEnd::Cut)) => Some(Failure {
                when,
                why: "the recorder ended well, but its file has no end: frames may be missing"
                    .into(),
            }),
            (None, _) => None,
        };
    }

    /// The frames that socket and card dropped; `None` when not known: only the totals of a
    /// recorder that ended well count, read together with all of its frames.
    pub fn drops(&self) -> Option<u64> {
        match (&self.failed, self.end) {
            (None, Some(FileEnd::Whole { drops })) => drops,
            _ => None,
        }
    }
}

/// The stderr of one port's guard and recorder, as far as read.
#[derive(Debug, Default)]
pub(super) struct ErrLog {
    lines: VecDeque<String>,
    /// The recorder's pid, from the guard's [`PID_LINE`] (not kept in `lines`).
    pub recorder_pid: Option<libc::pid_t>,
}

impl ErrLog {
    pub fn push(&mut self, line: String) {
        if let Some(pid) = line.strip_prefix(PID_LINE) {
            self.recorder_pid = pid.trim().parse().ok().filter(|p| *p > 1);
            return;
        }
        if self.lines.len() == LOG_LINES {
            self.lines.pop_front();
        }
        self.lines.push_back(line);
    }

    /// The last lines, for an error message.
    pub fn tail(&self) -> Vec<String> {
        let skip = self.lines.len().saturating_sub(TAIL_LINES);
        self.lines.iter().skip(skip).cloned().collect()
    }
}

/// Locks `m`; a poisoned lock still gives its data (the log is plain text).
pub(super) fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Reads the stderr `err` line by line into `log`, then echoes it to the agent's own stderr (a
/// closed stderr loses only the echo).
pub(super) fn read_stderr(err: ChildStderr, name: &str, log: &Mutex<ErrLog>) {
    let mut r = BufReader::new(err);
    let mut buf = Vec::new();
    loop {
        buf.clear();
        match r.read_until(b'\n', &mut buf) {
            Ok(0) | Err(_) => return,
            Ok(_) => {}
        }
        let line = String::from_utf8_lossy(&buf).trim_end().to_string();
        lock(log).push(line.clone());
        elog!("{name}: {line}");
    }
}
