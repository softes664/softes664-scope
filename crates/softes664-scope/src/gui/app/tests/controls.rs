// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! Headless tests of the timeline's controls: click, marker keys and drags, keys while a text
//! field has the keyboard, and the details panel's follow.

use super::*;
use crate::gui::app::reveal::{Reveal, extent, goal_view};

/// The viewer zoomed on the first VL 17 frame, with that frame.
fn on_first_vl17() -> (Window, u32) {
    let mut w = Window::open(|_| Start::default());
    let f = vl_frames(w.run(), 17)[0];
    w.zoom_on_frame(f);
    (w, f)
}

#[test]
fn a_click_on_a_frame_selects_it_and_sets_no_marker() {
    let (mut w, f) = on_first_vl17();
    assert_eq!(w.app.selected, None);
    w.click(w.over_frame(f, 0.5));
    assert_eq!(w.app.selected, Some((0, f)));
    assert!(w.app.details_open);
    assert!(w.app.markers.is_empty(), "{:?}", w.app.markers);
}

#[test]
fn keys_place_step_switch_and_clear_the_markers() {
    let (mut w, f) = on_first_vl17();
    let edges = w.edges(f);
    let row = markers::vl_row_of(&w.app.doc.as_ref().unwrap().index, 0, f);
    w.key_at(Key::Num1, w.over_frame(f, 0.2));
    assert_eq!(w.app.markers.get(Which::M1), (Some(edges[0]), row));
    w.key_at(Key::Num2, w.over_frame(f, 0.75));
    assert_eq!(w.app.markers.get(Which::M2), (Some(edges[1]), row));
    assert_eq!(w.app.markers.active, Which::M2);

    // → moves M2, the active one, to the next edge of its row
    let doc = w.app.doc.as_ref().unwrap();
    let next = markers::step(&doc.run, &doc.index, row, edges[1], true).expect("a later edge");
    w.key(Key::ArrowRight, Modifiers::NONE);
    assert_eq!(w.app.markers.m2, Some(next));
    assert_eq!(w.app.markers.m1, Some(edges[0]));

    // Tab makes M1 active: → now moves M1 to the FCS end of the frame
    w.key(Key::Tab, Modifiers::NONE);
    assert_eq!(w.app.markers.active, Which::M1);
    w.key(Key::ArrowRight, Modifiers::NONE);
    assert_eq!(w.app.markers.m1, Some(edges[1]));
    assert_eq!(w.app.markers.m2, Some(next));

    w.key(Key::Escape, Modifiers::NONE);
    assert!(w.app.markers.is_empty());
}

#[test]
fn marker_keys_without_markers_or_off_the_rows_do_nothing() {
    let (mut w, f) = on_first_vl17();
    for key in [Key::ArrowLeft, Key::ArrowRight, Key::Tab] {
        w.key(key, Modifiers::NONE);
        assert_eq!(w.app.markers, Markers::default(), "{key:?}");
    }
    let y = w.over_frame(f, 0.5).y;
    let label_column = Pos2::new(w.geom().tl_left - 20.0, y);
    let above_the_rows = Pos2::new(w.over_frame(f, 0.5).x, 10.0);
    for p in [label_column, above_the_rows] {
        w.key_at(Key::Num1, p);
        w.key_at(Key::Num2, p);
        assert_eq!(w.app.markers, Markers::default(), "at {p:?}");
    }
}

#[test]
fn dragging_the_m1_line_snaps_to_a_frame_edge() {
    let (mut w, f) = on_first_vl17();
    let edges = w.edges(f);
    w.key_at(Key::Num1, w.over_frame(f, 0.2));
    assert_eq!(w.app.markers.m1, Some(edges[0]));
    let y = w.over_frame(f, 0.0).y;
    let from = Pos2::new(w.x_of(edges[0]), y);
    w.drag(from, w.over_frame(f, 0.8));
    assert_eq!(
        w.app.markers.m1,
        Some(edges[1]),
        "the FCS end, not the pointer"
    );
    assert_eq!(w.app.drag, None, "the drag ended");
}

#[test]
fn dragging_the_m2_handle_snaps_in_its_own_row() {
    let (mut w, f) = on_first_vl17();
    let edges = w.edges(f);
    let row = markers::vl_row_of(&w.app.doc.as_ref().unwrap().index, 0, f);
    w.key_at(Key::Num2, w.over_frame(f, 0.75));
    assert_eq!(w.app.markers.get(Which::M2), (Some(edges[1]), row));
    // on the axis, over the handle: no row under the pointer, the marker's own row counts
    let y = w.geom().rows_rect.top() - 4.0;
    let from = Pos2::new(w.x_of(edges[1]), y);
    let to = Pos2::new(w.over_frame(f, 0.2).x, y);
    w.drag(from, to);
    assert_eq!(w.app.markers.get(Which::M2), (Some(edges[0]), row));
}

#[test]
fn keys_go_to_a_focused_capture_field_and_leave_the_markers() {
    let (mut w, f) = on_first_vl17();
    w.key_at(Key::Num1, w.over_frame(f, 0.2));
    let before = w.app.markers;
    assert!(before.m1.is_some());
    w.app.capture.show_window();
    w.pass(vec![]);
    // focus a field of the dialog with Tab as egui alone sees it
    for _ in 0..200 {
        if w.ctx.text_edit_focused() {
            break;
        }
        w.pass_with(vec![key_event(Key::Tab, Modifiers::NONE)], false);
    }
    assert!(
        w.ctx.text_edit_focused(),
        "no capture field took the keyboard"
    );
    w.pass(vec![]);
    let text = w.focused_value().unwrap_or_default();
    w.pass(vec![
        key_event(Key::Num1, Modifiers::NONE),
        Event::Text("1".to_owned()),
    ]);
    let typed = w.focused_value().expect("the field's text");
    assert_eq!(typed.matches('1').count(), text.matches('1').count() + 1);
    for key in [Key::ArrowLeft, Key::ArrowRight] {
        w.key(key, Modifiers::NONE);
        assert!(w.ctx.text_edit_focused(), "{key:?} moved the keyboard away");
    }
    assert_eq!(w.app.markers, before);
}

/// The search field of the open list of tables is drawn.
fn list_is_open(w: &Window) -> bool {
    w.bounds(|n| n.label() == Some("Search tables")).is_some()
}

/// The viewer with M1 set on a file and the list of tables open over it, after `passes` with it.
fn with_the_table_list(passes: usize) -> Window {
    let (mut w, f) = on_first_vl17();
    w.key_at(Key::Num1, w.over_frame(f, 0.2));
    assert!(w.app.markers.m1.is_some());
    let temp = tempfile::tempdir().unwrap();
    w.app.capture = crate::gui::capture::tests::states::dialog("tables-open", temp.path());
    for _ in 0..passes {
        w.pass(vec![]);
    }
    assert_eq!(list_is_open(&w), passes > 0);
    w
}

/// The keys of the open list of tables stay there: with a file open they move no marker, and Esc
/// closes the list and clears none.
#[test]
fn the_keys_of_the_table_list_leave_the_markers() {
    let mut w = with_the_table_list(3);
    let before = w.app.markers;
    w.key(Key::Escape, Modifiers::NONE);
    w.pass(vec![]);
    assert!(!list_is_open(&w));
    assert_eq!(w.app.markers, before);
    w.click(w.widget("Configuration table").center());
    // the first of these keys in the first pass that has the list
    for (key, modifiers) in [
        (Key::ArrowRight, Modifiers::NONE),
        (Key::ArrowDown, Modifiers::NONE),
        (Key::ArrowLeft, Modifiers::NONE),
        (Key::ArrowUp, Modifiers::NONE),
        (Key::Tab, Modifiers::NONE),
        (Key::Tab, Modifiers::SHIFT),
    ] {
        w.key(key, modifiers);
        w.pass(vec![]);
        let typing = list_is_open(&w) && w.ctx.text_edit_focused();
        assert!(typing, "{modifiers:?} {key:?}");
    }
    w.pass(vec![
        key_event(Key::Num1, Modifiers::NONE),
        Event::Text("1".to_owned()),
    ]);
    assert_eq!(w.focused_value().as_deref(), Some("1"));
    assert_eq!(w.app.markers, before);
    w.key(Key::Escape, Modifiers::NONE);
    assert!(
        !w.ctx.text_edit_focused(),
        "the next key is the timeline's again"
    );
    w.pass(vec![]);
    assert!(!list_is_open(&w));
    assert!(w.bounds(|n| n.label() == Some("Close")).is_some());
    assert_eq!(w.app.markers, before);
}

/// Before the search field has been drawn no text field has the keyboard; the list has its keys all
/// the same.
#[test]
fn esc_in_the_first_pass_of_the_table_list_closes_the_list_alone() {
    for search in [false, true] {
        let mut w = with_the_table_list(0);
        let before = w.app.markers;
        w.app.search.open = search;
        w.key(Key::Escape, Modifiers::NONE);
        w.pass(vec![]);
        assert!(!list_is_open(&w), "search bar {search}");
        assert_eq!(w.app.search.open, search);
        assert_eq!(w.app.markers, before, "search bar {search}");
    }
}

/// The system repeats a key that is held, and its press tells nothing of that.
#[test]
fn a_held_esc_closes_one_thing_and_the_next_press_the_next() {
    let press = || vec![key_event(Key::Escape, Modifiers::NONE)];
    let mut w = with_the_table_list(3);
    let before = w.app.markers;
    w.app.search.open = true;
    for _ in 0..4 {
        w.pass(press());
    }
    // Shift is down for one of the repeats
    w.pass(vec![key_event(Key::Escape, Modifiers::SHIFT)]);
    w.pass(press());
    assert!(!list_is_open(&w));
    assert!(w.app.search.open);
    w.pass(vec![released(Key::Escape)]);
    for _ in 0..4 {
        w.pass(press());
    }
    assert!(!w.app.search.open);
    assert_eq!(w.app.markers, before);
    // another window took the release
    w.pass(vec![Event::WindowFocused(false)]);
    w.pass(press());
    assert!(w.app.markers.is_empty());
}

#[test]
fn esc_with_the_search_bar_open_but_not_focused_closes_it_and_keeps_markers() {
    let (mut w, f) = on_first_vl17();
    w.key_at(Key::Num1, w.over_frame(f, 0.2));
    let before = w.app.markers;
    w.key(Key::F, Modifiers::COMMAND);
    w.pass(vec![]);
    assert!(w.app.search.open);
    assert!(w.ctx.text_edit_focused());
    w.click(w.over_frame(f, 0.5));
    w.pass(vec![]);
    assert!(
        !w.ctx.text_edit_focused(),
        "the timeline click took the keyboard"
    );
    w.key(Key::Escape, Modifiers::NONE);
    assert!(!w.app.search.open);
    assert_eq!(w.app.markers, before);
}

/// A point in the details panel away from its × (the panel sits at the bottom of the window).
fn in_details() -> Pos2 {
    Pos2::new(40.0, SCREEN.y - 15.0)
}

#[test]
fn a_details_click_recentres_a_frame_out_of_view() {
    let (mut w, f) = on_first_vl17();
    w.click(w.over_frame(f, 0.5));
    assert_eq!(w.app.selected, Some((0, f)));
    // the view moves far from the frame
    let view = ViewWindow {
        v0_ns: w.app.view.v0_ns + 50 * w.app.view.span_ns,
        span_ns: w.app.view.span_ns,
    };
    w.app.view = view;
    w.pass(vec![]);
    w.click(in_details());
    let doc = w.app.doc.as_ref().unwrap();
    let target = Target::Frame {
        channel: 0,
        frame: f,
        t_ns: doc.run.channels[0].frames[f as usize].t_ns,
    };
    let goal = goal_view(
        view,
        extent(&doc.run, &target),
        Reveal::Follow,
        doc.index.bounds,
    );
    assert_ne!(goal, view);
    let fr = &doc.run.channels[0].frames[f as usize];
    let (t0, t1) = (fr.t_ns, fr.t_ns + fr.wire_ns.expect("wire time"));
    assert!(
        goal.v0_ns <= t0 && t1 <= goal.v0_ns + goal.span_ns,
        "the frame {t0}..{t1} lies in the goal {goal:?}"
    );
    let tw = w.app.tween.expect("an animated move");
    assert_eq!((tw.from_v0, tw.to_v0), (view.v0_ns, goal.v0_ns));
    assert_eq!(w.app.view.span_ns, view.span_ns, "the zoom stays");
}

#[test]
fn a_details_click_on_a_visible_frame_moves_nothing() {
    let (mut w, f) = on_first_vl17();
    w.click(w.over_frame(f, 0.5));
    w.pass(vec![]);
    let view = w.app.view;
    w.click(in_details());
    w.pass(vec![]);
    assert_eq!(w.app.tween, None);
    assert_eq!(w.app.view, view);
}

/// The VL 17 and VL 18 frames nearest to each other.
fn near_pair(run: &Run) -> (u32, u32) {
    let t = |f: u32| run.channels[0].frames[f as usize].t_ns;
    let v18 = vl_frames(run, 18);
    vl_frames(run, 17)
        .into_iter()
        .flat_map(|a| v18.iter().map(move |&b| (a, b)))
        .min_by_key(|&(a, b)| t(a).abs_diff(t(b)))
        .expect("VL 17 and VL 18 frames")
}

#[test]
fn each_marker_steps_in_its_own_row() {
    let mut w = Window::open(|_| Start::default());
    let (a, b) = near_pair(w.run());
    let (ea, eb) = (w.edges(a), w.edges(b));
    w.show_span(ea[0].min(eb[0]), ea[2].max(eb[2]));
    let index = &w.app.doc.as_ref().unwrap().index;
    let (row17, row18) = (
        markers::vl_row_of(index, 0, a),
        markers::vl_row_of(index, 0, b),
    );
    assert_ne!(row17, row18);
    w.key_at(Key::Num1, w.over_frame(a, 0.1));
    w.key_at(Key::Num2, w.over_frame(b, 0.1));
    assert_eq!(w.app.markers.get(Which::M1), (Some(ea[0]), row17));
    assert_eq!(w.app.markers.get(Which::M2), (Some(eb[0]), row18));

    for (which, row, t) in [(Which::M1, row17, ea[0]), (Which::M2, row18, eb[0])] {
        if w.app.markers.active != which {
            w.key(Key::Tab, Modifiers::NONE);
        }
        let other = w.app.markers.get(match which {
            Which::M1 => Which::M2,
            Which::M2 => Which::M1,
        });
        let doc = w.app.doc.as_ref().unwrap();
        let next = markers::step(&doc.run, &doc.index, row, t, true).expect("a later edge");
        w.key(Key::ArrowRight, Modifiers::NONE);
        assert_eq!(w.app.markers.get(which), (Some(next), row), "{which:?}");
        let after = w.app.markers.get(match which {
            Which::M1 => Which::M2,
            Which::M2 => Which::M1,
        });
        assert_eq!(after, other, "the other marker moved with {which:?}");
    }
}

/// A sideways swipe over the timeline while a pan runs cancels the pan: the user's view stays.
#[test]
fn a_swipe_during_a_pan_cancels_it() {
    let (mut w, f) = on_first_vl17();
    let p = w.over_frame(f, 0.5);
    w.hover(p);
    let view = w.app.view;
    w.app.pan_to_time(view.v0_ns + 50 * view.span_ns);
    let goal = w.app.tween.expect("a pan").to_v0;
    w.pass(vec![
        Event::PointerMoved(p),
        Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: Vec2::new(-200.0, 0.0),
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Unknown,
            modifiers: Modifiers::NONE,
        },
    ]);
    for _ in 0..30 {
        w.pass(vec![Event::PointerMoved(p)]);
    }
    assert_eq!(w.app.tween, None);
    let moved = w.app.view.v0_ns - view.v0_ns;
    assert!(
        moved.abs() < view.span_ns,
        "the view went {moved} ns toward the pan's goal {goal}, not by the swipe alone"
    );
}

/// ⌘F and → in one pass: the search field takes the keyboard in that pass, so → leaves the
/// markers.
#[test]
fn a_marker_key_in_the_pass_a_field_takes_the_keyboard_does_nothing() {
    let (mut w, f) = on_first_vl17();
    w.key_at(Key::Num1, w.over_frame(f, 0.2));
    let before = w.app.markers;
    assert!(!w.ctx.text_edit_focused());
    w.pass(vec![
        key_event(Key::F, Modifiers::COMMAND),
        key_event(Key::ArrowRight, Modifiers::NONE),
    ]);
    assert!(
        w.ctx.text_edit_focused(),
        "the search field has the keyboard"
    );
    assert_eq!(w.app.markers, before);
}

/// The rectangle of the widget that has the keyboard in the last pass.
fn focused_rect(w: &Window) -> Rect {
    let tree = w.tree.as_ref().expect("an accessibility tree");
    let b = tree
        .nodes
        .iter()
        .find(|(id, _)| *id == tree.focus)
        .and_then(|(_, n)| n.bounds())
        .expect("the focused widget's bounds");
    Rect::from_min_max(
        Pos2::new(b.x0 as f32, b.y0 as f32),
        Pos2::new(b.x1 as f32, b.y1 as f32),
    )
}

/// A press on the open search field and → in one pass: the field takes the keyboard in that
/// pass, so → leaves the markers.
#[test]
fn a_marker_key_with_a_press_on_a_field_does_nothing() {
    let (mut w, f) = on_first_vl17();
    w.key_at(Key::Num1, w.over_frame(f, 0.2));
    let before = w.app.markers;
    w.key(Key::F, Modifiers::COMMAND);
    w.pass(vec![]);
    let field = focused_rect(&w).center();
    w.click(w.over_frame(f, 0.5));
    w.pass(vec![]);
    assert!(w.app.search.open);
    assert!(!w.ctx.text_edit_focused());
    w.hover(field);
    w.pass(vec![
        Event::PointerMoved(field),
        button(field, true),
        key_event(Key::ArrowRight, Modifiers::NONE),
    ]);
    w.pass(vec![button(field, false)]);
    assert!(
        w.ctx.text_edit_focused(),
        "the search field has the keyboard"
    );
    assert_eq!(w.app.markers, before);
}
