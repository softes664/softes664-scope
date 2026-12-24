// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! Headless tests of the top bar (its buttons, the names and the error left of them) and of the
//! summary block that its Summary button shows.

use std::sync::Arc;

use super::*;
use crate::gui::capture::tests::states;
use crate::test_data::stamped_by_the_computer;

/// The smallest window.
const SMALLEST: Vec2 = Vec2::new(640.0, 360.0);

/// The buttons of the top bar from left to right, the capture button named `capture`.
fn labels(capture: &str) -> [&str; 8] {
    [
        "Open…",
        capture,
        "−",
        "+",
        "Fit all",
        "Clear markers",
        "Summary",
        "Details",
    ]
}

/// The rectangles of [`labels`].
fn buttons(w: &Window) -> Vec<Rect> {
    labels(w.app.capture.button_label())
        .iter()
        .map(|l| w.widget(l))
        .collect()
}

/// Draws `w` at `size` until its panels have settled.
fn resize(w: &mut Window, size: Vec2) {
    w.screen = size;
    w.pass(vec![]);
    w.pass(vec![]);
}

/// The viewer without a file.
fn empty() -> Window {
    Window::started(None, &Start::default())
}

/// The summary block is on the screen, by one of its keys.
fn summary_shown(w: &Window) -> bool {
    w.bounds(|n| n.value() == Some("Clock fit")).is_some()
}

/// Clicks the middle of `r` and lets the panels settle.
fn press(w: &mut Window, r: Rect) {
    w.click(r.center());
    w.pass(vec![]);
}

#[test]
fn the_summary_button_shows_and_hides_the_block_and_the_cross_closes_it() {
    let mut w = Window::open(|_| Start::default());
    assert!(!summary_shown(&w), "hidden at first");
    for shown in [true, false, true] {
        let button = w.widget("Summary");
        press(&mut w, button);
        assert_eq!(summary_shown(&w), shown);
    }
    let r = w.widget("Close summary");
    assert!(r.right() <= SCREEN.x, "{r}");
    press(&mut w, r);
    assert!(!summary_shown(&w), "× closes it");
    assert!(!w.app.details_open);
    assert_eq!(w.app.selected, None);
}

#[test]
fn the_cross_of_the_summary_stands_where_that_of_the_details_does() {
    let mut w = Window::open(|_| Start::default());
    w.app.details_open = true;
    w.pass(vec![]);
    w.pass(vec![]);
    let of_details = w.widget("Close frame details");
    w.app.details_open = false;
    w.app.summary_open = true;
    w.pass(vec![]);
    w.pass(vec![]);
    let of_summary = w.widget("Close summary");
    assert_eq!(of_summary.size(), of_details.size());
    assert!((of_summary.right() - of_details.right()).abs() < 0.5);
}

#[test]
fn summary_and_details_are_disabled_without_a_file() {
    let mut w = empty();
    for label in ["Summary", "Details"] {
        assert!(
            w.bounds(|n| n.label() == Some(label) && n.is_disabled())
                .is_some(),
            "{label}"
        );
    }
    let button = w.widget("Summary");
    press(&mut w, button);
    assert!(!w.app.summary_open);
}

/// A file dropped on the window.
#[derive(Debug)]
struct Dropped(PathBuf);

impl egui::DroppedFile for Dropped {
    fn path(&self) -> &Path {
        &self.0
    }

    fn bytes(&self) -> Result<Vec<u8>, String> {
        Err("the viewer reads the file itself".into())
    }
}

/// Opens the file at a path in the viewer.
type Opener = fn(&mut Window, &Path);

/// Started with a file, opened by its path (the file dialog's way), dropped, or just captured:
/// each time the block is hidden, also when the file before had it shown.
#[test]
fn every_way_of_opening_a_file_hides_the_summary() {
    let (path, _) = sabre();
    let mut w = Window::open(|_| Start::default());
    assert!(!w.app.summary_open, "the command line");
    let ways: [(&str, Opener); 3] = [
        ("the file dialog", |w, p| w.app.open_path(p)),
        ("a drop", |w, p| w.dropped.push(Arc::new(Dropped(p.into())))),
        ("a finished capture", |w, p| {
            w.app.capture = states::finished(p);
        }),
    ];
    for (way, open) in ways {
        w.app.summary_open = true;
        w.app.markers.set(Which::M1, 5, None);
        open(&mut w, &path);
        w.pass(vec![]);
        w.pass(vec![]);
        assert!(w.app.markers.is_empty(), "{way} opened the file");
        assert!(!summary_shown(&w), "{way}");
    }
}

#[test]
fn a_failed_open_leaves_the_summary_as_it_was() {
    let mut w = Window::open(|_| Start::default());
    w.app.summary_open = true;
    w.app.open_path(Path::new("/no/such.pcap"));
    w.pass(vec![]);
    assert!(summary_shown(&w), "the file before is still open");
}

/// Hidden, the block leaves its whole height to the rows; the warnings stay in both states.
#[test]
fn the_timeline_gets_the_room_of_the_hidden_summary_and_the_warnings_stay() {
    let mut w = Window::open(|_| Start::default());
    let chip = "A · other traffic: ARP 6, TFTP 73";
    let at = |w: &mut Window, open: bool| {
        w.app.summary_open = open;
        w.pass(vec![]);
        w.pass(vec![]);
        let rows = w.geom().rows_rect;
        (w.text("Warnings").top(), w.widget(chip).top(), rows)
    };
    let (label_shown, chip_shown, rows_shown) = at(&mut w, true);
    let (label_hidden, chip_hidden, rows_hidden) = at(&mut w, false);
    let gained = rows_hidden.height() - rows_shown.height();
    assert!(gained > 40.0, "{gained}");
    assert!((label_shown - label_hidden - gained).abs() < 1.0);
    assert!((chip_shown - chip_hidden - gained).abs() < 1.0);
    assert!((rows_shown.bottom() - rows_hidden.bottom()).abs() < 1.0);
}

/// The buttons stay in the window and apart in every width from the smallest, also with the
/// longer label of the capture button; their padding shrinks only where the usual one has no room.
#[test]
fn the_buttons_of_the_top_bar_stay_inside_and_apart() {
    let temp = tempfile::tempdir().unwrap();
    for state in ["not-connected", "running"] {
        let mut w = Window::open(|_| Start::default());
        w.app.capture = states::dialog(state, temp.path());
        resize(&mut w, SCREEN);
        let usual = buttons(&w);
        let room = usual[7].right() - usual[0].left();
        for width in (640..=1440).step_by(20) {
            let width = width as f32;
            resize(&mut w, Vec2::new(width, 360.0));
            let now = buttons(&w);
            assert!(now[0].left() >= 15.9, "{state} {width}: {}", now[0]);
            assert!(now[7].right() <= width - 15.9, "{state} {width}");
            for (pair, names) in now.windows(2).zip(labels("Capture").windows(2)) {
                let gap = pair[1].left() - pair[0].right();
                assert!(gap >= 7.9, "{state} {width}: {names:?} {gap} apart");
            }
            let narrower = now[7].width() < usual[7].width() - 0.5;
            assert_eq!(narrower, room > width - 32.0, "{state} {width}");
        }
    }
}

/// The program's name and the file's end before the buttons; with almost no room they are gone.
#[test]
fn the_names_give_way_to_the_buttons() {
    let mut w = Window::open(|_| Start::default());
    let name = |w: &Window, text: &str| w.bounds(|n| n.value() == Some(text));
    let (program, file) = ("softes664-scope", "sabre_tx100.scope.pcapng");
    let (program_w, file_w) = (w.text(program).width(), w.text(file).width());
    for width in (640..=1440).step_by(20) {
        resize(&mut w, Vec2::new(width as f32, 360.0));
        let open = w.widget("Open…");
        let shown = [name(&w, program), name(&w, file)];
        for r in shown.iter().flatten() {
            assert!(r.right() < open.left(), "{width}: {r} and {open}");
            assert!(r.height() < 24.0, "{width}: one line: {r}");
        }
        if let [Some(p), Some(f)] = shown {
            assert!(p.right() < f.left(), "{width}: {p} and {f}");
        }
        if width == 640 {
            assert_eq!(shown, [None, None]);
        }
        if width == 1440 {
            let widths = shown.map(|r| r.map(|r| r.width()));
            assert_eq!(widths, [Some(program_w), Some(file_w)], "whole");
        }
    }
}

/// A file whose frames the computer stamped does not open: the top bar says why, and the run that
/// was open stays.
#[test]
fn a_file_the_computer_stamped_does_not_open() {
    let dir = tempfile::tempdir().expect("a folder");
    let path = dir.path().join("run.scope.pcapng");
    std::fs::write(&path, stamped_by_the_computer()).expect("the capture file");
    let mut w = Window::open(|_| Start::default());
    let name = |w: &Window| w.app.doc.as_ref().map(|d| d.name.clone());
    let before = name(&w);
    assert!(before.is_some());
    w.app.open_path(&path);
    assert_eq!(name(&w), before);
    let error = w.app.error.as_ref().expect("refused").to_string();
    let why = "the computer stamped these frames, not a capture card: ";
    assert!(error.contains(why), "{error}");
    resize(&mut w, Vec2::new(4000.0, 900.0));
    w.text(&error);
}

/// A failed open in a wide window stands after the names; in a small one it takes their room,
/// stays clear of the buttons and tells the whole text under the pointer.
#[test]
fn the_error_of_a_failed_open_takes_the_room_of_the_names() {
    let mut w = Window::open(|_| Start::default());
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml");
    w.app.open_path(&path);
    let full = w.app.error.as_ref().expect("no capture").to_string();
    let reason = full.rsplit(": ").next().expect("a reason");
    let error = |w: &Window| {
        w.bounds(|n| {
            n.value()
                .is_some_and(|v| full.ends_with(v) && v.ends_with(reason))
        })
        .expect("the error")
    };
    resize(&mut w, Vec2::new(2400.0, 900.0));
    assert!(w.text("softes664-scope").right() < w.text(&full).left());
    for size in [Vec2::new(900.0, 600.0), SMALLEST] {
        resize(&mut w, size);
        let r = error(&w);
        assert!(r.left() >= 15.9, "{r}");
        assert!(r.right() < w.widget("Open…").left(), "{r}");
        assert!(r.width() > 60.0, "{r}");
        assert!(w.bounds(|n| n.value() == Some("softes664-scope")).is_none());
    }
    let p = error(&w).center();
    w.hover(p);
    for _ in 0..60 {
        w.pass(vec![]);
    }
    let hover = w
        .painted()
        .into_iter()
        .any(|s| matches!(s, egui::Shape::Text(t) if t.galley.text() == full && !t.galley.elided));
    assert!(hover, "the whole text under the pointer");
    for b in buttons(&w) {
        assert!(b.left() >= 15.9 && b.right() <= SMALLEST.x - 15.9, "{b}");
    }
}
