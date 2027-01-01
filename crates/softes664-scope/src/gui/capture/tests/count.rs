// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The line on an own capture without a connection, which counts to its end. The time is handed in.

use std::cell::Cell;
use std::rc::Rc;

use egui_kittest::Harness;
use egui_kittest::kittest::Queryable as _;

use super::dialog::{WINDOW, colour_of, harness};
use super::*;
use crate::gui::capture::own::Known;
use crate::gui::capture::words;
use crate::gui::palette as pal;
use crate::remote::client::Error;
use crate::remote::proto::SILENCE;

const S: Duration = Duration::from_secs(1);
const MS: Duration = Duration::from_millis(1);

const LOST: &str = "The connection was lost.";
const KEEP: &str = "Connect to keep it.";
const OVER: &str = "Capture stopped. Connect to get its file.";

/// A capture of `es-1` whose End System was reserved by a command sent at `t0`; its start is under
/// way.
fn starting(t0: Steady) -> Machine {
    let mut m = ready();
    m.start().unwrap();
    m.on(reserved_at("r-1", t0));
    m
}

/// It runs; no other command was answered.
fn started(t0: Steady) -> Machine {
    let mut m = starting(t0);
    m.on(Report::Started {
        capture: CAPTURE.into(),
    });
    m
}

/// The connection ends without a reason.
fn lose(m: &mut Machine) {
    m.on(Report::Failed(error(LOST)));
}

/// The texts under the address at `now`.
fn at(m: &Machine, now: Steady) -> Vec<String> {
    m.lines(now).into_iter().map(|l| l.text).collect()
}

/// The line of a capture that ran and has `time` left.
fn stops(time: &str) -> String {
    format!("Capture stops in {time}. {KEEP}")
}

#[test]
fn after_a_disconnect_the_line_counts_down_and_then_says_that_it_stopped() {
    let t0 = Steady::now();
    let mut m = started(t0);
    m.on(Report::Heard(t0 + S));
    assert_eq!(m.lines(t0 + S), [], "nothing while it runs");
    assert!(m.disconnect());
    assert_eq!((&m.phase, m.address.as_str()), (&Phase::Idle, ADDRESS));
    // a part of a second is not shown as a whole one
    for (after, time) in [
        (Duration::ZERO, "1:00"),
        (MS, "0:59"),
        (S, "0:59"),
        (8 * S, "0:52"),
        (8 * S + MS, "0:51"),
        (55 * S, "0:05"),
        (59 * S, "0:01"),
    ] {
        let line = Line::strong(stops(time));
        assert_eq!(m.lines(t0 + S + after), [line], "{after:?}");
    }
    for after in [59 * S + MS, 60 * S, 1000 * S] {
        assert_eq!(at(&m, t0 + S + after), [OVER], "{after:?}");
    }
}

#[test]
fn without_a_capture_nothing_counts() {
    let now = Steady::now();
    let mut m = ready();
    m.on(Report::Heard(now));
    assert!(m.disconnect());
    assert_eq!((m.lines(now), m.next_count(now)), (Vec::new(), None));
    // the reservation had no answer
    let mut m = ready();
    m.start().unwrap();
    assert!(!m.disconnect(), "not while starting");
    lose(&mut m);
    assert_eq!(at(&m, now), [LOST]);
}

/// The line stands between the loss and the technical reason, if there is one.
#[test]
fn a_lost_connection_is_said_before_the_line_and_its_reason_after_it() {
    let t0 = Steady::now();
    let closed = |said: &str| Error::Closed {
        address: ADDRESS.into(),
        said: said.into(),
    };
    let mut m = started(t0);
    m.on(Report::Failed(words::lost(&closed("Broken pipe"))));
    let lines = [
        Line::error(LOST),
        Line::strong(stops("0:50")),
        Line::note("Broken pipe."),
    ];
    assert_eq!(m.lines(t0 + 10 * S), lines);

    let mut m = started(t0);
    m.on(Report::Failed(words::lost(&closed(""))));
    assert_eq!(at(&m, t0 + 10 * S), [LOST, &stops("0:50")]);
    // the thread ended without a word
    let mut m = started(t0);
    m.worker_gone();
    assert_eq!(at(&m, t0 + 10 * S), [LOST, &stops("0:50")]);
}

/// Behind a card that was not put back, whose own cause comes first, the line still stands between
/// the file that was not copied and why it was not.
#[test]
fn the_line_stands_with_the_file_and_not_with_the_card() {
    let t0 = Steady::now();
    let mut m = started(t0);
    let card = vec![Line::error("A card."), Line::note("Its cause.")];
    let e = Error::Io("broken pipe".into());
    m.on(Report::Failed(words::not_copied(&e, card, true)));
    let lines = [
        "A card.",
        "Its cause.",
        "The file was not copied.",
        &stops("0:50"),
        "broken pipe.",
    ];
    assert_eq!(at(&m, t0 + 10 * S), lines);
}

/// The time counts from the last answered command, not from when the loss was seen.
#[test]
fn a_loss_seen_late_leaves_less_time() {
    let t0 = Steady::now();
    let mut m = started(t0);
    m.on(Report::Heard(t0 + 5 * S));
    let seen = t0 + 40 * S;
    lose(&mut m);
    assert_eq!(at(&m, seen), [LOST, &stops("0:25")]);
    // so late that the minute is over
    assert_eq!(at(&m, t0 + 90 * S), [LOST, OVER]);
}

#[test]
fn without_an_answer_to_start_or_stop_the_line_says_what_is_known() {
    let t0 = Steady::now();
    let mut m = starting(t0);
    lose(&mut m);
    let told = |known, left| words::away(known, left, words::Connect::Here);
    let (start, stop) = (Known::StartAsked, Known::StopAsked);
    assert_eq!(at(&m, t0 + 8 * S), [LOST, &told(start, Some(52 * S))]);
    assert_eq!(at(&m, t0 + 60 * S), [LOST, &told(start, None)]);

    let mut m = started(t0);
    m.stop().unwrap();
    lose(&mut m);
    assert_eq!(at(&m, t0 + 8 * S), [LOST, &told(stop, Some(52 * S))]);
    assert_eq!(at(&m, t0 + 60 * S), [LOST, &told(stop, None)]);

    // a refused Stop had its answer
    let mut m = started(t0);
    m.stop().unwrap();
    m.on(Report::StopRefused(error("no")));
    lose(&mut m);
    assert_eq!(at(&m, t0 + 8 * S), [LOST, &stops("0:52")]);
}

/// In time the capture is taken up; the next loss counts from its own last command.
#[test]
fn a_connect_before_zero_takes_the_capture_up() {
    let t0 = Steady::now();
    let mut m = started(t0);
    m.disconnect();
    m.connect().unwrap();
    let connecting = at(&m, t0 + 20 * S);
    assert_eq!(connecting, ["Capture stops in 0:40."], "no word on Connect");
    assert_eq!(at(&m, t0 + 70 * S), ["Capture stopped."], "too late");
    m.on(Report::Heard(t0 + 21 * S));
    answer(&mut m, found_at(running(30_000, 7, &[]), t0 + 22 * S));
    assert!(matches!(m.phase, Phase::Running { .. }));
    let now = t0 + 22 * S;
    assert_eq!((m.lines(now), m.next_count(now)), (Vec::new(), None));
    m.disconnect();
    assert_eq!(at(&m, now + S), [stops("0:59")]);
}

/// The line stays and goes on beside the reason, whatever the agent has said by then.
#[test]
fn a_failed_connect_does_not_stop_the_count() {
    let t0 = Steady::now();
    let failed = |news: Vec<Report>| {
        let mut m = started(t0);
        m.disconnect();
        m.connect().unwrap();
        for r in news {
            m.on(r);
        }
        m.on(Report::Failed(vec![
            Line::error("Cannot connect."),
            Line::note("ssh ended."),
        ]));
        at(&m, t0 + 20 * S)
    };
    let with = |line: &str| ["Cannot connect.", line, "ssh ended."].map(str::to_owned);
    assert_eq!(failed(Vec::new()), with(&stops("0:40")));
    // taken up, then lost again
    let taken_up = vec![Report::Heard(t0 + 15 * S)];
    assert_eq!(failed(taken_up), with(&stops("0:55")));
    // the agent holds it no more, whatever the time says
    assert_eq!(failed(vec![Report::Ended]), with(OVER));

    // cancelled: the line alone
    let mut m = started(t0);
    m.disconnect();
    m.connect().unwrap();
    m.on(Report::Failed(Vec::new()));
    assert_eq!(at(&m, t0 + 20 * S), [stops("0:40")]);
}

/// Each address has its own capture; for another one the line says where to connect.
#[test]
fn another_address_in_the_field_does_not_mislead() {
    let t0 = Steady::now();
    let now = t0 + 8 * S;
    let mut m = started(t0);
    m.disconnect();
    let there = format!("Capture stops in 0:52. Connect to {ADDRESS} to keep it.");
    for address in ["ssh://user@host", ""] {
        m.address = address.into();
        assert_eq!(at(&m, now), [there.as_str()], "{address:?}");
    }
    m.address = "ssh:/".into();
    let wrong = m.address_error().unwrap();
    assert_eq!(at(&m, now), [wrong, there]);
    m.address = "ssh://user@host".into();
    m.connect().unwrap();
    assert_eq!(at(&m, now), [""; 0], "that machine has none");
    answer(&mut m, nothing());
    m.disconnect();
    assert_eq!(at(&m, now), [""; 0]);
    m.address = ADDRESS.into();
    assert_eq!(at(&m, now), [stops("0:52")]);
}

/// Just after each whole second, and only while the line counts.
#[test]
fn the_next_count_comes_with_the_next_second() {
    let t0 = Steady::now();
    let mut m = started(t0);
    assert_eq!(m.next_count(t0), None, "connected");
    m.disconnect();
    assert_eq!(m.next_count(t0), Some(MS), "a whole second still shows");
    assert_eq!(m.next_count(t0 + MS), Some(S));
    assert_eq!(m.next_count(t0 + 8 * S + 300 * MS), Some(701 * MS));
    assert_eq!(m.next_count(t0 + 59 * S), Some(MS));
    assert_eq!(m.next_count(t0 + 59 * S + MS), None, "over");
    m.address = "ssh://user@host".into();
    assert_eq!(m.next_count(t0), Some(MS), "with another address, too");
    // its end is known: nothing counts, although the minute is not over
    m.on(Report::Ended);
    assert_eq!(m.next_count(t0), None);
}

// --- drawn ---

/// The window with a capture that lost its connection, and the clock it is drawn by.
fn drawn(t0: Steady) -> (Harness<'static, Dialog>, Rc<Cell<Steady>>) {
    let clock = Rc::new(Cell::new(t0));
    let mut d = Dialog::new();
    d.m = started(t0);
    assert!(d.m.disconnect());
    let time = Rc::clone(&clock);
    d.clock = Box::new(move || time.get());
    d.show_window();
    (harness(d, WINDOW), clock)
}

/// When the last pass asks to be drawn again.
fn again(h: &Harness<'_, Dialog>) -> Duration {
    let root = &h.output().viewport_output[&egui::ViewportId::ROOT];
    root.repaint_delay
}

#[test]
fn the_window_draws_itself_again_only_while_the_line_counts() {
    let t0 = Steady::now();
    let (mut h, clock) = drawn(t0);
    for (after, time) in [(7600 * MS, "0:52"), (8600 * MS, "0:51")] {
        clock.set(t0 + after);
        h.run_steps(3);
        assert!(h.query_by_label(&stops(time)).is_some(), "{time}");
        // egui wakes up to a pass earlier
        let wait = again(&h);
        assert!(wait > 350 * MS && wait <= 401 * MS, "{time}: {wait:?}");
    }
    clock.set(t0 + SILENCE);
    h.run_steps(3);
    assert!(h.query_by_label(OVER).is_some());
    assert_eq!(again(&h), Duration::MAX, "over");

    // hidden it does not draw for the line, and shown again it has the time of that moment
    clock.set(t0 + 10 * S);
    h.state_mut().open = false;
    h.run_steps(3);
    assert_eq!(again(&h), Duration::MAX, "hidden");
    clock.set(t0 + 30 * S);
    h.state_mut().show_window();
    h.run_steps(3);
    assert!(h.query_by_label(&stops("0:30")).is_some());
}

/// The line is the largest text under the address, orange and on one row.
#[test]
fn the_line_stands_out() {
    let temp = tempfile::tempdir().unwrap();
    for name in ["goes-on", "goes-on-over", "start-lost", "stop-lost"] {
        let h = harness(states::dialog(name, temp.path()), WINDOW);
        let d = h.state();
        let lines = d.m.lines((d.clock)());
        let line = lines.iter().find(|l| l.tone == Tone::Strong).unwrap();
        assert_eq!(colour_of(&h, &line.text), Some(pal::TEXT_ERROR));
        let height = h.get_by_label(&line.text).rect().height();
        assert!((20.0..22.0).contains(&height), "{name}: {height}");
    }
}
