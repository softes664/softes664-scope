// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The agent's captures: the running ones, one per End System, and the last capture of each End
//! System that ended; their stops.

use std::collections::BTreeMap;

use super::capture::{Capture, StopFail, now_ns};
use super::owed::Owed;
use super::speed::Changed;
use super::start::Run;
use super::{Agent, Msg, store};
use crate::remote::proto::{self, Event, Finished, Outcome, Recorded, Running, Stopped};

/// The running captures and the last ones that ended.
#[derive(Default)]
pub(super) struct Captures {
    /// One per End System, in the order of their names.
    runs: Vec<Run>,
    /// The last capture of each End System that ended, by End System.
    last: BTreeMap<String, Finished>,
    /// Those a former agent was killed in whose files could not be set aside.
    withheld: Vec<store::Cut>,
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

    /// Takes the captures `cut` by the end of a former agent as the last ones of their End Systems.
    /// From now on [`Captures::withheld`] knows the files of those that could not be set aside.
    pub fn cut_before(&mut self, cut: Vec<store::Cut>) {
        for c in &cut {
            let Some(end_system) = &c.end_system else {
                continue;
            };
            let finished = Finished {
                file: c.file.clone(),
                end_system: end_system.clone(),
                outcome: Outcome::Failed {
                    error: c.error.clone(),
                    kept: None,
                    recorded: None,
                },
            };
            self.last.insert(end_system.clone(), finished);
        }
        self.withheld = cut.into_iter().filter(|c| !c.aside).collect();
    }

    /// Why nobody may be given the file `name`: it is of a capture that was cut and could not be set
    /// aside. `None` for every other file.
    pub fn withheld(&self, name: &str) -> Option<&str> {
        let of = self.withheld.iter().find(|c| c.names(name))?;
        Some(&of.error)
    }

    /// What was owed of the capture `file`, the last one of `end_system` unless another has ended
    /// since, is made up for: its failure is `error` now, `recorded` says where the recorders' files
    /// are, and with `cards_back` its cards are put back.
    pub fn made_up(
        &mut self,
        end_system: &str,
        file: &str,
        error: String,
        recorded: Recorded,
        cards_back: bool,
    ) {
        let last = self.last.get_mut(end_system).filter(|f| f.file == file);
        let Some(Outcome::Failed {
            error: said,
            recorded: asked,
            ..
        }) = last.map(|f| &mut f.outcome)
        else {
            return;
        };
        *said = error;
        if let Some(asked) = asked {
            asked.recording = recorded.recording;
            asked.recording_missing = recorded.recording_missing;
            asked.steps.cards_back = cards_back.then(|| proto::utc_time(now_ns()));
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

/// Puts the cards of a capture back; its steps in `recorded` say when that was done.
fn put_back(cards: Changed, recorded: Option<&mut Box<Recorded>>) -> Result<(), String> {
    cards.put_back()?;
    if let Some(r) = recorded {
        r.steps.cards_back = Some(proto::utc_time(now_ns()));
    }
    Ok(())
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
            if let Err(e) = self.finish(run) {
                elog!("agent: {e}");
            }
        }
    }

    /// Stops the capture of `run`, puts its cards back and keeps its result for `status`. A card
    /// that cannot be put back fails the stop; a file that was finished is kept all the same, and the
    /// result says what it holds. So are the recorders' files, whatever failed. While a recorder of the
    /// capture may still run nothing is put back: it is owed ([`Agent::owe`]).
    pub(super) fn finish(&mut self, run: Run) -> Result<Stopped, String> {
        let Run { capture, cards, .. } = run;
        elog!("agent: finishing {}", capture.file);
        let (file, end_system) = (capture.file.clone(), capture.end_system.clone());
        let result = capture.stop(&self.rx, &mut self.pending);
        // Only now: the second reading of the port clocks is made, and a card that is set may
        // reset its clock.
        let (result, kept, recorded) = match result {
            Err(StopFail {
                why,
                left: Some(left),
                recorded,
            }) => {
                let owed = Owed {
                    end_system: end_system.clone(),
                    file: Some(file.clone()),
                    why,
                    left: *left,
                    cards,
                };
                (Err(self.owe(owed)), None, recorded)
            }
            Err(StopFail {
                why,
                left: None,
                mut recorded,
            }) => {
                let error = match put_back(cards, recorded.as_mut()) {
                    Ok(()) => why,
                    Err(cards) => format!("{why}; {cards}"),
                };
                (Err(error), None, recorded)
            }
            Ok(mut stopped) => match put_back(cards, stopped.totals.recorded.as_mut()) {
                Ok(()) => (Ok(stopped), None, None),
                Err(cards) => {
                    let error = proto::kept_but(&file, &cards);
                    (Err(error), Some(stopped.totals), None)
                }
            },
        };
        let outcome = match &result {
            Ok(st) => Outcome::Done(st.totals.clone()),
            Err(e) => Outcome::Failed {
                error: e.clone(),
                kept,
                recorded,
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
