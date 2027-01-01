// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The session thread against a peer that gives fixed answers.

use super::super::live::copies;
use super::*;

#[test]
fn a_stop_answered_no_capture_runs_asks_the_status() {
    let tmp = tempfile::tempdir().unwrap();
    let mut script = greeting(None);
    script.extend(started());
    script.extend([
        status(Some(cap0_running(10, 1, &[])), None),
        ("stop", line(&Event::error("stop", "no capture runs"))),
        status(None, Some(done(4))),
        released(),
    ]);
    script.extend(fetched());
    let expected = names(&script);
    let peer = scripted(tmp.path(), script);
    let (w, mut m) = connect(tmp.path());
    start(&w, &mut m);
    w.send(m.stop().unwrap());
    until_ended(&w, &mut m);
    assert_here(tmp.path(), &mut m);
    assert_eq!(m.frames["cap0"], Some(7));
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
        status(None, Some(done(4))),
        released(),
    ]);
    script.extend(fetched());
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
    assert_here(tmp.path(), &mut m);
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

/// How a started capture ended is no longer known: the recordings that `files`
/// lists are fetched.
#[test]
fn a_started_capture_is_fetched_when_last_is_of_another_file() {
    let tmp = tempfile::tempdir().unwrap();
    let mut script = greeting(None);
    script.extend(started());
    let other = Finished {
        capture: "other".into(),
        ..done(9)
    };
    script.extend([status(None, Some(other)), released(), files(&[RECORDING])]);
    script.extend(fetched());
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

/// A start that failed after its cards were set, because of a port or not: a card that was not put back
/// has its own lines behind the reason.
#[test]
fn a_card_left_by_a_failed_start_has_its_own_lines() {
    let port = RefusedPort {
        port: "cap0".into(),
        gone: false,
    };
    let of_the_port = [
        "The capture was not started: the recorder refused Channel A.",
        "The disk is full.",
    ];
    let untick = "Fix it on the capture machine, then connect again.";
    for (refused, why, after) in [
        (None, &["The disk is full."][..], &[][..]),
        (Some(port), &of_the_port, &[untick]),
    ] {
        let tmp = tempfile::tempdir().unwrap();
        let error = Event::Error {
            cmd: "start".into(),
            msg: "the disk is full".into(),
            refused,
            cards: without_card().cards,
        };
        let mut script = [greeting(None), vec![held("reserve")]].concat();
        script.extend([("start", line(&error)), released()]);
        let expected = names(&script);
        let peer = scripted(tmp.path(), script);
        let (w, mut m) = connect(tmp.path());
        m.set_table(ChosenTable::here(&data("tx_100.table.bin")));
        w.send(m.start().unwrap());
        until(&w, &mut m, |m| m.phase != Phase::Starting);
        let lines = [why, &CARD_LEFT, after].concat();
        assert_eq!(texts_of(&m.under_button()), lines);
        disconnect(&w, &mut m);
        assert_eq!(peer.join().unwrap(), expected);
    }
}

/// Cancel while a kept file is copied: the agent keeps it, and the card is not forgotten.
#[test]
fn cancel_of_a_kept_files_copy_says_both() {
    let tmp = tempfile::tempdir().unwrap();
    let mut script = greeting(Some(cap0_running(10, 1, &[])));
    script.extend([
        status(Some(cap0_running(10, 1, &[])), None),
        ("stop", line(&Event::Stopped(Box::new(without_card())))),
        released(),
    ]);
    script.extend(copying(half()));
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
    let lines = [&CARD_LEFT[..], &[words::COPY_CANCELLED]].concat();
    assert_eq!(told(&m), lines);
    assert_eq!((m.take_opened(), &m.phase), (None, &Phase::Idle));
    assert_eq!(m.back().own, None, "given up");
    assert_eq!(here(tmp.path()), [""; 0], "nothing half copied stays");
    assert_eq!(peer.join().unwrap(), expected, "no delete");
}

/// The agent says that no port has a recording: nothing is asked for.
#[test]
fn a_capture_without_a_recording_is_over() {
    let tmp = tempfile::tempdir().unwrap();
    let mut script = greeting(None);
    script.extend(started());
    script.extend([status(None, Some(nothing_recorded())), released()]);
    let expected = names(&script);
    let peer = scripted(tmp.path(), script);
    let (w, mut m) = connect(tmp.path());
    start(&w, &mut m);
    until_ended(&w, &mut m);
    assert_eq!(told(&m), NOT_RECORDED);
    assert_eq!(m.back().own, None, "there is nothing to fetch");
    assert_eq!(peer.join().unwrap(), expected);
    assert_eq!(m.take_opened(), None);
    assert_eq!(here(tmp.path()), KEPT);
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
