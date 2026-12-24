// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
use std::path::Path;

use scope_core::query::{self, Target};

use super::*;

fn tx100() -> Run {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/data/tx_100.pcap");
    scope_file::open::open(&path).expect("tx_100 opens")
}

/// The matches of `text` in `run`, as `scope_core::query` finds them.
fn matches(run: &Run, text: &str) -> Vec<Target> {
    query::find(run, &query::parse(text).expect("parses")).expect("finds")
}

#[test]
fn a_closed_empty_search_has_no_matches() {
    let run = tx100();
    let mut s = Search::default();
    assert!(!s.open);
    assert_eq!(s.counter(), "");
    assert_eq!(s.go(false), None);
    assert_eq!(s.go_from(0), None);
    // blank text is no search, not "every frame"
    s.set_text(&run, "   ");
    assert_eq!(s.targets, Vec::new());
    assert_eq!(s.error, None);
    assert_eq!(s.counter(), "");
}

#[test]
fn counter_counts_the_match_shown() {
    let run = tx100();
    let mut s = Search::default();
    s.set_text(&run, "vl 17");
    let n = matches(&run, "vl 17").len();
    assert!(n > 3);
    assert_eq!(s.counter(), format!("{n} matches"));
    for _ in 0..3 {
        s.go(false);
    }
    assert_eq!(s.counter(), format!("3 of {n}"));
}

#[test]
fn counter_says_no_matches() {
    let run = tx100();
    let mut s = Search::default();
    s.set_text(&run, "vl 17 len >5000");
    assert_eq!(s.targets, Vec::new());
    assert_eq!(s.error, None);
    assert_eq!(s.counter(), "no matches");
    assert_eq!(s.go(false), None);
    assert_eq!(s.counter(), "no matches");
}

#[test]
fn a_bad_term_is_the_counter_and_marks_the_field() {
    let run = tx100();
    let mut s = Search::default();
    s.set_text(&run, "vl x");
    assert!(s.bad_term());
    assert_eq!(s.targets, Vec::new());
    assert_eq!(s.counter(), "vl: a VL number, e.g. vl 17");
    assert_eq!(s.go(false), None);
}

#[test]
fn an_unknown_vl_is_the_counter_but_not_a_bad_term() {
    let run = tx100();
    let mut s = Search::default();
    s.set_text(&run, "vl 99");
    assert!(!s.bad_term());
    assert_eq!(s.targets, Vec::new());
    let want = query::find(&run, &query::parse("vl 99").unwrap())
        .unwrap_err()
        .to_string();
    assert!(want.contains("VL 99") && want.contains("VL 17"), "{want}");
    assert_eq!(s.counter(), want);
}

#[test]
fn go_wraps_both_ways() {
    let run = tx100();
    let all = matches(&run, "vl 18");
    let n = all.len();
    let mut s = Search::default();
    s.set_text(&run, "vl 18");
    // back with nothing shown: the last
    assert_eq!(s.go(true), Some(all[n - 1]));
    assert_eq!(s.counter(), format!("{n} of {n}"));
    // forward past the last: the first
    assert_eq!(s.go(false), Some(all[0]));
    assert_eq!(s.counter(), format!("1 of {n}"));
    // back past the first: the last
    assert_eq!(s.go(true), Some(all[n - 1]));
    assert_eq!(s.go(true), Some(all[n - 2]));
}

#[test]
fn set_text_parses_and_finds_again() {
    let run = tx100();
    let mut s = Search::default();
    s.set_text(&run, "vl 17");
    s.go(false);
    s.go(false);
    s.set_text(&run, "VL 18");
    assert_eq!(s.text, "VL 18");
    assert_eq!(s.targets, matches(&run, "vl 18"));
    assert_eq!(s.current, None, "a new query shows no match yet");
    assert_eq!(s.go(false), Some(matches(&run, "vl 18")[0]));
    // a bad term drops the matches, and a good one brings them back
    s.set_text(&run, "vl 18 foo");
    assert!(s.bad_term());
    assert_eq!(s.targets, Vec::new());
    assert_eq!(s.current, None);
    s.set_text(&run, "vl 19");
    assert_eq!(s.error, None);
    assert_eq!(s.targets, matches(&run, "vl 19"));
}

#[test]
fn go_from_takes_the_first_at_or_after_and_wraps() {
    let run = tx100();
    let all = matches(&run, "vl 17");
    let mut s = Search::default();
    s.set_text(&run, "vl 17");
    // between two matches: the later one
    let t = all[4].t_ns() - 1;
    assert_eq!(s.go_from(t), Some(all[4]));
    assert_eq!(s.current, Some(4));
    // exactly on one: that one
    assert_eq!(s.go_from(all[7].t_ns()), Some(all[7]));
    // after the last: round to the first
    let last = all[all.len() - 1].t_ns();
    assert_eq!(s.go_from(last + 1), Some(all[0]));
    assert_eq!(s.counter(), format!("1 of {}", all.len()));
    // then Enter steps on from there
    assert_eq!(s.go(false), Some(all[1]));
}

#[test]
fn steps_only_with_matches() {
    let run = tx100();
    let mut s = Search::default();
    assert!(!s.can_step());
    s.set_text(&run, "vl 17");
    assert!(s.can_step());
    s.go(false);
    assert!(s.can_step());
    s.set_text(&run, "vl 17 len >5000");
    assert!(!s.can_step());
    s.set_text(&run, "vl 99");
    assert!(!s.can_step());
    s.set_text(&run, "vl x");
    assert!(!s.can_step());
}

#[test]
fn set_found_is_set_text_of_the_normalised_query() {
    let run = tx100();
    let q = query::parse("VL 17").unwrap();
    let mut found = Search::default();
    found.set_found(&q, matches(&run, "vl 17"));
    let mut typed = Search::default();
    typed.set_text(&run, "vl 17");
    assert_eq!(
        (&found.text, &found.targets, found.current),
        (&typed.text, &typed.targets, typed.current)
    );
    // the empty query, like blank text, is no search
    found.set_found(&query::Query::default(), matches(&run, "vlframes"));
    assert_eq!((found.text.as_str(), found.targets.len()), ("", 0));
    assert_eq!(found.counter(), "");
}
