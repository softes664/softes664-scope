// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The painting of the ends of a capture: the hatched area of a network without frames, its
//! words, and the dashed border of a frame beside it.

use egui::{FontId, Mesh, Painter, Pos2, Rect, Shape, Stroke};
use scope_core::model::Net;

use super::super::ends::{Area, BORDER_PX, dashes, words};
use super::super::{BOX_H, BoxGeom, CHANNEL_BOX_TOP};
use super::Canvas;
use crate::gui::palette as pal;

/// Distance of two stripes along a row and their width, px; they rise at 45 degrees.
const STRIPE_STEP: f32 = 12.75;
const STRIPE_W: f32 = 2.0;
/// A box narrower than this has no room for a border: its dashes go across all of it.
const MIN_BORDER_PX: f32 = 5.0;
/// Size of the words, as that of the legend.
const WORDS_SIZE: f32 = 12.0;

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

/// Hatches the `areas` of a channel over all its rows, which reach from `top` to `bottom`.
pub fn paint_areas(p: &Canvas<'_>, areas: &[Area], top: f32, bottom: f32) {
    for a in areas {
        let x = p.tl.left() + a.left..=p.tl.left() + a.right;
        paint_hatched(p.painter, Rect::from_x_y_ranges(x, top..=bottom));
    }
}

/// The line at the border of each of the `areas` of a channel of network `net` over all its rows,
/// from `top` to `bottom`, and in the channel's own row at the top the words where they fit.
pub fn paint_area_borders(p: &Canvas<'_>, net: Net, areas: &[Area], top: f32, bottom: f32) {
    let left = p.tl.left();
    for a in areas {
        if let Some(x) = a.line {
            let x = left + x;
            p.painter.rect_filled(
                Rect::from_x_y_ranges(x..=x + BORDER_PX, top..=bottom),
                0.0,
                pal::NO_FRAMES_BORDER,
            );
        }
        let galley = p.painter.layout_no_wrap(
            words(net, a.end),
            FontId::proportional(WORDS_SIZE),
            pal::NO_FRAMES_TEXT,
        );
        if let Some(x) = a.words_x(galley.size().x) {
            let mid = top + CHANNEL_BOX_TOP + BOX_H / 2.0;
            let at = Pos2::new(left + x, mid - galley.size().y / 2.0);
            p.painter.galley(at, galley, pal::NO_FRAMES_TEXT);
        }
    }
}

/// The dashed border of a frame at an end of the capture, around its parts `g` without the IFG,
/// which has its own; `top` is that of the box.
pub(super) fn paint_dashed(painter: &Painter, g: &BoxGeom, top: f32) {
    let r = Rect::from_x_y_ranges(g.pre.0..=g.fcs.1, top..=top + BOX_H);
    if r.width() < MIN_BORDER_PX {
        painter.add(bars(r));
        return;
    }
    dashed_border(painter, r);
}

/// A dashed border 1 px wide inside `r`, in the colour of a frame at an end of the capture. Only
/// the dashes in view are made: far zoomed in, a frame is much wider than the screen.
pub fn dashed_border(painter: &Painter, r: Rect) {
    let seen = painter.clip_rect();
    let mut mesh = Mesh::default();
    let mut add = |x, y| mesh.add_colored_rect(Rect::from_x_y_ranges(x, y), pal::AT_END_BORDER);
    // opposite sides alike, each from its own corner
    for (x0, x1) in dashes((r.left(), r.right()), (seen.left(), seen.right())) {
        add(x0..=x1, r.top()..=r.top() + 1.0);
        add(x0..=x1, r.bottom() - 1.0..=r.bottom());
    }
    for (y0, y1) in dashes((r.top(), r.bottom()), (seen.top(), seen.bottom())) {
        add(r.left()..=r.left() + 1.0, y0..=y1);
        add(r.right() - 1.0..=r.right(), y0..=y1);
    }
    painter.add(Shape::mesh(mesh));
}

/// Dashes over the whole width of the narrow box `r`, one under the other.
fn bars(r: Rect) -> Shape {
    let mut mesh = Mesh::default();
    // many such boxes are in view at once
    mesh.reserve_vertices(40);
    mesh.reserve_triangles(20);
    for (y0, y1) in dashes((r.top(), r.bottom()), (r.top(), r.bottom())) {
        let dash = Rect::from_x_y_ranges(r.x_range(), y0..=y1);
        mesh.add_colored_rect(dash, pal::AT_END_BORDER);
    }
    Shape::mesh(mesh)
}
