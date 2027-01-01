// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The requirements a run judges, that each has a check, and the verdict of made-up registries.

use std::collections::BTreeSet;

use super::*;
use crate::checks::testkit::{self, lines, with_tx100};
use crate::out::Place;

fn passes(_: &Inputs<'_>) -> Outcome {
    Outcome::default()
}

fn fails(_: &Inputs<'_>) -> Outcome {
    Outcome {
        failures: vec![Failure {
            uid: 31,
            place: Place::Run,
            text: "made up".to_owned(),
        }],
        blocked_by: None,
        ..Outcome::default()
    }
}

/// The check of 050, failing at the run.
fn fails_50(_: &Inputs<'_>) -> Outcome {
    Outcome {
        failures: vec![Failure {
            uid: 50,
            place: Place::Run,
            text: "made up".to_owned(),
        }],
        blocked_by: None,
        ..Outcome::default()
    }
}

/// Fails twice at the run, the texts out of order.
fn fails_twice(_: &Inputs<'_>) -> Outcome {
    let at_run = |text: &str| Failure {
        uid: 31,
        place: Place::Run,
        text: text.to_owned(),
    };
    Outcome {
        failures: vec![at_run("b"), at_run("a")],
        blocked_by: None,
        ..Outcome::default()
    }
}

fn blocked(_: &Inputs<'_>) -> Outcome {
    Outcome {
        failures: Vec::new(),
        blocked_by: Some(50),
        ..Outcome::default()
    }
}

fn blocked_by_31(_: &Inputs<'_>) -> Outcome {
    Outcome {
        failures: Vec::new(),
        blocked_by: Some(31),
        ..Outcome::default()
    }
}

/// Fails at the first frame of the capture and loses the rest by the failure of 050.
fn fails_at_a_frame_then_blocked(inputs: &Inputs<'_>) -> Outcome {
    let capture = &inputs.capture;
    Outcome {
        failures: vec![Failure {
            uid: 36,
            place: Place::frame(capture.resolution, &capture.records[0]),
            text: "made up".to_owned(),
        }],
        blocked_by: Some(50),
        ..Outcome::default()
    }
}

/// A registry of `run` for every requirement a run judges.
fn every_check(run: CheckFn) -> Vec<Check> {
    JUDGED.iter().map(|&uid| Check { uid, run }).collect()
}

/// The registry `registry` with the check of `uid` run by `run`.
fn replaced(mut registry: Vec<Check>, uid: u16, run: CheckFn) -> Vec<Check> {
    for c in &mut registry {
        if c.uid == uid {
            c.run = run;
        }
    }
    registry
}

#[test]
fn tor_txcap_007_every_check_of_the_list_passing_gives_pass() {
    let results = with_tx100(|i| run_with(JUDGED, &every_check(passes), i));
    assert!(results.failures.is_empty(), "{results:?}");
    assert_eq!(lines(results), ["PASS"]);
}

#[test]
fn tor_txcap_007_a_check_of_the_list_missing_from_the_registry_fails_as_not_built() {
    let registry: Vec<Check> = every_check(passes)
        .into_iter()
        .filter(|c| c.uid != 77)
        .collect();
    let results = with_tx100(|i| run_with(JUDGED, &registry, i));
    assert_eq!(lines(results), ["FAIL TOR-TXCAP-077 run not built", "FAIL"]);
}

#[test]
fn tor_txcap_007_the_empty_registry_gives_one_not_built_line_per_check_in_uid_order() {
    let results = with_tx100(|i| run_with(JUDGED, &[], i));
    let mut want: Vec<String> = JUDGED
        .iter()
        .map(|uid| format!("FAIL TOR-TXCAP-{uid:03} run not built"))
        .collect();
    want.push("FAIL".to_owned());
    assert_eq!(lines(results), want);
}

#[test]
fn tor_txcap_007_one_failing_check_gives_fail() {
    let registry = replaced(every_check(passes), 31, fails);
    let results = with_tx100(|i| run_with(JUDGED, &registry, i));
    assert_eq!(lines(results), ["FAIL TOR-TXCAP-031 run made up", "FAIL"]);
}

#[test]
fn tor_txcap_007_a_blocked_check_gives_fail_with_the_line_naming_the_other() {
    let registry = replaced(every_check(passes), 77, blocked);
    let registry = replaced(registry, 50, fails_50);
    let results = with_tx100(|i| run_with(JUDGED, &registry, i));
    assert_eq!(
        lines(results),
        [
            "FAIL TOR-TXCAP-050 run made up",
            "FAIL TOR-TXCAP-077 run not judged: TOR-TXCAP-050 failed",
            "FAIL"
        ]
    );
}

#[test]
fn tor_txcap_007_a_check_blocked_by_one_that_did_not_fail_fails_itself() {
    // 050 passed.
    let by_050 = replaced(every_check(passes), 77, blocked);
    // 074 is no requirement of the list.
    let by_074 = replaced(every_check(passes), 77, |_| Outcome {
        failures: Vec::new(),
        blocked_by: Some(74),
        ..Outcome::default()
    });
    // 077 itself, which fails.
    let by_077 = replaced(every_check(passes), 77, |_| Outcome {
        blocked_by: Some(77),
        ..made_up(77)
    });
    // Two that passed: the lower one is named.
    let mut by_both = replaced(every_check(passes), 77, blocked);
    by_both.push(Check {
        uid: 77,
        run: blocked_by_31,
    });
    for (registry, want) in [
        (
            by_050,
            &["FAIL TOR-TXCAP-077 run blocked by TOR-TXCAP-050, \
                 which has no failure line of its own"] as &[&str],
        ),
        (
            by_074,
            &["FAIL TOR-TXCAP-077 run blocked by TOR-TXCAP-074, \
                 which has no failure line of its own"],
        ),
        (
            by_077,
            &[
                "FAIL TOR-TXCAP-077 run blocked by TOR-TXCAP-077, \
                 which has no failure line of its own",
                "FAIL TOR-TXCAP-077 run made up",
            ],
        ),
        (
            by_both,
            &["FAIL TOR-TXCAP-077 run blocked by TOR-TXCAP-031, \
                 which has no failure line of its own"],
        ),
    ] {
        assert_eq!(failure_lines(&registry), want);
    }
}

#[test]
fn tor_txcap_007_of_several_blockers_of_one_requirement_the_lowest_is_named_once() {
    let mut registry = replaced(every_check(passes), 77, blocked);
    registry.push(Check {
        uid: 77,
        run: blocked_by_31,
    });
    let registry = replaced(replaced(registry, 50, fails_50), 31, fails);
    let results = with_tx100(|i| run_with(JUDGED, &registry, i));
    assert_eq!(
        lines(results),
        [
            "FAIL TOR-TXCAP-031 run made up",
            "FAIL TOR-TXCAP-050 run made up",
            "FAIL TOR-TXCAP-077 run not judged: TOR-TXCAP-031 failed",
            "FAIL"
        ]
    );
}

fn blocked_by_30(_: &Inputs<'_>) -> Outcome {
    Outcome {
        failures: Vec::new(),
        blocked_by: Some(30),
        ..Outcome::default()
    }
}

fn blocked_by_77(_: &Inputs<'_>) -> Outcome {
    Outcome {
        failures: Vec::new(),
        blocked_by: Some(77),
        ..Outcome::default()
    }
}

#[test]
fn tor_txcap_007_a_check_blocked_by_a_blocked_check_names_it() {
    // 077 by 050, 050 by 030, which fails.
    let registry = replaced(every_check(passes), 77, blocked);
    let registry = replaced(registry, 50, blocked_by_30);
    let registry = replaced(registry, 30, |_| Outcome {
        failures: vec![Failure {
            uid: 30,
            place: Place::Run,
            text: "made up".to_owned(),
        }],
        blocked_by: None,
        ..Outcome::default()
    });
    let results = with_tx100(|i| run_with(JUDGED, &registry, i));
    assert_eq!(
        lines(results),
        [
            "FAIL TOR-TXCAP-030 run made up",
            "FAIL TOR-TXCAP-050 run not judged: TOR-TXCAP-030 failed",
            "FAIL TOR-TXCAP-077 run not judged: TOR-TXCAP-050 failed",
            "FAIL"
        ]
    );
}

#[test]
fn tor_txcap_007_a_check_blocked_by_one_not_built_names_it() {
    let registry: Vec<Check> = replaced(every_check(passes), 77, blocked)
        .into_iter()
        .filter(|c| c.uid != 50)
        .collect();
    let results = with_tx100(|i| run_with(JUDGED, &registry, i));
    assert_eq!(
        lines(results),
        [
            "FAIL TOR-TXCAP-050 run not built",
            "FAIL TOR-TXCAP-077 run not judged: TOR-TXCAP-050 failed",
            "FAIL"
        ]
    );
}

#[test]
fn tor_txcap_007_of_several_blockers_the_lowest_that_failed_is_named() {
    // 031 passed, 077 is the check itself: neither hides 050, which failed.
    for (lower, run) in [(31, blocked_by_31 as CheckFn), (77, blocked_by_77)] {
        let mut registry = replaced(every_check(passes), 77, run);
        registry.push(Check {
            uid: 77,
            run: blocked,
        });
        let registry = replaced(registry, 50, fails_50);
        let results = with_tx100(|i| run_with(JUDGED, &registry, i));
        assert_eq!(
            lines(results),
            [
                "FAIL TOR-TXCAP-050 run made up",
                "FAIL TOR-TXCAP-077 run not judged: TOR-TXCAP-050 failed",
                "FAIL"
            ],
            "{lower}"
        );
    }
}

/// Fails at the first frame of the capture, at the second and at the first again, the texts of the
/// first out of order.
fn fails_at_two_frames(inputs: &Inputs<'_>) -> Outcome {
    let capture = &inputs.capture;
    let at = |record: usize, text: &str| Failure {
        uid: 31,
        place: Place::frame(capture.resolution, &capture.records[record]),
        text: text.to_owned(),
    };
    Outcome {
        failures: vec![at(0, "b"), at(1, "c"), at(0, "a")],
        blocked_by: None,
        ..Outcome::default()
    }
}

#[test]
fn tor_txcap_007_the_failures_of_one_check_at_one_place_are_one_line() {
    let registry = replaced(every_check(passes), 31, fails_twice);
    assert_eq!(failure_lines(&registry), ["FAIL TOR-TXCAP-031 run a; b"]);
    // The blocked line stays a line of its own.
    let mut registry = replaced(registry, 50, fails_50);
    registry.push(Check {
        uid: 31,
        run: blocked,
    });
    assert_eq!(
        failure_lines(&registry),
        [
            "FAIL TOR-TXCAP-031 run a; b",
            "FAIL TOR-TXCAP-031 run not judged: TOR-TXCAP-050 failed",
            "FAIL TOR-TXCAP-050 run made up",
        ]
    );
}

#[test]
fn tor_txcap_007_the_failures_at_one_frame_are_one_line_whatever_stands_between_them() {
    let registry = replaced(every_check(passes), 31, fails_at_two_frames);
    let places = with_tx100(|i| {
        let capture = &i.capture;
        [0, 1].map(|k| Place::frame(capture.resolution, &capture.records[k]))
    });
    assert_eq!(
        failure_lines(&registry),
        [
            format!("FAIL TOR-TXCAP-031 {} a; b", places[0]),
            format!("FAIL TOR-TXCAP-031 {} c", places[1]),
        ]
    );
}

#[test]
fn two_checks_of_one_requirement_both_run() {
    let mut registry = every_check(passes);
    registry.push(Check {
        uid: 31,
        run: passes,
    });
    let results = with_tx100(|i| run_with(JUDGED, &registry, i));
    assert_eq!(lines(results), ["PASS"]);
    registry.push(Check {
        uid: 31,
        run: fails,
    });
    let results = with_tx100(|i| run_with(JUDGED, &registry, i));
    assert_eq!(lines(results), ["FAIL TOR-TXCAP-031 run made up", "FAIL"]);
}

#[test]
fn tor_txcap_007_a_check_failing_at_a_frame_and_blocked_for_the_rest_gives_both_lines() {
    let registry = replaced(every_check(passes), 36, fails_at_a_frame_then_blocked);
    let registry = replaced(registry, 50, fails_50);
    let (results, place) = with_tx100(|i| {
        let capture = &i.capture;
        let place = Place::frame(capture.resolution, &capture.records[0]);
        (run_with(JUDGED, &registry, i), place)
    });
    assert_eq!(
        lines(results),
        [
            "FAIL TOR-TXCAP-036 run not judged: TOR-TXCAP-050 failed".to_owned(),
            format!("FAIL TOR-TXCAP-036 {place} made up"),
            "FAIL TOR-TXCAP-050 run made up".to_owned(),
            "FAIL".to_owned(),
        ]
    );
}

#[test]
fn a_check_outside_the_list_is_not_run() {
    let mut registry = every_check(passes);
    registry.push(Check {
        uid: 61,
        run: fails,
    });
    registry.push(Check {
        uid: 72,
        run: blocked,
    });
    let results = with_tx100(|i| run_with(JUDGED, &registry, i));
    assert_eq!(lines(results), ["PASS"]);
}

/// The requirements a run judges, written out.
const LIST: &[u16] = &[
    30, 31, 32, 33, 34, 35, 36, 37, 38, 39, 40, 43, 50, 77, 91, 94, 95, 101,
];

/// The requirements a run without a placement judges, written out.
const LIST_WITHOUT_PLACEMENT: &[u16] = &[30, 31, 32, 33, 34, 39, 40, 91];

/// Verifies TOR-TXCAP-114: the list of a run without a placement, a part of the other one, both in
/// the order of the requirements.
#[test]
fn tor_txcap_114_the_list_of_a_run_without_a_placement() {
    assert_eq!(JUDGED_WITHOUT_PLACEMENT, LIST_WITHOUT_PLACEMENT);
    assert!(JUDGED_WITHOUT_PLACEMENT.iter().all(|u| JUDGED.contains(u)));
    for list in [JUDGED, JUDGED_WITHOUT_PLACEMENT] {
        assert!(list.windows(2).all(|w| w[0] < w[1]), "{list:?}");
    }
}

/// Verifies TOR-TXCAP-114: the list of a run goes by its placement alone.
#[test]
fn tor_txcap_114_the_placement_of_a_run_gives_its_list() {
    with_tx100(|i| {
        assert_eq!(judged(i), LIST);
        for (placement, list) in [
            (Placement::NoFrame, LIST),
            (Placement::NotTaken(Vec::new()), LIST_WITHOUT_PLACEMENT),
        ] {
            let mut inputs = i.clone();
            inputs.placement = placement;
            assert_eq!(judged(&inputs), list);
        }
    });
}

/// The requirement a failure line names.
fn uid_of(line: &str) -> u16 {
    let rest = line.strip_prefix("FAIL TOR-TXCAP-").unwrap();
    rest.split(' ').next().unwrap().parse().unwrap()
}

/// The failure lines of a run of `registry` on the `tx_100` files, without the verdict.
fn failure_lines(registry: &[Check]) -> Vec<String> {
    let mut all = lines(with_tx100(|i| run_with(JUDGED, registry, i)));
    assert_eq!(all.pop().unwrap(), "FAIL");
    all
}

/// Verifies TOR-TXCAP-007: every requirement of the list has a check, in the order of the list, so
/// no run of this version has a line `run not built`, and no check is of another requirement.
#[test]
fn tor_txcap_007_every_requirement_of_the_list_has_a_check() {
    assert_eq!(JUDGED, LIST);
    let built: Vec<u16> = REGISTRY.iter().map(|c| c.uid).collect();
    assert_eq!(built, LIST);
}

/// Verifies TOR-TXCAP-007: whatever byte of a frame is changed, the failure lines name requirements
/// of the list.
#[test]
fn tor_txcap_007_no_line_names_a_requirement_outside_the_list() {
    let t = testkit::sample();
    let valid = testkit::recs(&testkit::run(&t, 5));
    let mut named = BTreeSet::new();
    for byte in 0..valid[6].data.len() {
        let mut recs = valid.clone();
        recs[6].data[byte] ^= 0x41;
        let file = testkit::marked_file(&recs, &[]);
        let judge = |i: &Inputs<'_>| lines(run_with(judged(i), REGISTRY, i));
        let all = testkit::with_placed(&t, &file, judge);
        let fails = all.iter().filter(|l| l.starts_with("FAIL "));
        named.extend(fails.map(|l| uid_of(l)));
    }
    assert!(named.iter().all(|uid| LIST.contains(uid)), "{named:?}");
    let reached = [31, 32, 33, 34, 35, 36, 38, 40, 43, 50];
    assert!(reached.iter().all(|uid| named.contains(uid)), "{named:?}");
}

/// The outcome of a check of `uid` that fails once, at the run.
fn made_up(uid: u16) -> Outcome {
    Outcome {
        failures: vec![Failure {
            uid,
            place: Place::Run,
            text: "made up".to_owned(),
        }],
        blocked_by: None,
        ..Outcome::default()
    }
}
