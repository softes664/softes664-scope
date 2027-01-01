// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! Whole runs on a table of another format version and on the settings of reception, which are
//! judged by their form and change nothing else of a run.

use scope_decode::table::Table;

use super::codes::{setup_of, three_periods};
use super::*;

/// The receive VL of the kit's table and its port.
const RECEIVE: usize = testkit::RECEIVE_VL;

/// A run on three periods of the kit's table after `edit`.
fn on(edit: impl FnOnce(&mut Table)) -> Setup {
    let mut table = testkit::sample();
    edit(&mut table);
    setup_of(&table, &three_periods(), &[])
}

/// Asserts that `setup` ends with the input error `line`.
#[track_caller]
fn assert_refused(setup: &Setup, line: &str) {
    let (lines, status) = setup.run();
    assert_eq!(status, 2, "{lines:?}");
    assert_eq!(lines.last().map(String::as_str), Some(line));
}

#[test]
fn tor_txcap_003_a_table_of_version_5_is_an_input_error() {
    let of_5 = Setup::n().table_edited(|b| b[5] = 5);
    assert_refused(&of_5, "ERROR table format_version 5, expected 6");
}

#[test]
fn tor_txcap_003_a_wrong_setting_of_reception_is_an_input_error() {
    type Edit = fn(&mut Table);
    let cases: [(Edit, &str); 4] = [
        (|t| t.vls[RECEIVE].integrity = 0, "VL record 3 integrity 0"),
        (|t| t.vls[0].redundancy = 2, "VL record 0 redundancy 2"),
        (
            |t| t.vls[RECEIVE].skew_max_ms = 0,
            "VL record 3 skew_max_ms 0",
        ),
        (|t| t.ports[RECEIVE].rx_network = 3, "port 3 rx_network 3"),
    ];
    for (edit, what) in cases {
        assert_refused(&on(edit), &format!("ERROR table {what} not allowed"));
    }
}

#[test]
fn tor_txcap_003_the_right_settings_of_reception_change_no_line_of_a_run() {
    let managed = on(|_| {}).run();
    assert_eq!(managed.1, 0, "{managed:?}");
    let unmanaged = on(|t| {
        let vl = &mut t.vls[RECEIVE];
        (vl.integrity, vl.redundancy, vl.skew_max_ms) = (2, 2, 0);
        t.ports[RECEIVE].rx_network = 1;
    });
    assert_eq!(unmanaged.run(), managed);
    // Two settings that do not fit another one: the End System's own check of the table has the
    // rules for them, the analyzer none.
    let named_network = on(|t| {
        assert_eq!(t.vls[RECEIVE].redundancy, 1);
        t.ports[RECEIVE].rx_network = 2;
    });
    assert_eq!(named_network.run(), managed);
    let largest_skew = on(|t| t.vls[RECEIVE].skew_max_ms = 65_535);
    assert_eq!(largest_skew.run(), managed);
}
