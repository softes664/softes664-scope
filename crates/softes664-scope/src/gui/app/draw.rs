// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The timeline area of the viewer: its rows, labels, markers and axis, the scrollbar, and the
//! gestures, clicks and marker drags on it.

use egui::{Align2, CornerRadius, FontId, Painter, Pos2, Rect, Sense, Stroke};
use scope_core::frame::{fmt_vl, net_name};
use scope_core::model::Run;
use scope_core::query::Target;
use scope_core::view::ViewWindow;

use super::{App, Doc, RIGHT_MARGIN};
use crate::gui::axis;
use crate::gui::markers::{self, Which};
use crate::gui::palette as pal;
use crate::gui::timeline::{self as tl, Canvas, Click, LossArea, RowKind, RowLayout};

/// Gap between the timeline and the vertical scrollbar, px.
const SCROLLBAR_GAP: f32 = 2.0;
/// Width of the vertical scrollbar, px (in the right margin).
const SCROLLBAR_W: f32 = 6.0;
/// A drag that starts this close to a marker line grabs the marker, px.
const LINE_GRAB_PX: f32 = 4.0;
/// The pointer this close to the area of a lost link shows its text, px.
const LOSS_HOVER_PX: f32 = 3.0;

impl App {
    pub(super) fn timeline(&mut self, ui: &mut egui::Ui) {
        if self.doc.is_none() {
            return;
        }
        let (rect, resp) = ui.allocate_exact_size(ui.available_size(), Sense::click_and_drag());
        let g = TimelineGeom::new(rect);
        self.tl_geom = Some(g);
        self.take_rows_height(g.rows_rect.height());
        // the user's gestures first: one of them cancels the tween before it moves the view
        let (rows_top, hovered_row) = self.handle_input(ui, &resp, &g);
        if self.advance_tween(self.now) {
            ui.ctx().request_repaint();
        }
        self.drag_marker(ui, &resp, &g, rows_top);
        let Some(doc) = &self.doc else { return };
        let TimelineGeom {
            tl_left,
            tl_right,
            axis_rect,
            rows_rect,
            tl_rect,
            bar_rect,
            width,
        } = g;
        let rows = self.row_layout();
        let content = tl::content_height(&rows);

        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, CornerRadius::ZERO, pal::BG);
        let mono = FontId::monospace(11.0);
        let char_px = painter
            .layout_no_wrap("0".to_owned(), mono.clone(), pal::TEXT)
            .size()
            .x;

        // rows: grounds and labels in the label column, contents in the timeline
        let rows_painter = painter.with_clip_rect(rows_rect);
        let tl_painter = painter.with_clip_rect(tl_rect);
        let canvas = Canvas {
            painter: &tl_painter,
            tl: tl_rect,
            view: self.view,
            mono: mono.clone(),
            char_px,
        };
        let ax = axis::axis(self.view.v0_ns, self.view.span_ns, width);
        // grid under the rows
        for t in &ax.ticks {
            let x = tl_left + self.view.x_of(t.t_ns, width);
            tl_painter.line_segment(
                [Pos2::new(x, tl_rect.top()), Pos2::new(x, tl_rect.bottom())],
                Stroke::new(1.0, pal::GRID),
            );
        }
        let losses = losses_in(doc, self.view, width);
        paint_grounds(&rows_painter, &canvas, &losses, &rows, rows_top);
        let paint = RowsPaint {
            doc,
            painter: &rows_painter,
            canvas: &canvas,
            matches: self.visible_matches(doc),
            marked: doc.reasons.marked_slot(&doc.run, &doc.results),
            losses: &losses,
        };
        for row in &rows {
            let top = rows_top + row.top;
            let r = Rect::from_x_y_ranges(rect.left()..=tl_right, top..=top + row.height);
            if !r.intersects(rows_rect) {
                continue;
            }
            let hovered = hovered_row == Some(row.kind);
            self.paint_row(&paint, row.kind, r, hovered);
        }

        if let Some(thumb) = tl::thumb(self.scroll_y, content, rows_rect.height()) {
            tl::paint_scrollbar(&painter, bar_rect, thumb);
        }

        // axis above the rows, with the base time (or what time 0 is) in the label column
        let axis_painter = painter.with_clip_rect(Rect::from_x_y_ranges(
            tl_left - 40.0..=tl_right + RIGHT_MARGIN,
            axis_rect.y_range(),
        ));
        let axis_canvas = Canvas {
            painter: &axis_painter,
            mono: canvas.mono.clone(),
            ..canvas
        };
        let base = painter.text(
            Pos2::new(rect.left() + 6.0, axis_rect.bottom() - 4.0),
            Align2::LEFT_BOTTOM,
            ax.base_label(tl::ORIGIN),
            mono,
            pal::TEXT_DIM,
        );
        tl::paint_axis(&axis_canvas, axis_rect, &ax, base.right());
        self.paint_markers(&canvas, &axis_canvas, axis_rect);
        self.paint_marker_edges(doc, &canvas, &rows, rows_top);

        let over = resp.hover_pos().filter(|p| tl_rect.contains(*p));
        let lost = over.and_then(|p| {
            let row = tl::row_at(&rows, p.y - rows_top)?;
            loss_text(doc, &losses, row, p.x - tl_left)
        });
        if let Some(text) = lost {
            resp.on_hover_text_at_pointer(text);
        }
    }

    /// The marker lines over all rows of `canvas` (M1 solid, M2 dashed) and their handles on
    /// the axis `axis_rect` of `axis_canvas`.
    fn paint_markers(&self, canvas: &Canvas, axis_canvas: &Canvas, axis_rect: Rect) {
        for (which, colour, dashed) in [
            (Which::M1, pal::MARKER_M1, false),
            (Which::M2, pal::MARKER_M2, true),
        ] {
            if let (Some(t), _) = self.markers.get(which) {
                let (top, bottom) = (canvas.tl.top(), canvas.tl.bottom());
                tl::paint_marker(canvas, t, top, bottom, colour, dashed);
                tl::paint_marker_handle(axis_canvas, axis_rect, t, colour);
            }
        }
    }

    /// The edge signs of the markers: in each row of `rows` (laid out from `rows_top`) whose
    /// frame start or FCS end a marker is on, a triangle in the marker's colour.
    fn paint_marker_edges(&self, doc: &Doc, canvas: &Canvas, rows: &[RowLayout], rows_top: f32) {
        for (which, colour) in [(Which::M1, pal::MARKER_M1), (Which::M2, pal::MARKER_M2)] {
            let (Some(t), _) = self.markers.get(which) else {
                continue;
            };
            for row in rows {
                let y = rows_top + row.top + row.height / 2.0;
                if !canvas.tl.y_range().contains(y) {
                    continue;
                }
                if let Some(edge) = markers::edge_at(&doc.run, &doc.index, row.kind, t) {
                    tl::paint_marker_edge(canvas, t, y, edge, colour);
                }
            }
        }
    }

    /// The marker a drag from `p` grabs, with the row it then snaps in: on a marker's handle
    /// (the marker's own row), or within [`LINE_GRAB_PX`] of its line in the rows (the row at
    /// `p`); `None` anywhere else.
    fn grab(
        &self,
        p: Pos2,
        g: &TimelineGeom,
        rows: &[RowLayout],
        rows_top: f32,
    ) -> Option<(Which, Option<RowKind>)> {
        let x = p.x - g.tl_left;
        let axis = g.axis_rect;
        let on_handles = axis.x_range().contains(p.x)
            && p.y <= axis.bottom()
            && p.y >= axis.bottom() - tl::HANDLE_HIT_PX;
        if on_handles {
            let w = markers::grab(
                &self.markers,
                self.view,
                g.width,
                x,
                tl::HANDLE_HIT_PX / 2.0,
            )?;
            return Some((w, self.markers.get(w).1));
        }
        if g.tl_rect.contains(p) {
            let w = markers::grab(&self.markers, self.view, g.width, x, LINE_GRAB_PX)?;
            return Some((w, tl::row_at(rows, p.y - rows_top)));
        }
        None
    }

    /// Drags a marker by its line or its handle: a drag that starts on one grabs it, and while
    /// it lasts the marker goes where [`markers::place`] puts it for the pointer, in the row of
    /// the grab. The cursor shows `ResizeHorizontal` over a grabbable marker and while dragging.
    fn drag_marker(
        &mut self,
        ui: &egui::Ui,
        resp: &egui::Response,
        g: &TimelineGeom,
        rows_top: f32,
    ) {
        let rows = self.row_layout();
        if resp.drag_started() {
            self.drag = ui
                .input(|i| i.pointer.press_origin())
                .and_then(|p| self.grab(p, g, &rows, rows_top));
        }
        if let (Some((which, row)), Some(doc)) = (self.drag, &self.doc)
            && resp.dragged()
            && let Some(p) = resp.interact_pointer_pos()
        {
            let pointer_ns = self
                .view
                .t_of((p.x - g.tl_left).clamp(0.0, g.width), g.width);
            let placed = markers::place(
                &doc.run, &doc.index, row, &self.open, self.view, g.width, pointer_ns,
            );
            self.markers.set_placed(which, placed, row);
        }
        if resp.drag_stopped() {
            self.drag = None;
        }
        let over = resp
            .hover_pos()
            .is_some_and(|p| self.grab(p, g, &rows, rows_top).is_some());
        if self.drag.is_some() || over {
            ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
        }
    }

    /// Paints the row of `kind` in `r` (label column included) on its ground
    /// ([`paint_grounds`]): its label (`hovered` when the pointer is over it)
    /// with `p.painter`, its slots, the outlines of the frames that are not there, search matches and
    /// frames on `p.canvas`.
    fn paint_row(&self, p: &RowsPaint, kind: RowKind, r: Rect, hovered: bool) {
        let (doc, rows_painter, canvas) = (p.doc, p.painter, p.canvas);
        let label = Rect::from_x_y_ranges(r.left()..=canvas.tl.left(), r.y_range());
        let top = r.top();
        let sel_in = |c: usize| self.selected.filter(|s| s.0 == c).map(|s| s.1);
        let silhouettes = |rows| tl::silhouettes(rows, canvas.view, canvas.tl.width());
        match kind {
            RowKind::Channel(c) => {
                let ch = &doc.run.channels[c];
                let ci = &doc.index.channels[c];
                let open = self.open.get(c).copied().unwrap_or(false);
                paint_row_label(rows_painter, &doc.run, kind, label, open, hovered);
                let empty = silhouettes(&ci.empty);
                tl::paint_silhouettes(canvas, &empty, false, top + tl::CHANNEL_BOX_TOP);
                paint_matches(doc, canvas, p, kind, top);
                tl::paint_frames(
                    canvas,
                    ch,
                    ci,
                    &ci.all,
                    top + tl::CHANNEL_BOX_TOP,
                    true,
                    sel_in(c),
                );
                // over the frames: in a long view one of them may have the place of a missed one
                tl::paint_silhouettes(canvas, &empty, true, top + tl::CHANNEL_BOX_TOP);
                tl::paint_loss_words(canvas, &p.losses[c], top);
            }
            RowKind::Vl(c, v) => {
                let ch = &doc.run.channels[c];
                let ci = &doc.index.channels[c];
                paint_row_label(rows_painter, &doc.run, kind, label, false, false);
                tl::paint_slots(canvas, ci.slots(v), top);
                let empty = silhouettes(ci.empty.get(v..=v).unwrap_or_default());
                tl::paint_silhouettes(canvas, &empty, false, top + tl::VL_BOX_TOP);
                paint_matches(doc, canvas, p, kind, top);
                tl::paint_frames(
                    canvas,
                    ch,
                    ci,
                    &ci.vls[v],
                    top + tl::VL_BOX_TOP,
                    false,
                    sel_in(c),
                );
                tl::paint_silhouettes(canvas, &empty, true, top + tl::VL_BOX_TOP);
                tl::paint_edge_sn(canvas, ch, &ci.vls[v], top + tl::VL_BOX_TOP);
            }
        }
    }

    /// The search matches that may show in the view, while the bar is open: those starting in
    /// `[v0 − max wire time, v0 + span]`, by binary search in the sorted matches.
    fn visible_matches<'a>(&'a self, doc: &Doc) -> &'a [Target] {
        if !self.search.open {
            return &[];
        }
        let targets = &self.search.targets;
        let max_wire = doc
            .index
            .channels
            .iter()
            .map(|c| c.all.max_wire)
            .max()
            .unwrap_or(0);
        let from = self.view.v0_ns.saturating_sub(max_wire);
        let to = self.view.v0_ns.saturating_add(self.view.span_ns);
        let lo = targets.partition_point(|t| t.t_ns() < from);
        let hi = targets.partition_point(|t| t.t_ns() <= to);
        &targets[lo..hi.max(lo)]
    }

    /// The vertical scrollbar right of the rows: dragging the thumb sets `scroll_y`, a click on
    /// the track outside the thumb pages one view up or down. `scroll_y` stays the only scroll
    /// state; the thumb is drawn from it.
    fn scrollbar(scroll_y: &mut f32, ui: &egui::Ui, bar: Rect, rows: Rect, content: f32) {
        let view_h = rows.height();
        let Some((top, h)) = tl::thumb(*scroll_y, content, view_h) else {
            return;
        };
        let resp = ui.interact(
            bar,
            ui.scope_id().with("timeline_scrollbar"),
            Sense::click_and_drag(),
        );
        if resp.dragged() {
            *scroll_y = tl::scroll_for_drag(top + resp.drag_delta().y, content, view_h);
        } else if resp.clicked()
            && let Some(p) = resp.interact_pointer_pos()
        {
            match tl::track_click(p.y - rows.top(), (top, h)) {
                tl::TrackClick::Above => *scroll_y -= view_h,
                tl::TrackClick::Below => *scroll_y += view_h,
                tl::TrackClick::OnThumb => {}
            }
        }
    }

    /// Gestures and clicks on the timeline: pinch and ⌘- or Ctrl-wheel zoom at the pointer,
    /// sideways swipe or shift-wheel pans, vertical scroll moves the rows; a click on a channel
    /// label opens or closes its VL rows, on a frame box selects the frame; a click elsewhere
    /// does nothing. Returns the top of the rows (scrolled) and the row whose label the pointer
    /// is over.
    fn handle_input(
        &mut self,
        ui: &egui::Ui,
        resp: &egui::Response,
        g: &TimelineGeom,
    ) -> (f32, Option<RowKind>) {
        let Some(bounds) = self.doc.as_ref().map(|d| d.index.bounds) else {
            return (g.rows_rect.top(), None);
        };
        let (tl_left, width, rows_rect) = (g.tl_left, g.width, g.rows_rect);
        let rows = self.row_layout();
        let content = tl::content_height(&rows);

        if resp.hovered() {
            let (zoom, scroll, pointer) = ui.input(|i| {
                (
                    i.zoom_delta(),
                    i.smooth_scroll_delta(),
                    i.pointer.hover_pos(),
                )
            });
            let px = pointer.map_or(width / 2.0, |p| (p.x - tl_left).clamp(0.0, width));
            #[expect(
                clippy::float_cmp,
                reason = "egui reports exactly 1.0 when there is no zoom"
            )]
            if zoom != 1.0 {
                self.set_view(self.view.zoom_at(px, width, zoom, bounds));
            }
            if scroll.x != 0.0 {
                self.set_view(self.view.pan(scroll.x, width, bounds));
            }
            if scroll.y != 0.0 {
                let max = (content - rows_rect.height()).max(0.0);
                self.scroll_y = (self.scroll_y - scroll.y).clamp(0.0, max);
            }
        }
        Self::scrollbar(&mut self.scroll_y, ui, g.bar_rect, rows_rect, content);
        self.scroll_y = self
            .scroll_y
            .clamp(0.0, (content - rows_rect.height()).max(0.0));
        let rows_top = rows_rect.top() - self.scroll_y;

        let pointer = resp.hover_pos();
        let hovered_row = pointer
            .filter(|p| p.x < tl_left && rows_rect.contains(*p))
            .and_then(|p| tl::row_at(&rows, p.y - rows_top));
        if let Some(RowKind::Channel(_)) = hovered_row {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        if resp.clicked()
            && let Some(p) = pointer.filter(|p| rows_rect.contains(*p))
            && let Some(doc) = &self.doc
        {
            let click = tl::click_target(
                &doc.run,
                &doc.index,
                &rows,
                self.view,
                width,
                p.x - tl_left,
                p.y - rows_top,
            );
            match click {
                Click::Toggle(c) => {
                    if let Some(o) = self.open.get_mut(c) {
                        *o = !*o;
                    }
                }
                Click::Select(c, f) => self.select_frame(c, f),
                Click::Nothing => {}
            }
        }
        (rows_top, hovered_row)
    }
}

/// Outlines of the search matches of `p` in the row of `kind` whose top is `top` px: the matched
/// frames drawn in it, and in a VL row the slot of the marked fault.
fn paint_matches(doc: &Doc, canvas: &Canvas, p: &RowsPaint, kind: RowKind, top: f32) {
    let matches = p.matches;
    let frames_of = |c: usize| {
        matches.iter().filter_map(move |t| match *t {
            Target::Frame { channel, frame, .. } if channel == c => Some(frame),
            _ => None,
        })
    };
    match kind {
        RowKind::Channel(c) => {
            let ch = &doc.run.channels[c];
            tl::paint_match_frames(canvas, ch, frames_of(c), top + tl::CHANNEL_BOX_TOP);
        }
        RowKind::Vl(c, v) => {
            let ch = &doc.run.channels[c];
            let row = &doc.index.channels[c].vls[v];
            let in_row = frames_of(c).filter(|f| row.frames.binary_search(f).is_ok());
            tl::paint_match_frames(canvas, ch, in_row, top + tl::VL_BOX_TOP);
            for t in matches.iter().chain(&p.marked) {
                if let Target::Slot {
                    channel,
                    vl_row,
                    t_ns,
                    ..
                } = *t
                    && channel == c
                    && usize::from(vl_row) == v
                {
                    tl::paint_match_slot(canvas, t_ns, top);
                }
            }
        }
    }
}

/// The grounds of `rows`, laid out from `rows_top`: that of each channel row and the line under
/// each row with `painter` (label column included), and on `canvas` the areas `losses` of the lost
/// link of each channel, over all its rows.
fn paint_grounds(
    painter: &Painter,
    canvas: &Canvas,
    losses: &[Vec<LossArea>],
    rows: &[RowLayout],
    rows_top: f32,
) {
    let x = painter.clip_rect().left()..=canvas.tl.right();
    for (c, losses) in losses.iter().enumerate() {
        let of_channel = |r: &&RowLayout| match r.kind {
            RowKind::Channel(i) | RowKind::Vl(i, _) => i == c,
        };
        let own: Vec<_> = rows.iter().filter(of_channel).collect();
        let (Some(first), Some(last)) = (own.first(), own.last()) else {
            continue;
        };
        let (top, bottom) = (rows_top + first.top, rows_top + last.top + last.height);
        painter.rect_filled(
            Rect::from_x_y_ranges(x.clone(), top..=top + first.height),
            0.0,
            pal::CHANNEL_ROW,
        );
        tl::paint_losses(canvas, losses, top, bottom);
        for r in own {
            let y = rows_top + r.top + r.height - 0.5;
            if painter.clip_rect().y_range().expand(1.0).contains(y) {
                painter.hline(x.clone(), y, Stroke::new(1.0, pal::ROW_LINE));
            }
        }
        tl::paint_loss_borders(canvas, losses, top, bottom);
    }
}

/// Where the link of each channel of `doc` was lost, in a `view` drawn `width` px wide.
fn losses_in(doc: &Doc, view: ViewWindow, width: f32) -> Vec<Vec<LossArea>> {
    let index = &doc.index;
    let areas = |losses: &Vec<_>| tl::loss_areas(losses, index.bounds, view, width);
    index.channels.iter().map(|c| areas(&c.losses)).collect()
}

/// The text for the pointer at `x_px` from the timeline's left edge in the row `row`: that of the lost
/// link there.
fn loss_text(doc: &Doc, losses: &[Vec<LossArea>], row: RowKind, x_px: f32) -> Option<String> {
    let (RowKind::Channel(c) | RowKind::Vl(c, _)) = row;
    let near = LOSS_HOVER_PX;
    let on = |a: &&LossArea| (a.left - near..=a.right + near).contains(&x_px);
    let area = losses[c].iter().find(on)?;
    Some(area.hover_text(doc.run.channels[c].net))
}

/// What [`App::paint_row`] paints with in one pass: the run, the painter of the rows (label
/// column included), the timeline's canvas, the search matches that may show in it, the slot of the
/// marked fault and per channel its lost links in view.
struct RowsPaint<'a> {
    doc: &'a Doc,
    painter: &'a Painter,
    canvas: &'a Canvas<'a>,
    matches: &'a [Target],
    marked: Option<Target>,
    losses: &'a [Vec<LossArea>],
}

/// Regions of the timeline area.
#[derive(Debug, Clone, Copy)]
pub(super) struct TimelineGeom {
    /// Left edge of the timeline (right of the label column).
    pub(super) tl_left: f32,
    tl_right: f32,
    axis_rect: Rect,
    /// The rows, label column included.
    pub(super) rows_rect: Rect,
    /// The rows right of the label column.
    pub(super) tl_rect: Rect,
    /// The vertical scrollbar, in the right margin beside the rows.
    bar_rect: Rect,
    pub(super) width: f32,
}

impl TimelineGeom {
    fn new(rect: Rect) -> Self {
        let tl_left = rect.left() + tl::LABEL_COL_PX;
        let tl_right = (rect.right() - RIGHT_MARGIN).max(tl_left + 1.0);
        let axis_rect =
            Rect::from_x_y_ranges(tl_left..=tl_right, rect.top()..=rect.top() + tl::AXIS_H);
        let rows_rect =
            Rect::from_x_y_ranges(rect.left()..=tl_right, axis_rect.bottom()..=rect.bottom());
        let tl_rect = Rect::from_x_y_ranges(tl_left..=tl_right, rows_rect.y_range());
        let bar_left = tl_right + SCROLLBAR_GAP;
        let bar_rect =
            Rect::from_x_y_ranges(bar_left..=bar_left + SCROLLBAR_W, rows_rect.y_range());
        Self {
            tl_left,
            tl_right,
            axis_rect,
            rows_rect,
            tl_rect,
            bar_rect,
            width: tl_rect.width(),
        }
    }
}

/// Channel row label: caret centre x, text x, title and subtitle y from the row top, px.
const CHANNEL_CARET_X: f32 = 12.0;
const CHANNEL_TEXT_X: f32 = 24.0;
const CHANNEL_TITLE_Y: f32 = 12.0;
const CHANNEL_SUB_Y: f32 = 31.0;
/// VL row label: text x, title and subtitle y from the row top, px.
const VL_TEXT_X: f32 = 26.0;
const VL_TITLE_Y: f32 = 14.0;
const VL_SUB_Y: f32 = 34.0;

/// The label of a row in the label column `label`: a channel's caret (`open`), network and
/// interface, its ground highlighted when `hovered`; a VL's id, BAG and Lmax.
fn paint_row_label(
    p: &egui::Painter,
    run: &Run,
    kind: RowKind,
    label: Rect,
    open: bool,
    hovered: bool,
) {
    let top = label.top();
    match kind {
        RowKind::Channel(c) => {
            let ch = &run.channels[c];
            if hovered {
                p.rect_filled(label, 0.0, pal::LABEL_HOVER);
            }
            tl::paint_caret(
                p,
                Pos2::new(label.left() + CHANNEL_CARET_X, label.center().y),
                open,
            );
            p.text(
                Pos2::new(label.left() + CHANNEL_TEXT_X, top + CHANNEL_TITLE_Y),
                Align2::LEFT_TOP,
                format!("Network {}", net_name(ch.net)),
                FontId::proportional(14.0),
                pal::TEXT,
            );
            p.text(
                Pos2::new(label.left() + CHANNEL_TEXT_X, top + CHANNEL_SUB_Y),
                Align2::LEFT_TOP,
                format!("{} · all VLs", ch.iface),
                FontId::proportional(11.0),
                pal::TEXT_DIM,
            );
        }
        RowKind::Vl(c, v) => {
            let vl = &run.channels[c].vls[v];
            p.text(
                Pos2::new(label.left() + VL_TEXT_X, top + VL_TITLE_Y),
                Align2::LEFT_TOP,
                fmt_vl(vl.vl_id),
                FontId::monospace(13.0),
                pal::TEXT,
            );
            if let Some(subtitle) = tl::vl_subtitle(vl) {
                p.text(
                    Pos2::new(label.left() + VL_TEXT_X, top + VL_SUB_Y),
                    Align2::LEFT_TOP,
                    subtitle,
                    FontId::proportional(11.0),
                    pal::TEXT_DIM,
                );
            }
        }
    }
}
