// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The quick search in the list of tables, without egui.

use super::*;
use crate::gui::capture::table::labels;
use crate::gui::capture::table_search::{Row, Search, Step};

const PATHS: [&str; 6] = [
    "/w/one/tx_100.bin",
    "/w/one/idle.bin",
    "/w/two/TX_100_long.bin",
    "/w/two/idle.bin",
    "/w/Größe/ÄRA.bin",
    "/w/tx_100/plain/rx.bin",
];

fn infos(paths: &[&str]) -> Vec<TableInfo> {
    paths.iter().map(|p| table_info(p, 0)).collect()
}

/// A search just opened, with `text` typed.
fn typed(text: &str) -> Search {
    let mut search = Search::default();
    search.text = text.into();
    search
}

fn rows_of(paths: &[&str], text: &str) -> Vec<Row> {
    let tables = infos(paths);
    typed(text).rows(&tables, &labels(&tables))
}

/// The places in [`PATHS`] of the tables that `text` leaves.
fn found(text: &str) -> Vec<usize> {
    rows_of(&PATHS, text).iter().map(|r| r.table).collect()
}

/// `name | detail` of the rows that `text` leaves of `paths`.
fn shown(paths: &[&str], text: &str) -> Vec<String> {
    let row = |r: &Row| format!("{} | {}", r.name, r.detail);
    rows_of(paths, text).iter().map(row).collect()
}

#[test]
fn the_text_may_be_anywhere_in_the_name_or_the_folder() {
    assert_eq!(found(""), [0, 1, 2, 3, 4, 5]);
    assert_eq!(found("tx_100"), [0, 2, 5], "two names and a folder");
    assert_eq!(found("TX_100"), [0, 2, 5]);
    assert_eq!(found("_LONG"), [2]);
    assert_eq!(found("two"), [2, 3]);
    assert_eq!(found("one/idle"), [1]);
    assert_eq!(found("tx_999"), [0; 0]);
}

#[test]
fn every_word_must_match_in_any_order() {
    assert_eq!(found("idle two"), [3]);
    assert_eq!(found("two idle"), [3]);
    assert_eq!(found("idle tx"), [0; 0]);
    assert_eq!(found("  tx_100 \t long "), [2]);
    assert_eq!(found("   "), [0, 1, 2, 3, 4, 5]);
}

#[test]
fn upper_and_lower_case_are_alike_in_other_alphabets_too() {
    assert_eq!(found("ära"), [4]);
    assert_eq!(found("GRÖSSE"), [0; 0], "ß stays ß");
    assert_eq!(found("GRÖß"), [4]);
}

/// Tables whose name holds every word come first; those that need their folder for one follow. Both
/// groups keep the order of the tables.
#[test]
fn a_name_that_holds_every_word_comes_first() {
    let paths = [
        "/w/tx_100/b.bin",
        "/w/tx_100/idle.bin",
        "/w/one/tx_100_z.bin",
        "/w/tx_100/a.bin",
        "/w/two/tx_100_idle.bin",
        "/w/idle/tx_100_a.bin",
    ];
    let order = |text: &str| order(&paths, text);
    assert_eq!(order("TX_100"), [2, 4, 5, 0, 1, 3]);
    assert_eq!(order("tx_100 idle"), [4, 1, 5], "one word in the folder");
    assert_eq!(order("idle tx_100"), [4, 1, 5]);
    assert_eq!(order("two/tx_100"), [4]);
    for text in ["", "  "] {
        assert_eq!(order(text), [0, 1, 2, 3, 4, 5], "{text:?}: as listed");
    }
}

/// The places in `paths` of the tables that `text` leaves, in the order of the rows.
fn order(paths: &[&str], text: &str) -> Vec<usize> {
    rows_of(paths, text).iter().map(|r| r.table).collect()
}

/// The table whose name is the text comes before the others, with or without its ending; the agent
/// lists tables of any ending.
#[test]
fn a_name_that_is_the_text_comes_first() {
    for name in [
        "tx_10.bin",
        "tx_10.table.bin",
        "tx_10.dat",
        "tx_10",
        "TX_10.Table.BIN",
    ] {
        let path = format!("/w/{name}");
        let paths = ["/w/tx_10/a.bin", "/w/tx_100.bin", "/w/my_tx_10.bin", &path];
        for text in ["tx_10", "TX_10", "  tx_10 ", name, &name.to_lowercase()] {
            let first = order(&paths, text)[0];
            assert_eq!(first, 3, "{text:?} with {name}");
        }
        assert_eq!(order(&paths, "tx_10"), [3, 1, 2, 0], "{name}");
    }
    // not a name cut somewhere else, and no word more or less
    let paths = ["/w/tx_10.b.bin", "/w/tx_10_b.bin", "/w/tx_10.bin"];
    assert_eq!(order(&paths, "tx_10"), [2, 0, 1]);
    assert_eq!(order(&paths, "tx_10 b"), [0, 1, 2]);
    assert_eq!(order(&["/w/a b c.bin", "/w/a b.bin"], "a b"), [1, 0]);
    let hidden = ["/w/a.bin", "/w/.bin"];
    assert_eq!(order(&hidden, " "), [0, 1], "no text is no name");
}

#[test]
fn namesakes_that_are_the_text_keep_their_order() {
    let paths = [
        "/w/tx_100.bin",
        "/w/b/tx_10.bin",
        "/w/tx_10_b.bin",
        "/w/a/tx_10.bin",
        "/w/a/tx_10.table.bin",
    ];
    assert_eq!(order(&paths, "tx_10"), [1, 3, 4, 0, 2]);
    assert_eq!(
        shown(&paths, "tx_10")[..2],
        ["tx_10.bin | b", "tx_10.bin | a"]
    );
    assert_eq!(order(&paths, "tx_10.bin"), [1, 3], "with its ending");
    let more = ["/w/my_tx_10.table.bin", "/w/tx_10.table.bin"];
    assert_eq!(order(&more, "tx_10.table"), [1, 0], "a part of its ending");
}

/// A row says why it is there: a match in the folder shows the folder, from that part on.
#[test]
fn a_match_that_the_row_does_not_show_brings_the_folder() {
    assert_eq!(shown(&PATHS, "rx"), ["rx.bin | "], "the name shows it");
    assert_eq!(
        shown(&PATHS, "tx_100"),
        [
            "tx_100.bin | ",
            "TX_100_long.bin | ",
            "rx.bin | …/tx_100/plain"
        ]
    );
    assert_eq!(shown(&PATHS, "plain rx"), ["rx.bin | …/plain"]);
    assert_eq!(shown(&PATHS, "plain tx"), ["rx.bin | …/tx_100/plain"]);
    assert_eq!(shown(&PATHS, "w/two/i"), ["idle.bin | /w/two"]);
    // what tells it from its namesake does already
    assert_eq!(shown(&PATHS, "two idle"), ["idle.bin | two"]);
}

/// The folder shown for a match still tells the tables of one name apart.
#[test]
fn namesakes_stay_apart_when_the_match_is_below_what_differs() {
    let paths = ["/w/a/tx_100/x.bin", "/w/b/tx_100/x.bin"];
    assert_eq!(shown(&paths, ""), ["x.bin | a", "x.bin | b"]);
    assert_eq!(
        shown(&paths, "tx_100"),
        ["x.bin | …/a/tx_100", "x.bin | …/b/tx_100"]
    );
}

/// The table marked after `text` came in place of a text under which the table `before` was
/// marked, with the table `chosen`.
fn mark_after(text: &str, before: Option<usize>, chosen: Option<usize>) -> Option<usize> {
    let tables = infos(&PATHS);
    let mut search = typed(text);
    if let Some(table) = before {
        search.mark(table);
    }
    let rows = search.rows(&tables, &labels(&tables));
    search.begin(&rows, chosen);
    search.marked(&rows).map(|i| rows[i].table)
}

#[test]
fn without_a_text_the_chosen_table_is_marked_else_the_first_one() {
    for before in [None, Some(2)] {
        for text in ["", " "] {
            assert_eq!(mark_after(text, before, Some(3)), Some(3), "{before:?}");
            assert_eq!(mark_after(text, before, None), Some(0), "{before:?}");
        }
    }
}

/// Also when the table marked before, or the chosen one, is still there further down.
#[test]
fn every_text_marks_its_first_row() {
    for before in [None, Some(2), Some(5)] {
        for chosen in [None, Some(2), Some(5)] {
            assert_eq!(mark_after("tx_100", before, chosen), Some(0));
            assert_eq!(mark_after("two", before, chosen), Some(2));
            assert_eq!(mark_after("idle", before, chosen), Some(1));
        }
    }
}

#[test]
fn nothing_found_marks_nothing() {
    let tables = infos(&PATHS);
    let mut search = typed("tx_999");
    search.mark(2);
    let rows = search.rows(&tables, &labels(&tables));
    assert_eq!(rows, []);
    search.begin(&rows, Some(0));
    search.step(&rows, Step::Down);
    assert_eq!(search.marked(&rows), None);
    // not even when rows come without a change of the text
    let all = typed("").rows(&tables, &labels(&tables));
    assert_eq!(search.marked(&all), None);
}

#[test]
fn a_step_goes_by_the_rows_and_stops_at_the_ends() {
    let tables = infos(&PATHS);
    let mut search = typed("tx_100");
    let rows = search.rows(&tables, &labels(&tables));
    search.begin(&rows, None);
    let mut walk = |step| {
        search.step(&rows, step);
        rows[search.marked(&rows).expect("a mark")].table
    };
    use Step::{Down, Up};
    let steps = [Up, Down, Down, Down, Up, Up, Up].map(&mut walk);
    assert_eq!(steps, [0, 2, 5, 5, 2, 0, 0]);
}
