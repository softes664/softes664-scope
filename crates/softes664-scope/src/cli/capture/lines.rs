// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The commands of `--run-before` and `--run-after`, in the order of [`Order`]. They have the terminal of
//! `capture`, and get its Ctrl-C by themselves.

use std::sync::atomic::Ordering;
use std::thread;
use std::time::{Duration, Instant};

use signal_hook::consts::SIGTERM;

use super::Signalled;
use crate::command::{self, UserCommand};
use crate::order::{AWAY, Order, Which};
use crate::remote::client::{Error, STATUS_EVERY, Session};
use crate::remote::test_ms;

/// How often a command that runs is looked at.
const TURN: Duration = Duration::from_millis(50);

/// The environment variable that shortens [`AWAY`] in the tests, in ms.
const AWAY_ENV: &str = "SCOPE_TEST_AWAY_MS";

/// The two commands of a capture.
pub(super) struct Lines<'a> {
    order: Order,
    before: &'a str,
    after: &'a str,
    running: Option<Running>,
    /// What went wrong with them.
    why: Vec<String>,
}

struct Running {
    which: Which,
    command: UserCommand,
    /// It is not to get a SIGTERM (any more).
    told: bool,
}

impl<'a> Lines<'a> {
    pub fn new(before: Option<&'a str>, after: Option<&'a str>) -> Self {
        Self {
            order: Order::new(before.is_some(), after.is_some()),
            before: before.unwrap_or_default(),
            after: after.unwrap_or_default(),
            running: None,
            why: Vec::new(),
        }
    }

    /// Runs the first command to its end; the session asks the status meanwhile, which keeps its reservation.
    ///
    /// # Errors
    /// No capture is to be made, and why.
    pub fn prepare(&mut self, s: &mut Session, signalled: &Signalled) -> Result<(), String> {
        let mut status_at = Instant::now() + STATUS_EVERY;
        loop {
            if signalled.stop.load(Ordering::SeqCst) {
                self.order.cancel();
            }
            self.turn(signalled);
            match self.order.may_start() {
                Some(true) => return Ok(()),
                Some(false) if signalled.stop.load(Ordering::SeqCst) => {
                    return Err(Error::Aborted.to_string());
                }
                Some(false) => return Err("no capture was made".into()),
                None => thread::sleep(TURN),
            }
            if Instant::now() >= status_at {
                if let Err(e) = s.status(Some(&signalled.stop)) {
                    self.order.cancel();
                    if !matches!(e, Error::Aborted) {
                        self.terminate();
                    }
                    return Err(e.to_string());
                }
                status_at = Instant::now() + STATUS_EVERY;
            }
        }
    }

    /// The agent has refused the capture, or was not asked for it.
    pub fn no_capture(&mut self) {
        self.order.no_capture();
    }

    /// No recorder needs the link any more: the second command starts, and goes on beside the fetch.
    pub fn capture_over(&mut self, signalled: &Signalled) {
        self.order.capture_over();
        self.turn(signalled);
    }

    /// Runs what is still to run, when all else is done; gives what went wrong with the two.
    pub fn finish(mut self, signalled: &Signalled) -> Vec<String> {
        if self.order.is_asked() && !self.order.is_over() && self.order.at_work() {
            // the connection was lost: the agent may still record
            let away = test_ms(AWAY_ENV, AWAY);
            elog!(
                "the command after the capture runs in {} s, when the agent has surely ended the capture",
                away.as_secs()
            );
            let until = Instant::now() + away;
            while Instant::now() < until && !signalled.abort.load(Ordering::SeqCst) {
                thread::sleep(TURN);
            }
            self.order.capture_over();
        }
        self.order.cancel();
        loop {
            self.turn(signalled);
            if !self.order.at_work() {
                return self.why;
            }
            thread::sleep(TURN);
        }
    }

    /// Looks at the command that runs, and starts the one that is to run now.
    fn turn(&mut self, signalled: &Signalled) {
        if let Some(running) = &mut self.running {
            let which = running.which;
            match running.command.ended() {
                Ok(None) => {
                    let term = which == Which::Before && signalled.term.load(Ordering::SeqCst);
                    if term || signalled.abort.load(Ordering::SeqCst) {
                        self.terminate();
                    }
                    return;
                }
                Ok(Some(0)) => self.ended(which, None),
                Ok(Some(status)) => {
                    let how = match command::signal_of(status) {
                        Some(signal) => format!("was ended by signal {signal}"),
                        None => format!("ended with status {status}"),
                    };
                    self.ended(which, Some(how));
                }
                Err(e) => self.ended(which, Some(format!("is not known to have ended: {e}"))),
            }
        }
        let Some(which) = self.order.take_next() else {
            return;
        };
        elog!("running the command {} the capture", which.word());
        let line = match which {
            Which::Before => self.before,
            Which::After => self.after,
        };
        match UserCommand::spawn(&mut command::sh(line)) {
            Ok(command) => {
                self.running = Some(Running {
                    which,
                    command,
                    // a signal from before is not for this command
                    told: signalled.abort.load(Ordering::SeqCst),
                });
            }
            Err(e) => self.ended(which, Some(format!("was not run: sh: {e}"))),
        }
    }

    /// The command has ended; `how`, when not well.
    fn ended(&mut self, which: Which, how: Option<String>) {
        self.running = None;
        self.order.ended(which, how.is_none());
        let what = how.map(|how| format!("the command {} the capture {how}", which.word()));
        self.why.extend(what);
    }

    /// Sends SIGTERM to the command that runs, once.
    fn terminate(&mut self) {
        if let Some(running) = self.running.as_mut().filter(|r| !r.told) {
            running.command.signal(SIGTERM);
            running.told = true;
        }
    }
}
