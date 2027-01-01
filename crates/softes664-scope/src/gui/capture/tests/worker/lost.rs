// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! Connections that are lost at a certain answer, and what the next Connect makes of it: a peer
//! with fixed answers for each connection. An agent that is killed, and one of an older version.

use super::*;
use crate::gui::capture::own::Known;

const LOST: &str = words::CONNECTION_LOST;

/// The line on a capture that still has time, as [`told`] gives it.
fn goes_on(known: Known) -> String {
    let left = Some(Duration::from_secs(52));
    words::away(known, left, words::Connect::Here).replace("0:52", "0:ss")
}

/// The line on a capture whose end is known.
fn has_ended() -> String {
    words::away(Known::Runs, None, words::Connect::Here)
}

/// Connected, a table chosen and Start pressed; until the connection is lost.
fn lose_at_start(dir: &Path) -> Machine {
    let (w, mut m) = connect(dir);
    m.set_table(ChosenTable::here(&data("tx_100.table.bin")));
    w.send(m.start().unwrap());
    until_ended(&w, &mut m);
    m
}

#[test]
fn a_connection_lost_in_the_capture_says_what_becomes_of_it() {
    let tmp = tempfile::tempdir().unwrap();
    let peer = scripted(tmp.path(), [greeting(None), started()].concat());
    let (w, mut m) = connect(tmp.path());
    start(&w, &mut m);
    until_ended(&w, &mut m);
    assert_eq!(m.phase, Phase::Idle);
    assert_eq!(told(&m), [LOST, &goes_on(Known::Runs)]);
    assert_eq!(m.back().own.unwrap().capture.as_deref(), Some(CAPTURE));
    peer.join().unwrap();
}

/// The answer to the start did not come. Connected again: the capture runs, or nothing was started,
/// or the minute is over and only the agent knows.
#[test]
fn a_connection_lost_before_the_answer_to_start() {
    let running = |elapsed_ms| status(Some(cap0_running(elapsed_ms, 7, &[])), None);
    let nothing_runs = status_of(Vec::new(), None, vec![dialogs_reservation(false)]);
    let cases = [
        (
            coming_back(held("resume"), vec![running(10), running(20)]),
            true,
            vec![],
        ),
        (
            coming_back(held("resume"), vec![nothing_runs, released()]),
            false,
            vec![],
        ),
        (
            coming_back(over(), vec![status(None, Some(done(4)))]),
            false,
            words::may_be_recorded(),
        ),
    ];
    for (second, runs, said) in cases {
        let tmp = tempfile::tempdir().unwrap();
        let first = [greeting(None), vec![held("reserve")]].concat();
        let expected = names(&second);
        let peer = scripted_each(tmp.path(), vec![first, second]);
        let mut m = lose_at_start(tmp.path());
        assert_eq!(told(&m), [LOST, &goes_on(Known::StartAsked)]);

        let w = again(tmp.path(), &mut m);
        assert_eq!((is_running(&m), &m.address_lines), (runs, &said));
        if runs {
            assert_eq!(m.frames["cap0"], Some(7));
            assert_eq!(m.back().own.unwrap().capture.as_deref(), Some(CAPTURE));
            // the thread goes on asking for it
            let elapsed = Duration::from_millis(20);
            until(&w, &mut m, |m| m.phase == Phase::Running { elapsed });
        } else {
            assert_eq!((&m.phase, m.taken()), (&Phase::Ready, None));
            assert_eq!(m.back().own, None);
        }
        disconnect(&w, &mut m);
        let mut got = peer.join().unwrap().remove(1);
        if runs && got.len() > expected.len() {
            assert_eq!(got.pop().unwrap(), "status", "the next one");
        }
        assert_eq!(got, expected);
    }
}

/// The minute is over, and alice captures the same End System: her capture is neither shown nor
/// stopped, whether the name of the own capture is known or not.
#[test]
fn after_the_minute_the_capture_of_somebody_else_is_not_taken_for_the_own() {
    let hers = || {
        let running = Running {
            capture: "hers".into(),
            ..cap0_running(10, 7, &[])
        };
        let held = Reservation {
            id: "r-2".into(),
            who: "alice@laptop".into(),
            why: "board test".into(),
            ..dialogs_reservation(false)
        };
        status_of(vec![running], Some(done(4)), vec![held])
    };
    let tmp = tempfile::tempdir().unwrap();
    let first = [greeting(None), vec![held("reserve")]].concat();
    let second = coming_back(over(), vec![hers()]);
    let expected = names(&second);
    let peer = scripted_each(tmp.path(), vec![first, second]);
    let mut m = lose_at_start(tmp.path());
    let w = again(tmp.path(), &mut m);
    assert_eq!(m.phase, Phase::Ready);
    assert_eq!(m.address_lines, words::may_be_recorded());
    assert_eq!(m.taken(), Some(&taken_by_alice("es-1")));
    m.set_table(ChosenTable::here(&data("tx_100.table.bin")));
    assert_eq!((m.can_start(), m.stop()), (false, None));
    assert_eq!(m.frames["cap0"], Some(0), "no counts of hers");
    disconnect(&w, &mut m);
    assert_eq!(peer.join().unwrap()[1], expected);

    let tmp = tempfile::tempdir().unwrap();
    let first = [greeting(None), started(), vec![CLOSE]].concat();
    let then = [vec![hers()], fetched()].concat();
    let second = coming_back(over(), then);
    let expected = names(&second);
    let peer = scripted_each(tmp.path(), vec![first, second]);
    let (w, mut m) = connect(tmp.path());
    start(&w, &mut m);
    until_ended(&w, &mut m);
    let w = again(tmp.path(), &mut m);
    assert_eq!(texts(&m), [words::ENDED_AWAY]);
    until_ended(&w, &mut m);
    assert_here(tmp.path(), &mut m);
    assert_eq!(peer.join().unwrap()[1], expected);
}

/// The refusal is known, and the connection goes with the release: nothing was started, and nothing
/// is told of a capture.
#[test]
fn a_connection_lost_after_a_refused_start_leaves_no_capture() {
    let tmp = tempfile::tempdir().unwrap();
    let refused = ("start", line(&Event::error("start", "port cap0: no")));
    let script = [greeting(None), vec![held("reserve"), refused]].concat();
    let peer = scripted(tmp.path(), script);
    let m = lose_at_start(tmp.path());
    assert_eq!((told(&m), m.back().own), (vec![LOST.to_owned()], None));
    assert_eq!(peer.join().unwrap().last().unwrap(), "release");
}

// --- what a former run of the viewer left ---

/// It was too late by a moment, or another viewer was faster: the form, without a word.
#[test]
fn a_lost_capture_that_cannot_be_taken_up_any_more_is_let_be() {
    let tmp = tempfile::tempdir().unwrap();
    let mut script = greeting(Some(cap0_running(10, 7, &[])));
    script.pop();
    script.push(over());
    let expected = names(&script);
    let peer = scripted(tmp.path(), script);
    let (w, mut m) = connect(tmp.path());
    assert_eq!((&m.phase, told(&m)), (&Phase::Ready, Vec::new()));
    assert_eq!(m.back().own, None);
    assert!(m.taken().is_some(), "as the status had it");
    disconnect(&w, &mut m);
    assert_eq!(peer.join().unwrap(), expected);
}

/// The first lost reservation has no capture and is let go, the second one has.
#[test]
fn the_lost_reservation_with_a_capture_is_found_among_several() {
    let tmp = tempfile::tempdir().unwrap();
    let empty = Reservation {
        id: "r-0".into(),
        end_systems: vec!["es-2".into()],
        ..dialogs_reservation(true)
    };
    let both = vec![empty, dialogs_reservation(true)];
    let resumed = line(&Event::Reserved { id: "r-0".into() });
    let released = line(&Event::Released { id: "r-0".into() });
    let mut script = lists();
    script.extend([
        status_of(vec![cap0_running(10, 7, &[])], None, both),
        ("resume", resumed),
        ("release", released),
        held("resume"),
        CLOSE,
    ]);
    let expected = names(&script);
    let peer = scripted(tmp.path(), script);
    let (_w, m) = connect(tmp.path());
    assert!(is_running(&m), "{:?}", m.phase);
    assert_eq!(m.back().own.unwrap().id, "r-1");
    assert_eq!(peer.join().unwrap(), expected);
}

/// Without a folder for its file no capture is taken up, and its reservation is left alone.
#[test]
fn without_a_folder_no_lost_capture_is_taken_up() {
    let tmp = tempfile::tempdir().unwrap();
    let mut script = greeting(Some(cap0_running(10, 7, &[])));
    script.pop();
    let expected = names(&script);
    let peer = scripted(tmp.path(), script);
    let mut m = Machine::new(Err("HOME is not set".into()));
    m.address = address(tmp.path()).to_string();
    let w = again(tmp.path(), &mut m);
    assert_eq!((&m.phase, m.back().own), (&Phase::Ready, None));
    assert!(m.taken().is_some());
    disconnect(&w, &mut m);
    assert_eq!(peer.join().unwrap(), expected);
}

/// A reservation whose answer did not come has no capture.
#[test]
fn a_connection_lost_before_the_answer_to_reserve_leaves_no_capture() {
    let tmp = tempfile::tempdir().unwrap();
    let peer = scripted(tmp.path(), greeting(None));
    let m = lose_at_start(tmp.path());
    assert_eq!(told(&m), [LOST]);
    assert_eq!(m.back().own, None);
    assert_eq!(peer.join().unwrap().last().unwrap(), "reserve");
}

/// The next Connect fails in the middle of its questions: the line on the capture goes by what the
/// agent has said by then.
#[test]
fn a_connect_that_is_lost_too_says_what_became_of_the_capture() {
    let nothing_runs = || status_of(Vec::new(), None, vec![dialogs_reservation(false)]);
    let (runs, stopped) = (goes_on(Known::Runs), has_ended());
    let start_lost = || vec![held("reserve")];
    for (what, first, second, line) in [
        ("taken up", started(), vec![held("resume")], Some(&runs)),
        ("too late", started(), vec![over()], Some(&stopped)),
        (
            "ended while it is held",
            started(),
            coming_back(held("resume"), vec![nothing_runs()]),
            Some(&stopped),
        ),
        (
            "never started",
            start_lost(),
            coming_back(held("resume"), vec![nothing_runs()]),
            None,
        ),
    ] {
        let tmp = tempfile::tempdir().unwrap();
        let first = [greeting(None), first].concat();
        let peer = scripted_each(tmp.path(), vec![first, second]);
        let mut m = lose_at_start(tmp.path());
        let w = again(tmp.path(), &mut m);
        until_ended(&w, &mut m);
        let failed = "Cannot connect: the capture machine closed the connection.";
        let lines: Vec<&str> = std::iter::once(failed)
            .chain(line.map(String::as_str))
            .collect();
        assert_eq!(told(&m), lines, "{what}");
        assert_eq!(m.back().own.is_some(), line.is_some(), "{what}");
        peer.join().unwrap();
    }
}

/// The capture runs, 10 ms after its start.
fn runs() -> (&'static str, Vec<u8>) {
    status(Some(cap0_running(10, 1, &[])), None)
}

/// A session with a started capture that is lost at the answer to its Stop.
fn stop_unanswered() -> Script {
    let end = vec![runs(), ("stop", Vec::new()), CLOSE];
    [greeting(None), started(), end].concat()
}

/// Connected and started, Stop pressed; until the connection is lost.
fn lose_at_stop(dir: &Path) -> Machine {
    let (w, mut m) = connect(dir);
    start(&w, &mut m);
    w.send(m.stop().unwrap());
    until_ended(&w, &mut m);
    assert_eq!(told(&m), [LOST, &goes_on(Known::StopAsked)]);
    m
}

/// The answer to the stop did not come, and the capture has ended by the next Connect, in the
/// minute or after it: that is no news to the user who stopped it, and its file is fetched.
#[test]
fn a_connection_lost_before_the_answer_to_stop() {
    let ended = |held: bool| {
        let held = held.then(|| dialogs_reservation(false));
        let last = Some(done(4));
        status_of(Vec::new(), last, held.into_iter().collect())
    };
    let copied = || fetched();
    let in_the_minute = [vec![ended(true), released()], copied()].concat();
    let after_it = [vec![ended(false)], copied()].concat();
    for second in [
        coming_back(held("resume"), in_the_minute),
        coming_back(over(), after_it),
    ] {
        let tmp = tempfile::tempdir().unwrap();
        let expected = names(&second);
        let peer = scripted_each(tmp.path(), vec![stop_unanswered(), second]);
        let mut m = lose_at_stop(tmp.path());
        let w = again(tmp.path(), &mut m);
        assert_eq!(texts(&m), [words::ENDED]);
        until_ended(&w, &mut m);
        assert_eq!(m.frames["cap0"], Some(7));
        assert_here(tmp.path(), &mut m);
        assert_eq!(peer.join().unwrap()[1], expected);
    }
}

/// The answer to the stop did not come, and the capture still runs at the next Connect, which
/// stops it and fetches the file. When that Stop has no answer either, the one after it does so.
#[test]
fn a_connect_carries_out_the_stop_that_had_no_answer() {
    let stops = |end: Script| {
        let end = [vec![runs(), runs()], end].concat();
        coming_back(held("resume"), end)
    };
    let copied = [vec![stopped(4), released()], fetched()].concat();
    let tmp = tempfile::tempdir().unwrap();
    let scripts = vec![
        stop_unanswered(),
        stops(vec![("stop", Vec::new()), CLOSE]),
        stops(copied),
    ];
    let expected: Vec<_> = scripts.iter().map(|s| names(s)).collect();
    let peer = scripted_each(tmp.path(), scripts);
    let mut m = lose_at_stop(tmp.path());

    let w = again(tmp.path(), &mut m);
    assert!(is_stopping(&m), "{:?}", m.phase);
    assert_eq!(m.stop(), None);
    assert_eq!(texts(&m), [""; 0]);
    until_ended(&w, &mut m);
    assert_eq!(told(&m), [LOST, &goes_on(Known::StopAsked)]);

    let w = again(tmp.path(), &mut m);
    assert!(is_stopping(&m), "{:?}", m.phase);
    until_ended(&w, &mut m);
    assert_eq!(m.frames["cap0"], Some(7));
    assert_here(tmp.path(), &mut m);
    assert_eq!(peer.join().unwrap(), expected);
}

/// The link was dead before the Stop: the `status` before it had no answer, and the `stop` was
/// never sent. The next Connect sends it.
#[test]
fn a_connect_carries_out_the_stop_that_was_never_sent() {
    let tmp = tempfile::tempdir().unwrap();
    let first = [greeting(None), started()].concat();
    let copied = [vec![stopped(4), released()], fetched()].concat();
    let second = coming_back(held("resume"), [vec![runs(), runs()], copied].concat());
    let expected = [names(&first), names(&second)];
    let peer = scripted_each(tmp.path(), vec![first, second]);
    let mut m = lose_at_stop(tmp.path());
    let w = again(tmp.path(), &mut m);
    until_ended(&w, &mut m);
    assert_here(tmp.path(), &mut m);
    let mut got = peer.join().unwrap();
    assert_eq!(got[0].pop().unwrap(), "status", "no stop");
    assert_eq!(got, expected);
}

/// The agent refuses the Stop that a Connect carries out: the capture runs on with the reason, and
/// no Stop is asked for any more.
#[test]
fn a_refused_stop_of_a_connect_leaves_the_capture_running() {
    let tmp = tempfile::tempdir().unwrap();
    let running = |elapsed_ms| status(Some(cap0_running(elapsed_ms, 1, &[])), None);
    let refused = ("stop", line(&Event::error("stop", "a card")));
    let end = vec![runs(), runs(), refused, running(20), running(30), CLOSE];
    let second = coming_back(held("resume"), end);
    let third = coming_back(held("resume"), vec![runs()]);
    let expected = names(&second);
    let peer = scripted_each(tmp.path(), vec![stop_unanswered(), second, third]);
    let mut m = lose_at_stop(tmp.path());
    let w = again(tmp.path(), &mut m);
    until(&w, &mut m, |m| !is_stopping(m));
    assert!(is_running(&m), "{:?}", m.phase);
    let why = ["The capture was not stopped.", "a card."];
    assert_eq!(texts_of(&m.refusal), why);
    // it is followed further
    let elapsed = Duration::from_millis(30);
    until(&w, &mut m, |m| m.phase == Phase::Running { elapsed });
    until_ended(&w, &mut m);
    assert_eq!(told(&m), [LOST, &goes_on(Known::Runs)]);

    let w = again(tmp.path(), &mut m);
    assert!(is_running(&m), "kept: {:?}", m.phase);
    disconnect(&w, &mut m);
    assert_eq!(peer.join().unwrap()[1], expected);
}

/// Cancelled in the middle of its questions, a Connect stops nothing, and the Stop is still asked
/// for.
#[test]
fn a_cancelled_connect_leaves_the_stop_to_the_next_one() {
    let tmp = tempfile::tempdir().unwrap();
    // `list` has no answer
    let second = vec![held("resume"), ("list", Vec::new())];
    let copied = [vec![stopped(4), released()], fetched()].concat();
    let third = coming_back(held("resume"), [vec![runs(), runs()], copied].concat());
    let expected = [names(&second), names(&third)];
    let peer = scripted_each(tmp.path(), vec![stop_unanswered(), second, third]);
    let mut m = lose_at_stop(tmp.path());
    let cancel = Arc::new(AtomicBool::new(false));
    let w = begin_again(tmp.path(), &mut m, &cancel);
    let heard = w.recv_timeout(LIMIT).unwrap();
    assert!(matches!(heard, Report::Heard(_)), "{heard:?}");
    m.on(heard);
    cancel.store(true, Ordering::SeqCst);
    until_ended(&w, &mut m);
    assert_eq!(told(&m), [goes_on(Known::StopAsked)]);

    let w = again(tmp.path(), &mut m);
    until_ended(&w, &mut m);
    assert_here(tmp.path(), &mut m);
    assert_eq!(peer.join().unwrap()[1..], expected);
}

/// Cancel right after a Connect has made the folder of a capture whose Start had no answer: the next one
/// goes on in that folder.
#[test]
fn a_cancelled_connect_keeps_the_folder_it_made() {
    let tmp = tempfile::tempdir().unwrap();
    let copied = [vec![runs(), runs(), stopped(4), released()], fetched()].concat();
    let scripts = vec![
        [greeting(None), vec![held("reserve")]].concat(),
        coming_back(held("resume"), vec![runs()]),
        coming_back(held("resume"), copied),
    ];
    let peer = scripted_each(tmp.path(), scripts);
    let mut m = lose_at_start(tmp.path());
    assert_eq!(here(tmp.path()), [""; 0]);

    let cancel = Arc::new(AtomicBool::new(false));
    let (flag, dir) = (Arc::clone(&cancel), tmp.path().to_owned());
    // called on the thread of the session, after each report
    let cancel_with_the_folder = move || {
        if !here(&dir).is_empty() {
            flag.store(true, Ordering::SeqCst);
        }
    };
    m.connect().unwrap();
    let connect = connector(address(tmp.path()));
    let w = Worker::spawn(
        connect,
        m.back(),
        cancel,
        Box::new(cancel_with_the_folder),
        Arc::new(Commands::new()),
    );
    until_ended(&w, &mut m);
    assert_eq!(
        (&m.phase, here(tmp.path())),
        (&Phase::Idle, KEPT.map(str::to_owned).into())
    );

    let w = again(tmp.path(), &mut m);
    w.send(m.stop().unwrap());
    until_ended(&w, &mut m);
    assert_here(tmp.path(), &mut m);
    assert_eq!(here(tmp.path()), WHOLE);
    peer.join().unwrap();
}

/// Under another spelling of the address the id brings the wish to stop with it.
#[test]
fn the_stop_goes_with_the_reservation_to_another_spelling_of_the_address() {
    let tmp = tempfile::tempdir().unwrap();
    let lost = vec![dialogs_reservation(true)];
    let found = status_of(vec![cap0_running(10, 1, &[])], None, lost);
    let copied = [vec![stopped(4), released()], fetched()].concat();
    let end = vec![found, held("resume"), runs()];
    let second = [lists(), end, copied].concat();
    let expected = names(&second);
    let peer = scripted_each(tmp.path(), vec![stop_unanswered(), second]);
    let mut m = lose_at_stop(tmp.path());
    let first = std::mem::replace(&mut m.address, "ssh://other-spelling".into());
    let w = again(tmp.path(), &mut m);
    assert!(is_stopping(&m), "{:?}", m.phase);
    until_ended(&w, &mut m);
    assert_here(tmp.path(), &mut m);
    m.address = first;
    assert_eq!(told(&m), [""; 0], "nor is it known there");
    assert_eq!(peer.join().unwrap()[1], expected);
}

/// Only the capture whose Stop had no answer is stopped: a viewer that was started again knows of
/// no Stop, and one that runs on stops no other capture that it takes up.
#[test]
fn a_connect_stops_no_other_capture() {
    for (id, new_run) in [("r-1", true), ("r-2", false)] {
        let tmp = tempfile::tempdir().unwrap();
        let lost = Reservation {
            id: id.into(),
            ..dialogs_reservation(true)
        };
        let resumed = line(&Event::Reserved { id: id.into() });
        let mut second = lists();
        second.push(status_of(vec![cap0_running(10, 1, &[])], None, vec![lost]));
        second.push(("resume", resumed));
        let peer = scripted_each(tmp.path(), vec![stop_unanswered(), second]);
        let mut m = lose_at_stop(tmp.path());
        if new_run {
            m = Machine::new(Ok(tmp.path().join("mac")));
        }
        m.address = "ssh://other-spelling".into();
        let w = again(tmp.path(), &mut m);
        assert!(is_running(&m), "{id}: {:?}", m.phase);
        disconnect(&w, &mut m);
        let got = peer.join().unwrap().remove(1);
        assert!(!got.contains(&"stop".to_owned()), "{id}: {got:?}");
    }
}

/// A capture that ended without a recording while nobody was connected has no file to fetch.
#[test]
fn a_capture_without_a_recording_away_says_so() {
    let tmp = tempfile::tempdir().unwrap();
    let second = coming_back(over(), vec![status(None, Some(nothing_recorded()))]);
    let peer = scripted_each(
        tmp.path(),
        vec![[greeting(None), started()].concat(), second],
    );
    let (w, mut m) = connect(tmp.path());
    start(&w, &mut m);
    until_ended(&w, &mut m);
    let w = again(tmp.path(), &mut m);
    let lines = [&[words::ENDED_AWAY], &NOT_RECORDED[..]].concat();
    assert_eq!(texts(&m), lines);
    assert_eq!((&m.phase, m.back().own), (&Phase::Ready, None));
    disconnect(&w, &mut m);
    peer.join().unwrap();
}

/// An agent of an older version connects, but refuses a reservation that can be taken up again.
#[test]
fn an_older_agent_is_named_when_it_refuses_the_start() {
    let tmp = tempfile::tempdir().unwrap();
    let mut script = greeting(None);
    script.extend([
        ("reserve", line(&refusal_of_an_older_agent())),
        status(None, None),
    ]);
    let expected = names(&script);
    let peer = scripted(tmp.path(), script);
    let (w, mut m) = connect(tmp.path());
    m.set_table(ChosenTable::here(&data("tx_100.table.bin")));
    w.send(m.start().unwrap());
    until(&w, &mut m, |m| m.phase != Phase::Starting);
    let text = "The capture machine runs another version of softes664-scope.";
    assert_eq!((&m.phase, &m.refusal), (&Phase::Ready, &error(text)));
    disconnect(&w, &mut m);
    assert_eq!(peer.join().unwrap(), expected);
}

/// The connection goes with the answer that lets the End System go: the end is known, and the next
/// Connect fetches the file.
#[test]
fn a_connection_lost_at_the_release_does_not_lose_the_file() {
    let tmp = tempfile::tempdir().unwrap();
    let first = [greeting(None), started(), vec![status(None, Some(done(4)))]].concat();
    let second = coming_back(
        over(),
        [vec![status(None, None), files(&[RECORDING])], fetched()].concat(),
    );
    let peer = scripted_each(tmp.path(), vec![first, second]);
    let (w, mut m) = connect(tmp.path());
    start(&w, &mut m);
    until_ended(&w, &mut m);
    assert_eq!(told(&m), [LOST, &has_ended()]);
    let w = again(tmp.path(), &mut m);
    assert_eq!(texts(&m), [words::ENDED], "it was known");
    until_ended(&w, &mut m);
    assert_here(tmp.path(), &mut m);
    assert_eq!(peer.join().unwrap()[0].last().unwrap(), "release");
}

/// The agent is killed in the capture and started again: the next Connect brings the recording, which
/// says that it is not whole, to the table, and why it ends early.
#[test]
fn the_capture_of_a_killed_agent_is_brought() {
    let tmp = tempfile::tempdir().unwrap();
    let server = serve(tmp.path(), "cap0=nopace");
    let (w, mut m) = connect(tmp.path());
    start(&w, &mut m);
    let capture = capture_on(tmp.path());
    until(&w, &mut m, |m| m.frames["cap0"] == Some(2240));
    drop(server);
    until_ended(&w, &mut m);
    assert_eq!(here(tmp.path()), KEPT);

    let _server = serve(tmp.path(), "");
    let w = again(tmp.path(), &mut m);
    until_ended(&w, &mut m);
    assert_eq!(told(&m), [words::CUT_SHORT, words::SAVED]);
    let folder = tmp.path().join("mac").join(&capture);
    let failed = folder.join(proto::recording_name(&capture, Network::A, false));
    assert_eq!(m.take_opened().as_ref(), Some(&failed));
    assert_eq!(here(tmp.path()), ["-A.pcapng.failed", ".table.bin"]);
    let run = scope_file::open(&failed).unwrap();
    assert_eq!(run.channels[0].frames.len(), 2240);
    assert!(run.table.is_some());
    let left = fs::read_dir(tmp.path().join("home/captures")).unwrap();
    assert_eq!(left.count(), 0, "the agent's copy is deleted");
}

/// The agent was killed when only the first of two recordings had its name: the other one says so.
#[test]
fn the_second_recording_alone_tells_of_a_killed_agent() {
    let tmp = tempfile::tempdir().unwrap();
    let failed = proto::recording_name(CAPTURE, Network::B, false);
    let [_, _, deleted @ ..] = &fetched()[..] else {
        panic!("two copies, then the deletes")
    };
    let note = proto::no_such_file(&proto::note_name(CAPTURE));
    let copies = vec![
        ("fetch", line(&Event::error("fetch", &note))),
        whole(&recorded()),
        whole(&recorded()),
    ];
    let then = [
        vec![status(None, None), files(&[RECORDING, &failed])],
        copies,
        deleted.to_vec(),
    ];
    let first = [greeting(None), started()].concat();
    let peer = scripted_each(tmp.path(), vec![first, coming_back(over(), then.concat())]);
    let (w, mut m) = connect(tmp.path());
    start(&w, &mut m);
    until_ended(&w, &mut m);
    let w = again(tmp.path(), &mut m);
    until_ended(&w, &mut m);
    assert_eq!(told(&m), [words::CUT_SHORT, words::SAVED]);
    peer.join().unwrap();
}

/// Nobody knows how the capture ended, but its agent wrote the note: it was not killed in it.
#[test]
fn a_failed_recording_with_a_note_does_not_blame_the_agent() {
    let tmp = tempfile::tempdir().unwrap();
    let failed = proto::recording_name(CAPTURE, Network::A, false);
    let then = [vec![status(None, None), files(&[&failed])], fetched()].concat();
    let first = [greeting(None), started()].concat();
    let peer = scripted_each(tmp.path(), vec![first, coming_back(over(), then)]);
    let (w, mut m) = connect(tmp.path());
    start(&w, &mut m);
    until_ended(&w, &mut m);
    let w = again(tmp.path(), &mut m);
    until_ended(&w, &mut m);
    assert_eq!(told(&m), [""; 0]);
    assert!(m.take_opened().is_some());
    peer.join().unwrap();
}
