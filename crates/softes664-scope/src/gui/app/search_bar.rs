// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The search bar above the timeline: the query field with its counter, the hint of a bad term
//! under it, the field's keys, the ▲ / ▼ buttons, and the magnifier button that opens the bar.

use egui::{Key, RichText, Stroke};
use scope_core::query::Target;

use super::App;
use super::reveal::Reveal;
use crate::gui::palette as pal;

/// Width of the query field, px.
const FIELD_W: f32 = 360.0;

/// A button beside the counter that steps through the matches like its key.
#[derive(Debug, Clone, Copy)]
pub(super) struct StepButton {
    pub(super) icon: &'static str,
    pub(super) hover: &'static str,
    /// The argument of [`App::search_step`]: `true` steps back.
    pub(super) back: bool,
}

/// ▲ (previous match, as ⇧Enter) and ▼ (next match, as Enter), in the order drawn.
pub(super) const STEP_BUTTONS: [StepButton; 2] = [
    StepButton {
        icon: "▲",
        hover: "Previous match (⇧Enter)",
        back: true,
    },
    StepButton {
        icon: "▼",
        hover: "Next match (Enter)",
        back: false,
    },
];

impl App {
    /// Opens the bar and gives its field the keyboard (⌘F, the magnifier button, a chip).
    pub(super) fn open_search(&mut self) {
        self.search.open = true;
        self.focus_search = true;
    }

    /// Shows the next match of the search, the previous one when `back` (Enter, ⌘G); nothing
    /// without a match.
    pub(super) fn search_step(&mut self, back: bool) {
        if let Some(t) = self.search.go(back) {
            self.go_to(t);
        }
    }

    /// A chip's click: the search becomes the chip's query `text`, the bar opens, and the first
    /// match at or after the centre of the view is shown (the first one when none is later).
    pub(super) fn search_chip(&mut self, text: &str) {
        let Some(doc) = &self.doc else { return };
        self.search.set_text(&doc.run, text);
        self.open_search();
        let centre = self.view.v0_ns.saturating_add(self.view.span_ns / 2);
        if let Some(t) = self.search.go_from(centre) {
            self.go_to(t);
        }
    }

    /// Centres `target` (time and row, animated); a frame is also selected with its details
    /// open. A slot has no frame to select: the selection stays.
    fn go_to(&mut self, target: Target) {
        if let Target::Frame { channel, frame, .. } = target {
            self.select_frame(channel, frame);
        }
        self.reveal(target, Reveal::Centre);
    }

    /// The magnifier button: opens the bar, or closes it when open.
    pub(super) fn magnifier(&mut self, ui: &mut egui::Ui) {
        let resp = ui
            .add(egui::Button::new("🔍").selected(self.search.open))
            .on_hover_text("Find");
        if resp.clicked() {
            if self.search.open {
                self.search.open = false;
            } else {
                self.open_search();
            }
        }
    }

    /// The bar: `Find`, the field, the counter and the ▲ / ▼ buttons, or under a bad term the
    /// field framed red with the hint under it. Enter and ⇧Enter in the field, or a click on ▼
    /// and ▲, step through the matches; Esc in the field closes the bar.
    pub(super) fn search_bar(&mut self, ui: &mut egui::Ui) {
        let Some(doc) = &self.doc else { return };
        let mut text = self.search.text.clone();
        let bad = self.search.bad_term();
        let counter = self.search.counter();
        let can_step = self.search.can_step();
        let (mut changed, mut step, mut close) = (false, None, false);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 10.0;
            ui.label(RichText::new("Find").color(pal::TEXT_DIM));
            let resp = ui.add(
                egui::TextEdit::singleline(&mut text)
                    .desired_width(FIELD_W)
                    .font(egui::TextStyle::Monospace)
                    .hint_text("vl 17 warn late"),
            );
            if bad {
                ui.painter().rect_stroke(
                    resp.rect,
                    4.0,
                    Stroke::new(1.5, pal::FAULT_LABEL.0),
                    egui::StrokeKind::Outside,
                );
            }
            if std::mem::take(&mut self.focus_search) {
                resp.request_focus();
            }
            changed = resp.changed();
            if resp.lost_focus() {
                let (enter, esc) = ui.input(|i| (enter_pressed(i), i.key_pressed(Key::Escape)));
                if let Some(shift) = enter {
                    step = Some(shift);
                    resp.request_focus();
                } else if esc {
                    close = true;
                }
            }
            if !bad {
                ui.label(RichText::new(&counter).monospace().color(pal::TEXT_DIM));
            }
            ui.spacing_mut().item_spacing.x = 2.0;
            for b in STEP_BUTTONS {
                let resp = ui
                    .add_enabled(can_step, egui::Button::new(b.icon).small())
                    .on_hover_text(b.hover);
                if resp.clicked() {
                    step = Some(b.back);
                }
            }
        });
        if bad {
            let (ground, colour) = pal::FAULT_LABEL;
            let hint = RichText::new(&counter).size(12.0).color(colour);
            super::filled(ui, ground, |ui| ui.label(hint));
        }
        if changed {
            self.search.set_text(&doc.run, &text);
        }
        if let Some(back) = step {
            self.search_step(back);
        }
        if close {
            self.search.open = false;
        }
    }
}

/// Whether Enter was pressed in this pass, with ⇧ (`Some(true)`) or without; the modifiers
/// are those of the key event itself.
fn enter_pressed(i: &egui::InputState) -> Option<bool> {
    i.events.iter().find_map(|e| match e {
        egui::Event::Key {
            key: Key::Enter,
            pressed: true,
            modifiers,
            ..
        } => Some(modifiers.shift),
        _ => None,
    })
}
