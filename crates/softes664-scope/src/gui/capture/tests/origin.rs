// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! Where the chosen table comes from, told in its closed field.

use egui::Rect;
use egui::accesskit::Role;
use egui::epaint::TextShape;
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT as _, Queryable as _};

use super::dialog::{SMALL, WINDOW, all_painted, harness};
use super::states::{LONG, STATES, dialog, table_here};
use super::*;

const HERE: &str = "this computer";
const MACHINE: &str = "capture machine";

type Dialogs = Harness<'static, Dialog>;

/// The closed field of the table: the second drop-down.
fn field(h: &Dialogs) -> Option<(Rect, String)> {
    let node = h.query_all_by_role(Role::ComboBox).nth(1)?;
    let value = node.accesskit_node().value().unwrap_or_default();
    Some((node.rect(), value))
}

/// What the field tells a screen reader of the table of `m`.
fn told(m: &Machine) -> String {
    let mut d = Dialog::new();
    d.m = m.clone();
    d.show_window();
    field(&harness(d, WINDOW)).expect("the field").1
}

/// The texts painted in the field, from left to right.
fn painted(h: &Dialogs) -> Vec<TextShape> {
    let (rect, _) = field(h).expect("the field");
    let mut out = all_painted(h);
    out.retain(|t| rect.contains(t.visual_bounding_rect().center()));
    out.sort_by(|a, b| a.pos.x.total_cmp(&b.pos.x));
    out
}

fn texts(shapes: &[TextShape]) -> Vec<&str> {
    shapes.iter().map(|t| t.galley.text()).collect()
}

#[test]
fn the_field_tells_where_its_table_comes_from() {
    let temp = tempfile::tempdir().unwrap();
    let mut m = connected();
    m.choose_end_system("es-1");
    assert_eq!(told(&m), "", "not chosen");
    choose_table(&mut m, "/w/new.bin", Ok(good_table(100)));
    assert_eq!(told(&m), format!("new.bin, {MACHINE}"));
    // the same name, from the other place, and back
    m.set_table(table_here(temp.path(), "new.bin"));
    assert_eq!(told(&m), format!("new.bin, {HERE}"));
    choose_table(&mut m, "/w/new.bin", Ok(good_table(100)));
    assert_eq!(told(&m), format!("new.bin, {MACHINE}"));
    // also while it is read, and when it is no good
    let _ = m.choose_table("/w/old.bin");
    assert_eq!(told(&m), format!("old.bin, {MACHINE}"));
    choose_table(&mut m, "/w/old.bin", Err(error("no table")));
    assert_eq!(told(&m), format!("old.bin, {MACHINE}"));
    m.choose_end_system("es-2");
    assert_eq!(told(&m), "", "the table was the other one's");
}

/// The form keeps a table of this computer for the next connection, and no other.
#[test]
fn a_new_connection_keeps_the_origin_with_the_table() {
    let temp = tempfile::tempdir().unwrap();
    let again = |mut m: Machine| {
        assert!(m.disconnect());
        m.connect().unwrap();
        answer(&mut m, nothing());
        told(&m)
    };
    assert_eq!(again(ready()), "");
    let mut m = ready();
    m.set_table(table_here(temp.path(), "mine.bin"));
    assert_eq!(again(m), format!("mine.bin, {HERE}"));
}

/// The name, the folder and the origin stand beside each other in the field. The origin is whole;
/// the name is cut before the folder is, and enough of it stays to tell it.
#[test]
fn the_origin_is_whole_beside_a_long_name_and_a_folder() {
    let temp = tempfile::tempdir().unwrap();
    let short = "es-1.table.bin";
    for size in [WINDOW, SMALL] {
        for (state, parts) in [
            ("table-here", vec![short, HERE]),
            ("table-machine", vec![short, MACHINE]),
            ("table-long-here", vec![LONG, HERE]),
            ("table-long-machine", vec![LONG, MACHINE]),
            (
                "table-folder",
                vec!["tx_100_idle.table.bin", "nightly", "·", MACHINE],
            ),
            (
                "table-folder-long",
                vec![LONG, "integration-2026-12", "·", MACHINE],
            ),
        ] {
            let h = harness(dialog(state, temp.path()), size);
            let (rect, value) = field(&h).unwrap();
            let shapes = painted(&h);
            assert_eq!(texts(&shapes), parts, "{state}");
            let words: Vec<&str> = parts.iter().copied().filter(|p| *p != "·").collect();
            assert_eq!(value, words.join(", "), "{state}");

            let origin = &shapes[shapes.len() - 1];
            assert!(!origin.galley.elided, "{state}: the origin is cut");
            let name = &shapes[0];
            assert_eq!(name.galley.elided, parts[0] == LONG, "{state}");
            let least = name.galley.size().x;
            assert!(least >= 75.0, "{state}: {least} of the name");
            let cut = state == "table-folder-long";
            if parts.len() == 4 {
                assert_eq!(shapes[1].galley.elided, cut, "{state}: the folder");
            }
            for pair in shapes.windows(2) {
                let (a, b) = (pair[0].visual_bounding_rect(), pair[1].pos.x);
                assert!(a.right() < b, "{state}: {a:?} over {b}");
            }
            let right = origin.visual_bounding_rect().right();
            assert!(right < rect.right() - 20.0, "{state}: room for the arrow");
        }
    }
}

/// Whether one of the node's texts has an origin as a part of its own; a button and some messages
/// have the same words inside a sentence.
fn names_origin(node: &egui_kittest::Node<'_>) -> bool {
    let node = node.accesskit_node();
    [node.label(), node.value()].iter().flatten().any(|text| {
        text.split([',', '·'])
            .any(|part| [HERE, MACHINE].contains(&part.trim()))
    })
}

/// While the capture starts the field is there still, and later no table shows. In the list and at
/// the End System there is no origin.
#[test]
fn the_origin_stands_in_the_closed_field_only() {
    let temp = tempfile::tempdir().unwrap();
    let mut m = ready();
    m.start().unwrap();
    assert_eq!(told(&m), format!("new.bin, {MACHINE}"), "starting");
    for state in STATES {
        let h = harness(dialog(state, temp.path()), WINDOW);
        let shown = h.root().children_recursive().filter(names_origin).count();
        let chosen = field(&h).is_some_and(|(_, value)| !value.is_empty());
        assert_eq!(shown, usize::from(chosen), "{state}");
    }
}
