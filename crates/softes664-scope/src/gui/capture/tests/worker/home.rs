// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! What of a capture is here in the end, on every way to it: its recordings, the note of the agent, the
//! table and what the user typed, all in one folder.

use scope_file::capture::{Files, Note, User};

use super::*;

/// The files of a whole capture with a table and a note of the user, as [`here`] gives them.
const ALL: [&str; 4] = ["-A.pcapng", ".capture.json", ".table.bin", ".user.json"];

/// Types a note and starts a capture on `cap0`.
fn start_with_note(w: &Worker, m: &mut Machine) {
    m.note = " bench 3 ".into();
    start(w, m);
}

/// The capture `capture` is the only one in `dir` here, whole, with the table and the note of its start.
#[track_caller]
fn assert_all(dir: &Path, m: &mut Machine, capture: &str) {
    let recording = recording_of(dir, capture);
    assert_eq!(texts(m), [""; 0]);
    assert_eq!(m.take_opened().as_ref(), Some(&recording));
    assert_eq!(here(dir), ALL);
    let files = Files::of(&recording);
    let table = fs::read(files.table.expect("the table")).unwrap();
    assert_eq!(table, fs::read(data("tx_100.table.bin")).unwrap());
    let user = fs::read(files.user.expect("the user's file")).unwrap();
    let user: User = serde_json::from_slice(&user).unwrap();
    assert_eq!(user.note.as_deref(), Some("bench 3"));
}

#[test]
fn a_capture_comes_with_its_table_and_its_note() {
    let tmp = tempfile::tempdir().unwrap();
    let _server = serve(tmp.path(), "");
    let (w, mut m) = connect(tmp.path());
    start_with_note(&w, &mut m);
    let kept = [".table.bin", ".user.json"];
    assert_eq!(here(tmp.path()), kept, "from the start on");
    let capture = capture_on(tmp.path());
    w.send(m.stop().unwrap());
    until_ended(&w, &mut m);
    assert_all(tmp.path(), &mut m, &capture);
}

/// The connection is lost in the capture, or before the answer to the start: then the name of the capture
/// is not known here, and the table is written once it is.
#[test]
fn a_capture_taken_up_after_a_lost_connection_has_table_and_note() {
    let runs = || status(Some(cap0_running(10, 1, &[])), None);
    let unanswered = started().remove(0);
    for (first, before) in [
        (started(), &[".table.bin", ".user.json"][..]),
        (vec![unanswered], &[]),
    ] {
        let tmp = tempfile::tempdir().unwrap();
        let mut second = coming_back(held("resume"), vec![runs(), runs(), stopped(4), released()]);
        second.extend(fetched());
        let peer = scripted_each(tmp.path(), vec![[greeting(None), first].concat(), second]);
        let (w, mut m) = connect(tmp.path());
        m.note = "bench 3".into();
        m.set_table(ChosenTable::here(&data("tx_100.table.bin")));
        w.send(m.start().unwrap());
        until_ended(&w, &mut m);
        assert_eq!(here(tmp.path()), before);

        let w = again(tmp.path(), &mut m);
        assert!(is_running(&m), "{:?}: {:?}", m.phase, texts(&m));
        assert_eq!(here(tmp.path()), [".table.bin", ".user.json"]);
        w.send(m.stop().unwrap());
        until_ended(&w, &mut m);
        assert_all(tmp.path(), &mut m, CAPTURE);
        peer.join().unwrap();
    }
}

/// A new run of the viewer remembers nothing: it finds the folder of the last one.
#[test]
fn a_capture_taken_up_by_a_later_run_has_table_and_note() {
    let tmp = tempfile::tempdir().unwrap();
    let _server = serve(tmp.path(), "cap0=speed:1");
    let (w, mut m) = connect(tmp.path());
    start_with_note(&w, &mut m);
    let capture = capture_on(tmp.path());
    drop(m);
    w.leave();
    until_ended_unheard(&w);

    let deadline = Instant::now() + LIMIT;
    while !reservation_on(tmp.path()).lost {
        assert!(Instant::now() < deadline, "the connection stays open");
        thread::sleep(Duration::from_millis(5));
    }
    let (w, mut m) = connect(tmp.path());
    assert!(is_running(&m), "{:?}", m.phase);
    w.send(m.stop().unwrap());
    until_ended(&w, &mut m);
    assert_all(tmp.path(), &mut m, &capture);
}

/// Somebody else took it: only the table stays here, and the next Connect does not ask for the capture.
#[test]
fn a_capture_whose_files_are_gone_leaves_the_table() {
    let tmp = tempfile::tempdir().unwrap();
    let mut script = greeting(None);
    script.extend(started());
    let gone = |name: &str| {
        (
            "fetch",
            line(&Event::error("fetch", proto::no_such_file(name))),
        )
    };
    script.extend([status(None, Some(done(4))), released()]);
    script.extend([gone(&proto::note_name(CAPTURE)), gone(RECORDING)]);
    let peer = scripted(tmp.path(), script);
    let (w, mut m) = connect(tmp.path());
    start(&w, &mut m);
    until_ended(&w, &mut m);
    let gone = "The file is no longer on the capture machine.";
    assert_eq!(told(&m), [gone]);
    assert_eq!(m.back().own, None);
    assert_eq!(here(tmp.path()), KEPT);
    peer.join().unwrap();
}

/// A card was not put back, and the recordings are whole: they come, with the card beside them. After a
/// Stop and after a Connect that found the capture ended.
#[test]
fn a_capture_with_a_card_left_is_brought() {
    let last = || status(None, Some(without_card()));
    let here_first = vec![[greeting(None), started(), vec![last(), released()]].concat()];
    let away = vec![
        [greeting(None), started(), vec![CLOSE]].concat(),
        coming_back(over(), vec![last()]),
    ];
    for mut scripts in [here_first, away] {
        let tmp = tempfile::tempdir().unwrap();
        scripts.last_mut().unwrap().extend(fetched());
        let connections = scripts.len();
        let peer = scripted_each(tmp.path(), scripts);
        let (w, mut m) = connect(tmp.path());
        start(&w, &mut m);
        until_ended(&w, &mut m);
        if connections == 2 {
            let w = begin_again(tmp.path(), &mut m, &Arc::default());
            until_ended(&w, &mut m);
        }
        assert_eq!(told(&m), [&CARD_LEFT[..], &[words::SAVED]].concat());
        assert_eq!(m.take_opened(), Some(recording_of(tmp.path(), CAPTURE)));
        assert_eq!(here(tmp.path()), WHOLE);
        assert_eq!(m.back().own, None);
        peer.join().unwrap();
    }
}

/// How [`CAPTURE`] ended while a recorder goes on after the stop.
fn waiting() -> Finished {
    Finished {
        recordings: Vec::new(),
        waits: Some("the recorder of port cap0 may still run".into()),
        ..done(0)
    }
}

/// A recorder outlives the stop: its recording is waited for.
#[test]
fn a_recording_that_comes_later_is_waited_for() {
    let tmp = tempfile::tempdir().unwrap();
    let mut script = [greeting(None), started()].concat();
    script.extend([status(None, Some(waiting())), released()]);
    script.extend([status(None, Some(waiting())), status(None, Some(done(4)))]);
    script.extend(fetched());
    let expected = names(&script);
    let peer = scripted(tmp.path(), script);
    let (w, mut m) = connect(tmp.path());
    start(&w, &mut m);
    until_ended(&w, &mut m);
    assert_here(tmp.path(), &mut m);
    assert_eq!(peer.join().unwrap(), expected);
}

/// The recorder goes on for longer than the client waits: that is no failed copy, the port that failed is
/// named, and the next Connect brings the capture into the same folder.
#[test]
fn a_recorder_that_does_not_end_keeps_the_capture() {
    let tmp = tempfile::tempdir().unwrap();
    let why = "the recorder stopped: no link";
    let failed = || Finished {
        failed: [("cap0".to_owned(), why.to_owned())].into(),
        ..waiting()
    };
    let still = || status(None, Some(failed()));
    let mut first = [greeting(None), started(), vec![still(), released()]].concat();
    // one a second, for 10 s
    first.extend(std::iter::repeat_with(still).take(12));
    let found = coming_back(over(), vec![status(None, Some(done(4)))]);
    let peer = scripted_each(tmp.path(), vec![first, [found, fetched()].concat()]);
    let (w, mut m) = connect(tmp.path());
    start(&w, &mut m);
    until_ended(&w, &mut m);
    let lines = [
        "Channel A stopped recording early: later frames are missing.",
        "No link.",
        "The capture failed.",
        "the recorder of port cap0 may still run.",
        "The file was not copied.",
        "Capture stopped. Connect to get its file.",
        "a recorder on the capture machine has not ended yet.",
    ];
    assert_eq!(told(&m), lines);
    assert!(m.back().own.is_some() && !m.back().copy_failed);
    assert_eq!(
        (m.take_opened(), here(tmp.path())),
        (None, KEPT.map(str::to_owned).into())
    );
    let w = begin_again(tmp.path(), &mut m, &Arc::default());
    until_ended(&w, &mut m);
    assert_here(tmp.path(), &mut m);
    assert_eq!(here(tmp.path()), WHOLE);
    peer.join().unwrap();
}

/// A port without a recording is named beside the capture, and why.
#[test]
fn a_channel_without_a_recording_is_named() {
    let tmp = tempfile::tempdir().unwrap();
    let finished = Finished {
        missing: [("cap1".to_owned(), "it was empty".to_owned())].into(),
        ..done(4)
    };
    let mut script = [greeting(None), started()].concat();
    let last = status(None, Some(finished));
    script.extend([last, released()]);
    script.extend(fetched());
    let peer = scripted(tmp.path(), script);
    let (w, mut m) = connect(tmp.path());
    start(&w, &mut m);
    until_ended(&w, &mut m);
    let lines = ["Port cap1 has no recording.", "It was empty.", words::SAVED];
    assert_eq!(told(&m), lines);
    assert_eq!(m.take_opened(), Some(recording_of(tmp.path(), CAPTURE)));
    peer.join().unwrap();
}

/// Channel B of two: somebody else took its recording, or nobody knows how the capture ended and the agent
/// does not list one. What there is of the capture comes, B is named, and nothing is deleted there.
#[test]
fn a_recording_that_is_not_there_is_named() {
    let b = "20261211T101500Z-es-1-B.pcapng";
    let mut finished = done(4);
    finished.recordings.push(FileInfo {
        name: b.into(),
        size: 4,
    });
    let both = whole(&note(&[(Net::A, "cap0"), (Net::B, "cap1")]));
    let refused = line(&Event::error("fetch", proto::no_such_file(b)));
    let gone = vec![
        status(None, Some(finished)),
        released(),
        both.clone(),
        whole(&super::recorded()),
        ("fetch", refused),
    ];
    let not_listed = vec![
        status(None, None),
        released(),
        files(&[RECORDING]),
        both,
        whole(&super::recorded()),
    ];
    let said = "The capture machine lists no recording of Channel B.";
    for end in [gone, not_listed] {
        let tmp = tempfile::tempdir().unwrap();
        let script = [greeting(None), started(), end].concat();
        let peer = scripted(tmp.path(), script);
        let (w, mut m) = connect(tmp.path());
        start(&w, &mut m);
        until_ended(&w, &mut m);
        assert_eq!(told(&m), [said, words::SAVED]);
        assert_eq!(m.take_opened(), Some(recording_of(tmp.path(), CAPTURE)));
        assert_eq!(here(tmp.path()), WHOLE);
        peer.join().unwrap();
    }
}

/// Nobody knows how the capture ended, but its note is here: it names the port that failed and says that a
/// card was not put back.
#[test]
fn without_a_result_the_note_says_what_went_wrong() {
    let tmp = tempfile::tempdir().unwrap();
    let mut noted = Note::from_json(&note(&[(Net::A, "cap0")])).unwrap();
    noted.ports[0].failed = Some("the recorder stopped: no link".into());
    noted.cards_back = None;
    let mut home = fetched();
    home[0] = whole(&serde_json::to_vec(&noted).unwrap());
    let end = vec![status(None, None), released(), files(&[RECORDING])];
    let peer = scripted(tmp.path(), [greeting(None), started(), end, home].concat());
    let (w, mut m) = connect(tmp.path());
    start(&w, &mut m);
    until_ended(&w, &mut m);
    let lines = [
        "Channel A: lost frames are not known.",
        "No link.",
        "A card of the capture machine was not put back.",
        words::SAVED,
    ];
    assert_eq!(told(&m), lines);
    assert_eq!(m.take_opened(), Some(recording_of(tmp.path(), CAPTURE)));
    peer.join().unwrap();
}

/// The capture is here, and the agent does not delete its files: one line names them.
#[test]
fn what_is_not_deleted_there_is_named() {
    let tmp = tempfile::tempdir().unwrap();
    let refused = ("delete", line(&Event::error("delete", "no right to do so")));
    let end = vec![status(None, Some(done(4))), released()];
    let home = [copying(whole(&super::recorded())), vec![refused; 2]].concat();
    let peer = scripted(tmp.path(), [greeting(None), started(), end, home].concat());
    let (w, mut m) = connect(tmp.path());
    start(&w, &mut m);
    until_ended(&w, &mut m);
    let names = format!("{RECORDING}, {CAPTURE}.capture.json");
    let line = format!("Deleting {names} on the capture machine: no right to do so.");
    assert_eq!(told(&m), [&line, words::SAVED]);
    assert_eq!(here(tmp.path()), WHOLE);
    peer.join().unwrap();
}
