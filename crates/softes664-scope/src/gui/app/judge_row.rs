// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The row under the header: the verdicts of the analyzer, then what the recording itself says of what
//! it lacks, and at the right end what can be done now.

use std::time::{Duration, Instant};

use egui::{Button, Sense, Stroke, TextStyle, Vec2};

use scope_file::results::Slot;

use super::analyzing::Control;
use super::{App, CHIP_GAP, Doc, chip, top_bar};
use crate::gui::judge::{NOT_INSTALLED, Tone, no_schedule};
use crate::gui::palette as pal;
use crate::gui::reasons::Choice;

/// The time of a run is drawn again this long after its second has changed: egui wakes a little early, and
/// the old second would be drawn once more.
const AFTER_SECOND: Duration = Duration::from_millis(30);

/// Where less room than this is left of the right end, the chips stand on lines of their own below it, px.
const LEAST_CHIPS_W: f32 = 360.0;

/// What a click in the row asks for.
#[derive(Clone, Copy)]
enum Act {
    /// Narrows the reasons to this run, or widens them again.
    Only(Slot),
    /// Shows or hides the reasons.
    Reasons,
    /// Something about the runs of the analyzer.
    Runs(Control),
}

/// Something at the right end of the row.
enum AtRight {
    Button {
        text: String,
        pressed: bool,
        on: bool,
        act: Act,
    },
    /// Dim words, and what stands under the pointer.
    Words(&'static str, String),
}

impl AtRight {
    fn text(&self) -> &str {
        match self {
            Self::Button { text, .. } => text,
            Self::Words(text, _) => text,
        }
    }
}

impl App {
    /// The row; nothing, and no room for it, when it has nothing to say.
    pub(super) fn judge_row(&mut self, ui: &mut egui::Ui, bar: egui::Frame) {
        let Some(doc) = &self.doc else { return };
        let right = at_right(doc);
        let chips = doc.has_analyzer() || !doc.facts.is_empty();
        if !chips && right.is_empty() {
            return;
        }
        let row = egui::Panel::top("judge").frame(bar);
        let act = row.show(ui, |ui| {
            let mut act = None;
            let mut below = false;
            ui.horizontal_top(|ui| {
                let around = 2.0 * ui.spacing().button_padding.x + ui.spacing().item_spacing.x;
                let widths = right
                    .iter()
                    .map(|r| around + top_bar::width(ui, r.text().into(), TextStyle::Button));
                let room = ui.available_width() - widths.sum::<f32>();
                below = chips && room < LEAST_CHIPS_W;
                ui.vertical(|ui| {
                    ui.set_width(room.max(0.0));
                    if chips && !below {
                        act = shown_chips(ui, doc);
                    }
                });
                act = show_right(ui, right).or(act.take());
            });
            if below {
                ui.add_space(CHIP_GAP - ui.spacing().item_spacing.y);
                act = shown_chips(ui, doc).or(act.take());
            }
            act
        });
        if let Some(act) = act.inner {
            self.act_of_row(act);
        }
    }

    fn act_of_row(&mut self, act: Act) {
        let Some(doc) = &mut self.doc else { return };
        match act {
            Act::Only(slot) => {
                let choice = doc.reasons.list.choice();
                let only = (choice.only != Some(slot)).then_some(slot);
                doc.reasons
                    .choose(&doc.run, &doc.results, Choice { only, ..choice });
                doc.reasons.show(true);
            }
            Act::Reasons => doc.reasons.show(!doc.reasons.open),
            Act::Runs(control) => self.control(control),
        }
    }
}

/// What stands at the right end: the list of the analyzer while it is shown, why it has no result, then what
/// can be done.
fn at_right(doc: &Doc) -> Vec<AtRight> {
    let mut right = Vec::new();
    if !doc.has_analyzer() {
        let why = doc.analysis.why_none();
        right.extend(why.map(|(text, hint)| AtRight::Words(text, hint)));
    } else if let Some(what_to_do) = &doc.analysis.stages.missing {
        right.push(AtRight::Words(NOT_INSTALLED, what_to_do.clone()));
    }
    if doc.has_analyzer() {
        let any = doc.chips.iter().any(|c| c.reasons);
        right.push(AtRight::Button {
            text: doc.reasons.button().to_owned(),
            pressed: doc.reasons.open && any,
            on: any,
            act: Act::Reasons,
        });
    }
    let control = doc.analysis.control();
    right.extend(control.map(|control| AtRight::Button {
        text: control.label().to_owned(),
        pressed: false,
        on: true,
        act: Act::Runs(control),
    }));
    right
}

/// Draws what stands at the right end.
fn show_right(ui: &mut egui::Ui, right: Vec<AtRight>) -> Option<Act> {
    let mut act = None;
    for item in right {
        match item {
            AtRight::Button {
                text,
                pressed,
                on,
                act: of_button,
            } => {
                let button = Button::new(text).selected(pressed);
                if ui.add_enabled(on, button).clicked() {
                    act = Some(of_button);
                }
            }
            AtRight::Words(text, hint) => words(ui, text, &hint),
        }
    }
    act
}

/// The chips of the analyzer and of the facts, in as many lines as they need.
fn shown_chips(ui: &mut egui::Ui, doc: &Doc) -> Option<Act> {
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = Vec2::splat(CHIP_GAP);
        let act = doc.has_analyzer().then(|| verdicts(ui, doc)).flatten();
        let schedules = doc.results.without_schedule().map(no_schedule);
        for text in schedules.chain(doc.facts.iter().cloned()) {
            ui.add(chip(&text, Tone::NoVerdict.colours()).sense(Sense::hover()));
        }
        act
    })
    .inner
}

/// The chips of the analyzer: what it said of each run, or what the run does.
fn verdicts(ui: &mut egui::Ui, doc: &Doc) -> Option<Act> {
    let mut act = None;
    let now = Instant::now();
    for c in &doc.chips {
        let resp = ui.add(chip(&c.text_at(now), c.tone.colours()));
        let resp = if c.hint.is_empty() {
            resp
        } else {
            resp.on_hover_text(&c.hint)
        };
        if doc.reasons.list.choice().only == Some(c.slot) {
            let edge = Stroke::new(1.0, pal::SELECTED);
            let kind = egui::StrokeKind::Outside;
            ui.painter().rect_stroke(resp.rect, 12.0, edge, kind);
        }
        if resp.clicked() && c.reasons {
            act = Some(Act::Only(c.slot));
        }
        if let Some(since) = c.since {
            let part = u64::from((now - since).subsec_millis());
            let next = Duration::from_millis(1000 - part) + AFTER_SECOND;
            ui.ctx().request_repaint_after(next);
        }
    }
    act
}

/// Dim words with `hint` under the pointer.
fn words(ui: &mut egui::Ui, text: &str, hint: &str) {
    let resp = ui.add(chip(text, Tone::Dim.colours()));
    if !hint.is_empty() {
        resp.on_hover_text(hint);
    }
}
