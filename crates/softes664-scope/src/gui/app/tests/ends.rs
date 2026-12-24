// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The ends of a capture as the window draws them: the areas without frames, their words, the pale
//! frames and the legend.

use super::*;
use crate::gui::timeline::tests::ends::cut_scenario;

const MS: i64 = 1_000_000;
const WHOLE: (i64, i64) = (0, i64::MAX);
/// The entries of the legend for the ends of a capture.
const ENTRIES: [&str; 2] = [
    "no frames of this network",
    "no copy or message cut at the edge of the capture: not a fault",
];

/// The window on the good scenario, each channel with its frames in its range, all rows open.
fn window(ranges: [(i64, i64); 2]) -> Window {
    let run = cut_scenario("FS-01", ranges, |_, _, _| false);
    let opened = Some((PathBuf::from("cut.scope.pcapng"), run));
    let mut w = Window::started(opened, &Start::default());
    w.app.open = vec![true; 2];
    w.pass(vec![]);
    w
}

/// A stops at 290 ms, B at 310 ms.
pub(super) fn a_stops_first() -> Window {
    window([(0, 290 * MS), (0, 310 * MS)])
}

/// The filled rectangles of colour `fill` painted last.
fn filled_with(w: &Window, fill: Color32) -> Vec<Rect> {
    let rects = w.painted().into_iter().filter_map(|s| match s {
        egui::Shape::Rect(r) if r.fill == fill => Some(r.rect),
        _ => None,
    });
    rects.collect()
}

/// Where the text `text` is painted, with no accessible label.
fn painted_text(w: &Window, text: &str) -> Option<Rect> {
    w.painted().into_iter().find_map(|s| match s {
        egui::Shape::Text(t) if t.galley.text() == text => Some(t.visual_bounding_rect()),
        _ => None,
    })
}

#[test]
fn the_area_covers_all_rows_of_the_network_after_its_last_frame() {
    let mut w = a_stops_first();
    w.app.set_view(ViewWindow {
        v0_ns: 284 * MS,
        span_ns: 20 * MS,
    });
    w.pass(vec![]);
    let end = w.run().channels[0].ends.span.expect("frames").end_ns;
    let mut areas = filled_with(&w, pal::NO_FRAMES);
    areas.retain(|r| w.geom().tl_rect.contains(r.center()));
    let [area] = areas.as_slice() else {
        panic!("one area: {areas:?}");
    };
    let rows = w.app.row_layout();
    let top = w.geom().rows_rect.top();
    let b = rows.iter().find(|r| r.kind == RowKind::Channel(1));
    assert!((area.left() - w.x_of(end)).abs() < 2.1, "{area}");
    assert!((area.right() - w.geom().tl_rect.right()).abs() < 0.1);
    assert!((area.top() - top).abs() < 0.1);
    assert!((area.bottom() - top - b.expect("B's row").top).abs() < 0.1);
    let words = painted_text(&w, "network A: no frames after this").expect("the words");
    assert!(area.contains_rect(words), "{words} in {area}");
    assert_eq!(painted_text(&w, "network B: no frames after this"), None);
}

#[test]
fn the_area_before_the_first_frame_has_its_words_beside_the_line() {
    let mut w = window([(22 * MS, i64::MAX), WHOLE]);
    w.app.set_view(ViewWindow {
        v0_ns: 4 * MS,
        span_ns: 40 * MS,
    });
    w.pass(vec![]);
    let first = w.run().channels[0].ends.span.expect("frames").first_ns;
    let words = painted_text(&w, "network A: no frames before this").expect("the words");
    let gap = w.x_of(first) - words.right();
    assert!((5.0..20.0).contains(&gap), "{words}, {gap} px off the line");
}

#[test]
fn the_jitter_window_ends_at_the_area() {
    let mut w = a_stops_first();
    // 1 ms around the end of B, whose last slot's window would reach beyond its last frame
    let end = w.run().channels[1].ends.span.expect("frames").end_ns;
    w.app.set_view(ViewWindow {
        v0_ns: end - MS / 2,
        span_ns: MS,
    });
    w.pass(vec![]);
    let line = w.x_of(end);
    let bands = filled_with(&w, pal::JITTER_BAND);
    assert_ne!(bands, [] as [egui::Rect; 0]);
    for b in bands {
        assert!(b.right() <= line + 0.1, "{b} beyond {line}");
    }
}

#[test]
fn a_pale_frame_is_selected_with_a_click_as_any_other() {
    let mut w = a_stops_first();
    w.app.open[0] = false;
    let (i, _) = w.run().channels[1].ends.no_copy[0];
    let f = &w.run().channels[1].frames[i as usize];
    let (t0, t1) = (f.t_ns, f.t_ns + f.wire_ns.expect("wire time"));
    w.show_span(t0, t1);
    let p = Pos2::new(w.x_of(i64::midpoint(t0, t1)), w.row_y(RowKind::Channel(1)));
    w.click(p);
    assert_eq!(w.app.selected, Some((1, i)));
    assert!(w.app.details_open);
}

#[test]
fn the_legend_has_the_marks_of_the_ends_in_files_that_have_them() {
    let mut w = a_stops_first();
    let l = legend::line(&w);
    assert_eq!(l.marks.len(), 10, "in the same row: {:?}", l.marks);
    let mark = filled_with(&w, pal::AT_END_DARK);
    assert!(mark.contains(&l.marks[9]), "{mark:?}");
    w.hover(l.word.center());
    for text in ENTRIES {
        assert!(painted_text(&w, text).is_some(), "{text:?}");
    }
}

#[test]
fn the_legend_of_a_file_with_clean_ends_is_the_usual_one() {
    let clean = window([WHOLE; 2]);
    for mut w in [clean, Window::open(|_| Start::default())] {
        let l = legend::line(&w);
        assert_eq!(l.marks.len(), 8);
        w.hover(l.word.center());
        assert!(painted_text(&w, "slot without frame").is_some());
        for text in ENTRIES {
            assert_eq!(painted_text(&w, text), None, "{text:?}");
        }
        assert_eq!(filled_with(&w, pal::NO_FRAMES), []);
    }
}

/// Whether a filled rectangle or a mesh of the colour `colour` is painted in the frame boxes of B's
/// own row.
fn painted_in_b(w: &Window, colour: Color32) -> bool {
    let mid = w.row_y(RowKind::Channel(1));
    let row = w.geom().tl_rect.with_min_y(mid - 1.0).with_max_y(mid + 1.0);
    w.painted().into_iter().any(|s| match s {
        egui::Shape::Rect(r) => r.fill == colour && r.rect.intersects(row),
        egui::Shape::Mesh(m) => {
            m.vertices.iter().any(|v| v.color == colour) && m.calc_bounds().intersects(row)
        }
        _ => false,
    })
}

#[test]
fn a_pale_frame_has_its_colours_and_a_dashed_border() {
    let mut w = a_stops_first();
    let ch = &w.run().channels[1];
    let (pale, _) = ch.ends.no_copy[0];
    let spans = [0, pale].map(|i| {
        let f = &ch.frames[i as usize];
        (f.t_ns, f.t_ns + f.wire_ns.expect("wire time"))
    });
    for ((t0, t1), at_end) in spans.into_iter().zip([false, true]) {
        w.show_span(t0, t1);
        let ground = painted_in_b(&w, pal::AT_END_DARK);
        let border = painted_in_b(&w, pal::AT_END_BORDER);
        assert_eq!((ground, border), (at_end, at_end));
        assert_eq!(painted_in_b(&w, pal::FRAME_DARK), !at_end);
    }
}

#[test]
fn many_pale_frames_are_pale_bars() {
    let mut w = window([(0, 290 * MS), WHOLE]);
    // so narrow that there are more frames than two pixels each
    w.screen.x = 300.0;
    let ch = &w.run().channels[1];
    let start = ch.frames[ch.ends.no_copy[0].0 as usize].t_ns;
    let end = ch.frames[ch.frames.len() - 1].t_ns;
    for ((v0, v1), at_end) in [((0, 280 * MS), false), ((start, end), true)] {
        w.app.set_view(ViewWindow {
            v0_ns: v0,
            span_ns: v1 - v0,
        });
        w.pass(vec![]);
        assert_eq!(painted_in_b(&w, pal::AT_END_BAR), at_end);
        assert_eq!(painted_in_b(&w, pal::FRAME_DARK), !at_end);
        for of_a_box in [pal::AT_END_DARK, pal::AT_END_BORDER, pal::FRAME_LIGHT] {
            assert!(!painted_in_b(&w, of_a_box), "bars: {of_a_box:?}");
        }
    }
}
