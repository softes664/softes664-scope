// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
use std::time::{Duration, Instant};

use super::*;

/// The names that End Systems and counters make are compared whole: the second capture of `es` in a
/// second and the first one of `es-2` want the same one. A name once given is not given again, though no
/// file has it any more.
#[test]
fn a_name_is_given_once() {
    let dir = tempfile::tempdir().unwrap();
    let mut given = HashSet::new();
    let mut next = |stem| {
        let name = free_name(dir.path(), stem, &given).unwrap();
        given.insert(name.clone());
        name
    };
    assert_eq!(next("s-es"), "s-es");
    assert_eq!(next("s-es"), "s-es-2");
    assert_eq!(next("s-es-2"), "s-es-2-2");
    assert_eq!(next("s-es"), "s-es-3");
}

#[test]
fn the_search_for_a_free_name_ends() {
    let dir = tempfile::tempdir().unwrap();
    let numbered = (2..=MAX_NAME_TRIES).map(|n| format!("s-{n}"));
    let given = numbered.chain(["s".to_owned()]).collect();
    let err = free_name(dir.path(), "s", &given).unwrap_err();
    assert!(err.contains("taken"), "{err}");
}

/// A file renamed, or deleted and its name reused, between the open and the lock is refused: neither the
/// old file is sent nor the new one deleted.
#[test]
fn a_name_that_changed_before_the_lock_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a-A.pcapng");
    fs::write(&path, b"old").unwrap();
    let f = open_regular(&path).unwrap();
    fs::rename(&path, dir.path().join("a-A.pcapng.failed")).unwrap();
    let err = lock_opened(f, &path, "a-A.pcapng", false).unwrap_err();
    assert!(err.contains("changed"), "{err}");

    fs::write(&path, b"old").unwrap();
    let f = open_regular(&path).unwrap();
    fs::remove_file(&path).unwrap();
    fs::write(&path, b"new").unwrap();
    for exclusive in [false, true] {
        let f = f.try_clone().unwrap();
        let err = lock_opened(f, &path, "a-A.pcapng", exclusive).unwrap_err();
        assert!(err.contains("changed"), "{err}");
    }
    assert_eq!(fs::read(&path).unwrap(), b"new");
    let f = open_regular(&path).unwrap();
    assert!(lock_opened(f, &path, "a-A.pcapng", true).is_ok());
}

/// Waits until the lock of a dropped file is `free`: a child that another test spawns at this
/// moment holds a copy of the file until it runs its program.
#[track_caller]
fn wait_free(free: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !free() {
        assert!(Instant::now() < deadline, "still locked");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// A recording being written has its hidden name, which no command takes.
#[test]
fn a_recording_being_written_is_not_listed_fetched_or_deleted() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    fs::write(d.join("old-A.pcapng"), b"old").unwrap();
    let hidden = hidden_name("s-es", proto::Network::A);
    fs::write(d.join(&hidden), b"new").unwrap();
    let names: Vec<String> = list_files(d).unwrap().into_iter().map(|f| f.name).collect();
    assert_eq!(names, ["old-A.pcapng"]);
    for exclusive in [false, true] {
        let err = open_capture(d, &hidden, exclusive).unwrap_err();
        assert!(err.contains("bad file name"), "{err}");
    }
}

#[test]
fn a_file_that_is_fetched_is_not_deleted() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    fs::write(d.join("old-A.pcapng"), b"old").unwrap();
    // Two fetches may read the same file; a delete is refused while one does.
    let a = open_capture(d, "old-A.pcapng", false).unwrap();
    let b = open_capture(d, "old-A.pcapng", false).unwrap();
    let err = open_capture(d, "old-A.pcapng", true).unwrap_err();
    assert!(err.contains("in use"), "{err}");
    drop((a, b));
    wait_free(|| open_capture(d, "old-A.pcapng", true).is_ok());
}

#[test]
#[expect(
    unsafe_code,
    reason = "libc FFI (mkfifo), each block with its SAFETY comment"
)]
fn a_fifo_with_a_capture_name_does_not_block_files_or_fetch() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path().to_path_buf();
    fs::write(d.join("a-A.pcapng"), b"1").unwrap();
    let fifo = std::ffi::CString::new(d.join("f-A.pcapng").as_os_str().as_encoded_bytes()).unwrap();
    // SAFETY: mkfifo(3) with a valid C string.
    assert_eq!(unsafe { libc::mkfifo(fifo.as_ptr(), 0o600) }, 0);
    // Bounded: a blocking open of the FIFO would hang the thread, not the test.
    let (tx, rx) = std::sync::mpsc::channel();
    let dd = d.clone();
    std::thread::spawn(move || {
        let names: Vec<String> = list_files(&dd)
            .unwrap()
            .into_iter()
            .map(|f| f.name)
            .collect();
        let opened = open_regular(&dd.join("f-A.pcapng")).is_ok();
        let _ = tx.send((names, opened));
    });
    let (names, opened) = rx
        .recv_timeout(std::time::Duration::from_secs(5))
        .expect("files blocked on a FIFO");
    assert_eq!(names, ["a-A.pcapng"]);
    assert!(!opened);
    assert!(open_capture(&d, "f-A.pcapng", false).is_err());
}

#[test]
fn capture_files_are_bare_regular_files() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    fs::write(d.join("b-A.pcapng"), b"12").unwrap();
    fs::write(d.join("a-A.pcapng"), b"1").unwrap();
    fs::write(d.join("a.capture.json"), b"{}").unwrap();
    // the files of an older agent are none of this one's
    for other in ["notes.txt", "old.scope.pcapng", "old-A.pcap"] {
        fs::write(d.join(other), b"").unwrap();
    }
    fs::create_dir(d.join("dir-A.pcapng")).unwrap();
    std::os::unix::fs::symlink("/etc/hosts", d.join("l-A.pcapng")).unwrap();
    let names: Vec<String> = list_files(d).unwrap().into_iter().map(|f| f.name).collect();
    assert_eq!(names, ["a-A.pcapng", "a.capture.json", "b-A.pcapng"]);
    let files = list_files(&d.join("none")).unwrap();
    assert!(files.is_empty(), "{files:?}");

    assert!(capture_path(d, "a-A.pcapng").is_ok());
    for bad in [
        "l-A.pcapng",
        "dir-A.pcapng",
        "../a-A.pcapng",
        "notes.txt",
        "old.scope.pcapng",
        "old-A.pcap",
        "none-A.pcapng",
    ] {
        assert!(capture_path(d, bad).is_err(), "{bad}");
    }
    for dir in [d, &d.join("no-folder")] {
        assert_eq!(
            open_capture(dir, "none-A.pcapng", false).unwrap_err(),
            "none-A.pcapng: no such file"
        );
    }
}
