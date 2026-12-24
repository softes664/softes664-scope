// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The open list of configuration tables with its search field, drawn by egui without a screen.

use egui::accesskit::Role;
use egui::{Event, Key, Modifiers, MouseWheelSource, PointerButton, Pos2, Rect, TouchPhase};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT as _, Queryable as _};

use super::dialog::{SMALL, WINDOW, harness};
use super::states::many_tables;
use super::*;
use crate::gui::capture::form::List;
use crate::gui::capture::words;

const FIELD: &str = "Search tables";
const NONE: &str = "No table has this in its name or folder.";

type Dialogs = Harness<'static, Dialog>;

/// The dialog with [`many_tables`] and, if given, the one at `chosen` read; its list is closed.
fn closed(chosen: Option<usize>, size: egui::Vec2) -> Dialogs {
    let mut d = Dialog::new();
    d.m = connected();
    d.m.tables = many_tables();
    d.m.choose_end_system("es-1");
    if let Some(i) = chosen {
        let path = d.m.tables[i].path.clone();
        choose_table(&mut d.m, &path, Ok(good_table(100)));
    }
    d.show_window();
    harness(d, size)
}

/// The same with the list open and drawn.
fn open(chosen: Option<usize>, size: egui::Vec2) -> Dialogs {
    let mut h = closed(chosen, size);
    if size == WINDOW {
        open_list(&mut h);
    } else {
        // one scrolls to the drop-down first
        h.state_mut().unfolded.turn(Some(List::Tables));
    }
    h.run_steps(30);
    h
}

/// Clicks the drop-down of the tables; the list is not drawn yet.
fn open_list(h: &mut Dialogs) {
    let boxes: Vec<Rect> = h
        .query_all_by_role(Role::ComboBox)
        .map(|n| n.rect())
        .collect();
    click(h, boxes[1].center());
}

fn button(pos: Pos2, pressed: bool) -> Event {
    Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    }
}

fn click(h: &mut Dialogs, at: Pos2) {
    h.event(Event::PointerMoved(at));
    h.event(button(at, true));
    h.event(button(at, false));
    h.step();
}

fn type_in(h: &mut Dialogs, text: &str) {
    h.event(Event::Text(text.to_owned()));
    h.run_steps(4);
}

fn pressed(key: Key, modifiers: Modifiers) -> Event {
    Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers,
    }
}

/// The next pass, with all of `events`. (The harness gives each event of its queue a pass.)
fn pass(h: &mut Dialogs, events: impl IntoIterator<Item = Event>) {
    h.input_mut().events.extend(events);
    h.step();
}

/// Types `text` and presses `keys` after it, all in one pass, as in a slow one.
fn type_and_press(h: &mut Dialogs, text: &str, keys: &[Key]) {
    let keys = keys.iter().map(|key| pressed(*key, Modifiers::NONE));
    let text = Event::Text(text.to_owned());
    pass(h, std::iter::once(text).chain(keys));
    h.run_steps(2);
}

fn press(h: &mut Dialogs, key: Key, times: usize) {
    for _ in 0..times {
        h.key_press(key);
        h.run_steps(2);
    }
}

/// The rows of the open list, as a screen reader names them.
fn rows(h: &Dialogs) -> Vec<String> {
    h.query_all_by_role(Role::ListBoxOption)
        .map(|n| n.accesskit_node().label().expect("a name"))
        .collect()
}

fn row(h: &Dialogs, name: &str) -> Rect {
    h.get_by_role_and_label(Role::ListBoxOption, name).rect()
}

fn is_open(h: &Dialogs) -> bool {
    assert!(h.state().open, "the dialog stays");
    let open = h.state().unfolded.list == Some(List::Tables);
    assert_eq!(h.query_by_label(FIELD).is_some(), open, "field and list");
    open
}

/// The path of the chosen table.
fn chosen(h: &Dialogs) -> Option<String> {
    match &h.state().m.table.as_ref()?.origin {
        Origin::Machine(path) => Some(path.clone()),
        Origin::Here => None,
    }
}

/// What Enter takes now: its path.
fn taken(h: &mut Dialogs) -> String {
    press(h, Key::Enter, 1);
    assert!(!is_open(h), "closed by the choice");
    chosen(h).expect("a table")
}

#[test]
fn one_can_type_right_after_the_click_that_opens_the_list() {
    let mut h = closed(None, WINDOW);
    open_list(&mut h);
    type_in(&mut h, "tx_100");
    assert_eq!(
        rows(&h),
        [
            "tx_100_idle.table.bin, nightly",
            "tx_100_idle.table.bin, tables",
            "tx_100_burst.table.bin",
            "tx_100_jitter.table.bin",
            "replay.table.bin, …/tx_100_review",
        ]
    );
    assert_eq!(taken(&mut h), "/srv/builds/nightly/tx_100_idle.table.bin");
}

#[test]
fn up_and_down_move_the_mark_and_enter_takes_it() {
    let mut h = open(None, WINDOW);
    type_in(&mut h, "tx_100");
    press(&mut h, Key::ArrowDown, 3);
    press(&mut h, Key::ArrowUp, 1);
    assert_eq!(taken(&mut h), "/srv/scope/tables/tx_100_burst.table.bin");
    // the keys see the rows of the text before them
    let mut h = open(None, WINDOW);
    type_and_press(&mut h, "tx_100", &[Key::ArrowDown, Key::Enter]);
    let second = "/srv/scope/tables/tx_100_idle.table.bin";
    assert_eq!(chosen(&h).as_deref(), Some(second));
}

/// The first pass with the list, in which egui still moves the keyboard on an arrow.
#[test]
fn an_arrow_right_after_opening_moves_the_mark_not_the_keyboard() {
    let mut h = closed(None, WINDOW);
    open_list(&mut h);
    h.key_press(Key::ArrowDown);
    h.run_steps(3);
    assert_eq!(taken(&mut h), many_tables()[1].path);
    let mut h = closed(None, WINDOW);
    open_list(&mut h);
    h.key_press(Key::ArrowDown);
    h.run_steps(3);
    type_in(&mut h, "jitter tx_100");
    assert_eq!(rows(&h), ["tx_100_jitter.table.bin"], "it still types");
    let mut h = closed(None, WINDOW);
    open_list(&mut h);
    press(&mut h, Key::Escape, 1);
    assert!(!is_open(&h));
}

/// Tab would move the keyboard to a button, which Enter then presses.
#[test]
fn tab_does_nothing_while_the_list_is_open() {
    let by_enter = |h: &mut Dialogs| {
        let field = h.query_all_by_role(Role::ComboBox).nth(1);
        field.expect("the drop-down").focus();
        h.step();
        pass(h, [pressed(Key::Enter, Modifiers::NONE)]);
    };
    for modifiers in [Modifiers::NONE, Modifiers::SHIFT] {
        for (way, open) in [
            ("a click", &open_list as &dyn Fn(&mut Dialogs)),
            ("Enter", &by_enter),
        ] {
            for passes in [0, 4] {
                let at = format!("{modifiers:?}, {way}, {passes}");
                // with a table chosen there are fields and buttons after the list
                let mut h = closed(Some(50), WINDOW);
                open(&mut h);
                assert!(h.state().unfolded.list == Some(List::Tables), "{at}");
                assert!(h.query_by_label(FIELD).is_none(), "{at}: drawn already");
                h.run_steps(passes);
                for _ in 0..2 {
                    pass(&mut h, [pressed(Key::Tab, modifiers)]);
                    // the one that opened the list is up again
                    h.key_up(Key::Enter);
                    h.run_steps(3);
                }
                assert!(is_open(&h), "{at}");
                press(&mut h, Key::ArrowDown, 1);
                assert_eq!(taken(&mut h), many_tables()[51].path, "{at}");
                assert_eq!(h.state().m.phase, Phase::Ready, "{at}");
            }
        }
    }
}

/// The Enter that opened the list, held a little too long, repeats.
#[test]
fn an_enter_still_held_takes_nothing() {
    let mut h = closed(None, WINDOW);
    let held = pressed(Key::Enter, Modifiers::NONE);
    h.event(held.clone());
    open_list(&mut h);
    h.event(held);
    h.run_steps(2);
    assert!(is_open(&h));
    assert_eq!(chosen(&h), None);
}

#[test]
fn the_chosen_table_is_marked_when_the_list_opens() {
    let mut h = open(Some(50), WINDOW);
    press(&mut h, Key::ArrowDown, 1);
    assert_eq!(taken(&mut h), many_tables()[51].path);
}

/// After each change of the text Enter takes the first row, whatever was marked or is chosen; with
/// the text cleared again the chosen table, as on opening.
#[test]
fn every_change_of_the_text_marks_the_first_row() {
    let all = many_tables();
    let jitter = 14;
    assert!(all[jitter].path.ends_with("/tx_100_jitter.table.bin"));
    let nightly = "/srv/builds/nightly/tx_100_idle.table.bin";

    let mut h = open(Some(jitter), WINDOW);
    type_and_press(&mut h, "tx_100", &[Key::Enter]);
    assert_eq!(chosen(&h).as_deref(), Some(nightly));

    // the marked row is the third one under the longer text too
    let mut h = open(Some(jitter), WINDOW);
    type_in(&mut h, "tx_10");
    press(&mut h, Key::ArrowDown, 10);
    type_in(&mut h, "0");
    assert_eq!(taken(&mut h), nightly);

    let mut h = open(Some(jitter), WINDOW);
    type_in(&mut h, "es_1");
    press(&mut h, Key::ArrowDown, 2);
    press(&mut h, Key::Backspace, 4);
    assert_eq!(rows(&h).len(), all.len());
    let view = h.get_by_label(FIELD).rect().bottom();
    assert!(row(&h, "tx_100_jitter.table.bin").top() >= view, "in view");
    press(&mut h, Key::ArrowDown, 1);
    assert_eq!(taken(&mut h), all[jitter + 1].path);
}

/// `tx_10.bin` stands below `tx_100.bin` in the list.
#[test]
fn a_whole_name_and_enter_take_that_table() {
    let temp = tempfile::tempdir().unwrap();
    for text in ["tx_10", " Tx_10.bin "] {
        let mut h = harness(super::states::dialog("tables-exact", temp.path()), WINDOW);
        press(&mut h, Key::Backspace, 5);
        type_and_press(&mut h, text, &[Key::Enter]);
        assert!(!is_open(&h));
        let path = "/srv/scope/tables/tx_10.bin";
        assert_eq!(chosen(&h).as_deref(), Some(path), "{text:?}");
    }
}

#[test]
fn esc_closes_the_list_alone_and_its_text_is_gone() {
    let mut h = open(Some(50), WINDOW);
    let before = h.state().m.table.clone();
    type_in(&mut h, "tx_100");
    press(&mut h, Key::ArrowDown, 2);
    press(&mut h, Key::Escape, 1);
    assert!(!is_open(&h));
    assert_eq!(h.state().m.table, before, "nothing chosen");
    open_list(&mut h);
    h.run_steps(4);
    assert_eq!(rows(&h).len(), 100);
    press(&mut h, Key::ArrowUp, 1);
    assert_eq!(taken(&mut h), many_tables()[49].path, "the mark too");
}

/// Enter takes nothing when nothing is found, and never presses Start.
#[test]
fn nothing_found_is_said_and_enter_takes_nothing() {
    let mut h = open(Some(50), WINDOW);
    let before = h.state().m.table.clone();
    type_in(&mut h, "tx_999");
    assert_eq!(rows(&h), [""; 0]);
    assert!(h.query_by_label(NONE).is_some());
    press(&mut h, Key::Enter, 2);
    assert!(is_open(&h));
    assert_eq!(h.state().m.table, before);
    assert_eq!(h.state().m.phase, Phase::Ready);
    press(&mut h, Key::Backspace, 3);
    assert!(h.query_by_label(NONE).is_none());
    assert_eq!(taken(&mut h), "/srv/builds/nightly/tx_100_idle.table.bin");
    assert_eq!(h.state().m.phase, Phase::Ready, "a table, not the start");
}

#[test]
fn a_click_in_the_field_keeps_the_list_and_one_elsewhere_closes_it() {
    let mut h = open(None, WINDOW);
    type_in(&mut h, "tx_100");
    let field = h.get_by_label(FIELD).rect();
    for at in [field.center(), field.left_center() - egui::vec2(8.0, 0.0)] {
        click(&mut h, at);
        h.run_steps(2);
        assert!(is_open(&h), "{at:?}");
    }
    type_in(&mut h, " jitter");
    assert_eq!(rows(&h), ["tx_100_jitter.table.bin"], "it still types");
    let at = row(&h, "tx_100_jitter.table.bin").center();
    // under the only row the list is empty
    click(&mut h, at + egui::vec2(0.0, 80.0));
    h.run_steps(2);
    assert!(is_open(&h));
    type_in(&mut h, "x");
    assert!(rows(&h).is_empty(), "the keyboard is back in the field");
    click(&mut h, egui::pos2(5.0, 5.0));
    h.run_steps(2);
    assert!(!is_open(&h));
    assert_eq!(chosen(&h), None);
}

/// The marked row is always in view under the field, which stays where it is, and the list keeps
/// its height whatever is typed; also in the least window.
#[test]
fn the_marked_row_stays_in_view_and_nothing_jumps() {
    let all = many_tables();
    for size in [WINDOW, SMALL] {
        let mut h = open(Some(50), size);
        let field = h.get_by_label(FIELD).rect();
        let start = h.get_by_label("Start capture").rect();
        let title = h.get_by_label("Close").rect();
        assert!(field.top() > title.bottom(), "{size:?}: {field:?}");
        let name = |i: usize| all[i].path.rsplit('/').next().unwrap().to_owned();
        let in_view = |h: &Dialogs, i: usize| {
            let r = row(h, &name(i));
            assert_eq!(h.get_by_label(FIELD).rect(), field, "{size:?}, {i}");
            assert!(r.top() >= field.bottom(), "{size:?}, {i}: {r:?}");
            assert!(r.bottom() <= start.top(), "{size:?}, {i}: {r:?}");
        };
        in_view(&h, 50);
        press(&mut h, Key::ArrowDown, 20);
        in_view(&h, 70);
        press(&mut h, Key::ArrowUp, 45);
        in_view(&h, 25);
        for text in ["tx_100", " idle", " nothing"] {
            type_in(&mut h, text);
            assert_eq!(h.get_by_label(FIELD).rect(), field, "{size:?}: {text}");
            assert_eq!(h.get_by_label("Start capture").rect(), start, "{text}");
        }
    }
}

/// In the least window whole rows show under the field, and the list can be walked to its end.
#[test]
fn the_least_window_has_room_for_the_list() {
    let mut h = open(Some(98), SMALL);
    let end = h.get_by_label("Start capture").rect().top();
    let field = h.get_by_label(FIELD).rect().bottom();
    let rows = h.query_all_by_role(Role::ListBoxOption).map(|n| n.rect());
    let whole = rows.filter(|r| r.top() >= field && r.bottom() <= end);
    assert!(whole.count() >= 3);
    press(&mut h, Key::ArrowDown, 3);
    let last = h.query_all_by_role(Role::ListBoxOption).last().unwrap();
    assert!(last.rect().bottom() <= end, "{:?}", last.rect());
}

/// The mark follows the pointer when that moves, and a pointer at rest leaves it to the keys.
#[test]
fn the_mouse_and_the_keys_move_one_mark() {
    let mut h = open(None, WINDOW);
    let at = row(&h, "tx_10_idle.table.bin").center();
    h.event(Event::PointerMoved(at));
    h.run_steps(2);
    press(&mut h, Key::ArrowDown, 1);
    assert_eq!(taken(&mut h), "/srv/scope/tables/tx_10_burst.table.bin");

    // rows that the keys or the text bring under the pointer are not marked by it
    let mut h = open(None, WINDOW);
    h.event(Event::PointerMoved(at));
    h.run_steps(2);
    press(&mut h, Key::ArrowDown, 30);
    assert_eq!(taken(&mut h), many_tables()[34].path);
    let mut h = open(None, WINDOW);
    h.event(Event::PointerMoved(at));
    h.run_steps(2);
    type_in(&mut h, "rx_250");
    assert_eq!(taken(&mut h), "/srv/builds/nightly/rx_250_long.table.bin");

    // the wheel brings other rows under the pointer: the mark goes with it
    let mut h = open(None, WINDOW);
    h.event(Event::PointerMoved(at));
    h.run_steps(2);
    h.event(Event::MouseWheel {
        unit: egui::MouseWheelUnit::Point,
        delta: egui::vec2(0.0, -400.0),
        phase: egui::TouchPhase::Move,
        source: egui::MouseWheelSource::Unknown,
        modifiers: Modifiers::NONE,
    });
    h.run_steps(40);
    let first = row(&h, "replay.table.bin").top() - 40.0;
    let under = ((at.y - first) / 40.0) as usize;
    assert!(under > 5, "it scrolled: {under}");
    assert_eq!(taken(&mut h), many_tables()[under].path);
}

fn wheel(phase: TouchPhase, source: MouseWheelSource, y: f32) -> Event {
    Event::MouseWheel {
        unit: egui::MouseWheelUnit::Point,
        delta: egui::vec2(0.0, y),
        phase,
        source,
        modifiers: Modifiers::NONE,
    }
}

/// The open list with the pointer over one of its rows.
fn pointed_at() -> Dialogs {
    let mut h = open(None, WINDOW);
    let at = row(&h, "tx_10_idle.table.bin").center();
    h.event(Event::PointerMoved(at));
    h.run_steps(2);
    h
}

/// The same with `tx_` typed while a scroll runs: a flick of the trackpad that goes on by itself,
/// or with the fingers still down.
fn typed_into_a_scroll(source: MouseWheelSource) -> Dialogs {
    let mut h = pointed_at();
    h.event(wheel(TouchPhase::Start, source, 0.0));
    h.event(wheel(TouchPhase::Move, source, -4.0));
    h.step();
    let more = wheel(TouchPhase::Move, source, -4.0);
    pass(&mut h, [Event::Text("tx_".into()), more]);
    for _ in 0..5 {
        h.event(wheel(TouchPhase::Move, source, -4.0));
        h.step();
    }
    h
}

/// The first row after a change of the text stays marked while a scroll from before it goes on.
#[test]
fn a_scroll_that_runs_on_leaves_the_mark_to_the_text() {
    let first = "/srv/builds/nightly/tx_100_idle.table.bin";
    for source in [MouseWheelSource::Momentum, MouseWheelSource::Trackpad] {
        let mut h = typed_into_a_scroll(source);
        assert_eq!(taken(&mut h), first, "{source:?}");
    }
    // the fingers leave the trackpad, after the letter or in its pass, and the list runs on
    let trackpad = MouseWheelSource::Trackpad;
    let momentum = MouseWheelSource::Momentum;
    let end = || wheel(TouchPhase::End, trackpad, 0.0);
    let later = typed_into_a_scroll(trackpad);
    later.event(end());
    let mut with_it = pointed_at();
    with_it.event(wheel(TouchPhase::Start, trackpad, 0.0));
    with_it.event(wheel(TouchPhase::Move, trackpad, -4.0));
    with_it.step();
    pass(&mut with_it, [end(), Event::Text("tx_".into())]);
    for (what, mut h) in [("later", later), ("in its pass", with_it)] {
        h.run_steps(3);
        h.event(wheel(TouchPhase::Start, momentum, 0.0));
        h.event(wheel(TouchPhase::Move, momentum, -4.0));
        h.step();
        assert_eq!(taken(&mut h), first, "{what}");
    }

    // a wheel has no start and no end, and egui makes a scroll of several passes of it
    let mut h = pointed_at();
    h.event(wheel(TouchPhase::Move, MouseWheelSource::Unknown, -100.0));
    h.step();
    h.event(Event::Text("tx_".into()));
    h.step();
    for _ in 0..2 {
        let before = row(&h, "tx_10_idle.table.bin").top();
        h.step();
        let after = row(&h, "tx_10_idle.table.bin").top();
        assert!(after < before, "nothing left of the scroll");
    }
    assert_eq!(taken(&mut h), first);
}

#[test]
fn the_mark_follows_the_pointer_again_after_a_move_or_a_new_scroll() {
    let first = "/srv/builds/nightly/tx_100_idle.table.bin";
    let trackpad = MouseWheelSource::Trackpad;
    let momentum = MouseWheelSource::Momentum;
    let move_on = |h: &mut Dialogs| {
        let at = h.ctx.input(|i| i.pointer.latest_pos()).unwrap();
        h.event(Event::PointerMoved(at + egui::vec2(3.0, 0.0)));
    };
    let scroll = |h: &mut Dialogs| {
        h.event(wheel(TouchPhase::End, momentum, 0.0));
        h.event(wheel(TouchPhase::Start, trackpad, 0.0));
        h.event(wheel(TouchPhase::Move, trackpad, -4.0));
    };
    let turn_the_wheel = |h: &mut Dialogs| {
        h.event(wheel(TouchPhase::Move, MouseWheelSource::Wheel, -4.0));
    };
    let lift_and_turn = |h: &mut Dialogs| {
        h.event(wheel(TouchPhase::End, trackpad, 0.0));
        h.run_steps(2);
        turn_the_wheel(h);
    };
    for (what, source, by) in [
        ("a move", momentum, &move_on as &dyn Fn(&mut Dialogs)),
        ("a scroll", momentum, &scroll),
        ("a wheel in the momentum", momentum, &turn_the_wheel),
        ("a wheel after the fingers", trackpad, &lift_and_turn),
    ] {
        let mut h = typed_into_a_scroll(source);
        by(&mut h);
        h.run_steps(2);
        assert_ne!(taken(&mut h), first, "{what}");
    }
}

#[test]
fn a_click_takes_the_row_it_hits() {
    let mut h = open(None, WINDOW);
    type_in(&mut h, "tx_100");
    let at = row(&h, "tx_100_burst.table.bin").center();
    click(&mut h, at);
    h.run_steps(2);
    assert!(!is_open(&h));
    let path = "/srv/scope/tables/tx_100_burst.table.bin";
    assert_eq!(chosen(&h).as_deref(), Some(path));
}

/// Tables come only with a new connection: a lost one closes the list, so the mark of one set of
/// tables never stands on another.
#[test]
fn a_lost_connection_closes_the_list() {
    let mut h = open(None, WINDOW);
    type_in(&mut h, "tx_100");
    let m = &mut h.state_mut().m;
    m.on(Report::Failed(vec![Line::error(words::CONNECTION_LOST)]));
    h.run_steps(2);
    assert!(!is_open(&h));
    assert_eq!(h.state().unfolded.search.text, "");
}

#[test]
fn the_list_of_end_systems_has_no_search() {
    let mut h = closed(None, WINDOW);
    let at = h.query_all_by_role(Role::ComboBox).next().unwrap().rect();
    click(&mut h, at.center());
    h.run_steps(2);
    assert_eq!(h.state().unfolded.list, Some(List::EndSystems));
    assert!(h.query_by_label(FIELD).is_none());
    assert_eq!(rows(&h), ["es-1", "es-2"]);
}
