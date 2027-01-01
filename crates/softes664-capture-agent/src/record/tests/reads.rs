// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! Reads that give no answer or a wrong one, each alone, in the window and at the end: every one
//! aborts, since the file would claim a number that nobody knows (TOR-CAPAG-021).

use super::*;
use crate::ends::Abort;
use crate::sim::{Part, Trouble};

/// The stop request of these recordings.
const STOP: u64 = READY + 2 * S;

/// A host without any frame, stopped at [`STOP`].
fn quiet() -> Host {
    let mut host = Host::new();
    host.at(STOP, Event::Stop);
    host
}

/// The recording of K1 on `host` with `change` made in the window or, `at_end`, after the last
/// pass.
fn changed(mut host: Host, change: Change, at_end: bool) -> Run {
    send(&mut host, READY, MS, &k1s(0..210));
    host.at(STOP, Event::Stop);
    let at = if at_end { STOP + 500 * MS } else { READY + S };
    host.at(at, Event::Change(change));
    let run = record(host);
    assert_eq!(run.ended_before_the_stop(), !at_end);
    run
}

/// Asserts that `run` ended for a read, its line naming `word`, with every frame in the file.
fn assert_unread(run: &Run, word: &str) {
    let capture = run.aborted(&["read failed", word]);
    assert!(matches!(run.end, End::Aborted(Abort::Unread(_))));
    capture.assert_frames(&k1s(0..210));
}

/// Verifies: TOR-CAPAG-021 (fails), TOR-CAPAG-027 (fails), TOR-CAPAG-020 (fails)
#[test]
fn a_part_that_cannot_be_read_aborts() {
    let parts: [(Change, &str); 8] = [
        (|host| host.unreadable = Some(Part::LossCount), "LossCount"),
        (|host| host.unreadable = Some(Part::Carrier), "Carrier"),
        (
            |host| host.unreadable = Some(Part::Statistics),
            "Statistics",
        ),
        (|host| host.unreadable = Some(Part::Registers), "Registers"),
        (|host| host.unreadable = Some(Part::Speed), "Speed"),
        (|host| host.unreadable = Some(Part::Clock), "Clock"),
        (|host| host.unreadable = Some(Part::State), "State"),
        // The port has another name now and another port has its own.
        (|host| host.index = 8, "another interface"),
    ];
    for (change, word) in parts {
        for at_end in [false, true] {
            assert_unread(&changed(Host::new(), change, at_end), word);
        }
    }
}

/// Verifies: TOR-CAPAG-021 (fails), TOR-CAPAG-032 (fails)
#[test]
fn the_transmit_timeouts_have_to_be_read_without_the_carrier_too() {
    let mut host = Host::new();
    host.at(READY + S, Event::Cut);
    host.at(
        READY + 1500 * MS,
        Event::Change(|host| host.unreadable = Some(Part::Statistics)),
    );
    host.at(READY + 3 * S, Event::Stop);
    let run = record(host);
    assert!(run.ended_before_the_stop());
    run.aborted(&["read failed", "TxTimeouts", "Statistics"]);
}

/// Verifies: TOR-CAPAG-021 (fails), TOR-CAPAG-019 (fails)
#[test]
fn drops_that_cannot_be_read_abort() {
    // The first read is one of the window when the stop comes late, else the last one.
    for (stop, before) in [(READY + 15 * S, true), (STOP, false)] {
        let mut host = Host::new();
        send(&mut host, READY, MS, &k1s(0..210));
        host.at(stop, Event::Stop);
        host.trouble(Call::Drops, 0, Trouble::Fails);
        let run = record(host);
        assert_eq!(run.ended_before_the_stop(), before);
        assert_unread(&run, "Drops");
    }
}

/// Verifies: TOR-CAPAG-021 (fails)
#[test]
fn a_stop_request_that_cannot_be_looked_for_aborts() {
    let mut host = Host::new();
    let fails: Change = |host| host.trouble(Call::StopRequested, 5, Trouble::Fails);
    host.at(READY, Event::Change(fails));
    host.at(READY + S, Event::Stop);
    let run = record(host);
    assert!(run.ended_before_the_stop());
    run.aborted(&["StopRequested"]);
}

/// Verifies: TOR-CAPAG-021 (fails)
#[test]
fn a_counter_below_its_read_before_aborts() {
    let counters: [(Change, &str); 5] = [
        (|host| host.card.read.missed -= 1, "rx_missed_errors"),
        (|host| host.card.read.errors -= 1, "rx_errors"),
        (|host| host.card.read.rfc -= 1, "RFC"),
        (|host| host.card.read.rjc -= 1, "RJC"),
        (|host| host.card.losses -= 1, "carrier_down_count"),
    ];
    for (change, name) in counters {
        for at_end in [false, true] {
            let mut host = Host::new();
            host.card.losses = 5;
            host.card.read = Counts {
                missed: 5,
                errors: 5,
                rfc: 5,
                rjc: 5,
            };
            let run = changed(host, change, at_end);
            let capture = run.aborted(&[name, "fell from 5 to 4"]);
            capture.assert_frames(&k1s(0..210));
        }
    }
}

/// The loss count is another one for the read of the counters alone: above that of the passes, or
/// below it.
///
/// Verifies: TOR-CAPAG-021 (fails)
#[test]
fn a_loss_count_that_changes_for_the_read_of_the_counters_alone_aborts() {
    let reads = record(quiet()).times(|call| *call == Call::Card);
    let read = *reads.iter().find(|at| **at > READY).unwrap();
    let changes: [(Change, Change, &str); 2] = [
        (
            |host| host.card.losses += 1,
            |host| host.card.losses -= 1,
            "fell from 2 to 1",
        ),
        (
            |host| host.card.losses -= 1,
            |host| host.card.losses += 1,
            "fell from 1 to 0",
        ),
    ];
    for (change, back, word) in changes {
        let mut host = quiet();
        host.at(read + 1, Event::Change(change));
        host.at(read + MS, Event::Change(back));
        let run = record(host);
        assert!(run.ended_before_the_stop());
        run.aborted(&["carrier_down_count", word]);
    }
}

/// The carrier reads present, and the speed is gone already.
///
/// Verifies: TOR-CAPAG-021 (fails), TOR-CAPAG-034 (fails)
#[test]
fn an_end_read_without_the_link_speed_aborts() {
    let run = changed(Host::new(), |host| host.card.link = false, true);
    run.aborted(&["link speed is not known at the end read"]);
}

/// A loss and its return within the end read.
///
/// Verifies: TOR-CAPAG-021 (fails), TOR-CAPAG-034 (fails)
#[test]
fn an_end_read_in_which_the_loss_count_rises_aborts() {
    let end_read = |run: &Run| *run.times(|call| *call == Call::Card).last().unwrap();
    let at = end_read(&record(quiet()));
    let mut host = quiet();
    // The first of its two reads of the link takes 2 us after the call began.
    host.at(at + 5 * US, Event::Change(|host| host.card.losses += 1));
    let run = record(host);
    assert_eq!(end_read(&run), at);
    run.aborted(&["the carrier was lost during the end read"]);
}

/// Verifies: TOR-CAPAG-021 (fails), TOR-CAPAG-035 (fails)
#[test]
fn a_clock_of_the_card_below_0_in_the_window_aborts() {
    let mut host = Host::new();
    host.at(
        READY,
        Event::Change(|host| {
            host.card
                .clock
                .set(-1_000_000 * MS.cast_signed(), host.now_ns);
        }),
    );
    host.at(STOP, Event::Stop);
    let run = record(host);
    assert!(run.ended_before_the_stop());
    run.aborted(&["clock of the card below 0"]);
}

/// Samples of the clock more than 10 us wide are read again; for 500 ms, or 101 times at the end,
/// they abort.
///
/// Verifies: TOR-CAPAG-032 (holds), TOR-CAPAG-032 (fails), TOR-CAPAG-021 (fails)
#[test]
fn wide_samples_of_the_clock_are_read_again_and_then_abort() {
    let wide = |at: u64, set: Change| {
        let mut host = Host::new();
        host.at(at, Event::Change(set));
        host.at(STOP, Event::Stop);
        record(host)
    };
    let all: Change = |host| host.wide_clock_reads = usize::MAX;
    let some: Change = |host| host.wide_clock_reads = 40;

    let run = wide(READY, some);
    run.recorded();
    let reads = run.times(|call| *call == Call::Clock);
    let again = reads
        .iter()
        .filter(|at| (READY..READY + 500 * MS).contains(at));
    assert!(again.count() > 40, "{reads:?}");
    let run = wide(READY, all);
    assert!(run.ended_before_the_stop());
    run.aborted(&["clock of the card could not be read closely"]);
    // 500 ms after the last good read, no more than a pass later.
    let reads = run.times(|call| *call == Call::Clock);
    let good = reads.iter().rfind(|at| **at < READY).unwrap();
    let elapsed = reads.last().unwrap() - good;
    assert!((490 * MS..510 * MS).contains(&elapsed), "{elapsed} ns");

    wide(STOP + 500 * MS, some).recorded();
    let run = wide(STOP + 500 * MS, all);
    run.aborted(&["read failed", "clock of the card"]);
    let after = |at: &&u64| **at > STOP;
    let reads = run.times(|call| *call == Call::Clock);
    assert_eq!(reads.iter().filter(after).count(), 101);
}

/// A kernel that gives all statistics there are, whatever was asked for, and a driver that has more
/// of them from some time on: (a) one, and (b) more than the request has room for. The number
/// is seen in both and nothing of the answer is used. In (b) a real kernel has written behind the
/// request by then, and nothing the recorder can look at afterwards makes that good.
///
/// Verifies: TOR-CAPAG-020 (fails), TOR-CAPAG-021 (fails), TOR-CAPAG-004 (holds)
#[test]
fn more_statistics_than_at_the_start_abort() {
    let more: [(Change, bool); 2] = [
        (|host| host.card.more_statistics = 1, false),
        (|host| host.card.more_statistics = 4_096, true),
    ];
    for (change, overrun) in more {
        let mut host = Host::new();
        host.card.gives_all = true;
        send(&mut host, READY, MS, &k1s(0..100));
        host.at(READY + S, Event::Change(change));
        host.at(READY + 3 * S, Event::Stop);
        let run = record(host);
        assert!(run.ended_before_the_stop());
        let capture = run.aborted(&["statistics", "values instead of 59"]);
        capture.assert_frames(&k1s(0..100));
        assert_eq!(run.host().card.overrun, overrun);
    }
}

/// A driver with more statistics than any known one is refused by their number, before a request
/// with room for them is made.
///
/// Verifies: TOR-CAPAG-020 (fails)
#[test]
fn more_statistics_than_there_is_room_for_at_the_start_are_not_read() {
    let mut host = Host::new();
    host.card.gives_all = true;
    host.card.more_statistics = 4_096;
    host.at(READY, Event::Stop);
    let run = record(host);
    assert_eq!(run.end.status(), 2, "{:?}", run.end);
    assert!(
        run.end.line().unwrap().contains("4155 names"),
        "{:?}",
        run.end
    );
    assert!(!run.host().card.overrun);
}
