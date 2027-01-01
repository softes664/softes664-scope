// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The readings of the clock of the card in the file: when they are made, where they lie among the
//! frames, what they say of the link, and how the stop request ends them.

use super::*;
use crate::ends::Abort;
use crate::sim::{Part, STEP_NS, Trouble};

/// The longest time from the stamp of a frame until it can be taken.
const TAKEN_WITHIN: u64 = 100 * MS;

/// A host without any frame, stopped at `stop`.
fn quiet(stop: u64) -> Host {
    let mut host = Host::new();
    host.at(stop, Event::Stop);
    host
}

/// The begin of the first call `call` of `run`.
fn first(run: &Run, call: Call) -> u64 {
    run.times(|other| *other == call)[0]
}

/// The begin of the last call `call` of `run`.
fn last(run: &Run, call: Call) -> u64 {
    *run.times(|other| *other == call).last().unwrap()
}

/// The times at which the readings of the window of `run` began, those that gave none too: without
/// the start read, which comes before the bind, and the end read, which comes after the last read of
/// the drops.
fn in_window(run: &Run) -> Vec<u64> {
    let window = first(run, Call::Bind)..last(run, Call::Drops);
    let reads = run.times(|call| *call == Call::Clock);
    reads.into_iter().filter(|at| window.contains(at)).collect()
}

/// Asserts that every frame stamped before a clock block of `capture` lies before it, for frames
/// that can be taken at once.
fn assert_apart(capture: &Capture) {
    for block in &capture.clocked {
        let mut behind = capture.packets[block.behind..].iter();
        assert!(behind.all(|packet| packet.stamp_ns >= block.card_ns));
    }
}

/// Verifies: TOR-CAPAG-036 (holds)
#[test]
fn the_first_reading_comes_at_once_after_the_bind_and_before_the_first_take() {
    let run = record(quiet(READY));
    let capture = run.recorded();
    let calls = run.calls();
    let bind = calls.iter().position(|call| *call == Call::Bind).unwrap();
    let begin = &calls[bind + 1..bind + 7];
    assert!(matches!(begin[0], Call::Append(_)));
    let expected = [
        Call::StopRequested,
        Call::Clock,
        Call::StopRequested,
        Call::RawNs,
        Call::Ready,
    ];
    assert_eq!(begin[1..], expected);
    let read = in_window(&run)[0];
    assert!(read - first(&run, Call::Bind) < TAKEN_WITHIN);
    assert_eq!(capture.clocked.len(), in_window(&run).len());
}

/// A frame stamped just before a reading reaches the socket 99 ms later, alone: before the first
/// reading, one in the window and the last one, just after which the stop request comes.
///
/// Verifies: TOR-CAPAG-036 (holds)
#[test]
fn a_frame_that_can_be_taken_99_ms_after_its_stamp_lies_before_the_reading_after_it() {
    let reads = in_window(&record(quiet(READY)));
    let last = reads.len() - 1;
    assert!(last >= 2, "{reads:?}");
    for place in [0, 1, last] {
        let mut host = quiet(reads[last] + 5 * MS);
        host.at(reads[place], Event::Late(k1(0), 99 * MS));
        let run = record(host);
        // The frame moves the readings after it by its own time.
        assert_eq!(in_window(&run)[..=place], reads[..=place]);
        assert_eq!(in_window(&run).len(), reads.len());
        let capture = run.recorded();
        capture.assert_frames(&k1s(0..1));
        let behind: Vec<usize> = capture.clocked.iter().map(|block| block.behind).collect();
        let expected: Vec<usize> = (0..=last).map(|i| usize::from(i >= place)).collect();
        assert_eq!(behind, expected, "the reading {place}");
        assert!(capture.packets[0].stamp_ns < capture.clocked[place].card_ns);
    }
}

/// Without a frame, and under traffic that never ends, in which no pass waits.
///
/// Verifies: TOR-CAPAG-036 (holds), TOR-CAPAG-032 (holds)
#[test]
fn ten_seconds_have_20_readings_at_most_510_ms_apart() {
    for traffic in [false, true] {
        let mut host = Host::new();
        let sent = if traffic { k1s(0..5_000) } else { Vec::new() };
        host.write_ns = 5 * MS;
        send(&mut host, READY, 2 * MS, &sent);
        host.at(READY + 9_900 * MS, Event::Stop);
        let run = record(host);
        let window = last(&run, Call::Drops) - first(&run, Call::Bind);
        let capture = run.recorded();
        assert_eq!(capture.packets.is_empty(), !traffic);
        assert_apart(&capture);
        let blocks = &capture.clocked;
        assert!(blocks.len() >= 20 * usize::try_from(window / (10 * S)).unwrap());
        for pair in blocks.windows(2) {
            assert!(pair[1].after_ns - pair[0].before_ns <= 510 * MS, "{pair:?}");
        }
    }
}

/// Every write is blocked for longer than a frame can take to be taken.
///
/// Verifies: TOR-CAPAG-036 (holds)
#[test]
fn a_pass_longer_than_100_ms_leaves_every_reading_in_its_place() {
    let mut host = Host::new();
    let sent = k6_during(READY..READY + 5 * S);
    send_at(&mut host, &sent);
    host.at(READY, Event::Change(|host| host.write_ns = 150 * MS));
    host.at(READY + 3 * S, Event::Stop);
    let run = record(host);
    let capture = run.recorded();
    assert_apart(&capture);
    assert_eq!(capture.clocked.len(), in_window(&run).len());
    let taken = run.times(|call| *call == Call::Ready);
    let long = taken.windows(2).filter(|t| t[1] - t[0] > TAKEN_WITHIN);
    assert!(long.count() > 5, "{taken:?}");
}

/// The ring has one slot, and three frames come at once after the stop request.
///
/// Verifies: TOR-CAPAG-036 (holds), TOR-CAPAG-019 (holds)
#[test]
fn a_stop_just_after_a_reading_ends_the_window_within_110_ms_and_makes_none_after_it() {
    let read = *in_window(&record(quiet(READY + S))).last().unwrap();
    let stop = read + 5 * MS;
    let mut host = quiet(stop);
    host.slots = 1;
    send(&mut host, stop + 50 * MS, 1, &k1s(0..3));
    let run = record(host);
    let capture = run.recorded();
    assert_eq!(in_window(&run).last(), Some(&read));
    assert_eq!(capture.clocked.len(), in_window(&run).len());
    assert_eq!(capture.clocked.last().unwrap().behind, 1);
    let end = last(&run, Call::Drops);
    assert!((read + TAKEN_WITHIN..=stop + 110 * MS).contains(&end));
    assert!(last(&run, Call::Ready) < end);
    capture.assert_totals(0, 2, NO_LOSS);
}

/// The window is held up to the stop request, so the pass that finds it writes for more than a
/// second, part by part.
///
/// Verifies: TOR-CAPAG-036 (holds)
#[test]
fn the_pass_that_finds_the_stop_makes_no_reading_between_its_parts() {
    let mut host = quiet(READY + S);
    host.hold(READY, S);
    let sent: Vec<Vec<u8>> = (0..10_000).map(k6).collect();
    send(&mut host, READY + MS, 50 * US, &sent);
    host.at(READY, Event::Change(|host| host.write_ns = 100 * MS));
    let run = record(host);
    let capture = run.recorded();
    capture.assert_frames(&sent);
    let taken = last(&run, Call::Ready);
    let writes = run.times(|call| matches!(call, Call::Append(_)));
    let end = last(&run, Call::Drops);
    let parts = writes.iter().filter(|at| (taken..end).contains(at)).count();
    assert!(parts > 10 && end - taken > S, "{parts} parts");
    let read = *in_window(&run).last().unwrap();
    assert!(read < READY + S, "{read}");
    assert_eq!(capture.clocked.len(), in_window(&run).len());
    assert_apart(&capture);
}

/// Without the time at which a take begins nothing says when a reading can be written.
///
/// Verifies: TOR-CAPAG-036 (fails), TOR-CAPAG-021 (fails)
#[test]
fn a_raw_clock_that_cannot_be_read_aborts() {
    for before in [0, 50] {
        let mut host = quiet(READY + S);
        host.trouble(Call::RawNs, before, Trouble::Fails);
        let run = record(host);
        assert!(run.ended_before_the_stop());
        run.aborted(&["read failed", "RawNs"]);
        assert!(matches!(run.end, End::Aborted(Abort::Unread(_))));
    }
}

/// The links of the clock blocks of `capture`, `true` for one that was away.
fn links(capture: &Capture) -> Vec<bool> {
    capture.clocked.iter().map(|b| b.link_down).collect()
}

/// Verifies: TOR-CAPAG-035 (holds)
#[test]
fn a_link_that_is_away_at_the_start_read_alone_is_down_in_the_first_reading() {
    let without = || {
        let mut host = quiet(5 * S);
        (host.card.link, host.card.link_speed, host.card.carrier) = (false, 0, false);
        host
    };
    let mut host = without();
    host.at(4_500 * MS, Event::LinkUp);
    let bind = first(&record(host), Call::Bind);
    let mut host = without();
    host.at(bind, Event::LinkUp);
    let run = record(host);
    assert_eq!(first(&run, Call::Bind), bind);
    let links = links(&run.recorded());
    assert!(links.len() > 2);
    assert_eq!(links.iter().position(|down| !down), Some(1), "{links:?}");
    assert!(!links[1..].contains(&true), "{links:?}");
}

/// Verifies: TOR-CAPAG-035 (holds)
#[test]
fn the_readings_in_a_cut_and_the_first_one_after_it_are_down() {
    let mut host = Host::new();
    let gone = READY + 300 * MS;
    let back = cut(&mut host, gone, S, Counts::default());
    host.at(back + 2 * S, Event::Stop);
    let run = record(host);
    let links = links(&run.recorded());
    let reads = in_window(&run);
    assert_eq!(links.len(), reads.len());
    // The driver takes the carrier away 3 ms after the cut, and a pass finds it 5 ms later at most.
    let mut before = first(&run, Call::Bind);
    for (at, down) in reads.into_iter().zip(&links) {
        assert!(!(gone..gone + 10 * MS).contains(&at), "not known: {at}");
        assert_eq!(*down, at > gone && before < back, "{at}: {links:?}");
        before = at;
    }
    assert!(!links[0] && links.contains(&true) && !links[links.len() - 1]);
}

/// The carrier is away at the first of the two looks that a read of the counters takes, once at the
/// start read and once in the window: no pass finds it so.
///
/// Verifies: TOR-CAPAG-035 (holds), TOR-CAPAG-034 (holds)
#[test]
fn a_carrier_away_before_the_counters_alone_is_down_in_the_next_reading() {
    let plain = record(quiet(READY + S));
    let reads = plain.times(|call| *call == Call::Card);
    let in_the_window = *reads.iter().find(|at| **at > READY).unwrap();
    for (read, at_start) in [(reads[0], true), (in_the_window, false)] {
        let mut host = quiet(READY + S);
        // The call takes 1 us, its look at the loss count another, that at the carrier a third.
        let looked = read + 3 * STEP_NS;
        host.at(looked, Event::Change(|host| host.card.carrier = false));
        host.at(looked + 1, Event::Change(|host| host.card.carrier = true));
        let run = record(host);
        let capture = run.recorded();
        capture.assert_totals(0, 0, NO_LOSS);
        let next = in_window(&run).iter().position(|at| *at > read).unwrap();
        assert_eq!(next == 0, at_start);
        let expected: Vec<bool> = (0..capture.clocked.len()).map(|i| i == next).collect();
        assert_eq!(links(&capture), expected);
    }
}

/// Verifies: TOR-CAPAG-036 (holds), TOR-CAPAG-023 (holds)
#[test]
fn mode_host_has_no_reading_and_ends_with_the_first_take_after_the_stop() {
    // The request names the mode, or the card gives no stamps.
    for mode in [Some(Mode::Host), None] {
        let mut host = Host::new();
        if mode.is_none() {
            host.card.grants = None;
        }
        k1_recording(&mut host);
        let run = run_with(host, mode, CFG_1);
        let capture = run.recorded();
        assert!(capture.set_up.contains(" mode=host "));
        assert_eq!(capture.clocked, []);
        capture.assert_frames(&k1s(0..210));
        assert_eq!(run.times(|c| matches!(c, Call::RawNs | Call::Clock)), []);
        let stop = READY + 209 * MS + 2 * S;
        assert!(last(&run, Call::Drops) < stop + MS);
        let after = run.times(|call| *call == Call::Ready);
        assert_eq!(after.iter().filter(|at| **at > stop).count(), 1);
    }
}

/// Verifies: TOR-CAPAG-036 (holds), TOR-CAPAG-032 (holds)
#[test]
fn a_first_reading_without_a_good_sample_is_made_again_in_the_next_pass() {
    let bind = first(&record(quiet(READY)), Call::Bind);
    let wide: Change = |host| host.wide_clock_reads = 3;
    let with = |stop: u64| {
        let mut host = quiet(stop);
        host.at(bind, Event::Change(wide));
        record(host)
    };
    let run = with(READY);
    let reads = in_window(&run);
    // Three without one, then a good one, with a wait of 4 ms between two at most.
    assert!(reads[3] - reads[0] < 20 * MS, "{reads:?}");
    assert!(reads[4] - reads[3] >= 250 * MS, "{reads:?}");
    assert_eq!(run.recorded().clocked.len(), reads.len() - 3);

    // The stop request comes just after the first try: there is no other, and no clock block.
    let run = with(reads[0] + 1);
    assert_eq!(in_window(&run), reads[..1]);
    assert_eq!(run.recorded().clocked, []);
}

/// Every sample after a reading is wide, and a wait of 90 ms, too short for time held, ends with the
/// stop request more than 500 ms after that reading.
///
/// Verifies: TOR-CAPAG-032 (fails)
#[test]
fn a_stop_does_not_hide_that_no_good_sample_came_for_500_ms() {
    let read = *in_window(&record(quiet(READY + S))).last().unwrap();
    let mut host = quiet(read + 505 * MS);
    host.at(
        read + 100 * MS,
        Event::Change(|host| host.wide_clock_reads = usize::MAX),
    );
    let slow: Change = |host| host.trouble(Call::Wait(0), 0, Trouble::Takes(90 * MS));
    host.at(read + 430 * MS, Event::Change(slow));
    let run = record(host);
    run.aborted(&["clock of the card could not be read closely"]);
    assert_eq!(run.calls().iter().rev().nth(1), Some(&Call::StopRequested));
}

/// Verifies: TOR-CAPAG-036 (holds), TOR-CAPAG-005 (fails), TOR-CAPAG-004 (holds)
#[test]
fn an_abort_can_leave_a_reading_as_the_last_block() {
    let mut host = Host::new();
    send(&mut host, READY, MS, &k1s(0..10));
    host.at(
        READY + S,
        Event::Change(|host| host.unreadable = Some(Part::Carrier)),
    );
    host.at(READY + 2 * S, Event::Stop);
    let run = record(host);
    assert!(run.ended_before_the_stop());
    let capture = run.aborted(&["read failed", "Carrier"]);
    capture.assert_frames(&k1s(0..10));
    assert_eq!(capture.clocked.last().unwrap().behind, 10);
    assert_eq!(capture.unfinished, 0);
}
