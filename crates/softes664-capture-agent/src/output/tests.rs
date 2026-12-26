// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The output file on real files in a folder of the test.

use std::io::ErrorKind;
use std::os::unix::fs::symlink;

use super::*;
use crate::test_util::{in_time, make_pipe, read_only_folder};

/// A folder of the test and the output file `x1.pcapng` in it, not made yet.
fn output() -> (tempfile::TempDir, PathBuf, OutputFile) {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("x1.pcapng");
    let output = OutputFile::new(&path);
    (folder, path, output)
}

/// Asserts that neither the look nor the making of the file goes through, each for `kind`, and
/// that the refusal names the path.
fn assert_refused(output: &mut OutputFile, path: &Path, kind: ErrorKind) {
    for error in [output.look().unwrap_err(), output.create().unwrap_err()] {
        assert_eq!(error.kind(), kind, "{error}");
        let refusal = refusal(path, &error);
        let exists = matches!(refusal, Refusal::OutputExists { .. });
        assert_eq!(exists, kind == ErrorKind::AlreadyExists, "{refusal:?}");
        let line = refusal.to_string();
        assert!(line.contains(path.to_str().unwrap()), "{line}");
        assert!(line.contains("output"), "{line}");
    }
}

/// Verifies: TOR-CAPAG-033 (holds)
#[test]
fn a_file_is_made_and_written() {
    let (_folder, path, mut output) = output();
    output.look().unwrap();
    assert!(!path.exists(), "a look makes nothing");
    output.create().unwrap();
    assert_eq!(fs::read(&path).unwrap(), b"");
    output.append(b"one ").unwrap();
    output.append(b"two").unwrap();
    assert_eq!(fs::read(&path).unwrap(), b"one two", "written at once");
    output.sync().unwrap();
    output.close().unwrap();
    assert_eq!(fs::read(&path).unwrap(), b"one two");
}

/// TVP-CAPAG-040 (a) and (b): a file of 100 bytes and an empty one.
///
/// Verifies: TOR-CAPAG-033 (fails), TOR-CAPAG-003 (holds)
#[test]
fn a_file_there_refuses_and_stays_as_it_was() {
    for bytes in [100, 0] {
        let (_folder, path, mut output) = output();
        fs::write(&path, vec![0x5a; bytes]).unwrap();
        let before = fs::metadata(&path).unwrap().modified().unwrap();
        assert_refused(&mut output, &path, ErrorKind::AlreadyExists);
        // A refusal after a failed making takes nothing away.
        output.remove().unwrap();
        assert_eq!(fs::read(&path).unwrap(), vec![0x5a; bytes]);
        assert_eq!(fs::metadata(&path).unwrap().modified().unwrap(), before);
    }
}

/// TVP-CAPAG-040 (c): a symbolic link whose target does not exist.
///
/// Verifies: TOR-CAPAG-033 (fails), TOR-CAPAG-003 (holds)
#[test]
fn a_link_there_refuses_and_its_target_is_not_made() {
    let (folder, path, mut output) = output();
    let target = folder.path().join("TARGET");
    symlink(&target, &path).unwrap();
    assert_refused(&mut output, &path, ErrorKind::AlreadyExists);
    output.remove().unwrap();
    assert_eq!(fs::read_link(&path).unwrap(), target);
    assert!(fs::symlink_metadata(&target).is_err());
}

/// TVP-CAPAG-040 (d): a folder that does not exist; and one that is a file.
///
/// Verifies: TOR-CAPAG-033 (fails), TOR-CAPAG-003 (holds)
#[test]
fn a_path_in_no_folder_refuses_and_makes_none() {
    let (folder, _, _) = output();
    let missing = folder.path().join("none");
    let path = missing.join("x1.pcapng");
    assert_refused(&mut OutputFile::new(&path), &path, ErrorKind::NotFound);
    assert!(!missing.exists());

    fs::write(&missing, b"a file").unwrap();
    assert_refused(&mut OutputFile::new(&path), &path, ErrorKind::NotADirectory);
    assert_eq!(fs::read(&missing).unwrap(), b"a file");
}

/// Verifies: TOR-CAPAG-033 (fails)
#[test]
fn a_folder_or_nothing_as_the_path_refuses() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path();
    assert_refused(&mut OutputFile::new(path), path, ErrorKind::AlreadyExists);
    let none = Path::new("");
    assert_refused(&mut OutputFile::new(none), none, ErrorKind::NotFound);
}

/// Such a path names a folder, so no file can be made there. The look says so already, before any
/// setting is changed.
///
/// Verifies: TOR-CAPAG-033 (fails), TOR-CAPAG-024 (fails)
#[test]
fn a_path_that_ends_as_a_folder_refuses_at_the_look() {
    let folder = tempfile::tempdir().unwrap();
    for end in ["new/", "new//", "new/.", "new/./", "new/.."] {
        let path = PathBuf::from(format!("{}/{end}", folder.path().display()));
        let mut output = OutputFile::new(&path);
        let error = output.look().unwrap_err();
        let line = refusal(&path, &error).to_string();
        assert!(line.contains(end) && line.contains("output"), "{line}");
        output.create().unwrap_err();
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 0, "{end}");
    }
}

/// The look says so already, before any setting is changed.
///
/// Verifies: TOR-CAPAG-033 (fails), TOR-CAPAG-024 (fails)
#[test]
fn a_folder_that_may_not_be_written_refuses_at_the_look() {
    let folder = tempfile::tempdir().unwrap();
    let path = read_only_folder(folder.path()).join("x1.pcapng");
    let mut output = OutputFile::new(&path);
    assert_refused(&mut output, &path, ErrorKind::PermissionDenied);
}

/// Only an answer that says no for certain refuses; the making of the file judges the others. The
/// answer stands here for a read-only storage, which only `tests/netns` can make.
///
/// Verifies: TOR-CAPAG-033 (holds), TOR-CAPAG-033 (fails)
#[test]
fn only_a_denial_refuses_before_the_making() {
    let error = io::Error::from_raw_os_error;
    for denial in [libc::EACCES, libc::EROFS] {
        assert_eq!(
            unless_denied(Err(error(denial)))
                .unwrap_err()
                .raw_os_error(),
            Some(denial)
        );
    }
    unless_denied(Ok(())).unwrap();
    for unclear in [libc::EPERM, libc::ENOSYS, libc::EINVAL, libc::EIO] {
        unless_denied(Err(error(unclear))).unwrap();
    }
}

/// Verifies: TOR-CAPAG-033 (holds)
#[test]
fn a_bare_name_is_in_the_working_folder() {
    let name = "no-such-capture-in-the-working-folder.pcapng";
    OutputFile::new(Path::new(name)).look().unwrap();
}

/// Verifies: TOR-CAPAG-033 (fails)
#[test]
fn a_file_that_appears_after_the_look_is_not_replaced() {
    let (_folder, path, mut output) = output();
    output.look().unwrap();
    fs::write(&path, b"another run").unwrap();
    let error = output.create().unwrap_err();
    assert_eq!(error.kind(), ErrorKind::AlreadyExists);
    assert!(output.append(b"x").is_err());
    output.remove().unwrap();
    assert_eq!(fs::read(&path).unwrap(), b"another run");
}

/// Verifies: TOR-CAPAG-003 (holds), TOR-CAPAG-033 (holds)
#[test]
fn a_refusal_takes_the_file_of_the_run_away() {
    let (_folder, path, mut output) = output();
    output.create().unwrap();
    output.remove().unwrap();
    assert!(fs::symlink_metadata(&path).is_err());
    // Gone already: nothing left to take away.
    output.remove().unwrap();
}

/// Verifies: TOR-CAPAG-003 (holds), TOR-CAPAG-033 (holds)
#[test]
fn a_file_put_in_the_place_of_the_own_one_stays() {
    let (folder, path, mut output) = output();
    output.create().unwrap();
    fs::rename(&path, folder.path().join("moved")).unwrap();
    output.remove().unwrap();
    fs::write(&path, b"another run").unwrap();
    output.remove().unwrap();
    assert_eq!(fs::read(&path).unwrap(), b"another run");
    // A link to the own file is not the own file either.
    fs::remove_file(&path).unwrap();
    symlink(folder.path().join("moved"), &path).unwrap();
    output.remove().unwrap();
    assert!(fs::symlink_metadata(&path).unwrap().is_symlink());
}

/// The folder of the file is no folder any more, so nothing tells whether the file is still there.
///
/// Verifies: TOR-CAPAG-003 (fails), TOR-CAPAG-033 (fails)
#[test]
fn a_file_that_cannot_be_looked_at_is_not_taken_away_in_silence() {
    let folder = tempfile::tempdir().unwrap();
    let inner = folder.path().join("inner");
    fs::create_dir(&inner).unwrap();
    let mut output = OutputFile::new(&inner.join("x1.pcapng"));
    output.create().unwrap();
    fs::rename(&inner, folder.path().join("moved")).unwrap();
    fs::write(&inner, b"a file").unwrap();
    let error = output.remove().unwrap_err();
    assert_eq!(error.kind(), ErrorKind::NotADirectory, "{error}");
}

/// Verifies: TOR-CAPAG-033 (holds)
#[test]
fn the_last_block_is_cut_back_before_and_after_the_close() {
    let (_folder, path, mut output) = output();
    output.create().unwrap();
    output.append(b"frames, statistics").unwrap();
    output.cut_back(6).unwrap();
    assert_eq!(fs::read(&path).unwrap(), b"frames");
    // What is written next follows what is left, without a hole.
    output.append(b", statistics").unwrap();
    output.close().unwrap();
    assert_eq!(fs::read(&path).unwrap(), b"frames, statistics");
    output.cut_back(6).unwrap();
    assert_eq!(fs::read(&path).unwrap(), b"frames");
}

/// Verifies: TOR-CAPAG-033 (fails)
#[test]
fn another_file_at_the_path_is_not_cut_back() {
    let (folder, path, mut output) = output();
    let moved = folder.path().join("moved");
    output.create().unwrap();
    output.append(b"frames, statistics").unwrap();
    output.close().unwrap();
    fs::rename(&path, &moved).unwrap();
    assert!(output.cut_back(6).is_err(), "nothing at the path");
    fs::write(&path, b"another run").unwrap();
    assert!(output.cut_back(6).is_err(), "another file at the path");
    assert_eq!(fs::read(&path).unwrap(), b"another run");
    assert_eq!(fs::read(&moved).unwrap(), b"frames, statistics");
    // A link to the own file is not the own file either.
    fs::remove_file(&path).unwrap();
    symlink(&moved, &path).unwrap();
    assert!(output.cut_back(6).is_err(), "a link at the path");
    assert_eq!(fs::read(&moved).unwrap(), b"frames, statistics");
}

/// What comes to the path between the look at it and the open, a named pipe among it: the open waits
/// for no reader of the pipe, and the open file is looked at once more.
///
/// Verifies: TOR-CAPAG-004 (holds), TOR-CAPAG-033 (fails)
#[test]
fn what_comes_to_the_path_before_the_open_is_neither_waited_for_nor_changed() {
    let (folder, path, mut output) = output();
    output.create().unwrap();
    output.close().unwrap();
    fs::rename(&path, folder.path().join("moved")).unwrap();
    fs::write(&path, b"another run").unwrap();
    assert!(output.open_own().is_err(), "another file");
    assert_eq!(fs::read(&path).unwrap(), b"another run");
    fs::remove_file(&path).unwrap();
    make_pipe(&path);
    let output = in_time(move || {
        let error = output.open_own().unwrap_err();
        assert_eq!(error.raw_os_error(), Some(libc::ENXIO), "{error}");
        output
    });
    let both_ends = OpenOptions::new().read(true).write(true).open(&path);
    in_time(move || assert!(output.open_own().is_err(), "a pipe that is read"));
    drop(both_ends.unwrap());
}

/// The end of a pipe that nobody reads stands for a storage that takes nothing: it can be neither
/// written nor brought to a storage.
///
/// Verifies: TOR-CAPAG-033 (fails)
#[test]
fn the_errors_of_a_write_and_of_a_sync_are_given_on() {
    let (_folder, _, mut output) = output();
    let (reader, writer) = io::pipe().unwrap();
    drop(reader);
    output.file = Some(File::from(std::os::fd::OwnedFd::from(writer)));
    let error = output.append(b"x").unwrap_err();
    assert_eq!(error.kind(), ErrorKind::BrokenPipe);
    output.sync().unwrap_err();
}

/// Verifies: TOR-CAPAG-033 (fails)
#[test]
fn a_file_that_is_not_open_takes_nothing() {
    let (_folder, path, mut output) = output();
    assert!(output.append(b"x").is_err());
    assert!(output.sync().is_err());
    assert!(output.close().is_err());
    assert!(output.cut_back(0).is_err());
    assert!(!path.exists());
    output.create().unwrap();
    output.close().unwrap();
    assert!(output.append(b"x").is_err());
    assert!(output.sync().is_err());
    // The descriptor is given back once and never twice.
    assert!(output.close().is_err());
}
