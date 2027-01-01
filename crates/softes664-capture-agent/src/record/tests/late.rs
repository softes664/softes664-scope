// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! Losses of the link that a pass finds late or together with something else: which are marked
//! behind the frames of its two looks, and which end the recording, since their place is not
//! certain (TOR-CAPAG-027, TOR-CAPAG-046).

use super::*;
use crate::sim::{LockWait, STEP_NS};

/// The mark of one loss.
const MARK: &str = "softes664-link/1 losses=1";
/// The totals of a recording with one loss.
const ONE_LOSS: &str = "softes664-link/1 losses=1 damaged=0";

/// A host with the frames 0 to 99 of K1 from the ready point on, 1 ms apart, then none, whose reads
/// of the carrier in a pass wait for the lock of the kernel as `lock_wait_ns` says.
fn half_of_k1(lock_wait_ns: LockWait) -> Host {
    let mut host = Host::new();
    host.lock_wait_ns = lock_wait_ns;
    send(&mut host, READY, MS, &k1s(0..100));
    host
}

/// No wait.
const FREE: LockWait = |_, _| 0;
/// Every read of the carrier in a pass waits 50 ms.
const WAITS_50_MS: LockWait = |_, call| if call == Call::Link { 50 * MS } else { 0 };
/// Every read of the carrier in a pass waits 80 ms.
const WAITS_80_MS: LockWait = |_, call| if call == Call::Link { 80 * MS } else { 0 };

/// The begin of the first call `call` later than 1 s after the ready point in a recording of
/// [`half_of_k1`]: the same for every recording that is the same up to there.
fn begin_of(call: Call, lock_wait_ns: LockWait) -> u64 {
    let mut host = half_of_k1(lock_wait_ns);
    host.at(READY + 3 * S, Event::Stop);
    let times = record(host).times(|other| *other == call);
    *times.iter().find(|at| **at > READY + S).unwrap()
}

/// The restart of another port holds the lock of the kernel at a cut, and the read of the carrier or
/// that of the counters waits for it while the count rises. The last frame of before the cut
/// reaches the socket during the wait.
///
/// Verifies: TOR-CAPAG-027 (holds), TOR-CAPAG-028 (holds), TOR-CAPAG-029 (holds),
/// TOR-CAPAG-046 (holds)
#[test]
fn a_loss_while_the_lock_of_the_kernel_is_held_is_marked() {
    // A read of the counters takes 3 us up to its first read of the carrier.
    for (call, into_ns) in [(Call::Link, 0), (Call::Card, 3 * STEP_NS + 1)] {
        let read_ns = begin_of(call, FREE);
        for held_ns in [50 * MS, 75 * MS] {
            let mut host = half_of_k1(FREE);
            host.lock(read_ns + into_ns, held_ns);
            host.at(read_ns - 3 * MS, Event::Late(k1(100), 10 * MS));
            // The carrier goes 3 ms after the cut.
            let back = cut(&mut host, read_ns - 2 * MS, S, DAMAGE);
            send(&mut host, back + 30 * MS, MS, &k1s(101..210));
            host.at(back + 3 * S, Event::Stop);
            let run = record(host);
            let capture = run.recorded();
            capture.assert_frames(&k1s(0..210));
            assert_eq!(capture.marks(), [(101, MARK)], "{call:?}, {held_ns} ns");
            capture.assert_totals(0, 0, "softes664-link/1 losses=1 damaged=3");
            let reads = run.times(|call| *call == Call::Link);
            let long = reads.windows(2).filter(|pair| pair[1] - pair[0] >= held_ns);
            assert_eq!(long.count(), 1, "the wait of {held_ns} ns: {reads:?}");
        }
    }
}

/// The frame reaches the socket after the first look of the pass and after its count is read.
///
/// Verifies: TOR-CAPAG-027 (holds), TOR-CAPAG-029 (holds), TOR-CAPAG-046 (holds)
#[test]
fn a_frame_that_comes_between_the_two_looks_lies_before_the_mark() {
    let read_ns = begin_of(Call::Link, FREE);
    let mut host = half_of_k1(FREE);
    let back = cut(&mut host, read_ns - 3 * MS - 1, S, Counts::default());
    // The call takes 1 us, its read of the count another.
    let between_ns = read_ns + 2 * STEP_NS + 1;
    let sent_ns = read_ns - 4 * MS;
    host.at(sent_ns, Event::Late(k1(100), between_ns - sent_ns));
    send(&mut host, back + 30 * MS, MS, &k1s(101..210));
    host.at(back + S, Event::Stop);
    let run = record(host);
    let capture = run.recorded();
    capture.assert_frames(&k1s(0..210));
    assert_eq!(capture.marks(), [(101, MARK)]);
    capture.assert_totals(0, 0, ONE_LOSS);

    // The pass: both looks, and only then the write; no other pass looks twice.
    let host = run.host();
    let place = host.log.iter().position(|(at, _)| *at == read_ns).unwrap();
    let pass: Vec<Call> = host.log[place - 1..]
        .iter()
        .map(|(_, call)| *call)
        .collect();
    assert_eq!(
        pass[..4],
        [Call::Ready, Call::Link, Call::Ready, Call::Link]
    );
    assert!(matches!(pass[4..6], [Call::Append(_), Call::Release(1)]));
    let count = |call: Call| host.log.iter().filter(|(_, other)| *other == call).count();
    assert_eq!(count(Call::Ready), count(Call::RawNs) + 1);
}

/// TVP-CAPAG-053: the program is held over a cut under traffic.
///
/// Verifies: TOR-CAPAG-027 (holds), TOR-CAPAG-029 (holds), TOR-CAPAG-046 (holds)
#[test]
fn the_frames_that_waited_in_a_hold_with_a_loss_lie_before_the_mark() {
    for held_ns in [30 * MS, 100 * MS, 190 * MS] {
        let mut host = Host::new();
        let cut_ns = READY + 2 * S + 100 * US;
        host.hold(cut_ns - 10 * MS, held_ns);
        let back = cut(&mut host, cut_ns, S, DAMAGE);
        let sent = k6_during(READY..back + 2 * S);
        send_at(&mut host, &sent);
        host.at(back + 3 * S, Event::Stop);
        let capture = record(host).recorded();
        let arrived = sent.iter().filter(|(at, _)| !(cut_ns..back).contains(at));
        let frames: Vec<Vec<u8>> = arrived.map(|(_, frame)| frame.clone()).collect();
        capture.assert_frames(&frames);
        let before = sent.iter().filter(|(at, _)| *at < cut_ns).count();
        assert_eq!(capture.marks(), [(before, MARK)], "held for {held_ns} ns");
        capture.assert_totals(0, 0, "softes664-link/1 losses=1 damaged=3");
    }
}

/// TVP-CAPAG-054: every read of the carrier in a pass takes 80 ms, so the second one ends more than
/// 200 ms after the read before the pass, and the count before it is read in time.
///
/// Verifies: TOR-CAPAG-027 (holds), TOR-CAPAG-029 (holds), TOR-CAPAG-046 (holds)
#[test]
fn a_wait_in_the_second_read_of_the_carrier_does_not_count() {
    let read_ns = begin_of(Call::Link, WAITS_80_MS);
    // At once after the read of the count, and at the end of the pass.
    for into_ns in [3 * STEP_NS, 40 * MS, 80 * MS] {
        let mut host = half_of_k1(WAITS_80_MS);
        let gone_ns = read_ns + into_ns;
        let back = cut(&mut host, gone_ns - 3 * MS, S, Counts::default());
        send(&mut host, back + S, MS, &k1s(100..210));
        host.at(back + 3 * S, Event::Stop);
        let run = record(host);
        let capture = run.recorded();
        capture.assert_frames(&k1s(0..210));
        assert_eq!(capture.marks(), [(100, MARK)], "{into_ns} ns");
        capture.assert_totals(0, 0, ONE_LOSS);
        // The reads of the pass before and the two of the pass that found the loss.
        let reads = run.times(|call| *call == Call::Link);
        let place = reads.iter().position(|at| *at == read_ns).unwrap();
        let [before, first, second] = [0, 1, 2].map(|i| reads[place + i]);
        assert!(first - before < 90 * MS && second - before < 180 * MS);
        assert!(second + 80 * MS - before > 200 * MS, "{reads:?}");
    }
}

/// TVP-CAPAG-055: one condition does not hold in each, and the pass is short.
///
/// Verifies: TOR-CAPAG-004 (holds), TOR-CAPAG-046 (fails)
#[test]
fn a_loss_whose_place_is_not_certain_aborts() {
    const TWO: &str = "2 losses of the link were found at once";
    const AGAIN: &str = "the link was lost again";
    const BACK: &str = "the link was back";
    let lost: Change = |host| host.card.carrier_off();
    let lost_twice: Change = |host| {
        host.card.carrier_off();
        host.card.losses += 1;
    };
    let counted: Change = |host| host.card.losses += 1;
    let back: Change = |host| host.card.carrier = true;
    let gone: Change = |host| host.card.carrier = false;
    /// How the reads wait, what happens just before a read of the count, what so long after that, and
    /// the cause named.
    type Case = (LockWait, Change, Option<(u64, Change)>, &'static str);
    let cases: [Case; 5] = [
        (FREE, lost_twice, None, TWO),
        (WAITS_50_MS, lost, Some((25 * MS, counted)), AGAIN),
        (FREE, counted, None, BACK),
        (WAITS_50_MS, lost, Some((80 * MS, back)), BACK),
        (WAITS_50_MS, counted, Some((80 * MS, gone)), BACK),
    ];
    for (lock_wait_ns, first, second, words) in cases {
        let begin_ns = begin_of(Call::Link, lock_wait_ns);
        let mut host = half_of_k1(lock_wait_ns);
        host.at(begin_ns, Event::Change(first));
        if let Some((after_ns, change)) = second {
            host.at(begin_ns + after_ns, Event::Change(change));
        }
        host.at(begin_ns + 5 * S, Event::Stop);
        let run = record(host);
        assert!(run.ended_before_the_stop(), "{words}: {:?}", run.end);
        let capture = run.aborted(&[words, "not certain"]);
        capture.assert_frames(&k1s(0..100));
        assert_eq!(capture.marks(), []);
        // It gives up after the second look, which every raised count has.
        let reads = run.times(|call| *call == Call::Link);
        let last = &reads[reads.len() - 2..];
        assert_eq!(last[0], begin_ns, "{words}");
        assert!(last[1] - last[0] < 60 * MS, "{words}: {last:?}");
    }
}

/// The pass that finds the stop request finds a loss too, and a reading of the clock waits: the window
/// goes on for a pass, whose frame has the mark. Its first look begins less than 100 ms after the
/// reading and its second one later.
///
/// Verifies: TOR-CAPAG-027 (holds), TOR-CAPAG-029 (holds), TOR-CAPAG-036 (holds)
#[test]
fn both_looks_of_the_pass_that_finds_the_stop_are_one_take_begun_with_the_first() {
    let clock_ns = begin_of(Call::Clock, FREE);
    let stop_ns = clock_ns + 60 * MS;
    let mut host = half_of_k1(FREE);
    host.at(stop_ns, Event::Stop);
    // The lock is held from the first read of the carrier on, and the link is back in the wait
    // after the pass.
    host.lock(stop_ns + STEP_NS, 50 * MS);
    let gone_ns = stop_ns - 500 * US;
    host.at(gone_ns - 3 * MS, Event::Cut);
    host.at(stop_ns + 51 * MS, Event::Change(|host| host.cable = true));
    host.at(stop_ns + 51 * MS, Event::LinkUp);
    host.at(stop_ns + 52 * MS, Event::Frame(k1(100)));
    let run = record(host);
    let capture = run.recorded();
    capture.assert_frames(&k1s(0..101));
    assert_eq!(capture.marks(), [(100, MARK)]);
    capture.assert_totals(0, 0, ONE_LOSS);
    assert_eq!(capture.clocked.last().unwrap().behind, 101);
    let looks = run.times(|call| *call == Call::Ready);
    let after: Vec<u64> = looks.into_iter().filter(|at| *at > stop_ns).collect();
    assert_eq!(
        after.len(),
        3,
        "two looks and that of the last pass: {after:?}"
    );
    assert!(after[0] < clock_ns + 100 * MS && after[1] > clock_ns + 100 * MS);
}

/// A read of the counters is made 1 s before the second look at the loss and not 1 s before the first:
/// the loss window begins with the read before it, and the damage between the two is in D.
///
/// Verifies: TOR-CAPAG-028 (holds)
#[test]
fn the_loss_window_goes_by_the_first_of_the_two_reads() {
    let mut quiet = half_of_k1(FREE);
    quiet.at(READY + 4 * S, Event::Stop);
    let quiet = record(quiet);
    let first_after = |call: Call, after_ns: u64| {
        let times = quiet.times(|other| *other == call);
        *times.iter().find(|at| **at > after_ns).unwrap()
    };
    let counters_ns = first_after(Call::Card, READY + S);
    let read_ns = first_after(Call::Link, counters_ns + 900 * MS);
    let mut host = half_of_k1(FREE);
    let error = Counts {
        errors: 1,
        ..Counts::default()
    };
    host.at(counters_ns - 100 * MS, Event::Counted(error));
    host.lock(read_ns, 150 * MS);
    let back = cut(&mut host, read_ns - 3 * MS, S, Counts::default());
    host.at(back + 3 * S, Event::Stop);
    let run = record(host);
    let reads = run.times(|call| *call == Call::Link);
    let place = reads.iter().position(|at| *at == read_ns).unwrap();
    assert!(read_ns < counters_ns + S && reads[place + 1] > counters_ns + S + 10 * MS);
    let capture = run.recorded();
    capture.assert_totals(0, 0, "softes664-link/1 losses=1 damaged=1");
}

/// The link is lost twice and is back before the end read, which looks at it once.
///
/// Verifies: TOR-CAPAG-018 (holds), TOR-CAPAG-027 (holds), TOR-CAPAG-030 (holds)
#[test]
fn losses_that_the_end_read_finds_are_in_the_totals_alone() {
    let mut host = half_of_k1(FREE);
    host.link_up_ns = 100 * MS;
    let stop_ns = READY + S;
    host.at(stop_ns, Event::Stop);
    let back = cut(&mut host, stop_ns + 200 * MS, 10 * MS, Counts::default());
    cut(&mut host, back + 100 * MS, 10 * MS, Counts::default());
    let run = record(host);
    let capture = run.recorded();
    capture.assert_frames(&k1s(0..100));
    assert_eq!(capture.marks(), []);
    capture.assert_totals(0, 0, "softes664-link/1 losses=2 damaged=0");
    let looks = run.times(|call| *call == Call::Ready);
    assert!(*looks.last().unwrap() < stop_ns + 110 * MS, "{looks:?}");
}
