// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The wait with looks that give what the test says; the agent's own wait is in `tests/agent/`.

use std::cell::Cell;
use std::sync::mpsc;

use super::*;

/// More than any test here waits.
const LONG: Duration = Duration::from_secs(10);

/// The wait over `looks`, the last of them again and again, for `limit`; what it said.
fn waited(looks: &[&[&str]], limit: Duration, rx: &Receiver<Msg>) -> (Ready, Vec<String>) {
    let n = Cell::new(0);
    let look = || {
        let lines = looks[n.get().min(looks.len() - 1)];
        n.set(n.get() + 1);
        lines.iter().map(|&l| l.to_owned()).collect()
    };
    let mut said = Vec::new();
    let end = until_ready(look, rx, limit, |line| said.push(line.to_owned()));
    (end, said)
}

#[test]
fn without_a_fault_nothing_is_said() {
    let (_tx, rx) = mpsc::channel();
    assert_eq!(waited(&[&[]], LONG, &rx), (Ready::Yes, Vec::new()));
}

#[test]
fn faults_that_go_away_end_the_wait() {
    let (_tx, rx) = mpsc::channel();
    let t0 = Instant::now();
    let (end, said) = waited(&[&["a", "b"], &["b"], &[]], LONG, &rx);
    assert_eq!(end, Ready::Yes);
    let again = "not ready to record, looking again for 10 s";
    assert_eq!(said, ["a", "b", again, "ready to record now"]);
    assert!(t0.elapsed() < Duration::from_secs(5), "{:?}", t0.elapsed());
}

/// The last lines are those of the last look, in the order it gives them.
#[test]
fn a_fault_that_stays_or_changes_is_told_as_it_is_at_the_end() {
    let (_tx, rx) = mpsc::channel();
    for (looks, last) in [
        (&[&["a", "b"][..]][..], &["a", "b"][..]),
        (&[&["a"], &["b", "c"]], &["b", "c"]),
    ] {
        let (end, said) = waited(looks, Duration::from_millis(300), &rx);
        assert_eq!(end, Ready::No);
        let (told, ended) = said.split_at(said.len() - last.len());
        assert_eq!(ended, last);
        assert!(told.last().unwrap().contains("still not ready"), "{said:?}");
        assert_eq!(told[..looks[0].len()], *looks[0]);
    }
}

#[test]
fn a_signal_ends_the_wait_at_once() {
    let (tx, rx) = mpsc::channel();
    tx.send(Msg::Shutdown).unwrap();
    let t0 = Instant::now();
    assert_eq!(waited(&[&["a"]], LONG, &rx).0, Ready::Ended);
    assert!(t0.elapsed() < LONG, "{:?}", t0.elapsed());
}
