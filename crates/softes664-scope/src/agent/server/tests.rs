// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
use std::io::Read as _;

use super::*;

/// Waits until nobody listens at `path`, where a listener was dropped: a child that another test
/// spawns at this moment holds a copy of it until it runs its program.
fn wait_dead(path: &Path) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while UnixStream::connect(path).is_ok() {
        assert!(Instant::now() < deadline, "still listening");
        thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn a_path_is_cleared_only_of_a_dead_socket() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("s");
    assert_eq!(clear(&path), Ok(()));

    let listener = UnixListener::bind(&path).unwrap();
    let why = clear(&path).unwrap_err();
    assert!(why.contains("another program listens"), "{why}");
    assert!(path.exists());
    drop(listener);
    wait_dead(&path);
    assert_eq!(clear(&path), Ok(()));
    assert!(!path.exists());

    for make in [|p: &Path| fs::write(p, b"x"), |p: &Path| fs::create_dir(p)] {
        make(&path).unwrap();
        let why = clear(&path).unwrap_err();
        assert!(why.contains("not a socket"), "{why}");
        assert!(path.exists());
        let _ = fs::remove_file(&path);
    }
}

/// A symlink is refused even when it leads to a dead socket: neither is removed.
#[test]
fn a_symlink_at_the_socket_path_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let (path, target) = (dir.path().join("s"), dir.path().join("t"));
    drop(UnixListener::bind(&target).unwrap());
    std::os::unix::fs::symlink(&target, &path).unwrap();
    assert!(clear(&path).unwrap_err().contains("not a socket"));
    assert!(target.exists() && path.is_symlink());
}

#[test]
fn the_place_is_held_and_only_the_own_socket_is_removed() {
    let dir = tempfile::tempdir().unwrap();
    let socket = dir.path().join("s");
    let (place, _listener) = Place::take(&socket, dir.path()).unwrap();
    let why = Place::take(&socket, dir.path()).unwrap_err();
    assert!(
        why.contains("another agent serves the data folder"),
        "{why}"
    );
    place.leave();
    assert!(!socket.exists());

    // Someone else's socket at the path; the first one stays open, so its inode is not reused.
    let _other = UnixListener::bind(&socket).unwrap();
    place.leave();
    assert!(socket.exists());
}

#[test]
fn a_missing_data_folder_is_named() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("none");
    let why = Place::take(&dir.path().join("s"), &data).unwrap_err();
    assert!(why.contains(&data.display().to_string()), "{why}");
    assert!(!data.exists());
}

#[test]
fn a_full_answer_queue_closes_the_connection() {
    let (ours, mut theirs) = UnixStream::pair().unwrap();
    let (answers, _queued) = mpsc::sync_channel(ANSWER_QUEUE);
    let link = Link {
        answers,
        stream: Arc::new(ours),
    };
    let answer = || link.answer(Out::Event(Event::error("", "x")));
    for _ in 0..ANSWER_QUEUE {
        assert!(answer());
    }
    assert!(!answer());
    theirs
        .set_read_timeout(Some(Duration::from_secs(10)))
        .unwrap();
    assert_eq!(theirs.read(&mut [0; 1]).unwrap(), 0);
}
