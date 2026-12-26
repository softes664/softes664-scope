// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The window, drawn by egui without a screen.

use std::process::{Command, Stdio};

use egui::accesskit::Role;
use egui::epaint::TextShape;
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT as _, Queryable as _};

use super::*;
use crate::gui::capture::dialog::{SIDE, WIDTH};
use crate::gui::capture::form::{Action, channels_text, end_button};
use crate::gui::capture::words;
use crate::gui::chooser::tests::StandIn;
use crate::gui::palette as pal;

/// Size of the viewer's window, points, and the least it can have.
pub(super) const WINDOW: egui::Vec2 = egui::vec2(1440.0, 900.0);
pub(super) const SMALL: egui::Vec2 = egui::vec2(640.0, 360.0);

pub(super) fn harness(d: Dialog, size: egui::Vec2) -> Harness<'static, Dialog> {
    let mut chooser = StandIn::default().chooser();
    let mut h = Harness::builder()
        .with_size(size)
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(
            move |ui, d: &mut Dialog| {
                let ctx = ui.ctx().clone();
                d.ui(&ctx, &mut chooser);
            },
            d,
        );
    h.run_steps(4);
    h
}

/// The open dialog with the state `m`, drawn.
fn shown(m: Machine) -> Harness<'static, Dialog> {
    shown_at(m, WINDOW)
}

/// As [`shown`], in a window of this size.
pub(super) fn shown_at(m: Machine, size: egui::Vec2) -> Harness<'static, Dialog> {
    let mut d = Dialog::new();
    d.m = m;
    d.show_window();
    harness(d, size)
}

pub(super) fn off(h: &Harness<'_, Dialog>, label: &str) -> bool {
    h.get_by_label(label).accesskit_node().is_disabled()
}

fn click(h: &mut Harness<'_, Dialog>, label: &str) {
    h.get_by_label(label).click();
    h.run_steps(3);
}

#[test]
fn a_part_appears_when_the_one_before_is_settled() {
    let parts = |m: Machine| {
        let h = shown(m);
        [
            "Disconnect",
            "End System",
            "Channel A, port eth1",
            "Configuration table of es-1",
            "More options",
            "Start capture",
        ]
        .map(|label| h.query_all_by_label_contains(label).next().is_some())
    };
    let new = Machine::new(Ok(PathBuf::from("/out")));
    assert_eq!(parts(new), [false; 6]);
    assert_eq!(parts(connecting()), [false; 6]);
    let mut m = connected();
    assert_eq!(parts(m.clone()), [true, true, false, false, false, false]);
    m.choose_end_system("es-1");
    assert_eq!(parts(m), [true, true, true, true, false, false]);
    assert_eq!(parts(ready()), [true; 6]);
}

#[test]
fn a_bad_address_shows_its_reason() {
    let mut m = Machine::new(Ok(PathBuf::from("/out")));
    m.address = "http://bench".into();
    let why = m.address_error().unwrap();
    let mut h = shown(m);
    assert!(h.query_by_label(&why).is_some(), "no line {why:?}");
    assert!(off(&h, "Connect"));
    h.state_mut().m.address = ADDRESS.into();
    h.run_steps(2);
    assert!(h.query_by_label(&why).is_none());
    assert!(!off(&h, "Connect"));
}

/// The walk through the form with the pointer: an item of a list, a tick, More options.
#[test]
fn the_form_takes_clicks() {
    let mut h = shown(connected());
    // the heading has the name too; the drop-down is the one that opens
    let field = |h: &Harness<'_, Dialog>| h.get_by_role(Role::ComboBox).rect();
    let at = field(&h).center();
    let press = |h: &mut Harness<'_, Dialog>, at: egui::Pos2| {
        h.hover_at(at);
        for pressed in [true, false] {
            h.event(egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            });
        }
        h.run_steps(3);
    };
    press(&mut h, at);
    let item = h.get_by_label("es-1").rect().center();
    press(&mut h, item);
    assert_eq!(h.state().m.end_system.as_deref(), Some("es-1"));
    assert_eq!(h.state().unfolded.list, None, "closed by the choice");
    let row = h.get_by_label("Channel B, port eth2, cable connected");
    let row = row.rect().center();
    press(&mut h, row);
    assert!(!h.state().m.channels()[1].ticked);

    // a click elsewhere closes a list and chooses nothing
    press(&mut h, at);
    assert!(h.state().unfolded.list.is_some());
    press(&mut h, egui::pos2(5.0, 5.0));
    assert_eq!(h.state().unfolded.list, None);
    assert_eq!(h.state().m.end_system.as_deref(), Some("es-1"));

    let mut h = shown(ready());
    assert!(h.query_by_label("Note").is_none());
    click(&mut h, "More options");
    assert!(h.query_all_by_label("Note").next().is_some());
    assert!(h.query_all_by_label_contains("delay").next().is_none());
    click(&mut h, "Start capture");
    assert_eq!(h.state().m.phase, Phase::Starting);
    assert!(off(&h, "Starting…") && off(&h, "Disconnect"));
}

/// A channel's row: its port, the speed of the table once there is one, and its link.
#[test]
fn a_channel_row_tells_port_speed_and_link() {
    let temp = tempfile::tempdir().unwrap();
    let h = harness(states::dialog("no-link", temp.path()), WINDOW);
    for row in [
        "Channel A, port eth1, 100 Mb/s, cable connected",
        "Channel B, port eth2, 100 Mb/s, no link",
    ] {
        assert!(h.query_by_label(row).is_some(), "{row}");
    }
    assert!(!off(&h, "Start capture"), "no link does not block Start");
}

#[test]
fn a_running_capture_has_stop_and_the_agents_numbers() {
    let h = shown(resumed());
    assert!(!off(&h, "Stop capture") && !off(&h, "Disconnect"));
    assert!(h.query_by_label("Recording, 1:05, 50.0 kB").is_some());
    assert!(
        h.query_by_label("Channel A, port eth1, 500 frames")
            .is_some()
    );
}

#[test]
fn no_internal_word_shows() {
    let temp = tempfile::tempdir().unwrap();
    for name in states::STATES {
        let h = harness(states::dialog(name, temp.path()), WINDOW);
        let shown = format!("{:?}", h.root());
        for word in [
            env!("CARGO_PKG_VERSION"),
            "agent ",
            "HW stamps",
            "sha256",
            "reservation",
            "resum",
            "token",
        ] {
            assert!(!shown.contains(word), "{name}: {word:?}");
        }
    }
}

/// The window is only hidden, whatever goes on in it.
#[test]
fn closing_the_window_keeps_the_session_and_the_capture() {
    let mut h = shown(resumed());
    click(&mut h, "Close");
    assert!(!h.state().open);
    assert!(matches!(h.state().m.phase, Phase::Running { .. }));
    assert_eq!(h.state().button_label(), "Capture (running)…");
    h.state_mut().show_window();
    h.run_steps(2);
    assert!(h.query_by_label("Recording, 1:05, 50.0 kB").is_some());
    assert!(!off(&h, "Stop capture"));

    let mut h = shown(connected());
    h.state_mut().open = false;
    h.run_steps(2);
    assert_eq!(h.state().m.phase, Phase::Ready);
    assert_eq!(h.state().button_label(), "Capture…");
}

/// Who uses the End System stands under it; Start is off and nothing is told of the capture there.
#[test]
fn an_end_system_in_use_shows_by_whom() {
    let temp = tempfile::tempdir().unwrap();
    for (state, text) in [
        ("in-use", "es-1 is in use by alice@laptop: board test."),
        ("captured", "es-1 is being captured by another program."),
    ] {
        let mut h = harness(states::dialog(state, temp.path()), WINDOW);
        let line = h.get_by_label(text).rect();
        assert_eq!(
            label_look(&h, text),
            [pal::TEXT_ERROR],
            "{state}: stands out"
        );
        let field = h.get_by_role_and_label(Role::ComboBox, "End System").rect();
        let channel = h.get_by_label_contains("Channel A").rect();
        assert!(
            field.bottom() < line.top() && line.bottom() < channel.top(),
            "{state}"
        );
        assert!(
            off(&h, "Start capture") && !off(&h, "Disconnect"),
            "{state}"
        );
        assert!(h.query_by_label("Stop capture").is_none(), "{state}");
        let ground = |h: &Harness<'_, Dialog>| {
            let end = end_button(&h.state().m);
            end.unwrap().ground
        };
        assert_eq!(ground(&h), pal::DIALOG_BUTTON, "{state}: grey");
        let copying = harness(states::dialog("fetching", temp.path()), WINDOW);
        assert!(off(&copying, "Disconnect"));
        let dim = label_look(&copying, "Disconnect");
        assert_eq!(label_look(&h, "Start capture"), dim, "{state}: label");
        for told in ["Recording", "frames"] {
            let shown = h.query_all_by_label_contains(told).count();
            assert_eq!(shown, 0, "{state}: {told}");
        }

        h.state_mut().m.on(Report::Links {
            ports: ports(),
            taken: Vec::new(),
        });
        h.run_steps(2);
        assert!(h.query_by_label(text).is_none(), "{state}: free again");
        assert!(!off(&h, "Start capture"), "{state}");
        assert_eq!(ground(&h), pal::CAPTURE_START, "{state}");
    }
}

/// A long name and a long reason wrap inside the window, at each size, also without a space.
#[test]
fn long_texts_of_others_stay_inside_the_window() {
    let temp = tempfile::tempdir().unwrap();
    for size in [WINDOW, SMALL] {
        let part = "is in use by";
        for state in ["in-use-long", "start-refused"] {
            let h = harness(states::dialog(state, temp.path()), size);
            let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, size);
            let inside =
                screen.shrink2(egui::vec2((size.x - (WIDTH - 2.0 * SIDE)) / 2.0 - 0.5, 0.0));
            let line = h.get_by_label_contains(part).rect();
            assert!(line.height() > 30.0, "{state}: more than a row: {line:?}");
            let across = inside.x_range().contains(line.left()) && line.right() <= inside.right();
            assert!(across, "{state} at {size:?}: {line:?}");
            if state == "in-use-long" {
                let end = h.get_by_label("Start capture").rect();
                assert!(line.bottom() < end.top(), "in view at {size:?}: {line:?}");
            }
            for painted in painted(&h, part) {
                let painted = painted.visual_bounding_rect();
                assert!(
                    painted.right() <= inside.right() + 0.5,
                    "{state}: {painted:?}"
                );
            }
        }
    }
}

/// The longest name and reason in the refusal of a Stop: some rows of them under the button, which
/// stays in reach.
#[test]
fn a_long_refusal_leaves_the_button_in_reach() {
    let who = "capture-workstation-".repeat(10);
    let why = "a comparison of both networks ".repeat(7);
    let msg = format!("es-1 is reserved by {who}: {}", &why[..200]);
    for size in [WINDOW, SMALL] {
        let mut m = resumed();
        m.stop().unwrap();
        m.on(Report::StopRefused(words::not_stopped(&msg)));
        let h = shown_at(m, size);
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, size);
        let button = h.get_by_label("Stop capture").rect();
        assert!(screen.contains_rect(button), "{size:?}: {button:?}");
        let title = h.get_by_label("Close").rect();
        assert!(button.top() > title.bottom(), "{size:?}: {button:?}");
        let refused = h.get_by_label("The capture was not stopped.").rect();
        let text = h.get_by_label_contains("is reserved by").rect();
        assert!(button.bottom() < refused.top() && refused.bottom() < text.top());
        assert!(screen.contains_rect(text), "{size:?}: {text:?}");
        // the rows of the short line above it
        let rows = text.height() / refused.height();
        assert!((1.5..4.5).contains(&rows), "{size:?}: {rows} rows");
        for painted in painted(&h, "is reserved by") {
            let painted = painted.visual_bounding_rect();
            let across = button.x_range();
            assert!(
                painted.left() >= across.min - 0.5 && painted.right() <= across.max + 0.5,
                "{size:?}: {painted:?} beside {button:?}"
            );
        }
    }
}

/// The colour of each painting of the label `text`; strong text is painted more than once.
fn label_look(h: &Harness<'_, Dialog>, text: &str) -> Vec<egui::Color32> {
    let texts = painted(h, text);
    let colours = texts.iter().map(|t| t.galley.job.sections[0].format.color);
    colours.collect()
}

/// Each text with `part` in it as it is painted.
fn painted(h: &Harness<'_, Dialog>, part: &str) -> Vec<TextShape> {
    let mut texts = all_painted(h);
    texts.retain(|t| t.galley.text().contains(part));
    assert!(!texts.is_empty(), "{part} is not painted");
    texts
}

/// Every text as it is painted.
pub(super) fn all_painted(h: &Harness<'_, Dialog>) -> Vec<TextShape> {
    fn flat(shape: &egui::Shape, out: &mut Vec<TextShape>) {
        match shape {
            egui::Shape::Vec(v) => v.iter().for_each(|s| flat(s, out)),
            egui::Shape::Text(t) => out.push(t.clone()),
            _ => {}
        }
    }
    let mut out = Vec::new();
    for c in &h.output().shapes {
        flat(&c.shape, &mut out);
    }
    out
}

/// After a good copy the window makes room for the file; it stays to name a card that was not put
/// back, and one that was closed meanwhile stays closed.
#[test]
fn the_window_stays_after_the_copy_only_to_name_a_card() {
    let card = "The capture machine could not check network card eth1.";
    for (left, closed, open) in [
        (None, false, false),
        (Some(card), false, true),
        (Some(card), true, false),
    ] {
        let mut m = resumed();
        m.stop().unwrap();
        let mut h = shown(m);
        if closed {
            click(&mut h, "Close");
        }
        h.state_mut().m.on(Report::Fetched {
            path: PathBuf::from("/out").join(FILE),
            card: left.map_or_else(Vec::new, error),
        });
        h.run_steps(3);
        let what = format!("{left:?}, closed: {closed}");
        assert_eq!(h.state().open, open, "{what}");
        assert_eq!(h.state_mut().m.take_opened(), None, "opened: {what}");
        h.state_mut().show_window();
        h.run_steps(2);
        let mut above = 0.0;
        for (text, colour) in [(card, pal::TEXT_ERROR), (words::SAVED, pal::DIALOG_TEXT)] {
            let top = h.query_by_label(text).map(|n| n.rect().top());
            assert_eq!(top.is_some(), left.is_some(), "{text}: {what}");
            assert!(top.is_none_or(|top| top > above), "{text}: {what}");
            above = top.unwrap_or(above);
            assert_eq!(colour_of(&h, text), left.map(|_| colour), "{text}: {what}");
        }
    }
}

/// It stays for a channel that stopped early too: the error, its cause, then the good news.
#[test]
fn the_window_stays_to_name_a_channel_that_stopped_early() {
    let mut m = resumed();
    m.stop().unwrap();
    let mut h = shown(m);
    let m = &mut h.state_mut().m;
    m.on(Report::Stopped(totals(7, &[("eth1", "the clock moved")])));
    m.on(Report::Fetched {
        path: PathBuf::from("/out").join(FILE),
        card: Vec::new(),
    });
    h.run_steps(3);
    assert!(h.state().open);
    let early = "Channel A stopped recording early: later frames are missing.";
    let lines = [
        (early, pal::TEXT_ERROR),
        ("The clock moved.", pal::DIALOG_WEAK),
        (words::SAVED, pal::DIALOG_TEXT),
    ];
    let mut above = 0.0;
    for (text, colour) in lines {
        let top = h.get_by_label(text).rect().top();
        assert!(top > above, "{text}");
        above = top;
        assert_eq!(colour_of(&h, text), Some(colour), "{text}");
    }
}

/// The colour `text` is painted in.
pub(super) fn colour_of(h: &Harness<'_, Dialog>, text: &str) -> Option<egui::Color32> {
    let texts = all_painted(h);
    let t = texts.iter().find(|t| t.galley.text() == text)?;
    Some(t.override_text_color.unwrap_or(t.fallback_color))
}

/// In every state and at both sizes the window lies on the screen and the end button shows.
#[test]
fn the_end_button_is_always_in_reach() {
    let temp = tempfile::tempdir().unwrap();
    for size in [WINDOW, SMALL] {
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, size);
        for name in states::STATES {
            let h = harness(states::dialog(name, temp.path()), size);
            let close = h.get_by_label("Close").rect();
            assert!(screen.contains_rect(close), "{name}: {close:?}");
            let end = end_button(&h.state().m);
            if let Some(end) = end {
                let rect = h.get_by_label(end.text).rect();
                assert!(screen.contains_rect(rect), "{name} at {size:?}: {rect:?}");
            }
        }
    }
}

/// In a window too low for the form, what has just appeared is in view without scrolling.
#[test]
fn news_comes_into_view_in_a_low_window() {
    let temp = tempfile::tempdir().unwrap();
    for (name, label) in [
        (
            "error-table",
            "This table is for 1000 Mb/s. Capture supports 10 and 100 Mb/s.",
        ),
        ("in-use", "es-1 is in use by alice@laptop: board test."),
        ("running", "Recording, 1:05, 115.2 kB"),
        ("fetching", "12.3 MB of 45.6 MB"),
        (
            "ended-away",
            "The capture ended while this program was not connected.",
        ),
        ("ended-away", "12.3 MB of 45.6 MB"),
        ("es-list", "es-3"),
    ] {
        let h = harness(states::dialog(name, temp.path()), SMALL);
        let end = end_button(&h.state().m).unwrap();
        let end = h.get_by_label(end.text).rect();
        let rect = h.get_by_label(label).rect();
        assert!(rect.bottom() < end.top(), "{name}: {rect:?} under {end:?}");
        let title = h.get_by_label("Close").rect();
        assert!(rect.top() > title.bottom(), "{name}: {rect:?}");
    }
}

#[test]
fn channels_in_words() {
    assert_eq!(channels_text(&[Network::A, Network::B]), "channels A, B");
    assert_eq!(channels_text(&[Network::A]), "channel A");
}

/// Environment variable of the child run of [`nothing_is_read_or_written_in_the_config_folder`].
const CHILD: &str = "SCOPE_TEST_DIALOG_CHILD";

/// Runs itself as a process whose home holds a config folder with files in it.
#[test]
fn nothing_is_read_or_written_in_the_config_folder() {
    if std::env::var_os(CHILD).is_some() {
        let mut d = Dialog::new();
        assert!(d.m.address_lines.is_empty() && d.m.refusal.is_empty());
        assert!(d.m.note.is_empty() && d.m.end_system.is_none());
        d.show_window();
        d.m = ready();
        let mut chooser = StandIn::default().chooser();
        d.act(&egui::Context::default(), &mut chooser, Action::Start);
        assert_eq!(d.m.phase, Phase::Starting);
        return;
    }
    let home = tempfile::tempdir().unwrap();
    let config = home.path().join(".config/softes664-scope");
    fs::create_dir_all(&config).unwrap();
    for name in ["agents.toml", "state.toml"] {
        fs::write(config.join(name), "board = \"old\"\nports = 3\n").unwrap();
    }
    let name = std::thread::current().name().unwrap().to_owned();
    let mut cmd = Command::new(std::env::current_exe().unwrap());
    cmd.args([name.as_str(), "--exact", "--nocapture"])
        .env(CHILD, "1")
        .env("HOME", home.path())
        .stdin(Stdio::null());
    let status = test_bins::Kid::spawn(cmd).wait_by(Duration::from_secs(30));
    assert!(status.success(), "{status}");
    let mut left: Vec<_> = fs::read_dir(&config)
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    left.sort();
    assert_eq!(left, ["agents.toml", "state.toml"]);
    for name in left {
        let text = fs::read_to_string(config.join(name)).unwrap();
        assert_eq!(text, "board = \"old\"\nports = 3\n");
    }
}
