// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! One row per code of the dictionary: a run that gives the reason, with its place and values.

use std::cell::RefCell;
use std::collections::BTreeSet;

use scope_decode::table::Table;

use super::*;
use crate::form::read;
use crate::result::codes::Code;
use crate::result::file::tests::Faults;

mod capture;
mod dual;
mod frames;
mod messages;
mod table;
mod timing;
mod when;

/// A run and a reason it gives.
struct Row {
    code: Code,
    /// The reason from its place on, as written.
    rest: String,
    setup: Setup,
}

thread_local! {
    /// The codes of the reasons a test of this thread has found as it expects them.
    static NOTED: RefCell<BTreeSet<String>> = const { RefCell::new(BTreeSet::new()) };
}

/// Notes the codes of `lines`, which a test has compared with what a run gave.
fn note(lines: impl IntoIterator<Item = impl AsRef<str>>) {
    for line in lines {
        let mut words = line.as_ref().split(' ');
        if words.next() == Some("reason") {
            let code = words.nth(1).unwrap().to_owned();
            NOTED.with_borrow_mut(|noted| noted.insert(code));
        }
    }
}

/// The detail lines of the run `setup`, whose file is of its form.
pub(super) fn detail(setup: &Setup) -> Vec<String> {
    let ran = super::result::ran(setup, Faults::default());
    let file = ran.file.unwrap();
    let (detail, _) = read(&file, &ran.output);
    detail.into_iter().map(str::to_owned).collect()
}

/// The reason of `row`, as written.
fn line(row: &Row) -> String {
    let facts = row.code.facts();
    let kind = match facts.kind {
        crate::result::codes::Kind::Failure => "failure",
        crate::result::codes::Kind::InputError => "input-error",
        crate::result::codes::Kind::NotJudged => "not-judged",
    };
    let (code, uid) = (facts.text, facts.uid);
    format!("reason {kind} {code} TOR-TXCAP-{uid:03} {}", row.rest)
}

/// Asserts that the file of each of `rows` has its reason as the only detail line.
#[track_caller]
fn assert_only(rows: &[Row]) {
    for row in rows {
        let (lines, status) = row.setup.run();
        assert_eq!(status, 2, "{}: {lines:?}", line(row));
        assert_eq!(detail(&row.setup), [line(row)], "{:?}", row.code);
    }
}

/// Whether `rows` hold every code of `codes` but no other.
#[track_caller]
fn assert_whole(rows: &[Row], is_one: impl Fn(&str) -> bool) {
    let mut held: Vec<Code> = rows.iter().map(|r| r.code).collect();
    held.sort_unstable();
    held.dedup();
    let all = Code::ALL.iter().copied();
    let want: Vec<Code> = all.filter(|c| is_one(c.facts().text)).collect();
    assert_eq!(held, want);
}

/// Asserts that each of `rows` is a run that ends `FAIL` with its reason among those of the file,
/// and that the option changes nothing of the output.
#[track_caller]
fn assert_has(rows: &[Row]) {
    for row in rows {
        let (lines, status) = row.setup.run();
        assert_eq!(status, 1, "{}: {lines:?}", line(row));
        let ran = super::result::ran(&row.setup, Faults::default());
        assert_eq!(ran.output, lines.join("\n") + "\n", "{}", line(row));
        let detail = detail(&row.setup);
        let reasons: Vec<&String> = detail.iter().filter(|l| l.starts_with("reason ")).collect();
        assert!(reasons.contains(&&line(row)), "{}: {reasons:#?}", line(row));
    }
}

/// The table `t` and the records `recs` with the losses `marks`.
pub(super) fn setup_of(t: &Table, recs: &[Rec], marks: &[(usize, u32)]) -> Setup {
    let file = testkit::marked_file(recs, marks);
    Setup::n().table(&testkit::encode(t)).capture(&file)
}

/// The records of three periods of the kit's table.
pub(super) fn three_periods() -> Vec<Rec> {
    testkit::recs(&testkit::run(&testkit::sample(), 3))
}

/// Three periods of the kit's table, the record of index `at` changed by `edit`. Those of a period
/// are of VL 17, of VL 18 and the two fragments of VL 19.
fn edited(at: usize, edit: impl FnOnce(&mut Vec<u8>)) -> Setup {
    let mut recs = three_periods();
    edit(&mut recs[at].data);
    setup_of(&testkit::sample(), &recs, &[])
}

/// Verifies TOR-TXCAP-141, 142, 143, 158: a run gives each code of the dictionary. The rows are
/// held by the tests of their files, the tests of the timing and of the comparison run here once
/// more.
#[test]
fn tor_txcap_141_every_code_of_the_dictionary_has_a_run_that_gives_it() {
    let rows = [
        table::rows(),
        capture::rows(),
        frames::rows(),
        messages::rows(),
    ];
    note(rows.iter().flatten().map(line));
    for test in [
        timing::tor_txcap_143_161_a_run_without_a_placement_says_what_it_leaves_out,
        timing::tor_txcap_149_151_a_placement_told_has_its_reasons,
        timing::tor_txcap_150_a_run_of_which_no_placement_is_told_has_one_reason_of_it,
        timing::tor_txcap_152_a_frame_out_of_its_time_has_a_reason_alone,
        timing::tor_txcap_153_two_frames_too_close_have_one_reason_in_the_vl,
        timing::tor_txcap_158_a_table_that_sends_nothing_on_the_network_has_no_limits,
        timing::tor_txcap_158_each_vl_whose_distance_the_spread_limit_reaches_has_its_reason,
        timing::tor_txcap_158_every_segment_too_short_and_every_pause_too_long_has_its_reason,
        timing::tor_txcap_158_every_pause_in_doubt_has_its_reason,
        timing::tor_txcap_158_the_reasons_are_those_of_the_lowest_group,
        timing::tor_txcap_109_158_a_step_that_could_hide_a_frame_has_a_reason_for_each_vl,
        timing::tor_txcap_143_a_run_that_fails_has_the_reasons_of_its_steps_too,
        dual::tor_txcap_140_each_frame_to_compare_has_one_line,
        dual::tor_txcap_121_142_a_missing_copy_has_the_reason_why,
        dual::tor_txcap_123_142_the_length_and_the_bytes_have_a_reason_each,
        dual::tor_txcap_124_125_143_the_skew_has_its_reason_at_both_frames,
        dual::tor_txcap_158_160_every_cause_of_captures_that_cannot_be_compared_has_its_reason,
    ] {
        test();
    }
    let noted = NOTED.with_borrow(Clone::clone);
    let all: BTreeSet<String> = Code::ALL
        .iter()
        .map(|c| c.facts().text.to_owned())
        .collect();
    assert_eq!(all.len(), Code::ALL.len());
    assert_eq!(noted, all);
}
