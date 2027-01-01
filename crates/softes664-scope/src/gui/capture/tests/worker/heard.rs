// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The moments that the countdown is based on: when the thread sent a command that shows, by its
//! answer, that the agent still holds the own capture.

use super::*;

/// The moments in `reports`, in order.
fn moments(reports: &[Report]) -> Vec<Steady> {
    let moment = |r: &Report| match r {
        Report::Reserved { heard, .. }
        | Report::Heard(heard)
        | Report::Connected {
            found: Found::Running { heard, .. },
            ..
        } => Some(*heard),
        _ => None,
    };
    reports.iter().filter_map(moment).collect()
}

/// `told` has a moment for each command of `got` whose place `counts`, and for no other: after the
/// command before it was read, and not after it was read itself, so never too late.
#[track_caller]
fn assert_moments(told: &[Steady], got: &[Got], counts: impl Fn(usize) -> bool) {
    let places: Vec<usize> = (0..got.len()).filter(|&i| counts(i)).collect();
    let names: Vec<&str> = got.iter().map(|g| g.name.as_str()).collect();
    assert_eq!(told.len(), places.len(), "{names:?}");
    for (&told, i) in told.iter().zip(places) {
        let (before, read) = (got[i - 1].at, got[i].at);
        assert!(before <= told, "{} {i}: too early", got[i].name);
        assert!(told <= read, "{} {i}: too late", got[i].name);
    }
}

#[test]
fn the_time_counts_from_the_question_and_only_when_the_answer_shows_the_capture() {
    let tmp = tempfile::tempdir().unwrap();
    let runs = || status(Some(cap0_running(10, 7, &[])), None);
    let links = lists().remove(0);
    let own = [greeting(None), started(), vec![runs(), links, CLOSE]].concat();
    let taken_up = coming_back(held("resume"), vec![runs(), CLOSE]);
    let of_a_former_run = [greeting(Some(cap0_running(10, 7, &[]))), vec![CLOSE]].concat();
    let peer = timed_each(tmp.path(), vec![own, taken_up, of_a_former_run]);

    let (w, mut m) = connect(tmp.path());
    m.set_table(ChosenTable::here(&data("tx_100.table.bin")));
    w.send(m.start().unwrap());
    let mut first = until(&w, &mut m, |m| m.frames.get("cap0") == Some(&Some(7)));
    w.send(Job::Links);
    first.extend(until_ended(&w, &mut m));
    let again = |m: &mut Machine| {
        let w = begin_again(tmp.path(), m, &Arc::default());
        until_ended(&w, m)
    };
    let second = again(&mut m);
    let mut m = Machine::new(Ok(tmp.path().join("mac")));
    m.address = address(tmp.path()).to_string();
    let third = again(&mut m);

    let got = peer.join().unwrap();
    let reserved = got[0].iter().position(|g| g.name == "reserve").unwrap();
    assert_eq!(got[0].last().unwrap().name, "list");
    assert_moments(&moments(&first), &got[0], |i| {
        i >= reserved && got[0][i].name != "list"
    });
    assert_moments(&moments(&second), &got[1], |i| {
        ["resume", "status"].contains(&got[1][i].name.as_str())
    });
    assert_moments(&moments(&third), &got[2], |i| got[2][i].name == "resume");
}
