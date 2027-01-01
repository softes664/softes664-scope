// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
use scope_file::results;

use super::*;
use crate::gui::judge::states::{self, MANY};

fn opened(state: &str) -> (Run, Results) {
    let dir = tempfile::tempdir().unwrap();
    let run = scope_file::open(&states::write(state, dir.path())).unwrap();
    let results = results::find(&run);
    (run, results)
}

const FIRST: Choice = Choice {
    order: Order::Count,
    only: None,
};
const BY_CLASS: Choice = Choice {
    order: Order::Class,
    only: None,
};

/// The rows of `list` as texts.
fn texts(run: &Run, results: &Results, list: &List) -> Vec<String> {
    let mark = |open| if open { "v" } else { ">" };
    let row = |i| match list.row(results, i).expect("a row") {
        Row::Kind { kind, n, open } => format!("{} {kind:?} {n}", mark(open)),
        Row::Heading(name) => format!("[{name}]"),
        Row::Code {
            said, places, open, ..
        } => format!("{} {places} {}", mark(open), said.code()),
        Row::Reason { said, .. } => said.place(run, results),
    };
    (0..list.row_count()).map(row).collect()
}

/// The first row of `list` with `code`, for [`List::toggle`].
fn fold_of(results: &Results, list: &List, code: &str) -> Fold {
    let mut rows = (0..list.row_count()).filter_map(|i| list.row(results, i));
    let fold = rows.find_map(|row| match row {
        Row::Code { fold, said, .. } if said.code() == code => Some(fold),
        _ => None,
    });
    fold.expect(code)
}

/// What the first reason with `code` says.
fn told(state: &str, code: &str) -> (String, String) {
    let (run, results) = opened(state);
    let mut found = None;
    for (slot, bound) in results.shown() {
        let reasons = bound.reasons().unwrap();
        let mut list = reasons.list().iter();
        if let Some(reason) = list.find(|r| reasons.code(r) == code) {
            found = found.or(Some(Said {
                slot,
                bound,
                reasons,
                reason,
            }));
        }
    }
    let said = found.expect(code);
    (said.place(&run, &results), said.values(&run, &results))
}

#[test]
fn the_list_opens_with_a_line_per_kind_of_fault_the_most_frequent_first() {
    let (run, results) = opened("fail");
    let mut list = List::new(&run, &results, FIRST);
    let closed = texts(&run, &results, &list);
    let (first, last) = (closed.first().unwrap(), closed.last().unwrap());
    assert_eq!(first, "> 12 IPV4-005");
    assert_eq!(last, "> NotJudged 2");
    let mut others = closed[1..closed.len() - 1].to_vec();
    others.sort();
    let once = [
        "DUAL-002", "DUAL-006", "ETH-001", "SEQ-001", "TIME-013", "TIME-016", "UDP-004",
    ];
    assert_eq!(others, once.map(|code| format!("> 1 {code}")));
    assert_eq!(list.most(), 12);

    list.toggle(&results, fold_of(&results, &list, "IPV4-005"));
    let rows = texts(&run, &results, &list);
    assert_eq!(rows.len(), closed.len() + 12);
    assert_eq!(rows[0], "v 12 IPV4-005");
    assert_eq!(rows[1], "Network A, VL 17, SN 5, at 42.000 ms");
    list.toggle(&results, Fold::Kind(Kind::NotJudged));
    let rows = texts(&run, &results, &list);
    let end = ["v NotJudged 2", "> 1 ETH-011", "> 1 UDP-006"];
    assert_eq!(rows[rows.len() - 3..], end);
    list.toggle(&results, Fold::Kind(Kind::NotJudged));
    list.toggle(&results, fold_of(&results, &list, "IPV4-005"));
    assert_eq!(texts(&run, &results, &list), closed);
}

#[test]
fn grouped_the_codes_stand_below_their_classes() {
    let (run, results) = opened("fail");
    let list = List::new(&run, &results, BY_CLASS);
    let want = [
        "[Ethernet]",
        "> 1 ETH-001",
        "[IPv4]",
        "> 12 IPV4-005",
        "[UDP]",
        "> 1 UDP-004",
        "[ARINC 664 P7: order in the VL]",
        "> 1 SEQ-001",
        "[ARINC 664 P7: timing]",
        "> 1 TIME-013",
        "> 1 TIME-016",
        "[ARINC 664 P7: redundancy]",
        "> 1 DUAL-002",
        "> 1 DUAL-006",
        "> NotJudged 2",
    ];
    assert_eq!(texts(&run, &results, &list), want);
}

#[test]
fn a_run_alone_has_its_own_reasons() {
    let (run, results) = opened("fail");
    let only = |slot| {
        let only = Some(slot);
        let list = List::new(&run, &results, Choice { only, ..FIRST });
        texts(&run, &results, &list)
    };
    assert_eq!(only(Slot::Ab), ["> 1 DUAL-002", "> 1 DUAL-006"]);
    assert_eq!(only(Slot::B), Vec::<String>::new());
}

/// Without a fault there is nothing before the checks that were not made: no line hides them.
#[test]
fn without_a_fault_the_list_tells_at_once_why_there_is_no_verdict() {
    for (state, code) in [
        ("no-verdict", "> 2 TIME-008"),
        ("file-unusable", "> 3 CAP-016"),
    ] {
        let (run, results) = opened(state);
        let list = List::new(&run, &results, FIRST);
        assert!(!list.has(Kind::Failure));
        assert_eq!(texts(&run, &results, &list), [code], "{state}");
    }
}

/// Each row found by its number is the one of a walk over all reasons.
#[test]
fn every_row_of_a_long_list_is_found() {
    let (run, results) = opened("many");
    let mut list = List::new(&run, &results, FIRST);
    for code in ["IPV4-004", "IPV4-005"] {
        list.toggle(&results, fold_of(&results, &list, code));
    }
    assert_eq!(list.row_count(), MANY + 2);
    let mut walk = Vec::new();
    for (slot, bound) in results.shown() {
        let reasons = bound.reasons().unwrap();
        let of = |r: &Reason| (slot, reasons.code(r).to_owned(), r.place);
        walk.extend(reasons.list().iter().map(of));
    }
    // stable, so the places of a code stay in the order of the files; `IPV4-005` has more
    walk.sort_by_key(|w| w.1 == "IPV4-004");
    let mut rows = walk.iter();
    for i in 0..list.row_count() {
        match list.row(&results, i) {
            Some(Row::Reason { said, .. }) => {
                let found = (said.slot, said.code().to_owned(), said.reason.place);
                assert_eq!(Some(&found), rows.next(), "row {i}");
            }
            Some(Row::Code { .. }) => {}
            other => panic!("row {i}: {other:?}"),
        }
    }
    assert_eq!(rows.next(), None);
    assert_eq!(list.row(&results, list.row_count()), None);
}

/// The places of a code are as high as the highest at their ends, so not every one is measured.
#[test]
fn the_edges_follow_the_heights_of_the_rows() {
    let (run, results) = opened("many");
    let mut list = List::new(&run, &results, FIRST);
    list.toggle(&results, fold_of(&results, &list, "IPV4-005"));
    let last = list.row_count() - 2;
    let highest = list.row(&results, last).unwrap();
    let mut asked = 0;
    let edges = list.edges(&results, |row| {
        asked += 1;
        match row {
            Row::Code { .. } => 3,
            row if *row == highest => 7,
            _ => 5,
        }
    });
    assert_eq!(edges.len(), list.row_count() + 1);
    assert_eq!(edges[..3], [0, 3, 10]);
    assert_eq!(edges[last + 1] - edges[last], 7);
    assert_eq!(edges[last + 2] - edges[last + 1], 3);
    assert_eq!(asked, 2 * MEASURED + 2);
}

const BY_TIME: Choice = Choice {
    order: Order::Time,
    only: None,
};

/// The faults of `list` in the order in which they are counted, each on the row it has when it is shown.
fn walk(results: &Results, list: &mut List) -> Vec<usize> {
    let rows = (0..list.faults()).map(|n| {
        let entry = list.fault(n).unwrap();
        assert_eq!(list.number(entry), Some(n));
        let row = list.show(results, entry).unwrap();
        let shown = list.row(results, row);
        assert!(matches!(shown, Some(Row::Reason { entry: e, .. }) if e == entry));
        entry
    });
    let entries = rows.collect();
    assert_eq!(list.fault(list.faults()), None);
    entries
}

/// The faults of `list` as they stand on its rows, from the top.
fn on_screen(results: &Results, list: &List) -> Vec<usize> {
    let rows = (0..list.row_count()).filter_map(|i| list.row(results, i));
    let faults = rows.filter_map(|row| match row {
        Row::Reason { entry, said, .. } if said.reason.kind == Kind::Failure => Some(entry),
        _ => None,
    });
    faults.collect()
}

#[test]
fn the_faults_are_counted_as_they_stand_in_the_list() {
    let (run, results) = opened("fail");
    let both = Choice {
        only: Some(Slot::Ab),
        ..FIRST
    };
    for (choice, n) in [(FIRST, 19), (BY_CLASS, 19), (BY_TIME, 19), (both, 2)] {
        // whatever was open before, the order is the same
        for open in [&[][..], &["IPV4-005"], &["IPV4-005", "SEQ-001"]] {
            let mut list = List::new(&run, &results, choice);
            let grouped = choice.order != Order::Time && choice != both;
            for code in open.iter().filter(|_| grouped) {
                list.toggle(&results, fold_of(&results, &list, code));
            }
            let walked = walk(&results, &mut list);
            assert_eq!(walked.len(), n);
            assert_eq!(on_screen(&results, &list), walked, "{choice:?} {open:?}");
        }
    }
}

#[test]
fn in_the_order_of_time_each_fault_has_a_line() {
    let (run, results) = opened("fail");
    let list = List::new(&run, &results, BY_TIME);
    let rows = texts(&run, &results, &list);
    assert_eq!(rows.len(), 21);
    // two faults of one frame one after the other; a missed frame at its time, before the next of its VL
    let first = "Network A, VL 17, SN 5, at 42.000 ms";
    assert_eq!(rows[..2], [first, first]);
    let gap = rows
        .iter()
        .position(|r| r == "Network A, VL 18, at 115.000 ms");
    let next = rows
        .iter()
        .position(|r| r.starts_with("Network A, VL 18, SN 8"));
    assert!(gap.is_some() && gap < next, "{rows:?}");
    // then what has no time; what was not judged is closed at the end
    let end = [
        "[Faults without a time]",
        "Network A, whole run",
        "> NotJudged 2",
    ];
    assert_eq!(rows[18..], end);
    let start = |entry: usize| match list.target(&run, &results, entry) {
        Some(Shown::Frame(c, i)) => run.channels[c].frames[i as usize].t_ns,
        Some(Shown::Slot(slot)) => slot.t_ns(),
        other => panic!("{other:?}"),
    };
    let timed = on_screen(&results, &list).into_iter().take(18);
    let times: Vec<i64> = timed.map(start).collect();
    assert!(times.len() == 18 && times.is_sorted());
    // a fault of the whole run has no time
    let (run, results) = opened("no-placement");
    let list = List::new(&run, &results, BY_TIME);
    let want = ["[Faults without a time]", "Network A, whole run"];
    assert_eq!(texts(&run, &results, &list), want);
    assert_eq!((list.faults(), list.number(0)), (1, Some(0)));
}

#[test]
fn a_reason_is_found_again_in_another_order() {
    let (run, results) = opened("fail");
    let list = List::new(&run, &results, FIRST);
    let by_time = List::new(&run, &results, BY_TIME);
    let only_b = Choice {
        only: Some(Slot::B),
        ..FIRST
    };
    let none = List::new(&run, &results, only_b);
    for n in 0..list.faults() {
        let reason = list.reason(list.fault(n).unwrap()).unwrap();
        let there = by_time.find(reason).unwrap();
        assert_eq!(by_time.reason(there), Some(reason));
        assert_eq!(none.find(reason), None);
    }
}

#[test]
fn of_a_frame_with_two_faults_the_one_shown_is_taken() {
    let (run, results) = opened("fail");
    let mut list = List::new(&run, &results, FIRST);
    let code = |list: &List, entry| list.said(&results, entry).unwrap().code().to_owned();
    // the frame of the first fault has a second one of the comparison
    let first = list.fault(0).unwrap();
    let Some(Shown::Frame(c, i)) = list.target(&run, &results, first) else {
        panic!("a frame");
    };
    let of_frame = |list: &List| list.of_frame(&run, &results, (c, i)).unwrap();
    assert_eq!(code(&list, of_frame(&list)), "IPV4-005", "all are closed");
    list.toggle(&results, fold_of(&results, &list, "DUAL-006"));
    assert_eq!(code(&list, of_frame(&list)), "DUAL-006");
    assert_eq!(list.of_frame(&run, &results, (c, 0)), None);
}

/// In a short list each line is as high as its own text.
#[test]
fn the_lines_of_a_short_list_have_their_own_heights() {
    let (run, results) = opened("fail");
    let list = List::new(&run, &results, BY_TIME);
    let mut n = 0;
    let edges = list.edges(&results, |_| {
        n += 1;
        n
    });
    assert_eq!(edges[..4], [0, 1, 3, 6]);
}

#[test]
fn places_and_values_read_as_a_sentence() {
    let of = |place: &str, values: &str| (place.to_owned(), values.to_owned());
    let place = "Network A, VL 17, SN 5, at 42.000 ms";
    assert_eq!(told("fail", "IPV4-005"), of(place, "found 64, expected 1"));
    // the copy is a frame of B
    let values = "copy VL 17 SN 5 at 42.000 ms, offset 22, bytes 3";
    assert_eq!(told("fail", "DUAL-006"), of(place, values));
    let place = "Network A, VL 18, SN 8, at 131.000 ms";
    let values = "found 8, expected 7, before VL 18 SN 6 at 99.000 ms";
    assert_eq!(told("fail", "SEQ-001"), of(place, values));
    assert_eq!(told("no-verdict", "TIME-008").0, "Network A, whole run");
    let place = "Network A, the recording";
    assert_eq!(told("file-unusable", "CAP-016").0, place);
}

#[test]
fn numbers_of_a_vl_are_decimal() {
    assert_eq!(vl("0x1234"), "VL 4660");
    assert_eq!(vl("none"), "none");
}

#[test]
fn a_record_that_was_not_read_is_told_by_its_number() {
    let (run, _) = opened("pass");
    let text = "record 214, not read by the viewer".to_owned();
    assert_eq!(frame(&run, None, 214, ", "), (text, None));
}

#[test]
fn a_code_that_is_not_known_is_told_as_it_stands() {
    let (run, results) = opened("unknown-code");
    let list = List::new(&run, &results, BY_CLASS);
    let rows = texts(&run, &results, &list);
    // its class is known, the other one comes last under its own word
    assert_eq!(rows[..2], ["[IPv4]", "> 1 IPV4-099"]);
    assert_eq!(rows[rows.len() - 2..], ["[NEW]", "> 1 NEW-001"]);
    let Some(Row::Code { said, .. }) = list.row(&results, rows.len() - 1) else {
        panic!("a code");
    };
    let text = "a reason that this viewer does not know: limit 3 (NEW-001)";
    assert_eq!(said.text(&run, &results), text);
    let version = Dictionary::embedded().version();
    let hint = format!(
        "not in the viewer's table of reasons, version {version}; the file was written with \
         version {}\nTOR-TXCAP-202",
        version + 1
    );
    assert_eq!(said.hint(), hint);
}
