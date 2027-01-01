// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The legend under the timeline: a line with the marks, and over it, while the pointer is on the
//! line, a list of what they mean.

use std::sync::Arc;

use egui::{
    Color32, FontId, Galley, Id, Painter, Pos2, Rect, Sense, Stroke, StrokeKind, Vec2, WidgetInfo,
};

use super::{App, PANEL_LINE_H};
use crate::gui::palette as pal;
use crate::gui::timeline as tl;

/// The word at the start of the line.
const WORD: &str = "Legend";
/// Size of the word and of the texts of the list.
const TEXT_SIZE: f32 = 12.0;
/// Height of the line, px.
const LINE_H: f32 = 20.0;
/// Space around the line, px.
pub(super) const LINE_PAD: i8 = 10;
/// Height of the legend's panel: the line, the space around it and the panel's line, px.
pub(super) const PANEL_H: f32 = LINE_H + 2.0 * LINE_PAD as f32 + PANEL_LINE_H;
/// Space between the word and the first mark and between two marks, px.
const MARK_GAP: f32 = 14.0;
/// Size of most marks, px.
const MARK: Vec2 = Vec2::new(10.0, 10.0);
/// Size of the mark of a lost link: as high as the others, and wide enough for the stripes to show.
const LOST_MARK: Vec2 = Vec2::new(14.0, 10.0);
/// Size of the outline of a frame that is not there: its sides begin and end with a dash.
const EMPTY_MARK: Vec2 = Vec2::new(13.0, 10.0);

/// Height of a row of the list, px.
const ROW_H: f32 = 25.0;
/// Space around the rows inside the border of the list, px.
const LIST_PAD: Vec2 = Vec2::new(12.0, 10.0);
/// Space between the marks and the texts of the list, px.
const TEXT_GAP: f32 = 10.0;
/// Space between the list and the line under it, px.
const LIST_GAP: f32 = 16.0;
/// Least space between the list and the edge of the window, px.
const WINDOW_GAP: f32 = 4.0;
const LIST_RADIUS: u8 = 6;

/// What the open run shows beyond its frames.
#[derive(Debug, Clone, Copy, Default)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each stands for itself: what a file has"
)]
struct Shown {
    /// A result of the analyzer.
    result: bool,
    /// The schedule of the table, as a result lays it over the frames.
    schedule: bool,
    /// The area of a lost link.
    lost: bool,
    /// Frames that the capture host sent.
    from_host: bool,
}

/// One mark with its meaning.
struct Entry {
    size: Vec2,
    /// Paints the mark in a rectangle of `size`.
    paint: fn(&Painter, Rect),
    text: &'static str,
    needed: fn(Shown) -> bool,
}

/// All entries, in the order of the line and of the list.
static ENTRIES: [Entry; 9] = [
    Entry {
        size: Vec2::new(25.0, 10.0),
        paint: paint_frame,
        text: "preamble · captured frame · FCS · IFG (light = computed)",
        needed: |_| true,
    },
    Entry {
        size: MARK,
        paint: |p, r| fill(p, r, pal::RED_DARK),
        text: "fault",
        needed: |shown| shown.result,
    },
    Entry {
        size: MARK,
        paint: |p, r| fill(p, r, pal::UNPARSED_DARK),
        text: "check not made, other traffic, or not parsed",
        needed: |shown| shown.result,
    },
    Entry {
        size: MARK,
        paint: |p, r| fill(p, r, pal::UNPARSED_DARK),
        text: "other traffic, or not parsed",
        needed: |shown| !shown.result,
    },
    Entry {
        size: MARK,
        paint: |p, r| {
            fill(p, r, pal::UNPARSED_DARK);
            let outline = Stroke::new(1.0, pal::HOST_MARK);
            p.rect_stroke(r, 0.0, outline, StrokeKind::Inside);
        },
        text: "sent by the capture host",
        needed: |shown| shown.from_host,
    },
    Entry {
        size: MARK,
        paint: |p, r| {
            p.add(tl::slot_shape(r));
        },
        text: "time in the table",
        needed: |shown| shown.schedule,
    },
    Entry {
        size: EMPTY_MARK,
        paint: |p, r| tl::dashed_border(p, r, pal::MISSED),
        text: "missed",
        needed: |shown| shown.schedule,
    },
    Entry {
        size: EMPTY_MARK,
        paint: |p, r| tl::dashed_border(p, r, pal::NOT_RECORDED),
        text: "lost with the link",
        needed: |shown| shown.schedule,
    },
    Entry {
        size: LOST_MARK,
        paint: tl::paint_hatched,
        text: "link lost: no frames",
        needed: |shown| shown.lost,
    },
];

fn fill(p: &Painter, r: Rect, colour: Color32) {
    p.rect_filled(r, 0.0, colour);
}

/// A frame: preamble, captured bytes, FCS and the empty IFG.
fn paint_frame(p: &Painter, r: Rect) {
    let part =
        |from: f32, to: f32| Rect::from_x_y_ranges(r.left() + from..=r.left() + to, r.y_range());
    fill(p, part(0.0, 4.0), pal::FRAME_LIGHT);
    fill(p, part(4.0, 16.0), pal::FRAME_DARK);
    fill(p, part(16.0, 19.0), pal::FRAME_LIGHT);
    let border = Stroke::new(1.0, pal::FRAME_LIGHT);
    p.rect_stroke(
        part(19.0, 25.0).shrink(0.5),
        0.0,
        border,
        StrokeKind::Inside,
    );
}

/// The id of the line, which opens the list.
pub(super) fn line_id() -> Id {
    Id::unique("legend-line")
}

impl App {
    /// The entries for the open run.
    fn entries(&self) -> impl Iterator<Item = &'static Entry> + use<> {
        let shown = self.doc.as_ref().map_or_default(|doc| Shown {
            result: doc.results.any(),
            schedule: doc.index.channels.iter().any(|c| c.layer.is_some()),
            lost: doc.index.channels.iter().any(|c| !c.losses.is_empty()),
            from_host: doc.index.channels.iter().any(|c| c.from_host),
        });
        ENTRIES.iter().filter(move |e| (e.needed)(shown))
    }

    /// The line: the word and the marks, centred. Returns its place while the pointer is on it,
    /// from the word to the last mark, for [`Self::legend_list`].
    pub(super) fn legend_line(&self, ui: &mut egui::Ui) -> Option<Rect> {
        let size = Vec2::new(ui.available_width(), LINE_H);
        let (row, _) = ui.allocate_exact_size(size, Sense::hover());
        let word = text(ui.painter(), WORD, pal::LEGEND_WORD);
        let marks: f32 = self.entries().map(|e| MARK_GAP + e.size.x).sum();
        let width = word.size().x + marks;
        let left = (row.center().x - width / 2.0).round();
        let line = Rect::from_x_y_ranges(left..=left + width, row.y_range());

        // the texts in egui's tree of the window, where the tests read them
        let on_line = ui.interact(line, line_id(), Sense::hover());
        on_line.widget_info(|| {
            let texts: Vec<&str> = self.entries().map(|e| e.text).collect();
            let all = format!("{WORD}: {}", texts.join("; "));
            WidgetInfo::labeled(egui::Role::Label, true, all)
        });

        let mut x = left + word.size().x;
        paint_text(ui.painter(), left, line.center().y, word);
        for e in self.entries() {
            x += MARK_GAP;
            let centre = Pos2::new(x + e.size.x / 2.0, line.center().y);
            (e.paint)(ui.painter(), Rect::from_center_size(centre, e.size));
            x += e.size.x;
        }
        on_line.hovered().then_some(line)
    }

    /// The list of the entries over the `line`, or as far down as it needs to be inside the
    /// window. It is only painted: no widget, so it takes nothing from what lies under it. Call it
    /// with the painter of the main window when all of that is drawn; the dialogs lie above it.
    pub(super) fn legend_list(&self, painter: &Painter, line: Rect) {
        let rows: Vec<_> = self
            .entries()
            .map(|e| (e, text(painter, e.text, pal::LEGEND_TEXT)))
            .collect();
        let widest = |w: fn(&(&Entry, Arc<Galley>)) -> f32| rows.iter().map(w).fold(0.0, f32::max);
        let marks = widest(|(e, _)| e.size.x);
        let texts = widest(|(_, t)| t.size().x);
        let inner = Vec2::new(marks + TEXT_GAP + texts, rows.len() as f32 * ROW_H);
        let place = list_place(line, inner + 2.0 * LIST_PAD, painter.ctx().content_rect());

        painter.rect(
            place,
            LIST_RADIUS,
            pal::LEGEND_LIST,
            Stroke::new(1.0, pal::LEGEND_LIST_BORDER),
            StrokeKind::Inside,
        );
        let left = place.left() + LIST_PAD.x;
        let mut y = place.top() + LIST_PAD.y + ROW_H / 2.0;
        for (e, text) in rows {
            let centre = Pos2::new(left + marks / 2.0, y);
            (e.paint)(painter, Rect::from_center_size(centre, e.size));
            paint_text(painter, left + marks + TEXT_GAP, y, text);
            y += ROW_H;
        }
    }
}

/// Where a list of `size` stands: centred over the `line`, or lower and beside it as far as it
/// takes to be inside the `window`.
fn list_place(line: Rect, size: Vec2, window: Rect) -> Rect {
    let room = window.shrink(WINDOW_GAP);
    let left = line.center().x - size.x / 2.0;
    let top = line.top() - LIST_GAP - size.y;
    let at = Pos2::new(
        left.min(room.right() - size.x).max(room.left()),
        top.min(room.bottom() - size.y).max(room.top()),
    );
    Rect::from_min_size(at.round(), size)
}

fn text(painter: &Painter, text: &str, colour: Color32) -> Arc<Galley> {
    painter.layout_no_wrap(text.to_owned(), FontId::proportional(TEXT_SIZE), colour)
}

/// Paints `text` from `left` on, its middle at `y`.
fn paint_text(painter: &Painter, left: f32, y: f32, text: Arc<Galley>) {
    let at = Pos2::new(left, y - text.size().y / 2.0);
    painter.galley(at, text, pal::TEXT);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_list_stands_centred_over_the_line_and_inside_the_window() {
        let window = Rect::from_min_size(Pos2::ZERO, Vec2::new(640.0, 360.0));
        let size = Vec2::new(400.0, 200.0);
        for (line, left_top) in [
            ((320.0, 340.0), (120.0, 114.0)),
            // without room above it, at the left and at the right
            ((320.0, 200.0), (120.0, 4.0)),
            ((100.0, 340.0), (4.0, 114.0)),
            ((540.0, 340.0), (236.0, 114.0)),
        ] {
            let line = Rect::from_center_size(line.into(), Vec2::new(180.0, 20.0));
            let want = Rect::from_min_size(left_top.into(), size);
            assert_eq!(list_place(line, size, window), want, "over {line}");
        }
    }
}
