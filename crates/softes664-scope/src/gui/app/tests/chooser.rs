// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! "Open…" and the file chooser, which a stand-in replaces: no native dialog opens.

use super::*;
use crate::gui::capture::tests::states;
use crate::gui::chooser::tests::StandIn;

const OPEN: &str = "Open…";
const HERE: &str = "From this computer…";

/// The viewer without a file, its chooser replaced.
fn empty() -> (Window, StandIn) {
    let mut w = Window::started(None, &Start::default());
    let screen = StandIn::default();
    w.app.chooser = screen.chooser();
    (w, screen)
}

/// A click on the button `label`, where it is after all that came before.
fn press(w: &mut Window, label: &str) {
    w.pass(vec![]);
    w.pass(vec![]);
    let at = w.widget(label).center();
    w.click(at);
}

/// The file open in the viewer.
fn name(w: &Window) -> Option<&str> {
    w.app.doc.as_ref().map(|d| d.name.as_str())
}

fn tx_100() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/data/tx_100.pcap")
}

#[test]
fn the_chosen_file_opens_in_a_later_pass() {
    let (mut w, screen) = empty();
    press(&mut w, OPEN);
    assert_eq!(screen.shown(), [What::Capture]);
    w.pass(vec![]);
    assert_eq!(name(&w), None);
    screen.choose(Some(&tx_100()));
    w.pass(vec![]);
    assert_eq!(name(&w), Some("tx_100.pcap"));

    // a file that cannot be read is the error of a failed open
    press(&mut w, OPEN);
    screen.choose(Some(Path::new("/no/such.pcap")));
    w.pass(vec![]);
    assert!(w.app.error.is_some());
    assert_eq!(name(&w), Some("tx_100.pcap"));
}

#[test]
fn a_cancel_changes_nothing() {
    let (mut w, screen) = empty();
    w.app.open_path(&tx_100());
    w.app.markers.set(Which::M1, 5, None);
    press(&mut w, OPEN);
    screen.choose(None);
    w.pass(vec![]);
    assert_eq!(name(&w), Some("tx_100.pcap"));
    assert!(w.app.error.is_none() && !w.app.markers.is_empty());
}

/// "Open…" and the capture dialog share the chooser: while it is open neither opens another, and
/// once it has ended, in any way, both can.
#[test]
fn no_second_chooser_from_either_place() {
    let temp = tempfile::tempdir().unwrap();
    let (mut w, screen) = empty();
    w.app.capture = states::dialog("connected", temp.path());
    w.pass(vec![]);
    let ends: [fn(&StandIn); 2] = [|s| s.choose(None), StandIn::fail];
    for end in ends {
        for (first, what) in [(OPEN, What::Capture), (HERE, What::Table)] {
            press(&mut w, first);
            assert_eq!(screen.shown(), [what]);
            press(&mut w, OPEN);
            press(&mut w, HERE);
            assert_eq!(screen.shown(), [what], "{first} is open");
            end(&screen);
            w.pass(vec![]);
            assert_eq!(screen.shown(), [], "a click on the way opens none later");
        }
    }
}

/// The choice is the user's last word, also when another file was opened while the chooser was up.
#[test]
fn the_chosen_file_replaces_one_opened_meanwhile() {
    let (path, _) = sabre();
    let (mut w, screen) = empty();
    press(&mut w, OPEN);
    w.app.capture = states::finished(&path);
    w.pass(vec![]);
    assert_eq!(name(&w), path.file_name().and_then(|n| n.to_str()));
    screen.choose(Some(&tx_100()));
    w.pass(vec![]);
    assert_eq!(name(&w), Some("tx_100.pcap"));
}

#[test]
fn the_chosen_table_goes_to_the_capture_dialog() {
    let temp = tempfile::tempdir().unwrap();
    let (mut w, screen) = empty();
    w.app.capture = states::dialog("connected", temp.path());
    w.pass(vec![]);
    press(&mut w, HERE);
    let table = tx_100().with_file_name("tx_100.table.bin");
    screen.choose(Some(&table));
    w.pass(vec![]);
    w.pass(vec![]);
    assert_eq!(name(&w), None);
    assert!(
        w.painted()
            .iter()
            .any(|s| matches!(s, egui::Shape::Text(t) if t.galley.text().contains("tx_100.table")))
    );
}
