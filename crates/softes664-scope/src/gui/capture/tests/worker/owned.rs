// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! Whose a capture is, against a test server: it is reserved, left for a minute and taken up again;
//! a capture of somebody else is neither shown nor stopped.

use super::*;
use crate::remote::client::Status;

/// What the server in `dir` has.
fn on(dir: &Path) -> Status {
    other_client(dir).status(None).unwrap()
}

/// Waits until the server in `dir` knows that the connection of the reservation has closed.
fn until_lost(dir: &Path) {
    let deadline = Instant::now() + LIMIT;
    while !reservation_on(dir).lost {
        assert!(Instant::now() < deadline, "the connection stays open");
        thread::sleep(Duration::from_millis(5));
    }
}

/// The minute without a connection is over: the reservation ends, as by the silence.
fn end_the_minute(dir: &Path) {
    let id = reservation_on(dir).id;
    other_client(dir).release(&id, None).unwrap();
}

/// Reads the links and who uses the End Systems.
fn look(w: &Worker, m: &mut Machine) {
    w.send(m.links_due(Instant::now() + LIMIT).unwrap());
    let seen = std::cell::Cell::new(false);
    let deadline = Instant::now() + LIMIT;
    while !seen.get() {
        let left = deadline.saturating_duration_since(Instant::now());
        let r = w.recv_timeout(left).expect("a look");
        seen.set(matches!(r, Report::Links { .. }));
        m.on(r);
    }
}

#[test]
fn a_capture_is_reserved_from_its_start_to_its_end() {
    let tmp = tempfile::tempdir().unwrap();
    let _server = serve(tmp.path(), "");
    let (w, mut m) = connect(tmp.path());
    start(&w, &mut m);
    let held = reservation_on(tmp.path());
    assert_eq!(held.end_systems, ["es-1"]);
    assert_eq!((held.who, held.why.as_str()), (client::default_who(), WHY));
    let capture = capture_on(tmp.path());
    let mut other = other_client(tmp.path());
    other
        .stop(&capture, None)
        .expect_err("nobody else stops it");
    w.send(m.stop().unwrap());
    until_ended(&w, &mut m);
    assert_copied(tmp.path(), &mut m, &capture);
    assert_eq!(on(tmp.path()).reservations, []);
}

/// Its reservation ended while it ran, as after a silence: the file is fetched all the same, and
/// what somebody else has started since runs on.
#[test]
fn a_capture_that_ended_without_a_stop_is_fetched() {
    let tmp = tempfile::tempdir().unwrap();
    let _server = serve(tmp.path(), "");
    let (w, mut m) = connect(tmp.path());
    start(&w, &mut m);
    let capture = capture_on(tmp.path());
    let id = reservation_on(tmp.path()).id;
    let mut other = other_client(tmp.path());
    other.release(&id, None).unwrap();
    let second = other.start(start_command(), None).unwrap();
    until_ended(&w, &mut m);
    assert_copied(tmp.path(), &mut m, &capture);
    assert_eq!(capture_on(tmp.path()), second);
}

#[test]
fn a_refused_start_leaves_nothing_reserved_and_keeps_the_session() {
    let gone = [
        "The capture was not started: the network card of Channel A is missing.",
        "Port cap0 is not present on the host.",
        "Fix it on the capture machine, then connect again.",
    ];
    let refused = [
        "The capture was not started: the recorder refused Channel A.",
        "The link is down.",
        gone[2],
    ];
    let stopped = ["Port cap0: the recorder stopped: no luck."];
    for (fake, lines, can_start) in [
        ("", &gone[..], false),
        ("cap0=refuse:the link is down", &refused, false),
        ("cap0=abort_first:no luck", &stopped, true),
    ] {
        let tmp = tempfile::tempdir().unwrap();
        let _server = serve(tmp.path(), fake);
        let (w, mut m) = connect(tmp.path());
        m.set_table(ChosenTable::here(&data("tx_100.table.bin")));
        if fake.is_empty() {
            fs::remove_dir_all(tmp.path().join("sys/class/net/cap0")).unwrap();
        }
        w.send(m.start().unwrap());
        until(&w, &mut m, |m| m.phase != Phase::Starting);
        assert_eq!(m.phase, Phase::Ready, "{fake}");
        assert_eq!(on(tmp.path()).reservations, []);
        assert_eq!(m.back().own, None);
        look(&w, &mut m);
        assert_eq!(texts_of(&m.under_button()), lines, "it stays readable");
        assert_eq!(m.can_start(), can_start, "{fake}");
    }
}

#[test]
fn a_disconnect_leaves_the_capture_for_the_next_connect() {
    let tmp = tempfile::tempdir().unwrap();
    // new frames come however late the second Connect is
    let _server = serve(tmp.path(), "cap0=speed:1,loop");
    let (w, mut m) = connect(tmp.path());
    start(&w, &mut m);
    let capture = capture_on(tmp.path());
    until(&w, &mut m, |m| m.frames["cap0"] > Some(0));
    let Phase::Running { elapsed } = m.phase else {
        panic!("{:?}", m.phase)
    };
    let first = m.frames["cap0"];
    disconnect(&w, &mut m);
    assert_eq!(told(&m), ["Capture stops in 0:ss. Connect to keep it."]);
    until_lost(tmp.path());

    let w = again(tmp.path(), &mut m);
    assert!(is_running(&m), "{:?}: {}", m.phase, said(&m));
    assert!(m.frames["cap0"] >= first);
    assert!(matches!(m.phase, Phase::Running { elapsed: now } if now > elapsed));
    assert!(!reservation_on(tmp.path()).lost, "it is held again");
    until(&w, &mut m, |m| m.frames["cap0"] > first);
    w.send(m.stop().unwrap());
    until_ended(&w, &mut m);
    assert_copied(tmp.path(), &mut m, &capture);
    assert!(scope_file::open(&recording_of(tmp.path(), &capture)).is_ok());
}

/// The agent was killed in the capture and started again: what the recorder has written comes, under the
/// name that says that nobody saw its end.
#[test]
fn a_capture_cut_by_the_end_of_its_agent_is_brought() {
    let tmp = tempfile::tempdir().unwrap();
    let mut server = serve(tmp.path(), "");
    let (w, mut m) = connect(tmp.path());
    start(&w, &mut m);
    until(&w, &mut m, |m| m.frames["cap0"] > Some(0));
    disconnect(&w, &mut m);
    server.child.kill().unwrap();
    server.child.wait().unwrap();

    // it waits for the recorder of the first
    let _next = serve(tmp.path(), "");
    let w = again(tmp.path(), &mut m);
    assert_eq!(texts(&m), [words::ENDED_AWAY]);
    until_ended(&w, &mut m);
    assert_eq!(here(tmp.path()), ["-A.pcapng.failed", ".table.bin"]);
    let opened = m.take_opened().expect("the recording");
    let run = scope_file::open(&opened).unwrap();
    assert_ne!(run.channels[0].frames.len(), 0);
}

/// The connection was lost with the Stop, which never reached the agent: the next Connect stops the
/// capture that still runs.
#[test]
fn a_connect_stops_the_capture_whose_stop_was_lost() {
    let tmp = tempfile::tempdir().unwrap();
    let _server = serve(tmp.path(), "cap0=speed:1,loop");
    let (w, mut m) = connect(tmp.path());
    start(&w, &mut m);
    let capture = capture_on(tmp.path());
    m.stop().unwrap();
    w.leave();
    until_ended_unheard(&w);
    m.worker_gone();
    until_lost(tmp.path());
    assert_eq!(capture_on(tmp.path()), capture, "it still runs");

    let w = again(tmp.path(), &mut m);
    assert!(is_stopping(&m), "{:?}", m.phase);
    until_ended(&w, &mut m);
    assert_copied(tmp.path(), &mut m, &capture);
    assert!(scope_file::open(&recording_of(tmp.path(), &capture)).is_ok());
    let left = on(tmp.path());
    assert_eq!((left.captures, left.reservations), (vec![], vec![]));
}

/// The recording of the only channel ends while the capture runs: what there is of it is copied, and the
/// channel named, after a Stop and after a Connect to the ended capture alike.
#[test]
fn a_channel_that_stopped_early_is_named_after_the_copy() {
    for away in [false, true] {
        let tmp = tempfile::tempdir().unwrap();
        let _server = serve(tmp.path(), "cap0=exit_after:5");
        let (mut w, mut m) = connect(tmp.path());
        start(&w, &mut m);
        let capture = capture_on(tmp.path());
        until(&w, &mut m, |m| !m.channel_lines.is_empty());
        if away {
            disconnect(&w, &mut m);
            end_the_minute(tmp.path());
            w = again(tmp.path(), &mut m);
        } else {
            w.send(m.stop().unwrap());
        }
        until_ended(&w, &mut m);
        let dest = recording_of(tmp.path(), &capture).with_extension("pcapng.failed");
        assert_eq!(m.take_opened(), Some(dest), "{}", said(&m));
        let lines = told(&m);
        assert_eq!(lines.len(), 3, "away: {away}, {lines:?}");
        assert!(
            lines[0].starts_with("Channel A stopped recording early"),
            "{lines:?}"
        );
        assert_eq!(lines[2], words::SAVED);
    }
}

/// The recording of the only channel goes on until the stop and fails there: the same words after a
/// Stop and after a Connect to the ended capture.
#[test]
fn a_channel_that_failed_at_the_stop_is_named_after_the_copy() {
    for away in [false, true] {
        let tmp = tempfile::tempdir().unwrap();
        let _server = serve(tmp.path(), "cap0=idle,no_carrier");
        let (mut w, mut m) = connect(tmp.path());
        start(&w, &mut m);
        if away {
            disconnect(&w, &mut m);
            end_the_minute(tmp.path());
            w = again(tmp.path(), &mut m);
        } else {
            w.send(m.stop().unwrap());
        }
        until_ended(&w, &mut m);
        assert!(m.take_opened().is_some(), "{}", said(&m));
        let lines = [
            "Channel A: lost frames are not known.",
            "The carrier is absent at the end read.",
            words::SAVED,
        ];
        assert_eq!(told(&m), lines, "away: {away}");
    }
}

/// The port failed and its card was not put back: the port, then the card, each with its cause, and
/// the good news once, after a Stop and after a Connect to the ended capture.
#[test]
fn a_failed_channel_and_a_card_that_was_not_put_back_are_both_named() {
    for away in [false, true] {
        let tmp = tempfile::tempdir().unwrap();
        let _server = serve(tmp.path(), "cap0=nopace,no_carrier");
        negotiating(tmp.path());
        let (mut w, mut m) = connect(tmp.path());
        start(&w, &mut m);
        until(&w, &mut m, |m| m.frames["cap0"] == Some(2240));
        break_the_card(tmp.path());
        if away {
            disconnect(&w, &mut m);
            end_the_minute(tmp.path());
            w = again(tmp.path(), &mut m);
        } else {
            w.send(m.stop().unwrap());
        }
        until_ended(&w, &mut m);
        assert!(m.take_opened().is_some(), "{}", said(&m));
        let lines = [
            "Channel A: lost frames are not known.",
            "The carrier is absent at the end read.",
            CARD_LEFT[0],
            CARD_LEFT[1],
            words::SAVED,
        ];
        assert_eq!(told(&m), lines, "away: {away}");
        assert_eq!(m.frames["cap0"], Some(2240), "away: {away}");
    }
}

/// The dialog says how it ended, and a card that was not put back is named as after a Stop.
#[test]
fn a_connect_after_the_minute_fetches_the_file() {
    for card in [None, Some(CARD_LEFT)] {
        let tmp = tempfile::tempdir().unwrap();
        let _server = serve(tmp.path(), "");
        if card.is_some() {
            negotiating(tmp.path());
        }
        let (w, mut m) = connect(tmp.path());
        start(&w, &mut m);
        let capture = capture_on(tmp.path());
        until(&w, &mut m, |m| m.frames["cap0"] == Some(2240));
        disconnect(&w, &mut m);
        if card.is_some() {
            break_the_card(tmp.path());
        }
        end_the_minute(tmp.path());

        let w = again(tmp.path(), &mut m);
        assert!(matches!(m.phase, Phase::Fetching { .. }), "{:?}", m.phase);
        assert_eq!(
            texts(&m),
            ["The capture ended while this program was not connected."]
        );
        until_ended(&w, &mut m);
        assert_eq!(m.frames["cap0"], Some(2240));
        let dest = recording_of(tmp.path(), &capture);
        assert_eq!(m.take_opened(), Some(dest.clone()));
        let named = card.map_or_else(Vec::new, |[card, why]| vec![card, why, words::SAVED]);
        assert_eq!(told(&m), named);
        assert_eq!(
            scope_file::open(&dest).unwrap().channels[0].frames.len(),
            2240
        );
        let left = fs::read_dir(tmp.path().join("home/captures")).unwrap();
        assert_eq!(left.count(), 0);

        // it is done with: the next Connect shows the form
        let _w = again(tmp.path(), &mut m);
        assert_eq!((&m.phase, texts(&m)), (&Phase::Ready, Vec::new()));
    }
}

#[test]
fn a_file_that_somebody_took_meanwhile_is_said_to_be_gone() {
    let tmp = tempfile::tempdir().unwrap();
    let _server = serve(tmp.path(), "");
    let (w, mut m) = connect(tmp.path());
    start(&w, &mut m);
    disconnect(&w, &mut m);
    end_the_minute(tmp.path());
    let mut other = other_client(tmp.path());
    for taken in other.files(None).unwrap() {
        other.discard(&taken.name, None).unwrap();
    }

    let w = again(tmp.path(), &mut m);
    until_ended(&w, &mut m);
    assert_eq!(
        m.address_lines,
        [
            Line::good("The capture ended while this program was not connected."),
            Line::error("The file is no longer on the capture machine.")
        ]
    );
    let w = again(tmp.path(), &mut m);
    assert_eq!(m.phase, Phase::Ready, "the form can be used");
    start(&w, &mut m);
    assert_eq!(texts(&m), [""; 0], "gone with the next capture");
    disconnect(&w, &mut m);
}

/// A new start of the viewer takes up what its last run left, by the user and the reason.
#[test]
fn a_new_run_takes_up_the_capture_that_the_last_one_lost() {
    let tmp = tempfile::tempdir().unwrap();
    let _server = serve(tmp.path(), "cap0=speed:1");
    let (w, mut m) = connect(tmp.path());
    start(&w, &mut m);
    let capture = capture_on(tmp.path());
    drop(m);
    w.leave();
    until_ended_unheard(&w);
    until_lost(tmp.path());

    let (w, mut m) = connect(tmp.path());
    assert!(is_running(&m), "{:?}", m.phase);
    assert!(!reservation_on(tmp.path()).lost);
    w.send(m.stop().unwrap());
    until_ended(&w, &mut m);
    assert_copied(tmp.path(), &mut m, &capture);
    assert_eq!(on(tmp.path()).reservations, []);
}

/// What a lost reservation of the dialog is worth without a capture: it is let go.
#[test]
fn a_lost_reservation_without_a_capture_is_released() {
    let tmp = tempfile::tempdir().unwrap();
    let _server = serve(tmp.path(), "");
    let mut gone = other_client(tmp.path());
    let who = client::default_who();
    gone.reserve(&["es-1".into()], &who, WHY, true, None)
        .unwrap();
    drop(gone);
    until_lost(tmp.path());
    let (_w, m) = connect(tmp.path());
    assert_eq!((&m.phase, m.taken()), (&Phase::Ready, None));
    assert_eq!(on(tmp.path()).reservations, []);
}

/// Lost, but of another user or for another reason: it is somebody else's.
#[test]
fn a_lost_reservation_of_somebody_else_is_left_alone() {
    for (who, why) in [
        ("alice@laptop", WHY),
        (&client::default_who(), "board test"),
    ] {
        let tmp = tempfile::tempdir().unwrap();
        let _server = serve(tmp.path(), "");
        let mut gone = other_client(tmp.path());
        gone.reserve(&["es-1".into()], who, why, true, None)
            .unwrap();
        drop(gone);
        until_lost(tmp.path());
        let (_w, m) = connect(tmp.path());
        let by = Some((who.to_owned(), why.to_owned()));
        assert_eq!(m.taken().map(|t| t.by.clone()), Some(by));
        assert!(reservation_on(tmp.path()).lost);
    }
}

/// A second viewer of the same user that still runs keeps its capture.
#[test]
fn two_viewers_of_one_user_do_not_take_each_others_capture() {
    let tmp = tempfile::tempdir().unwrap();
    let _server = serve(tmp.path(), "cap0=speed:1");
    let (w, mut m) = connect(tmp.path());
    start(&w, &mut m);

    let (w2, mut m2) = connect(tmp.path());
    assert_eq!(m2.phase, Phase::Ready);
    let text = format!("es-1 is in use by {}: {WHY}.", client::default_who());
    assert_eq!(m2.taken().map(words::taken), Some(text));
    m2.set_table(ChosenTable::here(&data("tx_100.table.bin")));
    assert_eq!((m2.start(), m2.stop()), (None, None));
    assert_eq!(m2.frames, BTreeMap::new(), "no counts of it");
    look(&w2, &mut m2);
    assert!(m2.taken().is_some());

    let frames = m.frames["cap0"];
    until(&w, &mut m, |m| m.frames["cap0"] > frames);
    w.send(m.stop().unwrap());
    until_ended(&w, &mut m);
    assert!(m.take_opened().is_some(), "{:?}", m.address_lines);
    // free without a new Connect, and the table is still chosen
    look(&w2, &mut m2);
    assert_eq!(m2.taken(), None);
    start(&w2, &mut m2);
}

/// A capture without a reservation: nobody is named.
#[test]
fn a_capture_of_another_program_is_neither_shown_nor_stopped() {
    let tmp = tempfile::tempdir().unwrap();
    let _server = serve(tmp.path(), "cap0=idle");
    let mut other = other_client(tmp.path());
    let capture = other.start(start_command(), None).unwrap();
    let (w, mut m) = connect(tmp.path());
    assert_eq!(m.phase, Phase::Ready);
    let text = "es-1 is being captured by another program.";
    assert_eq!(m.taken().map(words::taken).as_deref(), Some(text));
    assert_eq!(m.back().own, None);
    disconnect(&w, &mut m);
    assert_eq!(texts(&m), [""; 0]);
    assert_eq!(capture_on(tmp.path()), capture, "it runs on");
}

/// Somebody was faster between the look and Start: the refusal says who, and so does the line under
/// the End System.
#[test]
fn a_start_after_somebody_faster_says_who_it_is() {
    let text = "es-1 is in use by alice@laptop: board test.";
    for reserves in [true, false] {
        let tmp = tempfile::tempdir().unwrap();
        let _server = serve(tmp.path(), "cap0=idle");
        let (w, mut m) = connect(tmp.path());
        m.set_table(ChosenTable::here(&data("tx_100.table.bin")));
        let mut other = other_client(tmp.path());
        let text = if reserves {
            let end_systems = ["es-1".to_owned()];
            let held = other.reserve(&end_systems, "alice@laptop", "board test", false, None);
            held.unwrap();
            text
        } else {
            other.start(start_command(), None).unwrap();
            "es-1 is being captured by another program."
        };
        w.send(m.start().unwrap());
        until(&w, &mut m, |m| m.phase != Phase::Starting);
        assert_eq!(m.phase, Phase::Ready);
        assert_eq!(m.refusal, error("The capture was not started."));
        assert_eq!(m.taken().map(words::taken).as_deref(), Some(text));
        assert_eq!(m.back().own, None);
        assert_eq!(on(tmp.path()).reservations.len(), usize::from(reserves));
    }
}

/// The viewer quits: the connection is closed at once, and the capture has its minute.
#[test]
fn the_end_of_the_viewer_neither_stops_nor_releases_the_capture() {
    let tmp = tempfile::tempdir().unwrap();
    let _server = serve(tmp.path(), "cap0=idle");
    let (w, mut m) = connect(tmp.path());
    start(&w, &mut m);
    let capture = capture_on(tmp.path());
    let mut d = Dialog::new();
    (d.m, d.worker) = (m, Some(w));
    // for an answer it would wait longer than any machine needs for this
    d.quit_wait = 3 * LIMIT;
    let t0 = Instant::now();
    drop(d);
    let took = t0.elapsed();
    assert!(took < LIMIT, "{took:?}");
    until_lost(tmp.path());
    assert_eq!(capture_on(tmp.path()), capture);
}
