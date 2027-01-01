// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The agent's captures: the running ones, one per End System, and the last capture of each End
//! System that ended; their stops.

use std::collections::BTreeMap;

use super::capture::Capture;
use super::owed::Owed;
use super::start::Run;
use super::{Agent, Msg};
use crate::remote::proto::{Event, Finished, Running};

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

    /// The running capture called `name`.
    pub fn named(&self, name: &str) -> Option<&Capture> {
        self.capture(|c| c.name == name)
    }

    fn capture(&self, mut which: impl FnMut(&Capture) -> bool) -> Option<&Capture> {
        self.runs.iter().map(|r| &r.capture).find(|c| which(c))
    }

    /// Adds a capture that runs; its End System has none yet.
    pub fn add(&mut self, run: Run) {
        let at = self
            .runs
            .partition_point(|r| r.capture.end_system < run.capture.end_system);
        self.runs.insert(at, run);
    }

    /// Takes the running capture called `name` out.
    pub fn take(&mut self, name: &str) -> Option<Run> {
        let at = self.runs.iter().position(|r| r.capture.name == name)?;
        Some(self.runs.remove(at))
    }

    /// The names of the running captures started in the reservation `id`.
    pub fn started_in(&self, id: &str) -> Vec<String> {
        let runs = self.runs.iter();
        let mine = runs.filter(|r| r.reservation.as_deref() == Some(id));
        mine.map(|r| r.capture.name.clone()).collect()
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

    /// What was owed of a capture is made up for: it is `finished` now, unless another of its End System
    /// has ended since.
    pub fn made_up(&mut self, finished: Finished) {
        let last = self.last.get_mut(&finished.end_system);
        if let Some(last) = last.filter(|l| l.capture == finished.capture) {
            *last = finished;
        }
    }

    /// The agent ends at a signal, which its terminal may have sent to the recorders as well: from now
    /// on one that has ended with status 0 was asked to.
    pub fn all_asked_to_end(&mut self) {
        for run in &mut self.runs {
            run.capture.asked_to_end();
        }
    }

    /// Applies what happened in a capture to it. News of a capture that has ended is dropped.
    pub fn news(&mut self, msg: Msg) {
        let mut msg = Some(msg);
        for run in &mut self.runs {
            msg = msg.and_then(|msg| run.capture.news(msg));
        }
    }
}

impl Agent {
    /// Stops the running capture `name` for a client of the reservation `reservation` (`None`:
    /// of none); refused when another reservation holds its End System.
    pub(super) fn stop(&mut self, name: &str, reservation: Option<&str>) -> Result<Event, String> {
        let Some(capture) = self.captures.named(name) else {
            return Err(if self.captures.is_empty() {
                "no capture runs".into()
            } else {
                format!("{name} is not a running capture")
            });
        };
        self.may_stop(&capture.end_system, reservation)?;
        let run = self.captures.take(name).ok_or("the capture has gone")?;
        Ok(Event::Stopped(Box::new(self.finish(run))))
    }

    /// Stops one running capture that has reached its maximum size, as a client's stop does, and notes
    /// why it ended; false when there is none.
    pub(super) fn stop_full(&mut self) -> bool {
        let runs = &mut self.captures.runs;
        let Some(at) = runs.iter().position(|r| r.capture.is_full()) else {
            return false;
        };
        let mut run = runs.remove(at);
        let mb = run.capture.note_full();
        let name = &run.capture.name;
        elog!("agent: {name} has reached the size limit set for it, {mb} MB");
        self.finish(run);
        true
    }

    /// Stops every running capture, one after another. What happened in the others while one is
    /// stopped is applied before the next stop, so a port that ended meanwhile is not waited for.
    pub(super) fn stop_all(&mut self) {
        loop {
            self.take_in();
            let Some(run) = self.captures.runs.pop() else {
                return;
            };
            self.finish(run);
        }
    }

    /// Stops the capture of `run`, puts its cards back, unless a recorder of it may still run
    /// ([`Agent::settle_or_owe`]), and keeps its result for `status`.
    pub(super) fn finish(&mut self, run: Run) -> Finished {
        let Run { capture, cards, .. } = run;
        elog!("agent: finishing {}", capture.name);
        let (finished, left) = capture.stop(&self.rx, &mut self.pending);
        let finished = self.settle_or_owe(Owed {
            finished,
            left,
            cards,
        });
        let end_system = finished.end_system.clone();
        self.captures.last.insert(end_system, finished.clone());
        finished
    }
}
