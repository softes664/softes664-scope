// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! A Start that was refused because of a port: its lines under the button and the grey button, as
//! long as the choice holds that port.

use egui_kittest::Harness;
use egui_kittest::kittest::Queryable as _;

use super::dialog::{SMALL, WINDOW, colour_of, harness, off, shown_at};
use super::*;
use crate::gui::capture::form::end_button;
use crate::gui::palette as pal;

const REFUSED_A: [&str; 2] = [
    "The capture was not started: the recorder refused Channel A.",
    "Start read failed: open of the clock of the card \"/dev/ptp1\": Permission denied.",
];
const REFUSED_B: [&str; 2] = [
    "The capture was not started: the recorder refused Channel B.",
    "The link is down.",
];
const UNTICK_A: &str = "Untick Channel A, or fix it and connect again.";
const FIX: &str = "Fix it on the capture machine, then connect again.";

/// The form of `es-1` after a Start that `refusal` answered.
fn after(mut m: Machine, refusal: Report) -> Machine {
    m.start().expect("ready to start");
    m.on(refusal);
    assert_eq!(m.phase, Phase::Ready);
    m
}

fn refused_a() -> Machine {
    after(ready(), recorder_refused("eth1", CLOCK_DENIED))
}

/// `lines` stand under the button, which is grey then; without lines it can be pressed.
#[track_caller]
fn assert_under(m: &Machine, lines: &[&str]) {
    assert_eq!(texts_of(&m.under_button()), lines);
    assert_eq!(m.can_start(), lines.is_empty());
    let end = end_button(m).expect("a table is chosen");
    let ground = if lines.is_empty() {
        pal::CAPTURE_START
    } else {
        pal::DIALOG_BUTTON
    };
    assert_eq!((end.ground, end.enabled), (ground, lines.is_empty()));
}

#[test]
fn the_lines_and_the_grey_button_follow_the_ticks() {
    let mut m = refused_a();
    let untick = [REFUSED_A[0], REFUSED_A[1], UNTICK_A];
    let fix = [REFUSED_A[0], REFUSED_A[1], FIX];
    assert_under(&m, &untick);
    let tones: Vec<Tone> = m.under_button().iter().map(|l| l.tone).collect();
    assert_eq!(tones, [Tone::Error, Tone::Note, Tone::Good]);
    assert_eq!(m.start(), None);
    assert!(m.address_lines.is_empty() && m.channel_lines.is_empty());

    m.toggle(Network::A);
    assert_under(&m, &[]);
    m.toggle(Network::A);
    assert_under(&m, &untick);
    // nothing else is ticked: there is nothing to untick
    m.toggle(Network::B);
    assert_under(&m, &fix);
    m.toggle(Network::B);
    assert_under(&m, &untick);
}

#[test]
fn another_end_system_does_not_have_the_refused_port() {
    let mut m = refused_a();
    m.choose_end_system("es-2");
    choose_table(&mut m, "new.bin", Ok(good_table(100)));
    assert_under(&m, &[]);
    m.choose_end_system("es-1");
    choose_table(&mut m, "new.bin", Ok(good_table(100)));
    assert_under(&m, &[REFUSED_A[0], REFUSED_A[1], UNTICK_A]);
}

#[test]
fn another_table_and_news_of_the_links_change_nothing() {
    let mut m = refused_a();
    let lines = [REFUSED_A[0], REFUSED_A[1], UNTICK_A];
    choose_table(&mut m, "old.bin", Ok(good_table(10)));
    assert_under(&m, &lines);
    m.set_table(ChosenTable::here(&data("tx_100.table.bin")));
    assert_under(&m, &lines);
    m.on(Report::Links {
        ports: ports(),
        taken: Vec::new(),
    });
    assert_under(&m, &lines);
}

#[test]
fn a_new_connect_forgets_the_refusal() {
    let mut m = refused_a();
    assert!(m.disconnect());
    assert_eq!(m.under_button(), []);
    m.connect().unwrap();
    answer(&mut m, nothing());
    choose_table(&mut m, "new.bin", Ok(good_table(100)));
    assert!(m.channels().iter().all(|c| c.ticked));
    assert_under(&m, &[]);
}

/// Channel A refused, then B alone as well: with both ticked both are named, and nothing is left to
/// untick. With one of them ticked, that one.
#[test]
fn both_channels_can_be_refused() {
    let mut m = refused_a();
    m.toggle(Network::A);
    let mut m = after(m, recorder_refused("eth2", "the link is down"));
    assert_under(&m, &[REFUSED_B[0], REFUSED_B[1], FIX]);
    m.toggle(Network::A);
    assert_under(
        &m,
        &[REFUSED_A[0], REFUSED_A[1], REFUSED_B[0], REFUSED_B[1], FIX],
    );
    m.toggle(Network::B);
    assert_under(&m, &[REFUSED_A[0], REFUSED_A[1], FIX]);
}

/// The recorder has not refused a card that is not there: words of its own.
#[test]
fn a_port_that_is_gone_is_said_to_be_missing() {
    let mut m = after(ready(), port_gone("eth2"));
    let lines = [
        "The capture was not started: the network card of Channel B is missing.",
        "Port eth2 is not present on the host.",
    ];
    let untick = "Untick Channel B, or fix it and connect again.";
    assert_under(&m, &[lines[0], lines[1], untick]);
    m.toggle(Network::B);
    assert_under(&m, &[]);
}

/// A card that was not put back after the refusal is told as after a capture, in lines of its own before
/// what to do; the cause is the recorder's alone.
#[test]
fn a_card_left_by_a_refused_start_has_its_own_lines() {
    let card = "port eth2: its former setting is not back: Input/output error (os error 5)";
    let mut refusal = recorder_refused("eth1", CLOCK_DENIED);
    if let Report::PortRefused(refused) = &mut refusal {
        refused.cards = crate::gui::capture::words::card_left(card);
    }
    let m = after(ready(), refusal);
    let left = [
        "The capture machine could not restore network card eth2.",
        "Input/output error.",
    ];
    assert_under(
        &m,
        &[REFUSED_A[0], REFUSED_A[1], left[0], left[1], UNTICK_A],
    );
}

/// An error without a port leaves the button lit, and its line goes with the next try, as ever. It
/// makes way for the refusal of a port that is ticked again.
#[test]
fn an_error_without_a_port_leaves_the_button_lit() {
    let mut m = refused_a();
    m.toggle(Network::A);
    let mut m = after(m, Report::Refused(error("A disk is full.")));
    assert_eq!(texts_of(&m.under_button()), ["A disk is full."]);
    assert!(m.can_start());
    assert_eq!(end_button(&m).unwrap().ground, pal::CAPTURE_START);
    m.toggle(Network::A);
    assert_under(&m, &[REFUSED_A[0], REFUSED_A[1], UNTICK_A]);
    m.toggle(Network::A);
    m.start().unwrap();
    assert_eq!(m.under_button(), []);
}

/// The whole of `h`, inside its window: the button below the title, each of `lines` under the one
/// before.
#[track_caller]
fn assert_in_reach(h: &Harness<'_, Dialog>, size: egui::Vec2, lines: &[&str]) {
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, size);
    let button = h.get_by_label("Start capture").rect();
    let title = h.get_by_label("Close").rect();
    assert!(title.bottom() < button.top(), "{size:?}: {button:?}");
    let mut above = button.bottom();
    for part in lines {
        let rect = h.get_by_label_contains(part).rect();
        assert!(above < rect.top(), "{size:?}: {part}");
        assert!(screen.contains_rect(rect), "{size:?}: {part} {rect:?}");
        let across = rect.left() >= button.left() - 0.5 && rect.right() <= button.right() + 0.5;
        assert!(across, "{size:?}: {part} {rect:?} beside {button:?}");
        above = rect.bottom();
    }
}

/// A cause of any length, of one port or of both, leaves the button and the last line in view.
#[test]
fn a_long_cause_stays_inside_the_window() {
    let words = "the setting of the card could not be read back ".repeat(30);
    let one_word = "capture-workstation-".repeat(60);
    for cause in [words, one_word] {
        for size in [WINDOW, SMALL] {
            let long = &cause[1..20];
            let m = after(ready(), recorder_refused("eth1", &cause));
            let mut h = shown_at(m, size);
            assert!(off(&h, "Start capture"));
            assert_in_reach(&h, size, &[REFUSED_A[0], long, UNTICK_A]);

            let m = &mut h.state_mut().m;
            m.toggle(Network::A);
            let mut both = after(m.clone(), recorder_refused("eth2", "the link is down"));
            both.toggle(Network::A);
            let h = shown_at(both, size);
            let lines = [REFUSED_A[0], long, REFUSED_B[0], REFUSED_B[1], FIX];
            assert_in_reach(&h, size, &lines);
        }
    }
}

/// Orange, grey and the colour of a text, as accepted.
#[test]
fn the_lines_have_their_colours() {
    let temp = tempfile::tempdir().unwrap();
    for (state, last) in [("error-recorder", UNTICK_A), ("error-recorder-only", FIX)] {
        let h = harness(states::dialog(state, temp.path()), WINDOW);
        assert_in_reach(&h, WINDOW, &[REFUSED_A[0], REFUSED_A[1], last]);
        for (text, colour) in [
            (REFUSED_A[0], pal::TEXT_ERROR),
            (REFUSED_A[1], pal::DIALOG_WEAK),
            (last, pal::DIALOG_TEXT),
        ] {
            assert_eq!(colour_of(&h, text), Some(colour), "{state}: {text}");
        }
    }
}
