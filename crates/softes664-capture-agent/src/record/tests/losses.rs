// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! Recordings with losses of the link: the mark on the first frame after each, the totals, and
//! the damage of a loss apart from the drops of the card.

use super::*;
use crate::sim::{Part, Trouble};

/// The mark of `losses`.
fn mark(losses: u64) -> String {
    format!("softes664-link/1 losses={losses}")
}

fn totals(losses: u64, damaged: u64) -> String {
    format!("softes664-link/1 losses={losses} damaged={damaged}")
}

/// Those of `sent` that arrive although the link is away in each of `gaps`.
fn arriving(sent: &[(u64, Vec<u8>)], gaps: &[Range<u64>]) -> Vec<(u64, Vec<u8>)> {
    let arrives = |at: &u64| !gaps.iter().any(|gap| gap.contains(at));
    let some = sent.iter().filter(|(at, _)| arrives(at));
    some.cloned().collect()
}

/// Asserts that `capture` holds `frames` in order with one mark `losses` on the first frame at or
/// after each time of `returns`, and no other mark.
fn assert_marked(capture: &Capture, frames: &[(u64, Vec<u8>)], returns: &[u64], losses: u64) {
    let data: Vec<Vec<u8>> = frames.iter().map(|(_, frame)| frame.clone()).collect();
    capture.assert_frames(&data);
    let text = mark(losses);
    let after = |time: &u64| frames.iter().position(|(at, _)| at >= time).unwrap();
    let expected: Vec<(usize, &str)> = returns.iter().map(|t| (after(t), &*text)).collect();
    assert_eq!(capture.marks(), expected);
}

/// TVP-CAPAG-009: a start without the carrier, (a) with no frame at the cut and (b) with the
/// damage of the cut still in the card. The recording begins inside a loss window.
///
/// Verifies: TOR-CAPAG-011 (holds), TOR-CAPAG-018 (holds), TOR-CAPAG-020 (holds),
/// TOR-CAPAG-028 (holds), TOR-CAPAG-029 (holds), TOR-CAPAG-030 (holds)
#[test]
fn a_start_without_the_carrier_puts_the_damage_held_by_the_card_into_d() {
    for (damage, damaged) in [(Counts::default(), 0), (DAMAGE, 3)] {
        let mut host = Host::new();
        (host.cable, host.card.link, host.card.carrier) = (false, false, false);
        host.card.link_speed = 0;
        host.card.waiting = damage;
        host.at(READY + 2 * S, Event::Plug);
        let begin = READY + 2 * S + host.link_up_ns + MS;
        send(&mut host, begin, MS, &k1s(0..210));
        host.at(begin + 3 * S, Event::Stop);
        let capture = record(host).recorded();
        capture.assert_frames(&k1s(0..210));
        assert_eq!(capture.marks(), []);
        capture.assert_totals(0, 0, &totals(0, damaged));
    }
}

/// TVP-CAPAG-016 (e) and (f): the port restarts at the change, and the carrier is not back when the
/// recording begins. The loss comes before the start read here, so it is no loss of the recording.
///
/// Verifies: TOR-CAPAG-017 (holds), TOR-CAPAG-018 (holds), TOR-CAPAG-032 (holds)
#[test]
fn a_restart_of_the_port_in_the_set_up_is_no_loss_and_no_step() {
    let rx_all: Change = |host| host.card.on.push("rx-all");
    let queues: Change = |host| {
        host.card.queues = 2;
        host.steering = vec![[0, 0]; 2];
    };
    for wrong in [rx_all, queues] {
        let mut host = Host::new();
        wrong(&mut host);
        send(&mut host, READY + 3 * S, MS, &k1s(0..210));
        host.at(READY + 6 * S, Event::Stop);
        let run = record(host);
        assert_eq!(run.host().card.restarts, 1);
        let capture = run.recorded();
        capture.assert_frames(&k1s(0..210));
        assert_eq!(capture.marks(), []);
        capture.assert_totals(0, 0, &totals(0, 0));
    }
}

/// The time at which the call `call` begins for the last time in `run`.
fn last(run: &Run, call: Call) -> u64 {
    *run.times(|other| *other == call).last().unwrap()
}

/// TVP-CAPAG-016 (e) and (f), the loss counted after the start read.
///
/// Verifies: TOR-CAPAG-027 (holds), TOR-CAPAG-029 (holds)
#[test]
fn a_loss_between_the_start_read_and_the_bind_is_marked_on_the_first_frame() {
    let quiet = || {
        let mut host = Host::new();
        // Room before the set-up for a cut.
        host.now_ns = 10 * MS;
        host.at(READY + 6 * S, Event::Stop);
        host
    };
    let bind_ns = last(&record(quiet()), Call::Bind);
    let mut host = quiet();
    cut(&mut host, bind_ns - 3 * MS, 10 * MS, Counts::default());
    // The set-up of this run is the same up to the loss, which comes just before the bind.
    send(&mut host, READY + 3 * S, MS, &k1s(0..210));
    let run = record(host);
    assert_eq!(last(&run, Call::Bind), bind_ns);
    let capture = run.recorded();
    capture.assert_frames(&k1s(0..210));
    assert_eq!(capture.marks(), [(0, &*mark(1))]);
    capture.assert_totals(0, 0, &totals(1, 0));
}

/// TVP-CAPAG-017.
///
/// Verifies: TOR-CAPAG-018 (holds), TOR-CAPAG-027 (holds), TOR-CAPAG-029 (holds),
/// TOR-CAPAG-030 (holds)
#[test]
fn the_first_frame_after_a_loss_has_the_mark() {
    let mut host = Host::new();
    send(&mut host, READY, MS, &k1s(0..100));
    let back = cut(&mut host, READY + 200 * MS, 3 * S, Counts::default());
    send(&mut host, back + 30 * MS, MS, &k1s(100..210));
    host.at(back + 3 * S, Event::Stop);
    let capture = record(host).recorded();
    capture.assert_frames(&k1s(0..210));
    assert_eq!(capture.marks(), [(100, &*mark(1))]);
    capture.assert_totals(0, 0, &totals(1, 0));
}

/// TVP-CAPAG-033 and 034: one cut and three under traffic, each with a damaged frame.
///
/// Verifies: TOR-CAPAG-018 (holds), TOR-CAPAG-020 (holds), TOR-CAPAG-027 (holds),
/// TOR-CAPAG-028 (holds), TOR-CAPAG-029 (holds), TOR-CAPAG-030 (holds)
#[test]
fn each_cut_under_traffic_has_its_mark_and_its_damage() {
    for cuts in [1, 3] {
        let mut host = Host::new();
        let mut gaps = Vec::new();
        // The cut falls into a frame, so between two that arrive.
        let mut next = READY + 2 * S + 100 * US;
        for _ in 0..cuts {
            let back = cut(&mut host, next, S, DAMAGE);
            gaps.push(next..back);
            next = back + 2 * S;
        }
        let sent = k6_during(READY..next);
        send_at(&mut host, &sent);
        host.at(next + S, Event::Stop);
        let capture = record(host).recorded();
        let returns: Vec<u64> = gaps.iter().map(|gap| gap.end).collect();
        assert_marked(&capture, &arriving(&sent, &gaps), &returns, 1);
        capture.assert_totals(0, 0, &totals(cuts, 3 * cuts));
    }
}

/// TVP-CAPAG-035.
///
/// Verifies: TOR-CAPAG-018 (holds), TOR-CAPAG-029 (holds), TOR-CAPAG-030 (holds)
#[test]
fn a_loss_after_the_last_frame_is_in_the_totals_alone() {
    let mut host = Host::new();
    send(&mut host, READY, MS, &k1s(0..210));
    let back = cut(&mut host, READY + 1210 * MS, S, Counts::default());
    host.at(back + 2 * S, Event::Stop);
    let capture = record(host).recorded();
    capture.assert_frames(&k1s(0..210));
    assert_eq!(capture.marks(), []);
    capture.assert_totals(0, 0, &totals(1, 0));
}

/// TVP-CAPAG-038: damage before, in and after a loss window.
///
/// Verifies: TOR-CAPAG-020 (holds), TOR-CAPAG-028 (holds), TOR-CAPAG-030 (holds)
#[test]
fn damage_outside_the_loss_windows_is_a_drop_of_the_card() {
    let long = Counts {
        errors: 1,
        ..Counts::default()
    };
    let mut host = Host::new();
    let mut k5 = k1s(0..210);
    host.at(READY + 50 * MS + 1, Event::Counted(long));
    k5.remove(50);
    let k6_begin = READY + 210 * MS + 2 * S;
    let gap_begin = k6_begin + 2 * S + 100 * US;
    let back = cut(&mut host, gap_begin, S, DAMAGE);
    let k6 = k6_during(k6_begin..back + 2 * S);
    let sent: Vec<(u64, Vec<u8>)> = (READY..).step_by(1_000_000).zip(k5).chain(k6).collect();
    send_at(&mut host, &sent);
    host.at(back + 4 * S, Event::Counted(long));
    host.at(back + 6 * S, Event::Stop);
    let capture = record(host).recorded();
    let frames = arriving(&sent, std::slice::from_ref(&(gap_begin..back)));
    assert_marked(&capture, &frames, &[back], 1);
    capture.assert_totals(2, 0, &totals(1, 3));
}

/// Verifies: TOR-CAPAG-029 (holds), TOR-CAPAG-030 (holds)
#[test]
fn losses_between_two_frames_are_one_mark_with_their_number() {
    let mut host = Host::new();
    host.link_up_ns = 100 * MS;
    send(&mut host, READY, MS, &k1s(0..100));
    let first = cut(&mut host, READY + 200 * MS, 10 * MS, Counts::default());
    let second = cut(&mut host, first + 100 * MS, 10 * MS, Counts::default());
    send(&mut host, second + 30 * MS, MS, &k1s(100..210));
    let third = cut(&mut host, second + S, 10 * MS, Counts::default());
    host.at(third + 2 * S, Event::Stop);
    let capture = record(host).recorded();
    capture.assert_frames(&k1s(0..210));
    assert_eq!(capture.marks(), [(100, &*mark(2))]);
    capture.assert_totals(0, 0, &totals(3, 0));
}

/// The loss count rises while the program is held for 14 ms: the same pass takes a frame
/// from before the loss and finds the loss, whose mark belongs to the next frame.
///
/// Verifies: TOR-CAPAG-027 (holds), TOR-CAPAG-029 (holds)
#[test]
fn a_frame_taken_in_the_pass_that_finds_a_loss_lies_before_it() {
    let mut host = Host::new();
    host.link_up_ns = 100 * MS;
    let held = READY + 200 * MS;
    host.hold(held, 14 * MS);
    host.at(held + MS, Event::Frame(k1(0)));
    let back = cut(&mut host, held + 2 * MS, 10 * MS, Counts::default());
    host.at(back + 30 * MS, Event::Frame(k1(1)));
    host.at(back + S, Event::Stop);
    let capture = record(host).recorded();
    capture.assert_frames(&k1s(0..2));
    assert_eq!(capture.marks(), [(1, &*mark(1))]);
}

/// The write of the pass that finds the loss is blocked until frames from after the return wait: the
/// next pass takes them.
///
/// Verifies: TOR-CAPAG-027 (holds), TOR-CAPAG-029 (holds)
#[test]
fn the_pass_after_the_one_that_finds_a_loss_marks_its_first_frame() {
    let mut host = Host::new();
    host.link_up_ns = 100 * MS;
    let at = READY + 200 * MS;
    host.hold(at, 14 * MS);
    host.at(at + MS, Event::Frame(k1(0)));
    let back = cut(&mut host, at + 2 * MS, 10 * MS, Counts::default());
    send(&mut host, back + 30 * MS, MS, &k1s(1..20));
    host.at(back + S, Event::Stop);
    let blocked: Change = |host| host.trouble(Call::Append(0), 0, Trouble::Takes(300 * MS));
    host.at(at, Event::Change(blocked));
    let run = record(host);
    let capture = run.recorded();
    let calls = run.calls();
    let mut released = calls.iter().filter(|c| matches!(c, Call::Release(_)));
    assert_eq!(released.next(), Some(&Call::Release(1)));
    assert_eq!(released.next(), Some(&Call::Release(19)), "all that waited");
    capture.assert_frames(&k1s(0..20));
    assert_eq!(capture.marks(), [(1, &*mark(1))]);
}

/// Verifies: TOR-CAPAG-018 (holds), TOR-CAPAG-023 (holds), TOR-CAPAG-029 (holds)
#[test]
fn mode_host_marks_a_loss_and_never_reads_the_transmit_timeouts() {
    let mut host = Host::new();
    send(&mut host, READY, MS, &k1s(0..100));
    let back = cut(&mut host, READY + 200 * MS, S, DAMAGE);
    send(&mut host, back + 30 * MS, MS, &k1s(100..210));
    host.at(back + 3 * S, Event::Stop);
    let run = run_with(host, Some(Mode::Host), CFG_1);
    let capture = run.recorded();
    capture.assert_frames(&k1s(0..210));
    assert_eq!(capture.marks(), [(100, &*mark(1))]);
    capture.assert_totals(0, 0, &totals(1, 3));
    let of_the_clock = |call: &Call| matches!(call, Call::Clock | Call::TxTimeouts);
    assert_eq!(run.times(of_the_clock), []);
}

/// The end read finds a loss and its return after the last pass.
///
/// Verifies: TOR-CAPAG-018 (holds), TOR-CAPAG-027 (holds), TOR-CAPAG-028 (holds),
/// TOR-CAPAG-030 (holds)
#[test]
fn a_loss_after_the_stop_request_is_in_the_totals() {
    let mut host = Host::new();
    host.link_up_ns = 100 * MS;
    send(&mut host, READY, MS, &k1s(0..210));
    let stop = READY + 3 * S;
    host.at(stop, Event::Stop);
    cut(&mut host, stop + 100 * MS, 10 * MS, DAMAGE);
    let capture = record(host).recorded();
    capture.assert_frames(&k1s(0..210));
    assert_eq!(capture.marks(), []);
    capture.assert_totals(0, 0, &totals(1, 3));
}

/// The link goes between the two reads of the link in one read of the counters, whose damage belongs
/// to the loss. It is back (a) after the pass that finds the loss, which is marked, and (b) still in
/// that read, after which its place is not certain.
///
/// Verifies: TOR-CAPAG-027 (holds), TOR-CAPAG-028 (holds), TOR-CAPAG-034 (holds),
/// TOR-CAPAG-046 (fails)
#[test]
fn a_loss_within_a_read_of_the_counters_is_marked_unless_the_link_is_back() {
    let host = |link_up_ns: u64| {
        let mut host = Host::new();
        host.link_up_ns = link_up_ns;
        send(&mut host, READY, MS, &k1s(0..100));
        send(&mut host, READY + 2 * S, MS, &k1s(100..210));
        host.at(READY + 4 * S, Event::Stop);
        host
    };
    let reads = |run: &Run| run.times(|call| *call == Call::Card);
    let quiet = |at: &&u64| (READY + S..READY + 2 * S).contains(*at);
    let read = *reads(&record(host(100 * MS))).iter().find(quiet).unwrap();

    let lost_in_the_read = |link_up_ns: u64| {
        let mut host = host(link_up_ns);
        let hold: Change = |host| host.held_after = Some((Part::Statistics, 12 * MS));
        host.at(read - 1, Event::Change(hold));
        // The call takes 1 us and the first read of the link 2 us more.
        cut(&mut host, read + 3 * US + 1, 5 * MS, DAMAGE);
        record(host)
    };
    let run = lost_in_the_read(100 * MS);
    let capture = run.recorded();
    // The read is not used, so the next one does not wait for its time. Without the carrier that is
    // one of the count of transmit timeouts alone.
    let next = run.times(|call| *call == Call::TxTimeouts);
    let next = next.iter().find(|at| **at > read).unwrap();
    assert!(*next < read + 30 * MS, "{next}");
    capture.assert_frames(&k1s(0..210));
    assert_eq!(capture.marks(), [(100, &*mark(1))]);
    capture.assert_totals(0, 0, &totals(1, 3));

    let run = lost_in_the_read(2 * MS);
    let capture = run.aborted(&["the link was back"]);
    capture.assert_frames(&k1s(0..100));
    assert_eq!(capture.marks(), []);
}

/// The reads of the counters while the driver knows no link speed are not used, and one is made
/// again until it is fresh.
///
/// Verifies: TOR-CAPAG-034 (holds), TOR-CAPAG-028 (holds)
#[test]
fn a_read_that_is_not_refreshed_is_made_again_and_not_used() {
    let mut host = Host::new();
    let speed: Change = |host| host.card.link = false;
    let back: Change = |host| host.card.link = true;
    host.at(READY, Event::Change(speed));
    host.at(READY + 600 * MS, Event::Change(back));
    host.at(READY + 3 * S, Event::Stop);
    let run = record(host);
    run.recorded().assert_totals(0, 0, NO_LOSS);
    let reads = run.times(|call| *call == Call::Card);
    let count = |during: Range<u64>| reads.iter().filter(|at| during.contains(at)).count();
    // One in each pass, which waits 4 ms, against one in 250 ms.
    assert!(count(READY + 300 * MS..READY + 600 * MS) > 50, "{reads:?}");
    assert!(count(READY + S..READY + 2 * S) <= 5, "{reads:?}");
}
