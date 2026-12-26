// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The locks of the ports, and the wait for the recorders of a former agent.

use std::sync::mpsc;
use std::thread;

use super::*;

#[test]
fn a_lock_is_free_until_it_is_taken_and_again_when_every_copy_is_gone() {
    let dir = tempfile::tempdir().unwrap();
    let file = path(dir.path(), "cap0");
    assert!(is_free(&file), "not there");
    let lock = take(dir.path(), "cap0").unwrap();
    let copy = lock.try_clone().unwrap();
    assert!(!is_free(&file));
    let why = take(dir.path(), "cap0").unwrap_err();
    assert!(why.contains("port cap0: a recorder may still run"), "{why}");
    take(dir.path(), "cap1").unwrap();
    drop(lock);
    assert!(!is_free(&file));
    drop(copy);
    assert!(is_free(&file));
    take(dir.path(), "cap0").unwrap();
}

#[test]
fn only_the_locks_of_ports_count_for_a_former_agent() {
    let dir = tempfile::tempdir().unwrap();
    let (_tx, rx) = mpsc::channel();
    let others = ["agent.lock", "recorder-", "x.lock"];
    let _held = others.map(|name| {
        let file = open(&dir.path().join(name)).unwrap();
        assert!(store::try_lock(&file, true).unwrap());
        file
    });
    drop(take(dir.path(), "cap0").unwrap());
    assert_eq!(wait_for_former(dir.path(), &rx), Ok(true));
}

#[test]
fn the_wait_ends_with_the_last_recorder() {
    let dir = tempfile::tempdir().unwrap();
    let (_tx, rx) = mpsc::channel();
    let locks = ["cap0", "gone"].map(|port| take(dir.path(), port).unwrap());
    assert_eq!(held_in(dir.path()).unwrap(), ["cap0", "gone"]);
    let after = Duration::from_millis(300);
    thread::spawn(move || {
        let [one, two] = locks;
        drop(one);
        thread::sleep(after);
        drop(two);
    });
    let t0 = Instant::now();
    assert_eq!(wait_for_former(dir.path(), &rx), Ok(true));
    assert!(t0.elapsed() >= after);
}

#[test]
fn a_signal_ends_the_wait() {
    let dir = tempfile::tempdir().unwrap();
    let (tx, rx) = mpsc::channel();
    let _lock = take(dir.path(), "cap0").unwrap();
    tx.send(Msg::Shutdown).unwrap();
    assert_eq!(wait_for_former(dir.path(), &rx), Ok(false));
}
