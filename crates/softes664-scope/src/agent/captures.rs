// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The agent's captures: the running ones, one per End System, and the last capture of each End
//! System that ended; their stops.

use std::collections::BTreeMap;

use super::capture::Capture;
use super::start::Run;
use super::{Agent, Msg};
use crate::remote::proto::{self, Event, Finished, Outcome, Running, Stopped};

/// The running captures and the last ones that ended.
#[derive(Default)]
pub(super) struct Captures {
    /// One per End System, in the order of their names.
    runs: Vec<Run>,
    /// The last capture of each End System that ended, by End System.
    last: BTreeMap<String, Finished>,
}

impl Captures {
    /// The running capture of `end_system`.
    pub fn of(&self, end_system: &str) -> Option<&Capture> {
        self.capture(|c| c.end_system == end_system)
    }

    /// The running capture that writes the file `file`.
    pub fn writing(&self, file: &str) -> Option<&Capture> {
        self.capture(|c| c.file == file)
    }

    fn capture(&self, mut which: impl FnMut(&Capture) -> bool) -> Option<&Capture> {
        self.runs.iter().map(|r| &r.capture).find(|c| which(c))
    }

    /// The running capture of the start `run_id`.
    pub fn by_run(&mut self, run_id: u64) -> Option<&mut Capture> {
        let mut captures = self.runs.iter_mut().map(|r| &mut r.capture);
        captures.find(|c| c.run_id == run_id)
    }

    /// Adds a capture that runs; its End System has none yet.
    pub fn add(&mut self, run: Run) {
        let at = self
            .runs
            .partition_point(|r| r.capture.end_system < run.capture.end_system);
        self.runs.insert(at, run);
    }

    /// Takes the running capture that writes `file` out.
    pub fn take(&mut self, file: &str) -> Option<Run> {
        let at = self.runs.iter().position(|r| r.capture.file == file)?;
        Some(self.runs.remove(at))
    }

    /// The files of the running captures started in the reservation `id`.
    pub fn started_in(&self, id: &str) -> Vec<String> {
        let runs = self.runs.iter();
        let mine = runs.filter(|r| r.reservation.as_deref() == Some(id));
        mine.map(|r| r.capture.file.clone()).collect()
    }

    /// No capture runs.
    pub fn is_empty(&self) -> bool {
        self.runs.is_empty()
    }

    /// The running captures as `status` shows them.
    pub fn running(&self) -> Vec<Running> {
        self.runs.iter().map(|r| r.capture.running()).collect()
    }

    /// The last capture of each End System that ended.
    pub fn last(&self) -> Vec<Finished> {
        self.last.values().cloned().collect()
    }

    /// Applies what happened in a capture to it. News of a capture that has ended is dropped, and
    /// so is a header, which only its start waits for.
    pub fn news(&mut self, msg: Msg) {
        match msg {
            Msg::PortEnded { run_id, port, why } => {
                if let Some(c) = self.by_run(run_id) {
                    c.port_ended(port, why);
                }
            }
            Msg::WriteFailed { run_id, msg } => {
                if let Some(c) = self.by_run(run_id) {
                    c.failed(msg);
                }
            }
            _ => {}
        }
    }
}

impl Agent {
    /// Stops the running capture `file` for a client of the reservation `reservation` (`None`:
    /// of none); refused when another reservation holds its End System.
    pub(super) fn stop(&mut self, file: &str, reservation: Option<&str>) -> Result<Event, String> {
        let Some(capture) = self.captures.writing(file) else {
            return Err(if self.captures.is_empty() {
                "no capture runs".into()
            } else {
                format!("{file} is not a running capture")
            });
        };
        self.may_stop(&capture.end_system, reservation)?;
        let run = self.captures.take(file).ok_or("the capture has gone")?;
        self.finish(run).map(Event::Stopped)
    }

    /// Stops every running capture, one after another. What happened in the others while one is
    /// stopped is applied before the next stop, so a port that ended meanwhile is not waited for.
    pub(super) fn stop_all(&mut self) {
        loop {
            self.take_in();
            let Some(run) = self.captures.runs.pop() else {
                return;
            };
            elog!("agent: finishing {}", run.capture.file);
            if let Err(e) = self.finish(run) {
                elog!("agent: {e}");
            }
        }
    }

    /// Stops the capture of `run`, puts its cards back and keeps its result for `status`. A card
    /// that cannot be put back fails the stop; a file that was finished is kept all the same.
    pub(super) fn finish(&mut self, run: Run) -> Result<Stopped, String> {
        let Run { capture, cards, .. } = run;
        let (file, end_system) = (capture.file.clone(), capture.end_system.clone());
        let result = capture.stop(&self.rx, &mut self.pending);
        // Only now: the second reading of the port clocks is made, and a card that is set may
        // reset its clock.
        let (result, kept) = match (result, cards.put_back()) {
            (result, Ok(())) => (result, false),
            (Ok(_), Err(cards)) => (Err(proto::kept_but(&file, &cards)), true),
            (Err(stop), Err(cards)) => (Err(format!("{stop}; {cards}")), false),
        };
        let outcome = match &result {
            Ok(st) => Outcome::Done(st.totals.clone()),
            Err(e) => Outcome::Failed {
                error: e.clone(),
                kept,
            },
        };
        let finished = Finished {
            file,
            end_system: end_system.clone(),
            outcome,
        };
        self.captures.last.insert(end_system, finished);
        result
    }
}
