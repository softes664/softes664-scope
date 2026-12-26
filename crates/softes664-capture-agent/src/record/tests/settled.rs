// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! What happens while the link settles is not in the recording: a frame that the card gives no
//! stamp, as an I340 can do with the first after its link came up, and damage. Of the window itself
//! nothing is forgiven.

use super::*;
use crate::sim::FILTER_ALL;

/// A host whose link comes at `up_ns`.
fn link_at(up_ns: u64) -> Host {
    let mut host = Host::new();
    (host.card.link, host.card.link_speed, host.card.carrier) = (false, 0, false);
    host.at(up_ns, Event::LinkUp);
    host
}

/// Lets `frame` arrive at `at_ns` without a stamp of the card.
fn unstamped(host: &mut Host, at_ns: u64, frame: Vec<u8>) {
    host.at(at_ns, Event::StampFilter(0));
    host.at(at_ns, Event::Frame(frame));
    host.at(at_ns, Event::StampFilter(FILTER_ALL));
}

/// Verifies: TOR-CAPAG-016 (holds), TOR-CAPAG-022 (holds), TOR-CAPAG-024 (holds)
#[test]
fn a_frame_without_a_stamp_before_the_window_does_not_abort() {
    let up = 1400 * MS;
    let mut host = link_at(up);
    unstamped(&mut host, up + 20 * MS, k1(0));
    send(&mut host, up + 21 * MS, MS, &k1s(1..100));
    let begin = up + S + 50 * MS;
    send(&mut host, begin, MS, &k1s(100..210));
    host.at(begin + 3 * S, Event::Stop);
    let capture = record(host).recorded();
    capture.assert_frames(&k1s(100..210));
    capture.assert_totals(0, 0, NO_LOSS);
}

/// Verifies: TOR-CAPAG-016 (fails), TOR-CAPAG-024 (holds)
#[test]
fn the_first_frame_of_the_window_without_a_stamp_aborts() {
    let up = 1400 * MS;
    let mut host = link_at(up);
    let begin = up + S + 50 * MS;
    unstamped(&mut host, begin, k1(0));
    send(&mut host, begin + MS, MS, &k1s(1..210));
    host.at(begin + 3 * S, Event::Stop);
    let run = record(host);
    assert!(run.ended_before_the_stop());
    let capture = run.aborted(&["frame 1 has no time stamp", "adapter"]);
    assert_eq!(capture.packets, []);
}

/// The card shows the damage of the link coming up a little later, still in the wait.
///
/// Verifies: TOR-CAPAG-020 (holds), TOR-CAPAG-024 (holds), TOR-CAPAG-028 (holds)
#[test]
fn damage_before_the_window_is_not_counted() {
    let up = 1400 * MS;
    for (in_window, card_drops) in [(false, 0), (true, 3)] {
        let mut host = link_at(up);
        let missed = Counts {
            missed: 3,
            ..Counts::default()
        };
        host.at(up + 900 * MS, Event::Counted(DAMAGE));
        host.at(up + 900 * MS, Event::Counted(missed));
        let begin = up + S + 50 * MS;
        if in_window {
            host.at(begin, Event::Counted(missed));
        }
        send(&mut host, begin, MS, &k1s(0..210));
        host.at(begin + 3 * S, Event::Stop);
        let capture = record(host).recorded();
        capture.assert_frames(&k1s(0..210));
        capture.assert_totals(card_drops, 0, NO_LOSS);
    }
}

/// Without a link the recording goes on as ever: whole when the link comes later, else not.
///
/// Verifies: TOR-CAPAG-005 (holds), TOR-CAPAG-005 (fails), TOR-CAPAG-024 (holds)
#[test]
fn a_recording_begins_without_a_link() {
    let up = 5 * S;
    let mut host = link_at(up);
    send(&mut host, up + 20 * MS, MS, &k1s(0..210));
    host.at(up + 3 * S, Event::Stop);
    let capture = record(host).recorded();
    capture.assert_frames(&k1s(0..210));
    capture.assert_totals(0, 0, NO_LOSS);

    let mut host = link_at(9 * S);
    host.at(up, Event::Stop);
    let run = record(host);
    let binds = run.times(|call| *call == Call::Bind);
    assert!((3 * S..3 * S + 50 * MS).contains(&binds[0]), "{binds:?}");
    let capture = run.aborted(&["the carrier is absent at the end read"]);
    assert_eq!(capture.packets, []);
}
