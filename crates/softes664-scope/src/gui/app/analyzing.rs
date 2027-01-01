// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The analyzer on the open capture: its runs begin by themselves when a result is lacking, and what they
//! find is shown as it comes. A capture without a table can be given one.

use std::path::Path;
use std::time::Instant;

use scope_core::model::Run;
use scope_core::view::ViewWindow;
use scope_file::capture;
use scope_file::results::{Inputs, Outcome, Slot, read_regular};

use super::{App, Doc};
use crate::analyzer::{Job, Places, Report, Setup};
use crate::gui::chooser::What;
use crate::gui::judge::{self, Stage, Stages};
use crate::gui::timeline::TimelineIndex;

/// The runs of the analyzer on an open capture.
#[derive(Default)]
pub(super) struct Analysis {
    /// Its files; `None` for a file that the analyzer does not read.
    inputs: Option<Inputs>,
    /// The runs that go on.
    job: Option<Job>,
    pub(super) stages: Stages,
    /// The runs are to begin.
    pub(super) due: bool,
    /// What the slots of the runs had before.
    before: Vec<(Slot, Option<Outcome>)>,
    /// A table is being chosen for this capture.
    choosing: bool,
    /// Why the chosen table was not taken, in a word and in full.
    no_table: Option<(&'static str, String)>,
}

/// What the user can do about the runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Control {
    Cancel,
    ChooseTable,
}

impl Control {
    /// The word on its button.
    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Cancel => "Cancel",
            Self::ChooseTable => "Choose table…",
        }
    }
}

impl Analysis {
    /// Of `run`, just opened: the runs whose results are lacking are to begin.
    pub(super) fn new(run: &Run) -> Self {
        Self {
            inputs: Inputs::of(run),
            due: true,
            ..Self::default()
        }
    }

    /// Whether runs go on.
    pub(super) fn running(&self) -> bool {
        self.job.is_some()
    }

    /// What can be done now.
    pub(super) fn control(&self) -> Option<Control> {
        if self.running() {
            return Some(Control::Cancel);
        }
        let inputs = self.inputs.as_ref()?;
        (!inputs.has_table()).then_some(Control::ChooseTable)
    }

    /// Why there is no result, in a word and in full.
    pub(super) fn why_none(&self) -> Option<(&'static str, String)> {
        self.no_table.clone().or_else(|| self.stages.why_none())
    }

    fn recording(&self) -> Option<&Path> {
        self.inputs.as_ref().map(Inputs::recording)
    }
}

impl Doc {
    /// Begins the runs that are due.
    fn begin(&mut self, ctx: &egui::Context) {
        if !std::mem::take(&mut self.analysis.due) {
            return;
        }
        let inputs = self.analysis.inputs.as_ref();
        let Some(inputs) = inputs.filter(|i| i.has_table()) else {
            return;
        };
        let slots = self.results.lacking();
        if slots.is_empty() {
            return;
        }
        let places = Places::of_system();
        let Some(program) = places.program() else {
            self.analysis.stages = Stages::without_program(places.missing());
            self.stages_changed();
            return;
        };
        let before = self.results.slots().iter();
        self.analysis.before = before
            .filter(|(slot, _)| slots.contains(slot))
            .cloned()
            .collect();
        for &slot in &slots {
            self.analysis.stages.set(slot, Stage::Waits);
        }
        let ctx = ctx.clone();
        self.analysis.job = Some(Job::start(Setup {
            program,
            inputs: inputs.clone(),
            slots,
            temp: std::env::temp_dir(),
            wake: Box::new(move || ctx.request_repaint()),
            #[cfg(test)]
            before_rename: Box::new(|| {}),
        }));
        self.stages_changed();
    }

    /// Takes the reports that have come.
    fn take_reports(&mut self) {
        while let Some(report) = self.analysis.job.as_ref().and_then(Job::report) {
            match report {
                Report::Started(slot) => {
                    let running = Stage::Running(Instant::now());
                    self.analysis.stages.set(slot, running);
                }
                Report::Done(slot, bound) => {
                    self.analysis.stages.done(slot);
                    self.set_result(slot, Some(Outcome::Shown(*bound)));
                }
                Report::NoResult(slot, why) => {
                    self.analysis.stages.set(slot, Stage::NoResult(why));
                    self.set_result(slot, None);
                }
                Report::End(unsaved) => {
                    self.analysis.job = None;
                    for (slot, why) in unsaved {
                        self.analysis.stages.not_saved(slot, why);
                    }
                }
            }
            self.stages_changed();
        }
    }

    /// Ends the runs, and all is as if they had never begun; nothing once their results are stored.
    fn cancel(&mut self) {
        if !self.analysis.job.as_ref().is_some_and(Job::cancel) {
            return;
        }
        self.analysis.job = None;
        self.analysis.stages = Stages::default();
        for (slot, outcome) in std::mem::take(&mut self.analysis.before) {
            self.results.set(&self.run, slot, outcome);
        }
        self.reasons.start_again(&self.run, &self.results);
        self.index = TimelineIndex::new(&self.run, &self.results);
        self.stages_changed();
    }

    /// Puts `outcome` in the place of the result of `slot`; what the user has opened stays as it is.
    fn set_result(&mut self, slot: Slot, outcome: Option<Outcome>) {
        let marked = self.reasons.before_change(&self.results, slot);
        self.results.set(&self.run, slot, outcome);
        self.reasons.renew(&self.run, &self.results, marked);
        self.index = TimelineIndex::new(&self.run, &self.results);
    }

    /// Whether there is a result to show, or will be.
    pub(super) fn has_analyzer(&self) -> bool {
        self.results.any() || self.analysis.running()
    }

    /// Renews the chips.
    fn stages_changed(&mut self) {
        self.chips = judge::chips(&self.results, &self.analysis.stages);
    }
}

impl App {
    /// Begins the runs of the analyzer that are due and takes what the running ones tell.
    pub(super) fn analyze(&mut self, ctx: &egui::Context) {
        self.change_results(|doc| {
            doc.begin(ctx);
            doc.take_reports();
        });
    }

    /// Does `change` to the open capture. The time axis can end earlier without a result, or with another
    /// one: then the view comes back to it, and a move to beyond it stops.
    fn change_results(&mut self, change: impl FnOnce(&mut Doc)) {
        let Some(doc) = &mut self.doc else { return };
        let before = doc.index.bounds;
        change(doc);
        let bounds = doc.index.bounds;
        if bounds == before {
            return;
        }
        let view = self.view.clamped(bounds);
        let goal = self.tween.map(|t| ViewWindow {
            v0_ns: t.to_v0,
            ..view
        });
        if view != self.view || goal.is_some_and(|g| g != g.clamped(bounds)) {
            self.set_view(view);
        }
    }

    /// Does what the button of `control` says.
    pub(super) fn control(&mut self, control: Control) {
        match control {
            Control::Cancel => {
                self.change_results(Doc::cancel);
                // the details have other red fields to scroll to
                self.fields_shown = None;
            }
            Control::ChooseTable => {
                let Some(doc) = &mut self.doc else { return };
                doc.analysis.choosing |= self.chooser.ask(What::TableOfCapture);
            }
        }
    }

    /// Gives the open capture the table `path` and opens it again; nothing when it was opened after the
    /// chooser.
    pub(super) fn table_chosen(&mut self, path: &Path) {
        let Some(doc) = &mut self.doc else { return };
        if !std::mem::take(&mut doc.analysis.choosing) {
            return;
        }
        let Some(recording) = doc.analysis.recording().map(Path::to_owned) else {
            return;
        };
        match give_table(&recording, path) {
            Ok(()) => self.open_path(&recording),
            Err(why) => doc.analysis.no_table = Some(why),
        }
    }
}

/// Copies the table `path` beside `recording`; or why not, in a word and in full.
fn give_table(recording: &Path, path: &Path) -> Result<(), (&'static str, String)> {
    let shown = path.display();
    let bytes =
        read_regular(path).map_err(|e| ("Table cannot be read", format!("{shown}: {e}")))?;
    capture::give_table(recording, &bytes).map_err(|e| match e {
        capture::GiveTableError::NoTable(e) => ("No table in this file", format!("{shown}: {e}")),
        capture::GiveTableError::Write(..) => ("Table not saved", e.to_string()),
    })
}
