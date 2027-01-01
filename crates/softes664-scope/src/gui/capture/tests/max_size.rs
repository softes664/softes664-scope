// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The maximum size of a capture: the field, the row of a running capture, and what is said of a
//! capture that the agent stopped there, whichever way the dialog learns of it.

use std::num::NonZeroU32;

use egui_kittest::kittest::Queryable as _;
use scope_core::model::Net;
use scope_file::capture::Note;

use super::dialog::{WINDOW, harness};
use super::live::here;
use super::worker::*;
use crate::gui::capture::form::{size_hint, size_text};
use crate::gui::capture::words;
use crate::test_data;

use super::*;

/// What the dialog says of a capture that ended at 2000 MB.
const REACHED: &str = "Capture stopped: it reached the size limit set for it, 2000 MB.";
/// What it says of the next one.
const MORE: &str = "To record more, set a larger maximum size under More options.";

/// `finished`, whose capture reached 2000 MB.
fn full(finished: Finished) -> Finished {
    Finished {
        reached_max_mb: Some(2000),
        ..finished
    }
}

#[test]
fn the_start_carries_the_maximum_size() {
    for (typed, max_mb) in [("", None), ("0", None), ("500", NonZeroU32::new(500))] {
        let mut m = ready();
        m.max_size = typed.into();
        assert_eq!(start_job(&mut m).start.max_mb, max_mb, "{typed:?}");
        assert_eq!(m.max_size, typed, "kept for the next capture");
    }
}

#[test]
fn the_field_takes_at_most_seven_digits() {
    let temp = tempfile::tempdir().unwrap();
    let mut h = harness(states::dialog("more-options", temp.path()), WINDOW);
    let help = "The capture stops by itself at this size.";
    assert!(h.query_by_label(help).is_some());
    for (typed, kept) in [
        ("2 GB", "2"),
        ("-1.5", "15"),
        ("12345678", "1234567"),
        ("\u{0665}", ""),
    ] {
        h.state_mut().m.max_size = typed.into();
        h.run_steps(2);
        assert_eq!(h.state().m.max_size, kept, "{typed:?}");
    }
}

/// Connected to a capture machine whose maximum is `max_capture_mb`.
fn connected_to(m: &mut Machine, max_capture_mb: u32) {
    m.on(Report::Connected {
        ports: ports(),
        taken: Vec::new(),
        max_capture_mb,
        found: nothing(),
    });
}

/// The number is that of the capture machine connected now, and it is never typed into the field.
#[test]
fn the_empty_field_names_the_maximum_of_the_capture_machine() {
    let mut m = connecting();
    assert_eq!(size_hint(&m), "set by the capture machine", "no status yet");
    connected_to(&mut m, 2000);
    assert_eq!(size_hint(&m), "2000, set by the capture machine");
    m.choose_end_system("es-1");
    choose_table(&mut m, "new.bin", Ok(good_table(100)));
    assert_eq!(start_job(&mut m.clone()).start.max_mb, None);

    assert!(m.disconnect());
    m.address = "unix:///run/other.sock".into();
    m.connect().unwrap();
    assert_eq!(size_hint(&m), "set by the capture machine", "another one");
    connected_to(&mut m, 500);
    assert_eq!(size_hint(&m), "500, set by the capture machine");
    assert_eq!(m.max_size, "");
}

#[test]
fn the_row_of_a_running_capture_has_its_maximum() {
    let status = || {
        Report::Status(Running {
            size: 1_200_000_000,
            ..running(65_000, 500, &[])
        })
    };
    let mut m = ready();
    m.start().unwrap();
    begun(&mut m);
    assert_eq!(size_text(&m), "0 B", "no status yet");
    m.on(status());
    assert_eq!(size_text(&m), "1.2 GB of 2.0 GB");

    // the next capture may have another one
    m.on(Report::Failed(Vec::new()));
    m.connect().unwrap();
    answer(&mut m, nothing());
    m.start().unwrap();
    begun(&mut m);
    assert_eq!(size_text(&m), "0 B");
}

/// Nobody presses Stop: the agent ends the capture at the size typed, and its files come. That is no fault,
/// so its line has the normal colour, and the advice after it the weak one.
#[test]
fn a_capture_that_reaches_its_maximum_size_comes_by_itself() {
    let tmp = tempfile::tempdir().unwrap();
    let _server = serve(tmp.path(), "cap0=loop");
    let (w, mut m) = connect(tmp.path());
    m.max_size = "1".into();
    start(&w, &mut m);
    until_ended(&w, &mut m);
    let reached = "Capture stopped: it reached the size limit set for it, 1 MB.";
    let lines = [
        Line::good(reached),
        Line::note(MORE),
        Line::good(words::SAVED),
    ];
    assert_eq!(
        (&m.phase, &m.lines(Steady::now())[..]),
        (&Phase::Idle, &lines[..])
    );
    assert!(m.untold, "a hidden window opens");
    let recording = m.take_opened().expect("the recording");
    assert!(fs::metadata(&recording).unwrap().len() >= 1_000_000);
    assert_eq!(here(tmp.path()), WHOLE);
    let status = other_client(tmp.path()).status(None).unwrap();
    assert!(status.captures.is_empty(), "{:?}", status.captures);
    assert!(status.reservations.is_empty(), "{:?}", status.reservations);
}

/// The reservation is held and no capture runs, one whose name is not known here: when the last one of
/// the End System ended at its maximum size, it may be that one.
#[test]
fn a_capture_without_a_name_may_have_reached_its_maximum_size() {
    let elsewhere = Finished {
        end_system: "es-2".into(),
        ..full(done(4))
    };
    for (last, said) in [
        (Some(full(done(4))), words::may_be_recorded()),
        (Some(done(4)), Vec::new()),
        (Some(elsewhere), Vec::new()),
        (None, Vec::new()),
    ] {
        // a Start that had no answer
        let tmp = tempfile::tempdir().unwrap();
        let ended = |lost| status_of(Vec::new(), last.clone(), vec![dialogs_reservation(lost)]);
        let first = [greeting(None), vec![held("reserve")]].concat();
        let second = coming_back(held("resume"), vec![ended(false), released()]);
        let peer = scripted_each(tmp.path(), vec![first, second]);
        let (w, mut m) = connect(tmp.path());
        m.set_table(ChosenTable::here(&data("tx_100.table.bin")));
        w.send(m.start().unwrap());
        until_ended(&w, &mut m);
        let w = again(tmp.path(), &mut m);
        assert_eq!((&m.phase, &m.address_lines), (&Phase::Ready, &said));
        assert_eq!(m.back().own, None);
        disconnect(&w, &mut m);
        assert_eq!(peer.join().unwrap()[1].last().unwrap(), "release");

        // the reservation of a former run of the viewer
        let tmp = tempfile::tempdir().unwrap();
        let end = vec![ended(true), held("resume"), released()];
        let peer = scripted_each(tmp.path(), vec![[lists(), end].concat()]);
        let (w, mut m) = connect(tmp.path());
        assert_eq!((&m.phase, &m.address_lines), (&Phase::Ready, &said));
        disconnect(&w, &mut m);
        assert_eq!(peer.join().unwrap()[0].last().unwrap(), "release");
    }
}

/// A session that ends with `end` after the start of a capture, and then the Connects `then`; gives what is
/// said in the end.
fn told_after(end: Script, then: Vec<Script>) -> Vec<String> {
    let tmp = tempfile::tempdir().unwrap();
    let connects = then.len();
    let first = [greeting(None), started(), end].concat();
    let peer = scripted_each(tmp.path(), [vec![first], then].concat());
    let (w, mut m) = connect(tmp.path());
    start(&w, &mut m);
    until_ended(&w, &mut m);
    for _ in 0..connects {
        let w = again(tmp.path(), &mut m);
        if m.phase == Phase::Ready {
            disconnect_keeping_the_lines(&w, &mut m);
        } else {
            until_ended(&w, &mut m);
        }
    }
    peer.join().unwrap();
    told(&m)
}

/// The connection ends; what stands under the address stays there.
fn disconnect_keeping_the_lines(w: &Worker, m: &mut Machine) {
    let lines = m.address_lines.clone();
    disconnect(w, m);
    m.address_lines = lines;
}

#[test]
fn a_failed_copy_tells_of_the_maximum_size_too() {
    let damaged = copying(sent(b"file", "0".repeat(64)));
    let end = vec![status(None, Some(full(done(4)))), released()];
    let lines = told_after([end, damaged].concat(), Vec::new());
    let expected = [
        REACHED,
        MORE,
        "The file was not copied.",
        "Capture stopped. Connect to get its file.",
        "It arrived damaged.",
    ];
    assert_eq!(lines, expected);
}

/// It is no fault, so it stands before what is one: the port that failed, then the card.
#[test]
fn the_maximum_size_comes_before_the_faults() {
    let last = full(Finished {
        failed: [("cap0".to_owned(), "a cause".to_owned())].into(),
        drops: [("cap0".to_owned(), None)].into(),
        cards: Some("a card".into()),
        ..done(4)
    });
    let end = vec![status(None, Some(last)), released()];
    let lines = told_after([end, fetched()].concat(), Vec::new());
    let expected = [
        REACHED,
        MORE,
        "Channel A stopped recording early: later frames are missing.",
        "A cause.",
        words::CARD_LEFT,
        "a card.",
        words::SAVED,
    ];
    assert_eq!(lines, expected);
}

#[test]
fn a_capture_without_a_recording_away_tells_of_the_maximum_size_too() {
    let last = full(nothing_recorded());
    let second = coming_back(over(), vec![status(None, Some(last))]);
    let lines = told_after(Vec::new(), vec![second]);
    let expected = [&[words::ENDED_AWAY, REACHED, MORE], &NOT_RECORDED[..]].concat();
    assert_eq!(lines, expected);
}

/// The agent was started again and no longer knows how the capture ended; its note does.
#[test]
fn the_note_tells_of_the_maximum_size_when_the_agent_has_no_result() {
    let note = test_data::note(&[(Net::A, "cap0")]);
    let mut note: Note = serde_json::from_slice(&note).unwrap();
    note.reached_max_mb = Some(2000);
    let note = serde_json::to_vec(&note).unwrap();
    let mut copies = fetched();
    copies[0] = whole(&note);
    let found = vec![status(None, None), files(&[RECORDING])];
    let second = coming_back(over(), [found, copies].concat());
    let lines = told_after(Vec::new(), vec![second]);
    assert_eq!(lines, [REACHED, MORE, words::SAVED]);
}
