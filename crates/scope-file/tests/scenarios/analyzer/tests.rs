// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! Tests of the comparison and of the trace on result files made here; no analyzer runs.

use super::*;
use made::{Said, compared, entry, frame, result, said};

/// [`check`] on `e` with the reasons that `change` makes of the right ones.
fn check_said(e: &Entry, change: impl Fn(&Lined<'_>, Slot, &mut Vec<Said>)) -> Result<(), String> {
    let dir = tempfile::tempdir().unwrap();
    let f = e.scenario.frames().unwrap();
    let lined = recorded(dir.path(), e, &f).unwrap();
    let judge = |e: &Entry, lined: &Lined<'_>, slot| {
        let mut reasons = said(e, lined, slot);
        change(lined, slot, &mut reasons);
        Ok(result(lined, slot, reasons))
    };
    check(e, &lined, &judge, |_| false)
}

/// [`check_said`] on `FS-02` with the run on B having `change` in place of its reason `code`.
fn moved(code: &str, change: impl Fn(&Lined<'_>) -> Place) -> Result<(), String> {
    check_said(&by_id("FS-02"), |lined, _, said| {
        if let Some((_, at)) = said.iter_mut().find(|(c, _)| *c == code) {
            *at = change(lined);
        }
    })
}

#[test]
fn what_a_scenario_expects_passes() {
    // a run without a fault, a missing frame, and ports swapped so that a reason stands at every frame
    for id in ["FS-01", "FS-02", "FS-14"] {
        check_said(&by_id(id), |_, _, _| ()).unwrap();
    }
}

#[test]
fn a_code_too_few_fails_naming_both_counts() {
    let err = check_said(&by_id("FS-02"), |_, _, said| {
        said.retain(|(code, _)| *code != "SEQ-001");
    });
    let err = err.unwrap_err();
    assert!(err.starts_with("FS-02 v1:"), "{err}");
    assert!(err.contains("B: expected {\"SEQ-001\": 1"), "{err}");
    assert!(err.contains("found {\"TIME-013\": 1"), "{err}");
    // what was found is told with its planned time
    let at = "entry of network B VL 17 at 162000000 ns";
    assert!(err.contains("B TIME-016 at ") && err.contains(at), "{err}");
}

#[test]
fn a_code_too_many_fails_also_at_the_right_frame() {
    let err = check_said(&by_id("FS-02"), |lined, slot, said| {
        if slot == Slot::B {
            said.push(("SEQ-002", frame(lined, Net::B, 17, 21)));
        }
    });
    assert!(err.unwrap_err().contains("\"SEQ-002\": 1"));
    let err = check_said(&by_id("FS-01"), |_, slot, said| {
        if slot == Slot::Ab {
            said.push(("DUAL-009", Place::Run));
        }
    });
    let err = err.unwrap_err();
    assert!(err.contains("AB: expected {}, found"), "{err}");
}

#[test]
fn a_reason_at_an_untouched_frame_fails() {
    for (vl, nth) in [(17, 19), (17, 22), (18, 10), (19, 40)] {
        let err = moved("SEQ-001", |lined| frame(lined, Net::B, vl, nth)).unwrap_err();
        assert!(err.contains("B SEQ-001 at "), "{err}");
        assert!(err.contains(&format!("VL {vl} SN {nth} ")), "{err}");
        assert!(err.contains("no fault is there"), "{err}");
    }
    // a place that the recording does not have
    let nowhere = Place::Frame {
        net: None,
        record: 9_999,
    };
    let err = moved("SEQ-001", |_| nowhere).unwrap_err();
    assert!(err.contains("no frame or entry of the scenario"), "{err}");
}

#[test]
fn a_reason_at_the_entry_of_an_untouched_frame_fails() {
    for (vl, due_ns) in [(17, 154_000_000), (17, 170_000_000), (18, 163_000_000)] {
        let err = moved("TIME-016", |lined| entry(lined, vl, due_ns)).unwrap_err();
        let at = format!("entry of network B VL {vl} at {due_ns} ns  <- no fault is there");
        assert!(err.contains(&at), "{err}");
    }
}

#[test]
fn a_reason_at_an_entry_of_another_part_fails() {
    // the right period and entry, but the run has one part
    let err = moved("TIME-016", |lined| match entry(lined, 17, 162_000_000) {
        Place::Entry { period, entry, .. } => Place::Entry {
            part: 2,
            period,
            entry,
        },
        place => place,
    });
    let err = err.unwrap_err();
    assert!(!err.contains("expected"), "{err}");
    assert!(err.contains("no frame or entry of the scenario"), "{err}");
}

#[test]
fn a_scenario_that_expects_nothing_yet_tells_what_was_found() {
    let mut e = by_id("FS-02");
    e.result = None;
    let err = check_said(&e, |_, _, _| ()).unwrap_err();
    let lines: Vec<&str> = err.lines().map(str::trim).collect();
    let (seq, time) = ("VL 17 SN 21", "VL 17 at 162000000 ns");
    let want = [
        ("FS-02 v1: no result to compare with, found", ""),
        ("A: PASS", ""),
        ("B: FAIL", ""),
        ("B SEQ-001 at ", seq),
        ("B TIME-016 at ", time),
        ("B TIME-013 at Run: the run", ""),
        ("AB: FAIL", ""),
        ("AB DUAL-002 at ", "VL 17 SN 20"),
    ];
    assert_eq!(lines.len(), want.len(), "{err}");
    for (start, part) in want {
        let is_it = |l: &&str| l.starts_with(start) && l.contains(part);
        assert_eq!(
            lines.iter().filter(|l| is_it(l)).count(),
            1,
            "{start}: {err}"
        );
    }
}

#[test]
fn a_run_has_to_end_as_its_result_says() {
    let ends = |last: &str, code| ended_as_told(format!("tool 0\n{last}\n").as_bytes(), code);
    let verdicts = [("PASS", 0), ("FAIL", 1), ("ERROR of a file", 2)];
    for (verdict, due) in verdicts {
        for code in [Some(0), Some(1), Some(2), Some(101), None] {
            let right = code == Some(due);
            assert_eq!(ends(verdict, code).is_ok(), right, "{verdict} {code:?}");
        }
    }
    let err = ends("PASS", None).unwrap_err();
    assert_eq!(err, "exit status None, but the result file says PASS");
    assert!(ends("tool 1", Some(0)).unwrap_err().contains("no verdict"));
}

#[test]
fn the_copy_of_a_touched_frame_is_explained_and_no_other() {
    let e = by_id("FS-02");
    let at = |nth| {
        check_said(&e, |lined, slot, said| {
            if slot == Slot::Ab {
                *said = vec![("DUAL-002", compared(lined, Net::A, 17, nth))];
            }
        })
    };
    at(20).unwrap();
    for nth in [19, 21] {
        let err = at(nth).unwrap_err();
        assert!(err.contains(&format!("network A VL 17 SN {nth} ")), "{err}");
    }
}

#[test]
fn another_fragment_of_a_touched_message_is_explained() {
    // the last fragment of a message of VL 19 lost on A: the first one of it and the next frame
    let e = by_id("FS-32");
    let dir = tempfile::tempdir().unwrap();
    let f = e.scenario.frames().unwrap();
    let lined = recorded(dir.path(), &e, &f).unwrap();
    let explains = |nth| {
        let of_vl = lined.sent(Net::A).iter();
        let mut found = of_vl.filter(|(_, p)| (p.vl, p.nth) == (19, Some(nth)));
        let (_, planned) = found.next().unwrap();
        explained(&lined, &e.scenario.faults, Target::Frame(planned))
    };
    let explained: Vec<u32> = (36..46).filter(|&n| n != 41 && explains(n)).collect();
    assert_eq!(explained, [40, 42]);
}

#[test]
fn a_frame_that_only_counts_on_behind_an_added_one_is_not_explained() {
    // one frame of VL 17 more on both networks: every later SN is one higher
    let e = by_id("FS-10");
    let dir = tempfile::tempdir().unwrap();
    let f = e.scenario.frames().unwrap();
    let lined = recorded(dir.path(), &e, &f).unwrap();
    let explains = |p| explained(&lined, &e.scenario.faults, Target::Frame(p));
    let of_a = lined.sent(Net::A).iter().map(|&(_, p)| p);
    let explained: Vec<Option<u32>> = of_a.filter(|&p| explains(p)).map(|p| p.nth).collect();
    // the added one and the next of its VL
    assert_eq!(explained, [None, Some(21)]);
}

#[test]
fn a_scenario_that_allows_it_has_reasons_elsewhere() {
    let mut e = by_id("FS-14");
    e.elsewhere = None;
    let err = check_said(&e, |_, _, _| ()).unwrap_err();
    assert_eq!(err.matches("no fault is there").count(), 2 * 224 + 3);
}

#[test]
fn a_verdict_goes_with_its_reasons() {
    for (codes, verdict) in [
        (&[][..], "PASS"),
        (&["DUAL-014"], "ERROR"),
        (&["DUAL-014", "SEQ-001"], "FAIL"),
    ] {
        let codes = codes.iter().map(|&c| (c.to_owned(), 1)).collect();
        assert_eq!(verdict_of(&codes), verdict);
    }
}

#[test]
fn a_result_that_cannot_be_read_or_is_of_another_run_fails() {
    let e = by_id("FS-01");
    let dir = tempfile::tempdir().unwrap();
    let f = e.scenario.frames().unwrap();
    let lined = recorded(dir.path(), &e, &f).unwrap();
    let cut = |_: &Entry, _: &Lined<'_>, _| Ok(b"softes664-result/1 reasons=1\n".to_vec());
    let of_a = |_: &Entry, lined: &Lined<'_>, _| Ok(result(lined, Slot::A, Vec::new()));
    let none = |_: &Entry, _: &Lined<'_>, _| Err("not started".to_owned());
    for (judge, why) in [
        (&cut as Judge<'_>, "A: Cut"),
        (&of_a, "B: AnotherRun(A)"),
        (&none, "A: not started"),
    ] {
        let err = check(&e, &lined, judge, |_| false).unwrap_err();
        assert_eq!(err, format!("FS-01 v1: {why}"));
    }
}

#[test]
fn a_program_without_a_result_fails() {
    let e = by_id("FS-01");
    let dir = tempfile::tempdir().unwrap();
    let f = e.scenario.frames().unwrap();
    let lined = recorded(dir.path(), &e, &f).unwrap();
    let run = |program: &str| run_program(Path::new(program), &lined, Slot::A).unwrap_err();
    assert!(run("/usr/bin/true").contains("no result file"));
    assert!(run("/no/such/program").contains("/no/such/program"));
}
