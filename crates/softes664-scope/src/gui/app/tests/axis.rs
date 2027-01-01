// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The labels of the time axis at the edges of the window: none is cut off.

use egui::Shape;

use super::*;

const MS: i64 = 1_000_000;

/// A text above the rows: its rectangle and the part of the window it is painted in.
#[derive(Debug, Clone, Copy)]
struct Label {
    rect: Rect,
    clip: Rect,
}

impl Label {
    fn is_whole(self) -> bool {
        self.clip.expand(0.1).contains_rect(self.rect)
    }

    /// The distance of its middle from `x`, px.
    fn off(self, x: f32) -> f32 {
        (self.rect.center().x - x).abs()
    }
}

/// The text `text` of the axis or of the column beside it, as painted last.
fn label(w: &Window, text: &str) -> Option<Label> {
    let rows = w.geom().rows_rect.top();
    w.shapes.iter().find_map(|c| match &c.shape {
        Shape::Text(t) if t.galley.text() == text => {
            let rect = Rect::from_min_size(t.pos, t.galley.size());
            let clip = c.clip_rect;
            let above = (rows - tl::AXIS_H..rows).contains(&rect.center().y);
            above.then_some(Label { rect, clip })
        }
        _ => None,
    })
}

/// A tick stands on the axis at `x`.
fn has_tick(w: &Window, x: f32) -> bool {
    let rows = w.geom().rows_rect.top();
    w.painted().into_iter().any(|s| match s {
        Shape::LineSegment { points: [a, b], .. } => {
            (a.x - x).abs() < 0.6
                && (a.x - b.x).abs() < 0.1
                && (b.y - rows).abs() < 0.1
                && a.y < b.y
        }
        _ => false,
    })
}

/// The bench capture in a window `width` px wide, with the view `v0_ns` long `span_ns` if given.
fn window(width: f32, view: Option<(i64, i64)>) -> Window {
    let mut w = Window::open(|_| Start::default());
    w.screen.x = width;
    if let Some((v0_ns, span_ns)) = view {
        w.app.set_view(ViewWindow { v0_ns, span_ns });
    }
    w.pass(vec![]);
    w.pass(vec![]);
    w
}

#[test]
fn the_last_label_at_the_right_edge_is_whole() {
    for width in [1440.0, 1280.0, 640.0] {
        let w = window(width, Some((0, 20 * MS)));
        let last = label(&w, "20 ms").expect("the last label");
        assert!(last.is_whole(), "{width}: {last:?}");
        // just as far as needed
        assert!((last.rect.right() - last.clip.right()).abs() < 0.1);
        assert!(has_tick(&w, w.x_of(20 * MS)), "{width}: its tick stays");
        for (text, t) in [("0 ms", 0), ("10 ms", 10 * MS)] {
            let l = label(&w, text).expect("a label");
            assert!(l.off(w.x_of(t)) < 0.1, "{width}: {text} is on its tick");
        }
    }
}

#[test]
fn a_label_moves_only_when_it_would_be_cut() {
    for (past_px, moved) in [(1.0, true), (4.0, true), (8.0, false), (40.0, false)] {
        // the view ends `past_px` after the tick of 20 ms; the label reaches 16.5 px beyond it
        let width = window(SCREEN.x, None).geom().width;
        let past_ns = (past_px / f64::from(width) * 20e6) as i64;
        let w = window(SCREEN.x, Some((past_ns, 20 * MS)));
        let l = label(&w, "20 ms").expect("the last label");
        assert!(l.is_whole(), "{past_px}: {l:?}");
        assert_eq!(l.off(w.x_of(20 * MS)) > 0.1, moved, "{past_px}: {l:?}");
        assert!(has_tick(&w, w.x_of(20 * MS)));
    }
}

#[test]
fn a_label_at_the_edge_without_room_beside_the_next_one_is_left_out() {
    let w = window(250.0, Some((0, 20 * MS)));
    assert!(label(&w, "20 ms").is_none());
    assert!(has_tick(&w, w.x_of(20 * MS)), "its tick stays");
    for (text, t) in [("0 ms", 0), ("10 ms", 10 * MS)] {
        let l = label(&w, text).expect("a label");
        assert!(l.is_whole() && l.off(w.x_of(t)) < 0.1, "{text}");
    }
}

/// The label `text` at the left edge, whole and one character after `column`, the text of the label
/// column.
fn check_left_edge(w: &Window, column: &str, text: &str) {
    let column = label(w, column).expect("the text of the column");
    let l = label(w, text).expect("the first label");
    assert!(l.is_whole(), "{l:?}");
    let char_px = l.rect.width() / text.len() as f32;
    let gap = l.rect.left() - column.rect.right();
    assert!((gap - char_px).abs() < 0.1, "{gap} px, not {char_px}");
}

#[test]
fn a_long_label_at_the_left_edge_is_whole() {
    let t = 10_000_000 * MS;
    let w = window(SCREEN.x, Some((t, 2 * MS)));
    check_left_edge(&w, "from first frame", "10000000.0 ms");
    assert!(has_tick(&w, w.x_of(t)));
}

#[test]
fn a_label_at_the_left_edge_does_not_run_into_the_base_time() {
    // the first tick, 200 us after the base time, is at the very edge
    let base = 1_000_000 * MS;
    let w = window(SCREEN.x, Some((base + 199_999, MS)));
    check_left_edge(&w, "@ 1000000.000 000 ms", "200 us");
    assert!(has_tick(&w, w.x_of(base + 200_000)));
}
