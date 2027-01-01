// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The hidden capture dialog opens by itself when the connection of its capture is lost or its capture has
//! ended with something to say, and takes nothing of what the user is doing in the main window.

use super::*;
use egui::{ViewportCommand, ViewportEvent, ViewportId};

use crate::gui::capture::Dialog;
use crate::gui::capture::tests::states;
use crate::gui::chooser::tests::StandIn;
use crate::order::Which;

/// The viewer on the bench capture with the capture dialog in the state `name`, hidden.
fn hidden(name: &str) -> Window {
    let mut w = Window::open(|_| Start::default());
    // its files are looked at only while a copy is drawn
    let temp = tempfile::tempdir().unwrap();
    w.app.capture = states::dialog(name, temp.path());
    w.app.capture.open = false;
    w.pass(vec![]);
    assert!(!told(&w));
    w
}

/// The window of the dialog says that the connection was lost.
fn told(w: &Window) -> bool {
    says(w, "The connection was lost.")
}

/// The window of the dialog says `line`.
fn says(w: &Window, line: &str) -> bool {
    w.bounds(|n| n.value() == Some(line) || n.label() == Some(line))
        .is_some()
}

fn lose(w: &mut Window) {
    states::lose(&mut w.app.capture);
}

/// Lets the areas that have just opened settle.
fn settle(w: &mut Window) {
    w.pass(vec![]);
    w.pass(vec![]);
}

#[test]
fn a_loss_opens_the_window_once() {
    for name in ["running", "stopping", "fetching"] {
        let mut w = hidden(name);
        lose(&mut w);
        settle(&mut w);
        assert!(told(&w), "{name}");
        assert!(!w.ctx.text_edit_focused(), "{name}: no field is chosen");
        w.click(w.widget("Close").center());
        settle(&mut w);
        assert!(!w.app.capture.open, "{name}: closed, it stays closed");
    }
}

/// The first recording of a capture that has been copied.
fn recording() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/data/tx_100.pcap")
}

/// Whether the capture is here or not: what went wrong in it is told, once.
#[test]
fn an_end_with_something_to_say_opens_the_window_once() {
    const WHY: &str = "Something went wrong.";
    let ends: [fn(&mut Dialog); 2] = [
        |d| states::copied(d, &recording(), &[WHY]),
        |d| states::not_copied(d, WHY),
    ];
    for (is_here, end) in [true, false].into_iter().zip(ends) {
        let mut w = hidden("fetching");
        end(&mut w.app.capture);
        settle(&mut w);
        assert!(says(&w, WHY), "here: {is_here}");
        w.click(w.widget("Close").center());
        settle(&mut w);
        assert!(!w.app.capture.open, "here: {is_here}");
    }
}

#[test]
fn a_capture_that_ended_well_leaves_the_window_closed() {
    let mut w = hidden("fetching");
    states::copied(&mut w.app.capture, &recording(), &[]);
    settle(&mut w);
    assert_eq!(w.app.doc.as_ref().unwrap().name, "tx_100.pcap");
    assert!(!w.app.capture.open);
}

/// The system asks the window to close, painted or not: whether the viewer refuses.
fn refuses_close(w: &mut Window, painted: bool) -> bool {
    let mut raw = egui::RawInput::default();
    let root = raw.viewports.entry(ViewportId::ROOT).or_default();
    root.events.push(ViewportEvent::Close);
    let (app, frame) = (&mut w.app, &mut w.frame);
    let commands = if painted {
        let mut out = w.ctx.run_ui(raw, |ui| {
            eframe::App::logic(app, ui.ctx(), frame);
            eframe::App::ui(app, ui, frame);
        });
        out.textures_delta.clear();
        out.viewport_output[&ViewportId::ROOT].commands.clone()
    } else {
        let logic = |ctx: &egui::Context| eframe::App::logic(app, ctx, frame);
        let out = w.ctx.run_logic(&raw, logic);
        out.viewport_commands.into_values().flatten().collect()
    };
    commands.contains(&ViewportCommand::CancelClose)
}

/// Its popup says why, or the window of the capture while none runs.
#[test]
fn the_viewer_stays_open_while_a_command_is_at_work() {
    const WHY: &str = "The viewer stays open until the scripts have ended.";
    for painted in [true, false] {
        let mut w = hidden("fetching");
        states::at_work(&mut w.app.capture);
        assert!(refuses_close(&mut w, painted), "painted: {painted}");
        settle(&mut w);
        assert!(says(&w, WHY) && w.app.capture.open);

        let mut w = hidden("fetching");
        states::script(&mut w.app.capture, Which::After, Some(1), "$ off", &[]);
        settle(&mut w);
        assert!(!says(&w, WHY));
        assert!(refuses_close(&mut w, painted), "painted: {painted}");
        settle(&mut w);
        assert!(says(&w, WHY) && !w.app.capture.open);
        states::commands_ended(&mut w.app.capture);
        settle(&mut w);
        assert!(!says(&w, WHY) && !says(&w, "Running after.sh"));
        assert!(!refuses_close(&mut w, painted), "painted: {painted}");
    }
}

/// The recording opens behind the popup of the second script, which stays when it has failed.
#[test]
fn the_popup_stands_in_front_of_the_recording() {
    let mut w = hidden("fetching");
    states::script(&mut w.app.capture, Which::After, Some(1), "$ off", &[]);
    states::copied(&mut w.app.capture, &recording(), &[]);
    settle(&mut w);
    assert!(w.app.doc.is_some() && !w.app.capture.open);
    assert!(says(&w, "Running after.sh"));
    let told = "The script failed: exit status 3.";
    states::script(&mut w.app.capture, Which::After, None, "$ off", &[told]);
    settle(&mut w);
    assert!(says(&w, told) && says(&w, "Close"));
}

#[test]
fn a_second_loss_opens_the_window_again() {
    let mut w = hidden("running");
    for _ in 0..2 {
        lose(&mut w);
        settle(&mut w);
        assert!(told(&w));
        w.click(w.widget("Close").center());
        states::take_up(&mut w.app.capture);
        settle(&mut w);
        assert!(!w.app.capture.open);
    }
}

/// Nothing is lost with a session that has no capture.
#[test]
fn a_loss_without_a_capture_leaves_the_window_closed() {
    for name in ["connecting", "connected"] {
        let mut w = hidden(name);
        lose(&mut w);
        settle(&mut w);
        assert!(!w.app.capture.open, "{name}");
    }
}

#[test]
fn an_open_window_that_told_the_loss_stays_closed_after_its_close() {
    let mut w = hidden("running");
    w.app.capture.show_window();
    settle(&mut w);
    lose(&mut w);
    settle(&mut w);
    assert!(told(&w));
    w.click(w.widget("Close").center());
    settle(&mut w);
    assert!(!w.app.capture.open);
}

/// The click that closes the window ends in the pass that brings the loss: nobody has read it.
#[test]
fn a_loss_in_the_pass_that_closes_the_window_is_still_told() {
    let mut w = hidden("running");
    w.app.capture.show_window();
    settle(&mut w);
    let close = w.widget("Close").center();
    w.pass(vec![Event::PointerMoved(close), button(close, true)]);
    lose(&mut w);
    w.pass(vec![button(close, false)]);
    assert!(!w.app.capture.open);
    settle(&mut w);
    assert!(told(&w));
}

/// The keys go on into the search field and do there what they do without the dialog.
#[test]
fn typing_in_the_search_goes_on() {
    let mut w = hidden("running");
    w.key(Key::F, Modifiers::COMMAND);
    w.pass(vec![]);
    w.pass(vec![Event::Text("vl".to_owned())]);
    lose(&mut w);
    for (key, text) in [(Key::Space, " "), (Key::Num1, "1"), (Key::Num8, "8")] {
        w.pass(vec![
            key_event(key, Modifiers::NONE),
            Event::Text(text.to_owned()),
            released(key),
        ]);
        assert!(w.ctx.text_edit_focused(), "{text:?}");
    }
    assert!(told(&w));
    assert_eq!(w.app.search.text, "vl 18");
    assert_eq!(w.focused_value().as_deref(), Some("vl 18"));
    settle(&mut w);
    for current in [0, 1] {
        w.key(Key::Enter, Modifiers::NONE);
        assert_eq!(w.app.search.current, Some(current));
    }
    w.key(Key::Escape, Modifiers::NONE);
    assert!(!w.app.search.open);
    settle(&mut w);
    assert!(told(&w), "no key pressed a button of the dialog");
}

/// The keys of the timeline stay those of the timeline.
#[test]
fn the_keys_of_the_markers_go_on() {
    let mut w = hidden("running");
    let f = vl_frames(w.run(), 17)[0];
    w.zoom_on_frame(f);
    w.key_at(Key::Num1, w.over_frame(f, 0.2));
    let edges = w.edges(f);
    lose(&mut w);
    settle(&mut w);
    w.key(Key::ArrowRight, Modifiers::NONE);
    assert_eq!(w.app.markers.m1, Some(edges[1]));
    for key in [Key::Enter, Key::Space] {
        w.key(key, Modifiers::NONE);
        assert!(told(&w), "{key:?}");
    }
    w.key(Key::Escape, Modifiers::NONE);
    assert!(w.app.markers.is_empty());
    assert!(told(&w), "Esc is the timeline's");
}

/// Presses at `from`, loses the connection on the way to `to` and lets go there: the window opens
/// only then.
fn drag_through_a_loss(w: &mut Window, from: Pos2, to: Pos2) {
    w.hover(from);
    w.pass(vec![button(from, true)]);
    for k in 1..=4u8 {
        if k == 2 {
            lose(w);
        }
        let p = from + (to - from) * (f32::from(k) / 4.0);
        w.pass(vec![Event::PointerMoved(p)]);
        assert!(!w.app.capture.open, "the button is down");
    }
    w.pass(vec![button(to, false)]);
    settle(w);
    assert!(told(w));
}

#[test]
fn a_drag_of_a_marker_goes_on() {
    let mut w = hidden("running");
    let f = vl_frames(w.run(), 17)[0];
    w.zoom_on_frame(f);
    let edges = w.edges(f);
    w.key_at(Key::Num1, w.over_frame(f, 0.2));
    let from = Pos2::new(w.x_of(edges[0]), w.over_frame(f, 0.0).y);
    let to = w.over_frame(f, 0.8);
    drag_through_a_loss(&mut w, from, to);
    assert_eq!(w.app.markers.m1, Some(edges[1]));
    assert_eq!(w.app.drag, None, "the drag ended");
}

/// The end of a drag in a viewer that loses nothing, and in one that does.
fn same_as_without_a_loss<T: PartialEq + std::fmt::Debug>(
    prepare: impl Fn(&mut Window) -> (Pos2, Pos2),
    end: impl Fn(&Window) -> T,
) {
    let mut calm = hidden("running");
    let (from, to) = prepare(&mut calm);
    let start = end(&calm);
    calm.drag(from, to);
    settle(&mut calm);
    assert_ne!(end(&calm), start, "the drag does something");
    let mut w = hidden("running");
    assert_eq!(prepare(&mut w), (from, to));
    drag_through_a_loss(&mut w, from, to);
    assert_eq!(end(&w), end(&calm));
}

#[test]
fn a_drag_of_the_overview_goes_on() {
    same_as_without_a_loss(
        |w| {
            let f = vl_frames(w.run(), 17)[0];
            w.zoom_on_frame(f);
            let y = w.geom().rows_rect.bottom() + 25.0;
            (Pos2::new(600.0, y), Pos2::new(900.0, y))
        },
        |w| w.app.view.v0_ns,
    );
}

/// The upper edge of the details panel: the line of the legend, 20 px high, with its margin of
/// 10 px stands on it.
fn details_top(w: &Window) -> f32 {
    legend::line(w).word.center().y + 20.0
}

#[test]
fn a_drag_of_the_edge_of_the_details_goes_on() {
    same_as_without_a_loss(
        |w| {
            w.app.selected = Some((0, vl_frames(w.run(), 17)[0]));
            w.app.details_open = true;
            for _ in 0..3 {
                w.pass(vec![]);
            }
            let from = Pos2::new(720.0, details_top(w));
            (from, from - Vec2::new(0.0, 60.0))
        },
        details_top,
    );
}

/// The user looks for a file while the connection is lost: the window opens behind the chooser,
/// whose answer counts as ever, and the dialog can be used afterwards.
#[test]
fn a_loss_behind_the_file_chooser_leaves_its_answer() {
    let mut w = hidden("running");
    let screen = StandIn::default();
    w.app.chooser = screen.chooser();
    w.click(w.widget("Open…").center());
    w.pass(vec![]);
    assert_eq!(screen.shown(), [What::Capture]);
    lose(&mut w);
    settle(&mut w);
    assert!(told(&w));
    assert_eq!(screen.shown(), [What::Capture], "still open, and no other");
    screen.choose(Some(&recording()));
    settle(&mut w);
    assert_eq!(w.app.doc.as_ref().unwrap().name, "tx_100.pcap");
    assert!(told(&w));
    w.click(w.widget("Close").center());
    settle(&mut w);
    assert!(!w.app.capture.open);
}
