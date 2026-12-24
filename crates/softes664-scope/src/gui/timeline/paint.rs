// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The painting of the timeline: frame boxes, slot markers with the
//! window of the allowed jitter, edge SNs, the
//! outlines of search matches, the axis, the markers with their handles, the scrollbar and the
//! channel caret.

use egui::{Align2, Color32, FontId, Painter, Pos2, Rect, Shape, Stroke, Vec2};
use scope_core::model::{Channel, Slot};
use scope_core::view::{ViewWindow, density, last_before_view, visible_range};

use super::ends::clear_of;
use super::{
    Area, BOX_H, BoxGeom, ChannelIndex, DENSE_PX_PER_FRAME, Look, RowIndex, box_geom, edge_label,
    frame_labels, outline_of, pick_label,
};
use crate::gui::axis;
use crate::gui::markers::Edge;
use crate::gui::palette as pal;

mod ends;

pub use ends::{dashed_border, paint_area_borders, paint_areas, paint_hatched};

/// Band of the allowed jitter after a slot in a VL row: top and bottom from the row top, px.
const BAND_TOP: f32 = 20.0;
const BAND_BOTTOM: f32 = 56.0;
/// Slot marker in a VL row: triangle half width, its top and tip from the row top, and the
/// bottom of the dashed line under it, px.
const SLOT_HALF_W: f32 = 5.0;
const SLOT_TOP: f32 = 6.0;
const SLOT_TIP: f32 = 15.0;
const SLOT_LINE_BOTTOM: f32 = 62.0;
/// Marker handle on the axis: half width and height of the downward triangle, px.
const HANDLE_HALF_W: f32 = 4.0;
const HANDLE_H: f32 = 7.0;
/// Side of the square around a marker handle that grabs it, px; its bottom is the axis bottom.
pub const HANDLE_HIT_PX: f32 = 12.0;

/// Draws the vertical scrollbar: the track `bar` with the thumb `(top, height)` px from its top.
pub fn paint_scrollbar(painter: &Painter, bar: Rect, (top, h): (f32, f32)) {
    let thumb = Rect::from_min_size(
        Pos2::new(bar.left(), bar.top() + top),
        Vec2::new(bar.width(), h),
    );
    painter.rect_filled(thumb, 3.0, pal::BORDER_STRONG);
}

/// Where the timeline is drawn and what it shows.
pub struct Canvas<'a> {
    pub painter: &'a Painter,
    /// The timeline area (right of the label column), clipped.
    pub tl: Rect,
    pub view: ViewWindow,
    pub mono: FontId,
    /// Width of one character of `mono`, px.
    pub char_px: f32,
}

impl Canvas<'_> {
    fn x(&self, t_ns: i64) -> f32 {
        self.tl.left() + self.view.x_of(t_ns, self.tl.width())
    }
}

/// Axis ticks and labels in `rect` (the axis strip right of the label column); the grid lines
/// over the rows are drawn by the caller. No label is cut off: they keep inside what
/// the painter shows and one character away from `text_end`, where the text of the label column
/// ends.
pub fn paint_axis(p: &Canvas<'_>, axis_rect: Rect, ax: &axis::Axis, text_end: f32) {
    p.painter.line_segment(
        [axis_rect.left_bottom(), axis_rect.right_bottom()],
        Stroke::new(1.0, pal::BORDER_STRONG),
    );
    let labels: Vec<_> = ax
        .ticks
        .iter()
        .map(|t| {
            let text = t.label.clone();
            p.painter
                .layout_no_wrap(text, p.mono.clone(), pal::TICK_LABEL)
        })
        .collect();
    let on_ticks: Vec<_> = ax
        .ticks
        .iter()
        .zip(&labels)
        .map(|(t, label)| (p.x(t.t_ns), label.size().x))
        .collect();
    let seen = p.painter.clip_rect();
    let room = (seen.left().max(text_end + p.char_px), seen.right());
    let places = axis::label_places(&on_ticks, room, p.char_px);
    for ((&(x, _), label), place) in on_ticks.iter().zip(labels).zip(places) {
        p.painter.line_segment(
            [
                Pos2::new(x, axis_rect.bottom() - 8.0),
                Pos2::new(x, axis_rect.bottom()),
            ],
            Stroke::new(1.0, pal::TICK),
        );
        if let Some(x) = place {
            let at = Pos2::new(x, axis_rect.top() + 4.0);
            let at = Align2::CENTER_TOP.anchor_size(at, label.size()).min;
            p.painter.galley(at, label, pal::TICK_LABEL);
        }
    }
}

/// Frames of one row, `box_top` px from the top of the screen.
pub fn paint_frames(
    p: &Canvas<'_>,
    ch: &Channel,
    ci: &ChannelIndex,
    row: &RowIndex,
    box_top: f32,
    channel_row: bool,
    selected: Option<u32>,
) {
    let w = p.tl.width();
    let r = visible_range(
        &row.starts,
        &row.ends,
        row.max_wire,
        p.view.v0_ns,
        p.view.span_ns,
    );
    if r.is_empty() {
        return;
    }
    let y = box_top..=box_top + BOX_H;
    if r.len() as f32 > w / DENSE_PX_PER_FRAME {
        for cell in density(&row.starts, r, p.view, w) {
            let look = row.look_of(cell.frames.clone());
            let dark = if look == Look::AtEnd {
                pal::AT_END_BAR
            } else {
                look.colours().1
            };
            let x = p.tl.left() + cell.col as f32;
            p.painter
                .rect_filled(Rect::from_x_y_ranges(x..=x + 1.0, y.clone()), 0.0, dark);
        }
        return;
    }
    let px_per_ns = w / p.view.span_ns as f32;
    for k in r {
        let i = row.frames[k] as usize;
        let f = &ch.frames[i];
        let look = ci.looks[i];
        let g = box_geom(p.x(f.t_ns), px_per_ns, f.wire_ns, f.captured);
        if g.end() < p.tl.left() {
            continue;
        }
        paint_box(p.painter, &g, look, box_top);
        if let Some(colour) = outline_of(f) {
            // a 1 px outline marks a frame that could not be parsed (its label is `?`) or one
            // sent by the capturing host
            p.painter.rect_stroke(
                Rect::from_x_y_ranges(g.pre.0..=g.end(), y.clone()),
                0.0,
                Stroke::new(1.0, colour),
                egui::StrokeKind::Inside,
            );
        }
        if selected == Some(row.frames[k]) {
            p.painter.rect_stroke(
                Rect::from_x_y_ranges(g.pre.0..=g.end(), y.clone()).expand(1.0),
                2.0,
                Stroke::new(2.0, pal::SELECTED),
                egui::StrokeKind::Outside,
            );
        }
        let labels = frame_labels(f, channel_row);
        if let Some(label) = pick_label(&labels, g.data.1 - g.data.0, p.char_px) {
            p.painter.text(
                Pos2::new(f32::midpoint(g.data.0, g.data.1), box_top + BOX_H / 2.0),
                Align2::CENTER_CENTER,
                label,
                p.mono.clone(),
                look.colours().2,
            );
        }
    }
}

/// The parts `g` of a frame's box of look `look`, its top at `box_top`; one at an end of the
/// capture with its dashed border.
fn paint_box(painter: &Painter, g: &BoxGeom, look: Look, box_top: f32) {
    let y = box_top..=box_top + BOX_H;
    let (light, dark, _) = look.colours();
    let part = |a: (f32, f32), c| {
        if a.1 > a.0 {
            painter.rect_filled(Rect::from_x_y_ranges(a.0..=a.1, y.clone()), 0.0, c);
        }
    };
    part(g.pre, light);
    part(g.data, dark);
    part(g.fcs, light);
    let at_end = look == Look::AtEnd;
    if at_end {
        ends::paint_dashed(painter, g, box_top);
    }
    if let Some((x0, x1)) = g.ifg {
        let s = Stroke::new(1.0, if at_end { pal::AT_END_BORDER } else { light });
        let (t, b) = (box_top + 0.5, box_top + BOX_H - 0.5);
        let path = [
            Pos2::new(x0, t),
            Pos2::new(x1 - 0.5, t),
            Pos2::new(x1 - 0.5, b),
            Pos2::new(x0, b),
        ];
        painter.extend(Shape::dashed_line(&path, s, 3.0, 2.0));
    }
}

/// A 1 px outline just outside the box of each frame of `frames` (indices into `ch.frames`),
/// `box_top` px from the top of the screen: the search matches. Painted before the boxes, so
/// a frame's own outline and the selection ring stay on top.
pub fn paint_match_frames(
    p: &Canvas<'_>,
    ch: &Channel,
    frames: impl Iterator<Item = u32>,
    box_top: f32,
) {
    let px_per_ns = p.tl.width() / p.view.span_ns as f32;
    let stroke = Stroke::new(1.0, pal::SEARCH_OUTLINE);
    for i in frames {
        let Some(f) = ch.frames.get(i as usize) else {
            continue;
        };
        let g = box_geom(p.x(f.t_ns), px_per_ns, f.wire_ns, f.captured);
        p.painter.rect_stroke(
            Rect::from_x_y_ranges(g.pre.0..=g.end(), box_top..=box_top + BOX_H),
            0.0,
            stroke,
            egui::StrokeKind::Outside,
        );
    }
}

/// A 1 px outline around the marker of the slot at `t_ns` in a VL row whose top is `top` px:
/// a search match on an empty slot.
pub fn paint_match_slot(p: &Canvas<'_>, t_ns: i64, top: f32) {
    let x = p.x(t_ns);
    p.painter.rect_stroke(
        Rect::from_x_y_ranges(
            x - SLOT_HALF_W - 1.0..=x + SLOT_HALF_W + 1.0,
            top + SLOT_TOP - 1.0..=top + SLOT_TIP + 1.0,
        ),
        0.0,
        Stroke::new(1.0, pal::SEARCH_OUTLINE),
        egui::StrokeKind::Outside,
    );
}

/// Slot markers and the windows of the allowed jitter of a VL row whose top is `top` px; the
/// windows end at the channel's `areas`, where no frame is to be judged by them.
pub fn paint_slots(
    p: &Canvas<'_>,
    ch: &Channel,
    ci: &ChannelIndex,
    areas: &[Area],
    vl: usize,
    top: f32,
) {
    let slots = &ch.vls[vl].slots;
    let allowed = ci.allowed_ns.unwrap_or(0);
    let end = p.view.v0_ns + p.view.span_ns;
    let lo = slots.partition_point(|s| s.t_ns + allowed < p.view.v0_ns);
    let hi = slots.partition_point(|s| s.t_ns <= end);
    if lo >= hi {
        return;
    }
    let band_px = p.view.x_of(p.view.v0_ns + allowed, p.tl.width());
    // the bands first, markers over them
    if band_px >= 1.0 {
        let clear = clear_of(areas, p.tl.width());
        let (from, to) = (p.tl.left() + clear.start, p.tl.left() + clear.end);
        let mut last = f32::NEG_INFINITY;
        for s in slots[lo..hi].iter().filter(|s| !s.outside) {
            let x = p.x(s.t_ns);
            if x < last + 1.0 {
                continue;
            }
            last = x;
            let (x0, x1) = (x.max(from), (x + band_px).min(to));
            if x0 >= x1 {
                continue;
            }
            p.painter.rect_filled(
                Rect::from_x_y_ranges(x0..=x1, top + BAND_TOP..=top + BAND_BOTTOM),
                0.0,
                pal::JITTER_BAND,
            );
        }
    }
    for (x, missing) in slot_marks(&slots[lo..hi], |t| p.x(t)) {
        let c = if missing {
            pal::SLOT_MISSING
        } else {
            pal::SLOT
        };
        p.painter.add(Shape::convex_polygon(
            vec![
                Pos2::new(x - SLOT_HALF_W, top + SLOT_TOP),
                Pos2::new(x + SLOT_HALF_W, top + SLOT_TOP),
                Pos2::new(x, top + SLOT_TIP),
            ],
            c,
            Stroke::NONE,
        ));
        p.painter.extend(Shape::dashed_line(
            &[
                Pos2::new(x, top + SLOT_TIP),
                Pos2::new(x, top + SLOT_LINE_BOTTOM),
            ],
            Stroke::new(1.0, c),
            3.0,
            3.0,
        ));
    }
}

/// Slot markers to draw for `slots` (in time order) at `x(t_ns)` px: one per pixel column, the
/// column's first slot, missing (`true`) when any slot of the column is missing (then at the
/// first missing slot). The count is bounded by the columns spanned, not by the slots.
pub(super) fn slot_marks(slots: &[Slot], x: impl Fn(i64) -> f32) -> Vec<(f32, bool)> {
    let mut out: Vec<(f32, bool)> = Vec::new();
    let mut col = f32::NAN;
    for s in slots.iter().filter(|s| !s.outside) {
        let xs = x(s.t_ns);
        let missing = s.frame.is_none();
        let c = xs.floor();
        #[expect(
            clippy::float_cmp,
            reason = "both sides are floor() of pixel positions, equal exactly when in one column"
        )]
        if c == col {
            if let Some(last) = out.last_mut()
                && missing
                && !last.1
            {
                *last = (xs, true);
            }
            continue;
        }
        col = c;
        out.push((xs, missing));
    }
    out
}

/// The SN of the last frame before the view at the left edge of a VL row.
pub fn paint_edge_sn(p: &Canvas<'_>, ch: &Channel, row: &RowIndex, box_top: f32) {
    let Some(k) = last_before_view(&row.starts, &row.ends, p.view.v0_ns) else {
        return;
    };
    let f = &ch.frames[row.frames[k] as usize];
    let mid = box_top + BOX_H / 2.0;
    let x = p.tl.left() + 4.0;
    let galley = p
        .painter
        .layout_no_wrap(edge_label(f.sn), p.mono.clone(), pal::TEXT_DIM);
    let bg = Rect::from_min_size(
        Pos2::new(x - 2.0, mid - galley.size().y / 2.0 - 2.0),
        Vec2::new(galley.size().x + 14.0, galley.size().y + 4.0),
    );
    p.painter.rect_filled(bg, 3.0, pal::BG);
    p.painter.add(Shape::convex_polygon(
        vec![
            Pos2::new(x, mid),
            Pos2::new(x + 5.0, mid - 4.0),
            Pos2::new(x + 5.0, mid + 4.0),
        ],
        pal::TEXT_DIM,
        Stroke::NONE,
    ));
    p.painter.galley(
        Pos2::new(x + 9.0, mid - galley.size().y / 2.0),
        galley,
        pal::TEXT_DIM,
    );
}

/// Expand caret of a channel row: pointing right when closed, down when open.
pub fn paint_caret(painter: &Painter, centre: Pos2, open: bool) {
    let pts = if open {
        vec![
            centre + Vec2::new(-4.5, -2.5),
            centre + Vec2::new(4.5, -2.5),
            centre + Vec2::new(0.0, 3.5),
        ]
    } else {
        vec![
            centre + Vec2::new(-2.5, -4.5),
            centre + Vec2::new(3.5, 0.0),
            centre + Vec2::new(-2.5, 4.5),
        ]
    };
    painter.add(Shape::convex_polygon(pts, pal::TEXT_DIM, Stroke::NONE));
}

/// A marker line at `t_ns` from `top` to `bottom`, across all rows: M1 solid, M2 dashed, 2 px;
/// nothing when `t_ns` is out of the view.
pub fn paint_marker(
    p: &Canvas<'_>,
    t_ns: i64,
    top: f32,
    bottom: f32,
    colour: Color32,
    dashed: bool,
) {
    if t_ns < p.view.v0_ns || t_ns > p.view.v0_ns + p.view.span_ns {
        return;
    }
    let x = p.x(t_ns);
    let ends = [Pos2::new(x, top), Pos2::new(x, bottom)];
    let stroke = Stroke::new(2.0, colour);
    if dashed {
        p.painter
            .extend(Shape::dashed_line(&ends, stroke, 6.0, 4.0));
    } else {
        p.painter.line_segment(ends, stroke);
    }
}

/// Gap between a marker line and the tip of its edge sign, px: clear of a selected frame's
/// outline.
const EDGE_GAP: f32 = 6.0;
/// Length of an edge sign along the axis, px.
const EDGE_LEN: f32 = 8.0;
/// Half the height of an edge sign, px.
const EDGE_HALF_H: f32 = 5.0;

/// The sign of a marker on a frame edge, in the row whose middle is at `y`: a triangle in
/// `colour` beside the line, its tip towards the frame (left of the line pointing right on a
/// start, right of it pointing left on an end); nothing when `t_ns` is out of the view.
pub fn paint_marker_edge(p: &Canvas<'_>, t_ns: i64, y: f32, edge: Edge, colour: Color32) {
    if t_ns < p.view.v0_ns || t_ns > p.view.v0_ns + p.view.span_ns {
        return;
    }
    let side = match edge {
        Edge::Start => -1.0,
        Edge::End => 1.0,
    };
    let x = p.x(t_ns);
    let tip = x + side * EDGE_GAP;
    let base = tip + side * EDGE_LEN;
    p.painter.add(Shape::convex_polygon(
        vec![
            Pos2::new(tip, y),
            Pos2::new(base, y - EDGE_HALF_H),
            Pos2::new(base, y + EDGE_HALF_H),
        ],
        colour,
        Stroke::NONE,
    ));
}

/// A marker's handle: a downward triangle in `colour` with its tip on the bottom of the axis
/// `axis_rect` at `t_ns`; nothing when `t_ns` is out of the view.
pub fn paint_marker_handle(p: &Canvas<'_>, axis_rect: Rect, t_ns: i64, colour: Color32) {
    if t_ns < p.view.v0_ns || t_ns > p.view.v0_ns + p.view.span_ns {
        return;
    }
    let x = p.x(t_ns);
    let b = axis_rect.bottom();
    p.painter.add(Shape::convex_polygon(
        vec![
            Pos2::new(x - HANDLE_HALF_W, b - HANDLE_H),
            Pos2::new(x + HANDLE_HALF_W, b - HANDLE_H),
            Pos2::new(x, b),
        ],
        colour,
        Stroke::NONE,
    ));
}
