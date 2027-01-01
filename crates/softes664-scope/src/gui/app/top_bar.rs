// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The top bar: the buttons at the right, and in the room left of them the program's name, the
//! open file and the error of a failed open.

use egui::{Align, Button, Color32, Label, Layout, RichText, TextStyle, TextWrapMode};

use super::App;
use crate::gui::palette as pal;
use crate::gui::timeline as tl;

/// Zoom factor of the − / + buttons.
const BUTTON_ZOOM: f32 = 2.0;
/// Space between the buttons, px.
const BUTTON_GAP: f32 = 8.0;
/// Width of the line between the two groups of buttons, px.
const LINE_W: f32 = 6.0;
/// Space left and right of a button's text where the style's own has no room, px.
const NARROW_PAD: f32 = 8.0;
/// Space between the names, px.
const NAME_GAP: f32 = 12.0;
/// The least room a text is shown in, px: less holds no more than a few letters.
const LEAST_TEXT: f32 = 48.0;
/// The room the buttons leave an error, px, if they can by a narrower padding.
const ERROR_ROOM: f32 = 160.0;

/// The buttons but that of the capture dialog, whose label changes.
const LABELS: [&str; 7] = [
    "Details",
    "Summary",
    "Clear markers",
    "Fit all",
    "+",
    "−",
    "Open…",
];

impl App {
    /// Draws the bar. The buttons come first; the texts get the room that is left.
    pub(super) fn top_bar(&mut self, ui: &mut egui::Ui) {
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = BUTTON_GAP;
            let error = self.error.as_ref().map_or(0.0, |e| {
                ERROR_ROOM.min(width(ui, e.kind.to_string().into(), TextStyle::Body))
            });
            if buttons_width(ui, self.capture.button_label()) + error > ui.available_width() {
                ui.spacing_mut().button_padding.x = NARROW_PAD;
            }
            self.buttons(ui);
            let room = ui.available_size();
            ui.allocate_ui_with_layout(room, Layout::left_to_right(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = NAME_GAP;
                self.names(ui);
            });
        });
    }

    /// The buttons, from the right.
    fn buttons(&mut self, ui: &mut egui::Ui) {
        let [details, summary, clear, fit, plus, minus, open] = LABELS;
        let has = self.doc.is_some();
        for (label, shown) in [
            (details, &mut self.details_open),
            (summary, &mut self.summary_open),
        ] {
            let button = Button::new(label).selected(*shown);
            if ui.add_enabled(has, button).clicked() {
                *shown = !*shown;
            }
        }
        if ui
            .add_enabled(!self.markers.is_empty(), Button::new(clear))
            .clicked()
        {
            self.markers.clear();
        }
        if ui.add_enabled(has, Button::new(fit)).clicked()
            && let Some(d) = &self.doc
        {
            self.set_view(tl::fit_window(d.index.traffic, d.index.bounds));
        }
        let zoom_in = ui.add_enabled(has, Button::new(plus));
        let zoom_out = ui.add_enabled(has, Button::new(minus));
        if let Some(d) = &self.doc {
            // centre of the timeline; the width only scales the pivot
            let f = if zoom_in.on_hover_text("Zoom in").clicked() {
                BUTTON_ZOOM
            } else if zoom_out.on_hover_text("Zoom out").clicked() {
                1.0 / BUTTON_ZOOM
            } else {
                1.0
            };
            #[expect(
                clippy::float_cmp,
                reason = "1.0 is the exact no-button value set just above"
            )]
            if f != 1.0 {
                self.set_view(self.view.zoom_at(0.5, 1.0, f, d.index.bounds));
            }
        }
        ui.add(egui::Separator::default().spacing(LINE_W));
        if ui.button(self.capture.button_label()).clicked() {
            self.capture.show_window();
        }
        if ui.button(open).clicked() {
            self.open_dialog();
        }
    }

    /// The program's name, the open file and the error of a failed open, shortened to the room.
    /// An error that does not fit beside the names stands alone, without the path before its
    /// reason if need be; its whole text then shows under the pointer.
    fn names(&self, ui: &mut egui::Ui) {
        let program = RichText::new("softes664-scope").strong().size(15.0);
        let file = self
            .doc
            .as_ref()
            .map(|d| RichText::new(&d.name).monospace().color(pal::TEXT_DIM));
        let names = [Some(program), file];
        let room = ui.available_width();
        if let Some(e) = &self.error {
            let full = e.to_string();
            let error_w = width(ui, red(&full), TextStyle::Body);
            let names_w: f32 = names
                .iter()
                .flatten()
                .map(|t| width(ui, t.clone(), TextStyle::Body) + NAME_GAP)
                .sum();
            if names_w + error_w > room {
                let text = if error_w > room {
                    e.kind.to_string()
                } else {
                    full.clone()
                };
                shortened(ui, red(&text), &full);
                return;
            }
        }
        for name in names.into_iter().flatten() {
            let whole = name.text().to_owned();
            shortened(ui, name, &whole);
        }
        if let Some(e) = &self.error {
            ui.label(red(&e.to_string()));
        }
    }
}

fn red(text: &str) -> RichText {
    RichText::new(text).color(pal::TEXT_ERROR)
}

/// `text` on one line, cut with `…` at the end of the room, or nothing where hardly any room is
/// left; `whole` shows under the pointer unless all of it is on the screen.
fn shortened(ui: &mut egui::Ui, text: RichText, whole: &str) {
    let room = ui.available_width();
    let (needed, cut) = (
        width(ui, text.clone(), TextStyle::Body),
        text.text() != whole,
    );
    if needed > room && room < LEAST_TEXT {
        return;
    }
    let label = Label::new(text).truncate().show_tooltip_when_elided(false);
    let shown = ui.add(label);
    if cut || needed > room {
        shown.on_hover_text(whole);
    }
}

/// Width of all buttons at the style's padding, the capture button labelled `capture`.
fn buttons_width(ui: &egui::Ui, capture: &str) -> f32 {
    let pad = 2.0 * ui.spacing().button_padding.x;
    LABELS
        .into_iter()
        .chain([capture])
        .map(|l| width(ui, l.into(), TextStyle::Button) + pad + BUTTON_GAP)
        .sum::<f32>()
        + LINE_W
}

/// Width of `text` on one line, px.
pub(super) fn width(ui: &egui::Ui, text: RichText, style: TextStyle) -> f32 {
    let text = egui::WidgetText::from(text.color(Color32::PLACEHOLDER));
    let galley = text.into_galley(ui, Some(TextWrapMode::Extend), f32::INFINITY, style);
    galley.size().x
}
