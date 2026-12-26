// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The timing checks on captures of the test kit: the helpers the themed files share.
//!
//! The kit's table has four TX entries of network A in a period, the positions 0 to 3: VL 17 at 1
//! ms, VL 18 at 2 ms, VL 19 at 3 and at 67 ms. Its Ls is [`LS_NS`].

use scope_decode::table::Table;

use crate::checks::testkit::{self, Rec, lines, marked_file};
use crate::checks::{REGISTRY, run_with};

mod bag;
mod hidden;
mod jitter;
mod long;
mod numbers;

/// Ls of the kit's table and set-up, ns: J 76 160, 1 for the clock (0.3808 rounded up) and 2 x 2000
/// for the stamps.
const LS_NS: i64 = 80_161;

/// The failure lines and the verdict of the checks of `uids` in a run on table `t` and `recs`,
/// losses marked on some of them, which the run must take.
fn run_lines(uids: &[u16], t: &Table, recs: &[Rec], marks: &[(usize, u32)]) -> Vec<String> {
    let file = marked_file(recs, marks);
    testkit::with_placed(t, &file, |i| lines(run_with(uids, REGISTRY, i)))
}

/// The start of the failure line of check `uid` at the record of index `record` of `recs`.
fn head(uid: u16, recs: &[Rec], record: usize) -> String {
    format!("FAIL TOR-TXCAP-{uid:03} {} ", testkit::place(recs, record))
}
