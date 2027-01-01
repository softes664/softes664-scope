// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The popup of a script of the user's own, in front of all else: which one runs and for how long, a terminal with
//! what it writes, and one button. The row at the top is green, and orange once a script has failed or
//! was cancelled.

use std::f32::consts::TAU;
use std::time::Duration;

use egui::text::{LayoutJob, TextFormat};
use egui::{
    Color32, CornerRadius, FontId, Id, Pos2, Rect, Shape, Stroke, Ui, UiBuilder, Vec2, vec2,
};

use super::commands::Popup;
use super::dialog::{MARGIN, SIDE};
use super::widgets::{self as w, Side, ink, strong};
use super::{fmt_elapsed, words};
use crate::gui::palette as pal;

/// Its size where the window has the room.
const SIZE: egui::Vec2 = vec2(720.0, 520.0);
/// Height of the row at the top, and the size of its text.
const TOP: f32 = 52.0;
const TITLE: f32 = 18.0;
/// Radius of the sign that turns while a script runs, seconds for one turn, and the time from one picture to the
/// next.
const SIGN: f32 = 6.0;
const TURN: f64 = 1.2;
const PICTURE: Duration = Duration::from_millis(66);
/// Between two parts, and around the text in the terminal.
const GAP: f32 = 12.0;
/// Over what stands behind it.
const DIM: Color32 = Color32::from_black_alpha(150);

/// Draws it, with the line on a refused close if the viewer `stays_open`; `true` when its button was clicked.
pub fn show(ctx: &egui::Context, p: &Popup, stays_open: bool) -> bool {
    let size = SIZE.min(ctx.content_rect().shrink(MARGIN).size() - vec2(2.0, 2.0));
    let modal = egui::Modal::new(Id::unique("script-popup"))
        .frame(w::window_frame())
        .backdrop_color(DIM);
    let content = |ui: &mut egui::Ui| {
        let (all, _) = ui.allocate_exact_size(size, egui::Sense::hover());
        let mut rest = all.shrink2(vec2(SIDE, 0.0));

        rest.min.y += TOP + GAP;
        head(ui, all.with_max_y(all.top() + TOP), p);

        rest.max.y -= SIDE;
        let button = rest.with_min_y(rest.bottom() - w::WIDE_HEIGHT);
        rest.max.y = button.top() - GAP;
        let (text, ground, enabled) = match p.lasts {
            None => ("Close", pal::DIALOG_BUTTON, true),
            Some(_) if p.ending => ("Ending…", pal::DIALOG_BUTTON, false),
            Some(_) => ("Cancel", pal::SCRIPT_CANCEL, true),
        };
        let clicked = w::wide_button(ui, button, text, ground, enabled);

        let look = ink(w::TEXT, pal::TEXT_ERROR);
        let stays = stays_open.then_some(words::STAYS_OPEN);
        for text in p.told.iter().map(String::as_str).chain(stays).rev() {
            let galley = w::layout(ui, text, look, rest.width(), 2);
            let line = Rect::from_min_size(
                rest.left_bottom() - vec2(0.0, galley.size().y),
                galley.size(),
            );
            w::named(ui, line, text);
            w::draw(ui, line.min, &galley, look);
            rest.max.y = line.top() - GAP / 2.0;
        }

        w::panel(ui, rest, pal::FIELD, pal::FIELD_BORDER);
        let mut terminal = ui.new_child(UiBuilder::new().max_rect(rest.shrink(GAP)));
        egui::ScrollArea::vertical()
            .id_salt(p.terminal.number)
            .auto_shrink(false)
            .stick_to_bottom(true)
            .show(&mut terminal, |ui| {
                ui.add(egui::Label::new(output(p)).wrap().selectable(true));
            });
        clicked
    };
    modal.show(ctx, content).inner
}

/// The row at the top: what runs, for how long, and the sign that turns meanwhile.
fn head(ui: &Ui, all: Rect, p: &Popup) {
    let ground = if p.told.is_empty() && !p.ending {
        pal::CAPTURE_START
    } else {
        pal::SCRIPT_FAILED
    };
    // those of the frame inside its border
    let corners = CornerRadius {
        nw: 11,
        ne: 11,
        sw: 0,
        se: 0,
    };
    ui.painter().rect_filled(all, corners, ground);
    let look = strong(TITLE, pal::FRAME_TEXT);
    let mut row = all.shrink2(vec2(SIDE, 0.0));
    let mut title = p.name.clone();
    if let Some(lasts) = p.lasts {
        let time = fmt_elapsed(lasts);
        let place = w::cut_right(&mut row, w::width_of(ui, &time, look).ceil());
        w::text_in(ui, place, Side::Right, &time, look);
        turning(ui, row.left_center() + vec2(SIGN, 0.0));
        row.min.x += 2.0 * SIGN + 10.0;
        title = format!("Running {title}");
    }
    w::text_in(ui, row, Side::Left, &title, look);
    w::named(ui, row, &title);
}

#[expect(clippy::cast_possible_truncation, reason = "a part of one turn")]
/// Three quarters of a circle around `centre`, turned by the time.
fn turning(ui: &Ui, centre: Pos2) {
    ui.ctx().request_repaint_after(PICTURE);
    let turn = ui.input(|i| (i.time / TURN).fract()) as f32;
    let point = |i: u8| centre + SIGN * Vec2::angled((turn + f32::from(i) / 32.0) * TAU);
    let line = Stroke::new(2.0, pal::FRAME_TEXT);
    ui.painter()
        .add(Shape::line((0..=24).map(point).collect(), line));
}

/// The text of the terminal, the commands themselves in green.
fn output(p: &Popup) -> LayoutJob {
    let look = |colour| TextFormat::simple(FontId::monospace(w::SMALL), colour);
    let mut job = LayoutJob::default();
    job.wrap.break_anywhere = true;
    for line in p.terminal.text.split_inclusive('\n') {
        let is_command = p.prompts.iter().any(|prompt| prompt == line.trim_end());
        let colour = if is_command {
            pal::DIALOG_OK
        } else {
            pal::DIALOG_TEXT
        };
        job.append(line, 0.0, look(colour));
    }
    job
}
