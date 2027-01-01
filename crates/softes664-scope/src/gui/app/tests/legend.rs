// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The legend as the window draws it: the line with the word and the marks, and the list with
//! their texts while the pointer is on the line.

use egui::Shape;

use super::*;
use crate::gui::capture::tests::states;

/// The texts of the list for every file without a result, in order.
const TEXTS: [&str; 2] = [
    "preamble · captured frame · FCS · IFG (light = computed)",
    "other traffic, or not parsed",
];
/// The text after them for a file with a lost link.
const LOST: [&str; 1] = ["link lost: no frames"];
/// The colours of the parts of each mark, in the order of the texts.
const MARKS: [&[Color32]; 3] = [
    // the IFG is empty
    &[
        pal::FRAME_LIGHT,
        pal::FRAME_DARK,
        pal::FRAME_LIGHT,
        Color32::TRANSPARENT,
    ],
    &[pal::UNPARSED_DARK],
    &[pal::NO_FRAMES],
];
/// The windows the legend is tried in: the least, a smaller one and the one at the start.
const SIZES: [Vec2; 3] = [Vec2::new(640.0, 360.0), Vec2::new(1280.0, 800.0), SCREEN];

/// The line: the word and the marks after it, each mark one rectangle.
pub(super) struct Line {
    pub(super) word: Rect,
    pub(super) marks: Vec<Rect>,
    /// The colours of the parts of each mark.
    colours: Vec<Vec<Color32>>,
}

impl Line {
    pub(super) fn rect(&self) -> Rect {
        self.marks.iter().fold(self.word, |r, m| r.union(*m))
    }
}

/// The painted texts, each with its rectangle and the clip it is painted in.
fn texts(w: &Window) -> Vec<(String, Rect, Rect)> {
    let of = |c: &egui::epaint::ClippedShape| match &c.shape {
        Shape::Text(t) => Some((
            t.galley.text().to_owned(),
            Rect::from_min_size(t.pos, t.galley.size()),
            c.clip_rect,
        )),
        _ => None,
    };
    w.shapes.iter().filter_map(of).collect()
}

/// The marks among `shapes` whose parts `is_part` takes, from left to right, each with the colours
/// of its parts. The parts of one mark touch, the marks have a gap between them.
fn marks(shapes: &[&Shape], is_part: impl Fn(Rect) -> bool) -> Vec<(Rect, Vec<Color32>)> {
    let part = |s: &&Shape| match s {
        Shape::Rect(r) => Some((r.rect, r.fill)),
        Shape::Path(p) => Some((Rect::from_points(&p.points), p.fill)),
        Shape::Mesh(m) => Some((m.calc_bounds(), m.vertices.first()?.color)),
        _ => None,
    };
    let mut parts: Vec<_> = shapes.iter().filter_map(part).collect();
    parts.retain(|p| is_part(p.0));
    parts.sort_by(|a, b| a.0.left().total_cmp(&b.0.left()));
    let mut marks: Vec<(Rect, Vec<Color32>)> = Vec::new();
    for (r, colour) in parts {
        match marks.last_mut() {
            Some((m, colours)) if r.left() < m.right() + 2.0 => {
                *m = m.union(r);
                colours.push(colour);
            }
            _ => marks.push((r, vec![colour])),
        }
    }
    marks
}

/// The line as painted last.
pub(super) fn line(w: &Window) -> Line {
    let word = texts(w).into_iter().find(|t| t.0 == "Legend");
    let word = word.expect("the word Legend").1;
    let on_line = |r: Rect| {
        r.height() < 12.0 && r.left() > word.right() && word.y_range().contains(r.center().y)
    };
    let (marks, colours) = marks(&w.painted(), on_line).into_iter().unzip();
    Line {
        word,
        marks,
        colours,
    }
}

/// The texts of a file, with that of a lost link if it has one (`lost`).
fn wanted(lost: bool) -> Vec<&'static str> {
    let lost = if lost { &LOST[..] } else { &[] };
    [&TEXTS[..], lost].concat()
}

/// The rectangles of the `wanted` texts of the list, `None` unless all of them are painted.
fn list(w: &Window, wanted: &[&str]) -> Option<Vec<Rect>> {
    let painted = texts(w);
    let find = |t: &&str| painted.iter().find(|p| p.0 == *t).map(|p| p.1);
    wanted.iter().map(find).collect()
}

/// The ground of the open list, with its place among the `painted` shapes.
fn ground(painted: &[&Shape]) -> (usize, Rect) {
    let found = painted.iter().enumerate().find_map(|(i, s)| match s {
        Shape::Rect(r) if r.fill == pal::LEGEND_LIST => Some((i, r.rect)),
        _ => None,
    });
    found.expect("the ground of the list")
}

/// No text of the list is painted.
fn closed(w: &Window) -> bool {
    let all = TEXTS.iter().chain(&LOST);
    !texts(w).iter().any(|t| all.clone().any(|a| *a == t.0))
}

/// The viewer on the bench capture, or on one with a `lost` link.
fn opened(lost: bool) -> Window {
    if lost {
        link_lost::window(true)
    } else {
        Window::open(|_| Start::default())
    }
}

/// The bench capture in a window of `size`.
fn sized(size: Vec2) -> Window {
    resized(opened(false), size)
}

fn resized(mut w: Window, size: Vec2) -> Window {
    w.screen = size;
    w.pass(vec![]);
    w.pass(vec![]);
    w
}

/// Checks the list for the `wanted` texts: each whole, on one line and inside the window, one
/// under the other in rows of 25 px with its mark in a column before them, all on one ground.
fn check_list(w: &Window, wanted: &[&str]) {
    let rects = list(w, wanted).expect("the list is open");
    let window = Rect::from_min_size(Pos2::ZERO, w.screen);
    for (text, r, clip) in texts(w) {
        if wanted.contains(&text.as_str()) {
            let seen = window.intersect(clip);
            assert!(seen.contains_rect(r), "{text:?} whole: {r} in {seen}");
            assert!(r.height() < 20.0, "{text:?} on one line: {r}");
        }
    }
    for pair in rects.windows(2) {
        let step = pair[1].center().y - pair[0].center().y;
        assert!((24.0..=26.0).contains(&step), "rows {step} apart");
        assert!((pair[1].left() - pair[0].left()).abs() < 0.6);
    }
    let painted = w.painted();
    let (at, ground) = ground(&painted);
    assert!(window.contains_rect(ground), "{ground}");
    let mut column = None;
    for (r, colours) in rects.iter().zip(MARKS) {
        assert!(ground.contains_rect(*r), "{r} on {ground}");
        let before = |m: Rect| {
            r.y_range().contains(m.center().y) && ground.with_max_x(r.left()).contains_rect(m)
        };
        let marks = marks(&painted[at + 1..], before);
        let [(mark, painted)] = marks.as_slice() else {
            panic!("one mark before {r}: {marks:?}");
        };
        assert_eq!(painted, colours, "{mark}");
        // the empty IFG of the frame is drawn half a pixel smaller
        let x = mark.center().x;
        assert!((x - *column.get_or_insert(x)).abs() < 0.3, "{mark}");
    }
}

#[test]
fn the_line_holds_the_word_and_the_marks_centred_in_every_window() {
    for lost in [false, true] {
        let wanted = wanted(lost);
        for size in SIZES {
            let w = resized(opened(lost), size);
            let l = line(&w);
            assert_eq!(l.colours, MARKS[..wanted.len()], "{size}: {:?}", l.marks);
            let r = l.rect();
            assert!((r.center().x - size.x / 2.0).abs() < 1.0, "{size}: {r}");
            let inside = Rect::from_min_size(Pos2::ZERO, size).shrink(8.0);
            assert!(inside.contains_rect(r), "{size}: {r}");
            for m in &l.marks {
                assert!((9.0..=10.0).contains(&m.height()), "{m}");
            }
            let on_line = texts(&w).into_iter();
            let on_line = on_line.filter(|t| r.y_range().contains(t.1.center().y));
            let words: Vec<String> = on_line.map(|t| t.0).collect();
            assert_eq!(words, ["Legend"], "{size}");
            // in the tree of the window
            let named = w.text(&format!("Legend: {}", wanted.join("; ")));
            assert!(named.expand(0.1).contains_rect(r), "{size}: {named}");
        }
    }
}

#[test]
fn the_list_opens_on_the_word_a_mark_and_between_two_marks() {
    for size in SIZES {
        let mut w = sized(size);
        let l = line(&w);
        let mid = l.word.center().y;
        let gap = f32::midpoint(l.marks[0].right(), l.marks[1].left());
        let on = [
            l.word.center(),
            l.marks[0].center(),
            l.marks[1].center(),
            Pos2::new(gap, mid),
            Pos2::new(f32::midpoint(l.word.right(), l.marks[0].left()), mid),
        ];
        let off = [
            Pos2::new(l.word.left() - 8.0, mid),
            Pos2::new(l.marks[1].right() + 8.0, mid),
            Pos2::new(l.marks[1].center().x, l.word.top() - 20.0),
        ];
        for p in on {
            assert!(closed(&w), "{size}: closed before {p}");
            w.hover(p);
            check_list(&w, &TEXTS);
            assert!(list(&w, &LOST[..1]).is_none());
            for q in off {
                w.hover(p);
                w.hover(q);
                assert!(closed(&w), "{size}: closed at {q}");
            }
        }
        w.hover(on[1]);
        w.pass(vec![Event::PointerGone]);
        assert!(
            w.ctx.has_requested_repaint(),
            "egui knows it one pass later"
        );
        w.pass(vec![]);
        assert!(
            closed(&w),
            "{size}: closed when the pointer left the window"
        );
    }
}

#[test]
fn the_list_is_whole_in_the_least_window_with_the_details_open() {
    for lost in [false, true] {
        let mut w = opened(lost);
        w.app.select_frame(0, 0);
        let mut w = resized(w, SIZES[0]);
        let wanted = wanted(lost);
        let l = line(&w);
        w.hover(l.marks[1].center());
        for _ in 0..4 {
            check_list(&w, &wanted);
            w.pass(vec![]);
        }
        let last = *list(&w, &wanted).expect("open").last().expect("a text");
        assert!(last.bottom() <= l.word.top(), "{last} above the line");
        w.hover(Pos2::new(20.0, l.word.center().y));
        assert!(closed(&w));
    }
}

#[test]
fn the_open_list_moves_nothing_in_the_window() {
    for size in SIZES {
        let mut w = sized(size);
        let l = line(&w);
        w.hover(Pos2::new(20.0, l.word.center().y));
        let before = w.shapes.clone();
        w.hover(l.marks[1].center());
        assert!(!closed(&w));
        assert!(w.shapes.len() > before.len());
        assert!(w.shapes.starts_with(&before), "{size}: only the list added");
    }
}

#[test]
fn clicks_and_keys_on_the_line_do_what_they_do_without_the_list() {
    let mut w = sized(SCREEN);
    let l = line(&w);
    let p = l.marks[1].center();
    let view = w.app.view;
    w.click(p);
    w.pass(vec![]);
    assert!(!closed(&w), "a click leaves the list open");
    assert_eq!((w.app.view, w.app.selected), (view, None));
    assert!(w.app.markers.is_empty() && !w.app.details_open);
    assert_eq!(w.ctx.memory(egui::Memory::focused), None);
    w.key(Key::F, Modifiers::COMMAND);
    w.pass(vec![]);
    assert!(w.app.search.open && w.ctx.text_edit_focused());
    w.pass(vec![Event::Text("vl 17".to_owned())]);
    assert_eq!(w.focused_value().as_deref(), Some("vl 17"));
    assert!(!closed(&w));
    w.key(Key::Escape, Modifiers::NONE);
    assert!(!w.app.search.open);
}

/// With a result the list is at its longest.
#[test]
fn the_list_of_a_file_with_a_result_is_whole_in_the_least_window() {
    let (mut w, _dir) = judged::opened("missed");
    w.app.doc.as_mut().expect("a run").reasons.show(false);
    let mut w = resized(w, SIZES[0]);
    let l = line(&w);
    let colours: Vec<_> = l.colours[1..].iter().map(|c| c[0]).collect();
    let of_schedule = [pal::SLOT, pal::MISSED, pal::NOT_RECORDED];
    let of_result = [pal::RED_DARK, pal::UNPARSED_DARK];
    assert_eq!(
        colours,
        [&of_result[..], &of_schedule, &[pal::NO_FRAMES]].concat()
    );
    w.hover(l.word.center());
    let wanted = [
        TEXTS[0],
        "fault",
        "check not made, other traffic, or not parsed",
        "time in the table",
        "missed",
        "lost with the link",
        LOST[0],
    ];
    let window = Rect::from_min_size(Pos2::ZERO, w.screen);
    let rows = list(&w, &wanted).expect("the list is open");
    assert!(rows.iter().all(|r| window.contains_rect(*r)), "{rows:?}");
    assert!(rows.is_sorted_by(|a, b| a.bottom() < b.top()), "{rows:?}");
    // without the places of the frames there is nothing of the schedule
    let (mut w, _dir) = judged::opened("not-determined");
    w.hover(line(&w).word.center());
    assert!(list(&w, &wanted[..3]).is_some());
    assert!(wanted[3..].iter().all(|t| w.painted_text(t).is_none()));
}

/// The press comes with the move, before a pass without the list.
#[test]
fn a_click_reaches_what_the_open_list_covered() {
    let click = |open: bool| {
        let mut w = sized(SIZES[0]);
        let (before, mark) = (w.app.view, line(&w).marks[1].center());
        let p = Pos2::new(mark.x, w.geom().rows_rect.bottom() + 25.0);
        if open {
            w.hover(mark);
            w.pass(vec![]);
            let covered = ground(&w.painted()).1;
            assert!(covered.contains(p), "{p} in {covered}");
        }
        w.click(p);
        w.pass(vec![]);
        assert!(closed(&w) && w.app.view != before);
        w.app.view
    };
    assert_eq!(click(true), click(false));
}

#[test]
fn a_drag_over_the_line_does_not_open_the_list() {
    let mut w = sized(SCREEN);
    let on = line(&w).marks[1].center();
    let g = w.geom();
    let overview = Pos2::new(600.0, g.rows_rect.bottom() + 25.0);
    for from in [g.rows_rect.center(), overview] {
        w.hover(from);
        w.pass(vec![button(from, true)]);
        for k in 1..=4u8 {
            let p = from + (on - from) * (f32::from(k) / 4.0);
            w.pass(vec![Event::PointerMoved(p)]);
            w.pass(vec![]);
            assert!(closed(&w), "dragged from {from} to {p}");
        }
        w.pass(vec![button(on, false)]);
        w.pass(vec![]);
        assert!(!closed(&w), "the drag is over");
        w.hover(from);
    }
}

#[test]
fn the_list_does_not_open_through_the_capture_dialog_nor_over_it() {
    let temp = tempfile::tempdir().unwrap();
    for (size, over) in [(SIZES[0], true), (SCREEN, false)] {
        let mut w = sized(size);
        let on = line(&w).marks[1].center();
        w.app.capture = states::dialog("running", temp.path());
        for _ in 0..3 {
            w.pass(vec![]);
        }
        w.hover(on);
        w.pass(vec![]);
        assert_eq!(closed(&w), over, "{size}");
        if !over {
            let place = |t: &str| texts(&w).iter().position(|p| p.0 == t);
            assert!(place(TEXTS[1]) < place("Capture"), "under the dialog");
        }
        w.app.capture.open = false;
        w.pass(vec![]);
        w.pass(vec![]);
        assert!(!closed(&w), "{size}: the dialog is hidden");
    }
}
