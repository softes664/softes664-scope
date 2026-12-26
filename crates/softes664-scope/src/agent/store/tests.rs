// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
use std::time::{Duration, Instant};

use super::*;

/// A new capture of `es-1` in `dir`, no name given before.
fn new_capture(dir: &Path) -> io::Result<(String, File)> {
    create_capture(dir, "20261211T101500Z", "es-1", &HashSet::new(), &[]).map(|c| (c.name, c.file))
}

#[test]
fn colliding_names_get_a_counter_and_keep_the_old_file() {
    let dir = tempfile::tempdir().unwrap();
    let first = dir.path().join("20261211T101500Z-es-1.scope.pcapng");
    fs::write(&first, b"first").unwrap();
    let (name, _) = new_capture(dir.path()).unwrap();
    assert_eq!(name, "20261211T101500Z-es-1-2.scope.pcapng");
    let (name, _) = new_capture(dir.path()).unwrap();
    assert_eq!(name, "20261211T101500Z-es-1-3.scope.pcapng");
    assert_eq!(fs::read(&first).unwrap(), b"first");
    assert!(proto::valid_file_name(&name));
}

/// The names that End Systems and counters make are compared whole: the second capture of `es`
/// and the first one of `es-2` want the same one.
#[test]
fn a_name_is_taken_once_given_or_set_aside() {
    let dir = tempfile::tempdir().unwrap();
    let mut given = HashSet::new();
    let mut next = |end_system| {
        let name = create_capture(dir.path(), "s", end_system, &given, &[])
            .unwrap()
            .name;
        fs::remove_file(dir.path().join(&name)).unwrap();
        given.insert(name.clone());
        name
    };
    assert_eq!(next("es"), "s-es.scope.pcapng");
    assert_eq!(next("es"), "s-es-2.scope.pcapng");
    assert_eq!(next("es-2"), "s-es-2-2.scope.pcapng");
    assert_eq!(next("es"), "s-es-3.scope.pcapng");

    // Set aside by an agent that has ended since: the file is not overwritten.
    fs::write(dir.path().join("s-es-4.scope.pcapng.failed"), b"").unwrap();
    assert_eq!(next("es"), "s-es-5.scope.pcapng");
}

/// A file set aside, or deleted and its name reused, between the open and the lock is
/// refused: neither the failed file is sent nor the new file deleted.
#[test]
fn a_name_that_changed_before_the_lock_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.scope.pcapng");
    fs::write(&path, b"old").unwrap();
    let f = open_regular(&path).unwrap();
    fs::rename(&path, dir.path().join("a.scope.pcapng.failed")).unwrap();
    let err = lock_opened(f, &path, "a.scope.pcapng", false).unwrap_err();
    assert!(err.contains("changed"), "{err}");

    fs::write(&path, b"old").unwrap();
    let f = open_regular(&path).unwrap();
    fs::remove_file(&path).unwrap();
    fs::write(&path, b"new").unwrap();
    for exclusive in [false, true] {
        let f = f.try_clone().unwrap();
        let err = lock_opened(f, &path, "a.scope.pcapng", exclusive).unwrap_err();
        assert!(err.contains("changed"), "{err}");
    }
    assert_eq!(fs::read(&path).unwrap(), b"new");
    let f = open_regular(&path).unwrap();
    assert!(lock_opened(f, &path, "a.scope.pcapng", true).is_ok());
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

#[test]
fn a_capture_being_written_is_not_listed_fetched_or_deleted() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    fs::write(d.join("old.scope.pcapng"), b"old").unwrap();
    let (name, writing) = new_capture(d).unwrap();
    let names: Vec<String> = list_files(d).unwrap().into_iter().map(|f| f.name).collect();
    assert_eq!(names, ["old.scope.pcapng"]);
    for exclusive in [false, true] {
        let err = open_capture(d, &name, exclusive).unwrap_err();
        assert!(err.contains("in use"), "{err}");
    }
    // Two fetches may read the same file; a delete is refused while one does.
    let a = open_capture(d, "old.scope.pcapng", false).unwrap();
    let b = open_capture(d, "old.scope.pcapng", false).unwrap();
    assert!(open_capture(d, "old.scope.pcapng", true).is_err());
    drop((a, b));
    wait_free(|| open_capture(d, "old.scope.pcapng", true).is_ok());
    // Finished (closed): listed and fetchable.
    drop(writing);
    wait_free(|| open_capture(d, &name, false).is_ok());
    assert_eq!(list_files(d).unwrap().len(), 2);
}

/// A name is free only when no file of its set is there, set aside or not; every file of the
/// set is locked.
#[test]
fn a_name_is_free_only_with_its_whole_set() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    fs::write(d.join("s-es-A.pcap"), b"").unwrap();
    fs::write(d.join("s-es-2-B.pcap.failed"), b"").unwrap();
    let made = create_capture(d, "s", "es", &HashSet::new(), &Network::ALL).unwrap();
    assert_eq!(made.name, "s-es-3.scope.pcapng");
    let pcaps: Vec<&str> = made.pcaps.iter().map(|(n, _)| n.as_str()).collect();
    assert_eq!(pcaps, ["s-es-3-A.pcap", "s-es-3-B.pcap"]);
    let mut entries: Vec<String> = fs::read_dir(d)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    entries.sort();
    let want = [
        "s-es-2-B.pcap.failed",
        "s-es-3-A.pcap",
        "s-es-3-B.pcap",
        "s-es-3.scope.pcapng",
        "s-es-A.pcap",
    ];
    assert_eq!(entries, want);
    for name in [&made.name, &made.pcaps[0].0, &made.pcaps[1].0] {
        let other = File::open(d.join(name)).unwrap();
        assert!(!try_lock(&other, false).unwrap(), "{name}");
    }
    let names: Vec<String> = list_files(d).unwrap().into_iter().map(|f| f.name).collect();
    assert_eq!(names, ["s-es-A.pcap"]);
}

#[test]
fn a_new_capture_is_locked_under_its_name_and_leaves_no_temporary_file() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    let (name, writing) = new_capture(d).unwrap();
    let entries: Vec<String> = fs::read_dir(d)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    assert_eq!(entries, std::slice::from_ref(&name));
    // The lock taken under the temporary name holds for the capture name.
    let other = File::open(d.join(&name)).unwrap();
    assert!(!try_lock(&other, false).unwrap());
    drop(writing);
    wait_free(|| try_lock(&other, false).unwrap());
}

#[test]
#[expect(
    unsafe_code,
    reason = "libc FFI (mkfifo), each block with its SAFETY comment"
)]
fn a_fifo_with_a_capture_name_does_not_block_files_or_fetch() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path().to_path_buf();
    fs::write(d.join("a.scope.pcapng"), b"1").unwrap();
    let fifo =
        std::ffi::CString::new(d.join("f.scope.pcapng").as_os_str().as_encoded_bytes()).unwrap();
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
        let opened = open_regular(&dd.join("f.scope.pcapng")).is_ok();
        let _ = tx.send((names, opened));
    });
    let (names, opened) = rx
        .recv_timeout(std::time::Duration::from_secs(5))
        .expect("files blocked on a FIFO");
    assert_eq!(names, ["a.scope.pcapng"]);
    assert!(!opened);
    assert!(open_capture(&d, "f.scope.pcapng", false).is_err());
}

#[test]
fn create_capture_in_a_missing_dir_fails() {
    let dir = tempfile::tempdir().unwrap();
    assert!(new_capture(&dir.path().join("none")).is_err());
}

#[test]
fn wildcards() {
    assert!(wildcard(b"wt-*", b"wt-abc"));
    assert!(wildcard(b"wt-*", b"wt-"));
    assert!(wildcard(b"*", b"x"));
    assert!(wildcard(b"a?c", b"abc"));
    assert!(!wildcard(b"wt-*", b"w"));
    assert!(!wildcard(b"a?c", b"ac"));
    assert!(wildcard(b"*-*-x", b"a-b-c-x"));
}

#[test]
fn globs_find_the_table_dirs() {
    let dir = tempfile::tempdir().unwrap();
    let base = fs::canonicalize(dir.path()).unwrap();
    for d in [
        "main/build/case-1/tables",
        "main/build/other/tables",
        "main/build/notables",
        "wt-fix/build/case-1/tables",
        "wt-.hidden/build/x/tables",
        ".main/build/x/tables",
    ] {
        fs::create_dir_all(base.join(d)).unwrap();
    }
    fs::write(base.join("main/build/file"), b"").unwrap();
    let found = |data_dir: &str, globs: &[&str]| -> Vec<String> {
        let globs: Vec<String> = globs
            .iter()
            .map(|g| format!("{}/{g}", base.display()))
            .collect();
        table_roots(&base.join(data_dir), &globs)
            .iter()
            .map(|r| r.strip_prefix(&base).unwrap().display().to_string())
            .collect()
    };
    assert_eq!(
        found("data", &["main/build/*/tables", "wt-*/build/*/tables"]),
        [
            "main/build/case-1/tables",
            "main/build/other/tables",
            "wt-.hidden/build/x/tables",
            "wt-fix/build/case-1/tables",
        ]
    );
    // As in a shell, `*` takes no leading dot; a folder found twice is one root.
    assert_eq!(
        found("data", &["*/build/other/tables", "main/build/o????/tables"]),
        ["main/build/other/tables"]
    );
    // The agent's own `tables/` comes first when it exists.
    fs::create_dir_all(base.join("data/tables")).unwrap();
    assert_eq!(
        found("data", &["main/build/other/tables"]),
        ["data/tables", "main/build/other/tables"]
    );
}

#[test]
fn table_heads_of_version_5_only_are_known() {
    assert!(!is_table_head(*b"ESCT\x00\x04"));
    assert!(is_table_head(*b"ESCT\x00\x05"));
    assert!(!is_table_head(*b"ESCT\x00\x06"));
    assert!(!is_table_head(*b"XSCT\x00\x05"));
}

#[test]
fn tables_and_paths_stay_under_the_roots() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("root");
    fs::create_dir_all(&root).unwrap();
    let mut table = b"ESCT\x00\x05".to_vec();
    table.resize(64, 0);
    fs::write(root.join("a.bin"), &table).unwrap();
    fs::write(root.join("b.txt"), b"text").unwrap();
    fs::write(dir.path().join("out.bin"), &table).unwrap();
    std::os::unix::fs::symlink(dir.path().join("out.bin"), root.join("link.bin")).unwrap();
    let roots = vec![fs::canonicalize(&root).unwrap()];
    let tables = list_tables(&roots);
    assert_eq!(tables.len(), 1, "{tables:?}");
    assert!(tables[0].path.ends_with("/root/a.bin"));
    assert_eq!(tables[0].size, 64);

    assert!(resolve_table(root.join("a.bin").to_str().unwrap(), &roots).is_ok());
    let err = resolve_table(root.join("link.bin").to_str().unwrap(), &roots).unwrap_err();
    assert!(err.contains("not under a table root"), "{err}");
    let err = resolve_table(root.to_str().unwrap(), &roots).unwrap_err();
    assert!(err.contains("not a file"), "{err}");
    assert!(resolve_table("/nonexistent/t.bin", &roots).is_err());
}

#[test]
fn capture_files_are_bare_regular_files() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    fs::write(d.join("b.scope.pcapng"), b"12").unwrap();
    fs::write(d.join("a.scope.pcapng"), b"1").unwrap();
    fs::write(d.join("notes.txt"), b"").unwrap();
    fs::create_dir(d.join("dir.scope.pcapng")).unwrap();
    std::os::unix::fs::symlink("/etc/hosts", d.join("l.scope.pcapng")).unwrap();
    let names: Vec<String> = list_files(d).unwrap().into_iter().map(|f| f.name).collect();
    assert_eq!(names, ["a.scope.pcapng", "b.scope.pcapng"]);
    let files = list_files(&d.join("none")).unwrap();
    assert!(files.is_empty(), "{files:?}");

    assert!(capture_path(d, "a.scope.pcapng").is_ok());
    for bad in [
        "l.scope.pcapng",
        "dir.scope.pcapng",
        "../a.scope.pcapng",
        "notes.txt",
        "none.scope.pcapng",
    ] {
        assert!(capture_path(d, bad).is_err(), "{bad}");
    }
    for dir in [d, &d.join("no-folder")] {
        assert_eq!(
            open_capture(dir, "none.scope.pcapng", false).unwrap_err(),
            "none.scope.pcapng: no such file"
        );
    }
}
