// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The session thread against a peer that gives fixed answers.

use super::super::live::copies;
use super::*;
use crate::gui::capture::worker::discard_copied;

#[test]
fn a_stop_answered_no_capture_runs_asks_the_status() {
    let tmp = tempfile::tempdir().unwrap();
    let mut script = greeting(None);
    script.extend(started());
    script.extend([
        status(Some(cap0_running(10, 1, &[])), None),
        ("stop", line(&Event::error("stop", "no capture runs"))),
        status(None, Some((FILE, done(4)))),
        released(),
    ]);
    script.extend(fetched(b"file"));
    let expected = names(&script);
    let peer = scripted(tmp.path(), script);
    let (w, mut m) = connect(tmp.path());
    start(&w, &mut m);
    w.send(m.stop().unwrap());
    until_ended(&w, &mut m);
    let dest = tmp.path().join("mac").join(FILE);
    assert_copied(&mut m, &dest);
    assert_eq!(fs::read(dest).unwrap(), b"file");
    assert_eq!(m.frames["cap0"], 7);
    assert_eq!(peer.join().unwrap(), expected);
}

/// The answer that refuses a `stop`.
fn stop_refused() -> (&'static str, Vec<u8>) {
    let why = "es-1 is reserved by alice: board test";
    ("stop", line(&Event::error("stop", why)))
}

/// The refusal of a Stop is said with its reason, and the capture is followed to its end.
#[test]
fn a_started_capture_is_fetched_after_a_refused_stop() {
    let tmp = tempfile::tempdir().unwrap();
    let mut script = greeting(None);
    script.extend(started());
    script.extend([
        status(Some(cap0_running(10, 1, &[])), None),
        stop_refused(),
        status(Some(cap0_running(20, 2, &[])), None),
        status(None, Some((FILE, done(4)))),
        released(),
    ]);
    script.extend(fetched(b"file"));
    let expected = names(&script);
    let peer = scripted(tmp.path(), script);
    let (w, mut m) = connect(tmp.path());
    start(&w, &mut m);
    w.send(m.stop().unwrap());
    until(&w, &mut m, |m| !is_stopping(m));
    assert!(is_running(&m), "{:?}: {}", m.phase, said(&m));
    let why = [
        "The capture was not stopped.",
        "es-1 is reserved by alice: board test.",
    ];
    assert_eq!(texts_of(&m.refusal), why);
    until_ended(&w, &mut m);
    let dest = tmp.path().join("mac").join(FILE);
    assert_copied(&mut m, &dest);
    assert_eq!(fs::read(dest).unwrap(), b"file");
    assert_eq!(m.refusal, []);
    assert_eq!(peer.join().unwrap(), expected);
}

/// Only the refusal of the `stop` itself leaves the session up: an error to the `status` that
/// follows it, at once or later, ends it.
#[test]
fn a_failed_status_after_a_refused_stop_is_a_lost_connection() {
    let failed = || ("status", line(&Event::error("status", "no numbers")));
    let running = || status(Some(cap0_running(10, 1, &[])), None);
    let unknown = "If running, capture stops in 0:ss. Connect to get its file.";
    let runs = "Capture stops in 0:ss. Connect to keep it.";
    for (after, line) in [(vec![failed()], unknown), (vec![running(), failed()], runs)] {
        let tmp = tempfile::tempdir().unwrap();
        let mut script = greeting(Some(cap0_running(10, 1, &[])));
        script.extend([running(), stop_refused()]);
        script.extend(after);
        let expected = names(&script);
        let peer = scripted(tmp.path(), script);
        let (w, mut m) = connect(tmp.path());
        w.send(m.stop().unwrap());
        until_ended(&w, &mut m);
        let lines = ["The connection was lost.", line, "no numbers."];
        assert_eq!(told(&m), lines);
        assert_eq!((&m.phase, &m.refusal[..]), (&Phase::Idle, &[][..]));
        assert_eq!(peer.join().unwrap(), expected);
    }
}

/// How a started capture ended is no longer known: it is fetched with the size `files` lists.
#[test]
fn a_started_capture_is_fetched_when_last_is_of_another_file() {
    let tmp = tempfile::tempdir().unwrap();
    let mut script = greeting(None);
    script.extend(started());
    script.extend([
        status(None, Some(("other.scope.pcapng", done(9)))),
        released(),
        files(&[FILE]),
    ]);
    script.extend(fetched(b"file"));
    let expected = names(&script);
    let peer = scripted(tmp.path(), script);
    let (w, mut m) = connect(tmp.path());
    start(&w, &mut m);
    let seen = until_ended(&w, &mut m);
    let size = seen.iter().find_map(|r| match r {
        Report::Fetching { size, .. } => Some(*size),
        _ => None,
    });
    assert_eq!(size, Some(4));
    assert!(m.take_opened().is_some(), "{:?}", m.address_lines);
    assert_eq!(peer.join().unwrap(), expected);
}

/// Cancel while a kept file is copied: the agent keeps it, and the card is not forgotten.
#[test]
fn cancel_of_a_kept_files_copy_says_both() {
    let tmp = tempfile::tempdir().unwrap();
    let mut script = greeting(Some(cap0_running(10, 1, &[])));
    script.extend([
        status(Some(cap0_running(10, 1, &[])), None),
        ("stop", line(&Event::error("stop", "a card"))),
        status(None, Some((FILE, failed(true)))),
        released(),
        files(&[FILE]),
        half(),
    ]);
    let expected = names(&script);
    let peer = scripted(tmp.path(), script);
    let cancel = Arc::new(AtomicBool::new(false));
    let (w, mut m) = connect_with(tmp.path(), &cancel);
    w.send(m.stop().unwrap());
    until(&w, &mut m, |m| !is_running(m) && !is_stopping(m));
    assert!(
        matches!(m.phase, Phase::Fetching { size: 4, .. }),
        "{:?}: {}",
        m.phase,
        said(&m)
    );
    let deadline = Instant::now() + LIMIT;
    while copies(tmp.path()) != [2] {
        assert!(Instant::now() < deadline, "half the file does not come");
        thread::sleep(Duration::from_millis(5));
    }
    cancel.store(true, Ordering::SeqCst);
    until_ended(&w, &mut m);
    let lines = [&[words::COPY_CANCELLED][..], &CARD_LEFT].concat();
    assert_eq!(told(&m), lines);
    assert_eq!((m.take_opened(), &m.phase), (None, &Phase::Idle));
    assert_eq!(m.back().own, None, "given up");
    assert_eq!(copies(tmp.path()), [0; 0], "nothing half copied stays");
    assert_eq!(peer.join().unwrap(), expected, "no delete");
}

/// A file that was not finished is not asked for.
#[test]
fn a_file_that_was_not_kept_is_not_fetched() {
    let tmp = tempfile::tempdir().unwrap();
    let mut script = greeting(None);
    script.extend(started());
    script.extend([status(None, Some((FILE, failed(false)))), released()]);
    let expected = names(&script);
    let peer = scripted(tmp.path(), script);
    let (w, mut m) = connect(tmp.path());
    start(&w, &mut m);
    until_ended(&w, &mut m);
    let why = format!("finishing {FILE}: no space left on device.");
    assert_eq!(told(&m), ["The capture failed.", &why]);
    assert_eq!(m.back().own, None, "there is nothing to fetch");
    assert_eq!(peer.join().unwrap(), expected);
    assert_eq!(m.take_opened(), None);
    assert!(!tmp.path().join("mac").exists());
}

#[test]
fn a_started_capture_whose_file_is_gone_says_so() {
    let tmp = tempfile::tempdir().unwrap();
    let mut script = greeting(None);
    script.extend(started());
    let gone = line(&Event::error("fetch", proto::no_such_file(FILE)));
    script.extend([status(None, None), released(), files(&[]), ("fetch", gone)]);
    let peer = scripted(tmp.path(), script);
    let (w, mut m) = connect(tmp.path());
    start(&w, &mut m);
    until_ended(&w, &mut m);
    assert!(said(&m).contains("no longer on"), "{}", said(&m));
    assert_eq!(m.back().own, None);
    peer.join().unwrap();
}

/// Cancel that comes when the copy is already in place: the agent keeps its file too.
#[test]
fn a_copied_file_is_deleted_unless_cancelled() {
    for (cancelled, commands) in [(true, &["hello"][..]), (false, &["hello", "delete"])] {
        let tmp = tempfile::tempdir().unwrap();
        let deleted = line(&Event::Deleted { file: FILE.into() });
        let peer = scripted(tmp.path(), vec![("delete", deleted)]);
        let mut s = other_client(tmp.path());
        discard_copied(&mut s, FILE, &AtomicBool::new(cancelled));
        drop(s);
        assert_eq!(peer.join().unwrap(), commands);
    }
}

/// The viewer quits: the session is closed, with its ssh, before the process ends.
#[test]
fn finish_ends_the_session() {
    let tmp = tempfile::tempdir().unwrap();
    let peer = scripted(tmp.path(), greeting(Some(cap0_running(10, 1, &[]))));
    let (w, _m) = connect(tmp.path());
    assert!(w.finish(LIMIT), "the thread still runs");
    peer.join().unwrap();
}
