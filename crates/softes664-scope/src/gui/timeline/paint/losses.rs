// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The painting of a lost link: the hatched area, its border lines and its words.

use egui::{FontId, Painter, Pos2, Rect, Stroke, Vec2};

use super::super::losses::{BORDER_PX, LINK_LOST, LossArea};
use super::super::{BOX_H, CHANNEL_BOX_TOP};
use super::Canvas;
use crate::gui::palette as pal;

/// Distance of two stripes along a row and their width, px; they rise at 45 degrees.
const STRIPE_STEP: f32 = 12.75;
const STRIPE_W: f32 = 2.0;
/// Size of the words, as that of the legend.
const WORDS_SIZE: f32 = 12.0;
/// Room of their ground around them, px.
const WORDS_MARGIN: Vec2 = Vec2::new(3.0, 0.0);

/// Fills `r` as a part without frames: its ground and stripes, which stay in place on the screen
/// so that they do not flicker while the view moves or zooms.
pub fn paint_hatched(painter: &Painter, r: Rect) {
    painter.rect_filled(r, 0.0, pal::NO_FRAMES);
    let seen = r.intersect(painter.clip_rect());
    if !seen.is_positive() {
        return;
    }
    let clipped = painter.with_clip_rect(seen);
    let stroke = Stroke::new(STRIPE_W, pal::NO_FRAMES_STRIPE);
    // x + y is the same all along a stripe
    let sum = |p: Pos2| ((p.x + p.y) / STRIPE_STEP).floor() as i32;
    for k in sum(seen.min)..=sum(seen.max) + 1 {
        let sum = k as f32 * STRIPE_STEP;
        let at = |y: f32| Pos2::new(sum - y, y);
        clipped.line_segment([at(seen.bottom() + 1.0), at(seen.top() - 1.0)], stroke);
    }
}

/// Hatches the areas `losses` of a channel over all its rows, which reach from `top` to `bottom`.
pub fn paint_losses(p: &Canvas<'_>, losses: &[LossArea], top: f32, bottom: f32) {
    for a in losses {
        let x = p.tl.left() + a.left..=p.tl.left() + a.right;
        paint_hatched(p.painter, Rect::from_x_y_ranges(x, top..=bottom));
    }
}

/// The lines at the borders of the areas `losses` of a channel over all its rows, from `top` to
/// `bottom`.
pub fn paint_loss_borders(p: &Canvas<'_>, losses: &[LossArea], top: f32, bottom: f32) {
    for l in losses {
        for x in l.lines.into_iter().flatten() {
            line(p, x, top, bottom);
        }
    }
}

/// A border line with its left edge at `x` px, from `top` to `bottom`.
fn line(p: &Canvas<'_>, x: f32, top: f32, bottom: f32) {
    let x = p.tl.left() + x;
    p.painter.rect_filled(
        Rect::from_x_y_ranges(x..=x + BORDER_PX, top..=bottom),
        0.0,
        pal::NO_FRAMES_BORDER,
    );
}

/// Paints the words of the areas `losses` in the channel row whose top is `top`, where they fit, on a
/// ground of their own: the outlines of the frames that were not recorded lie there too.
pub fn paint_loss_words(p: &Canvas<'_>, losses: &[LossArea], top: f32) {
    for loss in losses {
        let font = FontId::proportional(WORDS_SIZE);
        let galley = (p.painter).layout_no_wrap(LINK_LOST.to_owned(), font, pal::NO_FRAMES_TEXT);
        let Some(x) = loss.words_x(galley.size().x) else {
            continue;
        };
        let mid = top + CHANNEL_BOX_TOP + BOX_H / 2.0;
        let at = Pos2::new(p.tl.left() + x, mid - galley.size().y / 2.0);
        let ground = Rect::from_min_size(at, galley.size()).expand2(WORDS_MARGIN);
        p.painter.rect_filled(ground, 0.0, pal::NO_FRAMES);
        p.painter.galley(at, galley, pal::NO_FRAMES_TEXT);
    }
}
