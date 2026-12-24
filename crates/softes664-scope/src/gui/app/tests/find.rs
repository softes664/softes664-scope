// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! Headless tests of the search: the bar and its keys, the ▲ / ▼ buttons, the chips, and the
//! start from the command line with a query.

use scope_core::query;

use super::*;
use crate::ViewFlags;
use crate::gui::start;

/// The matches of `text` in `run`.
fn matches(run: &Run, text: &str) -> Vec<Target> {
    query::find(run, &query::parse(text).expect("query")).expect("matches")
}

fn frame_of(t: Target) -> (usize, u32) {
    match t {
        Target::Frame { channel, frame, .. } => (channel, frame),
        Target::Slot { .. } => panic!("a slot: {t:?}"),
    }
}

/// The viewer with ⌘F pressed and `text` typed in the search field.
fn typed(text: &str) -> Window {
    let mut w = Window::open(|_| Start::default());
    w.key(Key::F, Modifiers::COMMAND);
    w.pass(vec![]);
    assert!(w.app.search.open);
    assert!(w.ctx.text_edit_focused(), "⌘F gives the field the keyboard");
    w.pass(vec![Event::Text(text.to_owned())]);
    assert_eq!(w.app.search.text, text);
    // the pass that took the text drew ▲ / ▼ before its matches were found
    w.pass(vec![]);
    w
}

#[test]
fn find_enter_shift_enter_and_esc_in_the_field() {
    let mut w = typed("vl 18");
    let targets = matches(w.run(), "vl 18");
    w.key(Key::Enter, Modifiers::NONE);
    assert_eq!(w.app.search.current, Some(0));
    assert_eq!(w.app.selected, Some(frame_of(targets[0])));
    assert!(w.app.details_open);
    assert!(
        w.ctx.text_edit_focused(),
        "Enter keeps the keyboard in the field"
    );

    // from the first match ⇧Enter wraps round to the last
    w.key(Key::Enter, Modifiers::SHIFT);
    let last = targets.len() - 1;
    assert_eq!(w.app.search.current, Some(last));
    assert_eq!(w.app.selected, Some(frame_of(targets[last])));

    w.app.markers.set(Which::M1, 1_000_000, None);
    let before = w.app.markers;
    w.key(Key::Escape, Modifiers::NONE);
    assert!(!w.app.search.open);
    assert_eq!(w.app.markers, before);
}

/// (current match, selected frame) after each step.
type Steps = Vec<(Option<usize>, Option<(usize, u32)>)>;

#[test]
fn the_step_buttons_do_what_their_keys_do() {
    let mut keys = typed("vl 18");
    let mut got_keys: Steps = Vec::new();
    for back in [false, false, false, true] {
        let m = if back {
            Modifiers::SHIFT
        } else {
            Modifiers::NONE
        };
        keys.key(Key::Enter, m);
        got_keys.push((keys.app.search.current, keys.app.selected));
    }
    let mut buttons = typed("vl 18");
    let mut got_buttons: Steps = Vec::new();
    for icon in ["▼", "▼", "▼", "▲"] {
        buttons.click(buttons.widget(icon).center());
        got_buttons.push((buttons.app.search.current, buttons.app.selected));
    }
    assert_eq!(got_buttons, got_keys);
    assert_eq!(got_keys[3].0, Some(1));
    assert!(buttons.app.search.open, "the bar stays open");
}

#[test]
fn a_chip_click_selects_the_first_match_at_or_after_the_view_centre() {
    let mut w = Window::open(|_| Start::default());
    let doc = w.app.doc.as_ref().unwrap();
    let (label, q) = doc
        .groups
        .iter()
        .find_map(|g| {
            let q = summary::chip_query(g.kind, g.net)?;
            Some((summary::chip_text(&doc.run, g), q))
        })
        .expect("a chip that searches");
    let targets = matches(&doc.run, &q);
    assert!(targets.len() > 2, "{q}: {} matches", targets.len());
    // centre the view between two matches: the later one is the one shown
    let (t1, t2) = (targets[1].t_ns(), targets[2].t_ns());
    let centre = t1 + (t2 - t1) / 2 + 1;
    let span = w.app.view.span_ns;
    w.app.view.v0_ns = centre - span / 2;
    w.pass(vec![]);
    let centre = w.app.view.v0_ns + w.app.view.span_ns / 2;
    let want = query::first_from(&targets, centre).unwrap_or(0);
    w.click(w.widget(&label).center());
    assert!(w.app.search.open);
    assert_eq!(w.app.search.text, q);
    assert_eq!(w.app.search.current, Some(want));
    assert_eq!(w.app.selected, Some(frame_of(targets[want])));
}

/// The chip is grey, colours no frame, and a click on it leaves everything as it was.
#[test]
fn a_chip_of_a_check_not_done_starts_no_search() {
    let data = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/data");
    let mut w = Window::started(None, &Start::default());
    w.app.open_path(&data.join("tx_100.pcap"));
    w.pass(vec![]);
    w.pass(vec![]);
    let view = w.app.view;
    let chip = w.widget("lost frames unknown: the file has no counts");
    assert_eq!(w.ground_of(chip), Some(pal::UNPARSED_DARK));
    w.click(chip.center());
    w.pass(vec![]);
    assert!(!w.app.search.open);
    assert_eq!(w.app.selected, None);
    assert_eq!(w.app.view, view);
}

#[test]
fn a_start_with_a_query_opens_the_bar_on_the_target_at_once() {
    let at = 10_000_000;
    let w = Window::open(|run| {
        let args = ViewFlags {
            find: Some("vl 17".to_owned()),
            at: Some(at),
            ..Default::default()
        };
        start::resolve(run, &args).expect("a start")
    });
    let targets = matches(w.run(), "vl 17");
    let i = query::first_from(&targets, at).expect("a match after 10 ms");
    assert!(w.app.search.open);
    assert_eq!(w.app.search.text, "vl 17");
    assert_eq!(w.app.search.current, Some(i));
    assert_eq!(w.app.selected, Some(frame_of(targets[i])));
    assert!(w.app.details_open);
    let bounds = w.app.doc.as_ref().unwrap().index.bounds;
    assert_eq!(w.app.view, tl::jump_window(targets[i].t_ns(), bounds));
    assert_eq!(w.app.tween, None, "no animation");
}

#[test]
fn a_start_with_m1_and_m2_sets_both_markers_m1_active() {
    let w = Window::open(|run| {
        let args = ViewFlags {
            m1: Some(2_000_000),
            m2: Some(5_000_000),
            ..Default::default()
        };
        start::resolve(run, &args).expect("a start")
    });
    assert_eq!(w.app.markers.get(Which::M1), (Some(2_000_000), None));
    assert_eq!(w.app.markers.get(Which::M2), (Some(5_000_000), None));
    assert_eq!(w.app.markers.active, Which::M1);
    assert!(!w.app.search.open, "no query, no bar");
}

/// A search that opens the details panel shrinks the rows in the same pass: the revealed row
/// is scrolled into the smaller view, not the one of the pass before.
#[test]
fn a_reveal_that_opens_the_details_scrolls_in_the_smaller_view() {
    let mut w = Window::open(|_| Start::default());
    // a short window: the rows no longer fit once the panel opens
    w.screen = Vec2::new(1440.0, 700.0);
    w.pass(vec![]);
    assert!(!w.app.details_open);
    let c = w.run().channels.len() - 1;
    let last = w.run().channels[c].vls.len() - 1;
    let index = &w.app.doc.as_ref().unwrap().index;
    let f = (0..w.run().channels[c].frames.len())
        .map(|f| u32::try_from(f).unwrap())
        .find(|&f| markers::vl_row_of(index, c, f) == Some(RowKind::Vl(c, last)))
        .expect("a frame in the last VL row");
    let target = Target::frame(w.run(), c, f).expect("target");
    let before = w.geom().rows_rect.height();
    // as the search bar does it, before the panels of the pass are laid out
    w.app.select_frame(c, f);
    w.app.reveal(target, Reveal::Centre);
    w.pass(vec![]);
    let view_h = w.geom().rows_rect.height();
    assert!(view_h < before, "the details panel takes room");
    let rows = w.app.row_layout();
    let row = rows
        .iter()
        .find(|r| r.kind == RowKind::Vl(c, last))
        .unwrap();
    assert!(
        w.app.scroll_y <= row.top && row.top + row.height <= w.app.scroll_y + view_h,
        "row {row:?} outside the scroll {} of {view_h} px",
        w.app.scroll_y
    );
}
