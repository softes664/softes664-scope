// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! Recordings that are given up: at a frame, for a loss found too late, for the drops, the socket
//! or the clock of the card. Each leaves the frames before and no statistics block.

use super::*;
use crate::ends::{Abort, Refusal};
use crate::sim::{FILTER_ALL, SYSTEM_BEGIN_NS, There};

/// TVP-CAPAG-014.
///
/// Verifies: TOR-CAPAG-004 (holds), TOR-CAPAG-005 (fails), TOR-CAPAG-016 (fails)
#[test]
fn a_frame_without_a_stamp_of_the_card_aborts_by_its_number() {
    let mut host = Host::new();
    send(&mut host, READY, MS, &k1s(0..100));
    host.at(READY + S, Event::StampFilter(0));
    send(&mut host, READY + 2100 * MS, MS, &k1s(100..210));
    host.at(READY + 5 * S, Event::Stop);
    let run = record(host);
    assert!(run.ended_before_the_stop());
    let capture = run.aborted(&["frame 101 ", "stamp", "adapter"]);
    capture.assert_frames(&k1s(0..100));
    assert_eq!(capture.unfinished, 0);
}

/// The frames of the pass that lie before the one that aborts are written too.
///
/// Verifies: TOR-CAPAG-004 (holds), TOR-CAPAG-016 (fails), TOR-CAPAG-022 (holds)
#[test]
fn the_frames_before_the_one_that_aborts_are_all_in_the_file() {
    let mut host = Host::new();
    host.hold(READY, S);
    send(&mut host, READY + MS, MS, &k1s(0..100));
    host.at(READY + 100 * MS + 1, Event::StampFilter(0));
    send(&mut host, READY + 101 * MS, MS, &k1s(100..210));
    host.at(READY + 5 * S, Event::Stop);
    let capture = record(host).aborted(&["frame 101 "]);
    capture.assert_frames(&k1s(0..100));
}

/// The kernel makes its stamps later here than the set-up waits for them.
///
/// Verifies: TOR-CAPAG-023 (fails)
#[test]
fn a_frame_without_a_stamp_of_the_kernel_aborts_in_mode_host() {
    let mut host = Host::new();
    host.kernel_stamps_after_ns = 10 * S;
    k1_recording(&mut host);
    let run = run_with(host, Some(Mode::Host), CFG_1);
    let capture = run.aborted(&["frame 1 ", "stamp", "host"]);
    assert_eq!(capture.packets, []);
}

/// A stamp of the other clock would put the frame at another time.
///
/// Verifies: TOR-CAPAG-016 (fails), TOR-CAPAG-023 (fails)
#[test]
fn a_frame_with_a_stamp_of_the_other_mode_aborts() {
    let to_host: Change = |host| host.socket.as_mut().unwrap().stamps = Some((Mode::Host, 0));
    let to_card: Change = |host| {
        host.card.filter = FILTER_ALL;
        host.socket.as_mut().unwrap().stamps = Some((Mode::Adapter, 0));
    };
    for (mode, other) in [(Mode::Adapter, to_host), (Mode::Host, to_card)] {
        let mut host = Host::new();
        send(&mut host, READY, MS, &k1s(0..20));
        host.at(READY + 10 * MS - US, Event::Change(other));
        host.at(READY + S, Event::Stop);
        let run = run_with(host, Some(mode), CFG_1);
        assert!(run.ended_before_the_stop());
        run.aborted(&["frame 11 ", "stamp"])
            .assert_frames(&k1s(0..10));
    }
}

/// TVP-CAPAG-023: the frames of K1, but frame 50 has 9000 bytes and comes cut.
///
/// Verifies: TOR-CAPAG-004 (holds), TOR-CAPAG-022 (fails)
#[test]
fn a_frame_cut_by_the_socket_aborts_by_its_number() {
    let mut host = Host::new();
    let mut k4 = k1s(0..210);
    k4[50] = known(50, 9000, [0x02, 0, 0, 0, 0, 0x99], &[]);
    send(&mut host, READY, MS, &k4);
    host.at(READY + 3 * S, Event::Stop);
    let run = record(host);
    assert!(run.ended_before_the_stop());
    let capture = run.aborted(&["frame 51 ", "cut", "9000"]);
    capture.assert_frames(&k1s(0..50));
}

/// A slot that names more bytes than the frame had: nothing of it is written.
///
/// Verifies: TOR-CAPAG-004 (holds), TOR-CAPAG-022 (fails)
#[test]
fn a_frame_that_cannot_be_read_aborts_by_its_number() {
    let mut host = Host::new();
    host.hold(READY, S);
    send(&mut host, READY + MS, MS, &k1s(0..20));
    let spoil: Change = |host| host.socket.as_mut().unwrap().spoil(10);
    host.at(READY + 100 * MS, Event::Change(spoil));
    host.at(READY + 5 * S, Event::Stop);
    let run = record(host);
    assert!(run.ended_before_the_stop());
    let capture = run.aborted(&["frame 11 ", "slot"]);
    assert!(matches!(
        run.end,
        End::Aborted(Abort::FrameUnread { frame: 11, .. })
    ));
    capture.assert_frames(&k1s(0..10));
    assert_eq!(capture.unfinished, 0);
}

/// TVP-CAPAG-018: the abort comes at the end read, which does not wait for the carrier.
///
/// Verifies: TOR-CAPAG-004 (holds), TOR-CAPAG-018 (fails), TOR-CAPAG-021 (fails),
/// TOR-CAPAG-034 (fails)
#[test]
fn a_carrier_absent_at_the_end_aborts() {
    let mut host = Host::new();
    send(&mut host, READY, MS, &k1s(0..210));
    host.at(READY + S, Event::Cut);
    let stop = READY + S + 10 * MS;
    host.at(stop, Event::Stop);
    let run = record(host);
    let capture = run.aborted(&["the carrier is absent at the end read"]);
    capture.assert_frames(&k1s(0..210));
    assert_eq!(capture.marks(), []);
    let ended = run.host().now_ns;
    assert!((stop + S..stop + S + 100 * MS).contains(&ended), "{ended}");
}

/// TVP-CAPAG-036: a loss in a hold, (a) with frames and (b) without.
///
/// Verifies: TOR-CAPAG-004 (holds), TOR-CAPAG-027 (fails)
#[test]
fn a_loss_found_too_late_aborts() {
    for traffic in [true, false] {
        let mut host = Host::new();
        let held = READY + 2 * S;
        let sent = k6_during(READY..held + S);
        if traffic {
            send_at(&mut host, &sent);
        }
        host.hold(held, 303 * MS);
        host.at(held + 100 * MS, Event::Cut);
        host.at(held + 303 * MS + 5 * S, Event::Stop);
        let run = record(host);
        assert!(run.ended_before_the_stop());
        let capture = run.aborted(&["loss", "too late"]);
        assert!(matches!(run.end, End::Aborted(Abort::LossLate { .. })));
        assert_eq!(capture.marks(), []);
        let frames: Vec<Vec<u8>> = sent.iter().map(|(_, frame)| frame.clone()).collect();
        let count = capture.packets.len();
        capture.assert_frames(&frames[..count]);
        // Every frame sent 100 ms or more before the hold.
        let least = sent.iter().filter(|(at, _)| at + 100 * MS <= held).count();
        assert_eq!(count >= least, traffic, "{count} frames, at least {least}");
        // None of the pass that found the loss: its place is not known.
        let most = sent.iter().filter(|(at, _)| *at < held).count();
        assert!(!traffic || count <= most, "{count} frames, at most {most}");
    }
}

/// TVP-CAPAG-037.
///
/// Verifies: TOR-CAPAG-019 (fails)
#[test]
fn a_read_of_the_drops_after_a_hold_of_a_minute_aborts() {
    let mut host = Host::new();
    host.hold(READY + 2 * S, 61 * S);
    host.at(READY + 68 * S, Event::Stop);
    let run = record(host);
    assert!(run.ended_before_the_stop());
    let capture = run.aborted(&["drops of the socket"]);
    assert_eq!(capture.packets, []);
}

/// TVP-CAPAG-046.
///
/// Verifies: TOR-CAPAG-021 (fails)
#[test]
fn an_interface_set_down_aborts() {
    let mut host = Host::new();
    send(&mut host, READY, MS, &k1s(0..210));
    host.at(READY + 1209 * MS, Event::SetDown);
    host.at(READY + 6209 * MS, Event::Stop);
    let run = record(host);
    assert!(run.ended_before_the_stop());
    let capture = run.aborted(&["network is down"]);
    capture.assert_frames(&k1s(0..210));
    assert_eq!(capture.marks(), []);
}

/// Verifies: TOR-CAPAG-021 (fails), TOR-CAPAG-024 (holds)
#[test]
fn an_interface_set_down_just_before_the_bind_aborts() {
    let quiet = || {
        let mut host = Host::new();
        host.at(READY, Event::Stop);
        host
    };
    let bind_ns = record(quiet()).times(|call| *call == Call::Bind)[0];
    let mut host = quiet();
    host.at(bind_ns, Event::SetDown);
    let run = record(host);
    assert!(run.ended_before_the_stop());
    assert_eq!(run.times(|call| *call == Call::Bind), [bind_ns]);
    // The first two blocks alone: the recording has begun.
    assert_eq!(run.aborted(&[]).packets, []);
}

/// The socket holds an error, and everything else is good: found by the wait, by the last read of
/// the drops and by the end read.
///
/// Verifies: TOR-CAPAG-021 (fails)
#[test]
fn an_error_of_the_socket_alone_aborts() {
    let fail: Change = |host| host.socket.as_mut().unwrap().fail();
    let stop = READY + 2 * S;
    for (at, before, found_by) in [
        (stop - S, true, Call::Wait(0)),
        // Just after the wait that the stop request ends.
        (stop + 1, false, Call::Drops),
        (stop + 500 * MS, false, Call::Clock),
    ] {
        let mut host = Host::new();
        send(&mut host, READY, MS, &k1s(0..210));
        host.at(stop, Event::Stop);
        host.at(at, Event::Change(fail));
        let run = record(host);
        assert_eq!(run.ended_before_the_stop(), before);
        let capture = run.aborted(&["socket failed", "network is down"]);
        assert!(matches!(run.end, End::Aborted(Abort::Socket(_))));
        capture.assert_frames(&k1s(0..210));
        let calls = run.calls().into_iter().rev();
        let mut calls = calls.skip_while(|call| matches!(call, Call::Close | Call::SocketError));
        let last = calls.next().unwrap();
        let found_by_it = match last {
            Call::Wait(_) => found_by == Call::Wait(0),
            other => other == found_by,
        };
        assert!(found_by_it, "{last:?} in place of {found_by:?}");
    }
}

/// TVP-CAPAG-047: a change of the ring restarts the port and with it the clock of the card, which
/// is 10 s ahead of the system.
///
/// Verifies: TOR-CAPAG-032 (fails)
#[test]
fn a_restart_of_the_port_aborts_by_the_step_of_the_clock() {
    let mut host = Host::new();
    send(&mut host, READY, MS, &k1s(0..210));
    host.at(READY + 1209 * MS, Event::Restart);
    host.at(READY + 11_209 * MS, Event::Stop);
    let run = record(host);
    assert!(run.ended_before_the_stop());
    let capture = run.aborted(&["clock of the card"]);
    assert!(matches!(run.end, End::Aborted(Abort::ClockStep { .. })));
    capture.assert_frames(&k1s(0..210));
}

/// TVP-CAPAG-048 with a clock that the restart sets to the time it has already: the count alone
/// shows it, both without the carrier and with it.
///
/// Verifies: TOR-CAPAG-032 (fails)
#[test]
fn a_transmit_timeout_aborts_without_a_step_of_the_clock() {
    let counted: Change = |host| host.card.tx_timeouts += 1;
    for (event, link_back) in [(Event::TxTimeout, false), (Event::Change(counted), true)] {
        let mut host = Host::new();
        host.card.clock.set(SYSTEM_BEGIN_NS, 0);
        host.card.clock.rate_ppb = 0;
        host.at(READY + S, event);
        host.at(READY + 13 * S, Event::Stop);
        let run = record(host);
        assert!(run.ended_before_the_stop());
        assert_eq!(run.host().card.carrier, link_back);
        let capture = run.aborted(&["restarted the port", "tx_timeout_count"]);
        assert_eq!(capture.packets, []);
    }
}

/// The same with the count rising after the stop request.
///
/// Verifies: TOR-CAPAG-032 (fails)
#[test]
fn a_transmit_timeout_after_the_stop_request_aborts() {
    let counted: Change = |host| host.card.tx_timeouts += 1;
    let mut host = Host::new();
    host.at(READY, Event::Stop);
    host.at(READY + 500 * MS, Event::Change(counted));
    record(host).aborted(&["tx_timeout_count"]);
}

/// TVP-CAPAG-049 (b) and (c).
///
/// Verifies: TOR-CAPAG-032 (fails)
#[test]
fn a_step_of_the_clock_above_the_limit_aborts_in_the_window_and_at_the_end() {
    let quiet = READY + 1209 * MS;
    for (step_at, step_ns, stop, in_the_window) in [
        (quiet, -38_000, quiet + 5 * S, true),
        (quiet + 200 * MS, -1_000_000, quiet, false),
        (quiet + 200 * MS, 1_000_000, quiet, false),
    ] {
        let mut host = Host::new();
        send(&mut host, READY, MS, &k1s(0..210));
        host.at(step_at, Event::ClockStep(step_ns));
        host.at(stop, Event::Stop);
        let run = record(host);
        assert_eq!(run.ended_before_the_stop(), in_the_window);
        let capture = run.aborted(&["clock of the card"]);
        capture.assert_frames(&k1s(0..210));
    }
}

/// The mark is of a frame, which the line names and the file does not hold; the totals are of none.
///
/// Verifies: TOR-CAPAG-031 (fails), TOR-CAPAG-004 (holds)
#[test]
fn numbers_above_32_bits_abort() {
    let losses: Change = |host| host.card.losses += 1 << 32;
    let run_of = |event: Event, frame_after: bool| {
        let mut host = Host::new();
        send(&mut host, READY, MS, &k1s(0..10));
        host.at(READY + S, event);
        if frame_after {
            host.at(READY + 2 * S, Event::Frame(k1(10)));
        }
        host.at(READY + 4 * S, Event::Stop);
        record(host)
    };
    let marked = run_of(Event::Change(losses), true);
    assert!(marked.ended_before_the_stop());
    let capture = marked.aborted(&["losses before frame 11,", "4294967296"]);
    capture.assert_frames(&k1s(0..10));
    let of_the_totals = |event: Event, words: &[&str]| {
        let run = run_of(event, false);
        run.aborted(words).assert_frames(&k1s(0..10));
        assert!(!run.end.line().unwrap().contains("frame 1"));
    };
    of_the_totals(Event::Change(losses), &["number of losses,", "4294967296"]);
    let damage: Change = |host| {
        host.card.losses += 1;
        host.card.waiting.errors += 1 << 32;
    };
    of_the_totals(Event::Change(damage), &["damaged frames", "4294967296"]);
}

/// Verifies: TOR-CAPAG-003 (holds), TOR-CAPAG-005 (fails)
#[test]
fn a_refusal_of_the_set_up_records_nothing() {
    let mut host = Host::new();
    host.up = false;
    host.at(0, Event::Stop);
    let run = record(host);
    let interface = "p1a".to_owned();
    assert_eq!(run.end, End::Refused(Refusal::InterfaceDown { interface }));
    assert_eq!(run.host().there, There::Nothing);
    assert_eq!(run.host().written(), b"");
}
