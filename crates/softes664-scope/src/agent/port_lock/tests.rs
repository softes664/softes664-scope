// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The locks of the ports, and the wait for the recorders of a former agent.

use std::sync::mpsc;
use std::thread;

use super::*;
use crate::agent::test_bins::lock_comes_free;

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
    lock_comes_free(dir.path(), "cap0");
}

fn mode(path: &Path) -> u32 {
    fs::metadata(path).unwrap().permissions().mode() & 0o7777
}

#[test]
fn a_lock_that_is_taken_can_be_read_by_the_group() {
    let dir = tempfile::tempdir().unwrap();
    let file = path(dir.path(), "cap0");
    for before in [None, Some(0o600)] {
        if let Some(before) = before {
            fs::set_permissions(&file, Permissions::from_mode(before)).unwrap();
        }
        let lock = take(dir.path(), "cap0").unwrap();
        assert_eq!(mode(&file), MODE, "{before:?}");
        assert!(take(dir.path(), "cap0").is_err());
        drop(lock);
        lock_comes_free(dir.path(), "cap0");
    }
}

/// A link among them is not followed and does not keep the others from their mode.
#[test]
fn the_locks_that_are_there_get_the_mode_also_a_held_one() {
    let dir = tempfile::tempdir().unwrap();
    let files = ["a", "z"].map(|port| path(dir.path(), port));
    let _held = files.each_ref().map(|file| {
        let file = open(file).unwrap();
        assert!(store::try_lock(&file, true).unwrap());
        file
    });
    let other = dir.path().join("agent.lock");
    drop(open(&other).unwrap());
    let_group_read(dir.path()).unwrap();
    assert_eq!(files.each_ref().map(|file| mode(file)), [MODE; 2]);
    assert!(take(dir.path(), "a").is_err());

    for file in &files {
        fs::set_permissions(file, Permissions::from_mode(0o600)).unwrap();
    }
    std::os::unix::fs::symlink(&other, path(dir.path(), "link")).unwrap();
    let why = let_group_read(dir.path()).unwrap_err();
    assert!(why.contains("recorder-link.lock"), "{why}");
    assert_eq!(files.each_ref().map(|file| mode(file)), [MODE; 2]);
    assert_eq!(mode(&other), 0o600);
}

#[test]
fn a_mark_that_cannot_be_looked_for_refuses() {
    let dir = tempfile::tempdir().unwrap();
    assert_eq!(
        not_sent_on(&RunFolder::new(dir.path().join("none")), "p"),
        Ok(())
    );
    let file = dir.path().join("file");
    fs::write(&file, "").unwrap();
    let why = not_sent_on(&RunFolder::new(file), "p").unwrap_err();
    assert!(why.contains("port p: it cannot be told"), "{why}");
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
