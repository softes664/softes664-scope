// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! What a pass does and how long the reads may be apart, under traffic that never ends, while a whole
//! ring is written and while the lock of the kernel is held, and what the stop request leaves in the
//! file.

use super::*;
use crate::ends::Abort;
use crate::sim::{LockWait, Part, STEP_NS, Trouble};

/// The most bytes of one write: 1 MiB and the frame that reaches it, at most 1518 bytes with the 32
/// of its block and 3 of padding.
const WRITE_MAX_BYTES: usize = 1_048_576 + 1_553;

/// The short frames `numbers`.
fn short(numbers: Range<u32>) -> Vec<Vec<u8>> {
    let frame = |number| known(number, 60, [0x03, 0, 0, 0, 0, 0x01], &[]);
    numbers.map(frame).collect()
}

/// The calls of `run` from the bind to the last read of the drops, with their times.
fn window(run: &Run) -> Vec<(u64, Call)> {
    let host = run.host();
    let place = |call: Call| host.log.iter().rposition(|(_, other)| *other == call);
    let (bind, end) = (place(Call::Bind).unwrap(), place(Call::Drops).unwrap());
    host.log[bind..=end].to_vec()
}

/// The longest time between two calls that are `call`, from the first entry of `log` on.
fn longest_gap(log: &[(u64, Call)], call: Call) -> u64 {
    longest_gap_of(log, &[call])
}

/// The longest time between two calls that are one of `calls`, from the first entry of `log` on.
fn longest_gap_of(log: &[(u64, Call)], calls: &[Call]) -> u64 {
    let mut before = log[0].0;
    let mut longest = 0;
    for (at, _) in log.iter().filter(|(_, other)| calls.contains(other)) {
        longest = longest.max(at - before);
        before = *at;
    }
    longest
}

/// The calls of each pass of `log`, without the look for the stop request with which it begins.
fn passes(log: &[(u64, Call)]) -> Vec<Vec<Call>> {
    let calls: Vec<Call> = log.iter().map(|(_, call)| *call).collect();
    let begins = |call: &Call| *call == Call::StopRequested;
    let parts = calls.split(begins).map(<[Call]>::to_vec);
    // Before the first pass there are the bind, the write of the first two blocks and the first
    // reading of the clock.
    parts.filter(|calls| calls.contains(&Call::Ready)).collect()
}

/// Verifies: TOR-CAPAG-027 (holds), TOR-CAPAG-022 (holds)
#[test]
fn a_pass_takes_the_frames_reads_the_loss_count_and_only_then_writes() {
    let mut host = Host::new();
    k1_recording(&mut host);
    let run = record(host);
    run.recorded();
    let mut with_frames = 0;
    for pass in passes(&window(&run)) {
        assert_eq!(pass[..3], [Call::RawNs, Call::Ready, Call::Link]);
        let once = |call: Call| pass.iter().filter(|other| **other == call).count() == 1;
        assert!(once(Call::Ready) && once(Call::Link), "{pass:?}");
        // It waits only when it took no frame, and at most 5 ms.
        if pass.contains(&Call::Release(1)) {
            assert!(matches!(pass[3], Call::Append(_)), "{pass:?}");
            assert_eq!(pass[4], Call::Release(1));
            assert!(!pass.iter().any(|call| matches!(call, Call::Wait(_))));
            with_frames += 1;
        } else if let Some(Call::Wait(ms)) = pass.last() {
            assert!((1..=5).contains(ms), "{ms} ms");
        } else {
            assert_eq!(pass.last(), Some(&Call::Drops), "the last pass");
        }
    }
    assert_eq!(with_frames, 210);
}

/// More frames arrive during a write than the ring holds.
///
/// Verifies: TOR-CAPAG-027 (holds), TOR-CAPAG-019 (holds)
#[test]
fn a_pass_takes_at_most_one_lap_of_the_ring() {
    let mut host = Host::new();
    host.slots = 50;
    host.write_ns = MS;
    let sent = short(0..30_000);
    send(&mut host, READY, 10 * US, &sent);
    host.at(READY + 200 * MS, Event::Stop);
    let run = record(host);
    let capture = run.recorded();
    let taken: Vec<usize> = passes(&window(&run))
        .iter()
        .map(|pass| {
            let released = pass.iter().map(|call| match call {
                Call::Release(count) => *count,
                _ => 0,
            });
            released.sum()
        })
        .collect();
    assert_eq!(taken.iter().max(), Some(&50));
    assert_eq!(taken.iter().sum::<usize>(), capture.packets.len());
    // It ends though the traffic does not.
    assert!(run.host().now_ns < READY + 200 * MS + S + 10 * MS);
}

/// Every pass finds a frame, so none waits, and every write takes its time.
///
/// Verifies: TOR-CAPAG-019 (holds), TOR-CAPAG-028 (holds), TOR-CAPAG-032 (holds)
#[test]
fn the_reads_keep_their_times_under_traffic_that_never_ends() {
    let mut host = Host::new();
    host.write_ns = 5 * MS;
    let sent = short(0..12_500);
    send(&mut host, READY, 2 * MS, &sent);
    host.at(READY + 26 * S, Event::Stop);
    let run = record(host);
    run.recorded().assert_frames(&sent);
    let traffic: Vec<(u64, Call)> = window(&run)
        .into_iter()
        .filter(|(at, _)| (READY + 10 * MS..READY + 25 * S).contains(at))
        .collect();
    assert!(
        !traffic
            .iter()
            .any(|(_, call)| matches!(call, Call::Wait(_)))
    );
    let log = window(&run);
    for call in [Call::Card, Call::Clock] {
        let gap = longest_gap(&log, call);
        assert!((250 * MS..=500 * MS).contains(&gap), "{call:?}: {gap} ns");
    }
    let gap = longest_gap(&log, Call::Drops);
    assert!((10 * S..=60 * S).contains(&gap), "drops: {gap} ns");
}

/// The count of transmit timeouts and the clock of the card, before, in and after a cut.
///
/// Verifies: TOR-CAPAG-032 (holds)
#[test]
fn the_reads_of_the_clock_keep_their_times_without_the_carrier() {
    let mut host = Host::new();
    let gone = READY + 330 * MS;
    let back = cut(&mut host, gone, 5 * S, Counts::default());
    host.at(back + 2 * S, Event::Stop);
    let run = record(host);
    run.recorded();
    let log = window(&run);
    let without = |(at, call): &&(u64, Call)| {
        (gone + 10 * MS..back).contains(at) && *call == Call::TxTimeouts
    };
    assert!(log.iter().filter(without).count() >= 10);
    for calls in [&[Call::Card, Call::TxTimeouts][..], &[Call::Clock]] {
        let gap = longest_gap_of(&log, calls);
        assert!(gap <= 500 * MS, "{calls:?}: {gap} ns");
    }
}

/// The first reads in the window are timed from the start read, not from the bind.
///
/// Verifies: TOR-CAPAG-028 (holds), TOR-CAPAG-032 (holds)
#[test]
fn a_bind_that_takes_long_does_not_put_the_first_reads_off() {
    let mut host = Host::new();
    host.trouble(Call::Bind, 0, Trouble::Takes(300 * MS));
    host.at(READY + S, Event::Stop);
    let run = record(host);
    run.recorded();
    for call in [Call::Card, Call::Clock] {
        let reads = run.times(|other| *other == call);
        let first = reads[1] - reads[0];
        assert!(
            (300 * MS..=500 * MS).contains(&first),
            "{call:?}: {first} ns"
        );
    }
}

/// Verifies: TOR-CAPAG-019 (holds), TOR-CAPAG-028 (holds), TOR-CAPAG-032 (holds)
#[test]
fn the_reads_that_fall_due_while_a_whole_ring_is_written_are_made_between_its_parts() {
    // A write of 100 ms, and one that is blocked so long that the ring takes more than a minute.
    for write_ns in [100 * MS, 2 * S] {
        let mut host = Host::new();
        host.hold(READY, S);
        let sent: Vec<Vec<u8>> = (0..32_768).map(k6).collect();
        send(&mut host, READY, 10 * US, &sent);
        host.at(
            READY + 900 * MS,
            Event::Change(if write_ns < S {
                |host| host.write_ns = 100 * MS
            } else {
                |host| host.write_ns = 2 * S
            }),
        );
        host.at(READY + 200 * S, Event::Stop);
        let run = record(host);
        let capture = run.recorded();
        assert_eq!(capture.packets.len(), sent.len());
        capture.assert_totals(0, 0, NO_LOSS);

        let log = window(&run);
        let whole = passes(&log)
            .into_iter()
            .max_by_key(Vec::len)
            .expect("a pass wrote the ring");
        let sizes = whole.iter().filter_map(|call| match call {
            Call::Append(bytes) => Some(*bytes),
            _ => None,
        });
        assert!(sizes.clone().count() > 40, "{whole:?}");
        assert!(sizes.max().unwrap() <= WRITE_MAX_BYTES);
        let begin = log.iter().position(|(at, _)| *at > READY + S).unwrap();
        let bound = if write_ns < S {
            500 * MS
        } else {
            // A write that is blocked is time held. A pass makes that of its last frames and that of
            // the readings of the clock one after the other.
            2 * write_ns + 250 * MS
        };
        for call in [Call::Card, Call::Clock] {
            let gap = longest_gap(&log[begin..], call);
            assert!(gap <= bound, "{call:?}: {gap} ns");
        }
        let gap = longest_gap(&log, Call::Drops);
        assert!(gap <= 60 * S, "drops: {gap} ns");
    }
}

/// The program is held until after the stop request, and the write of the last frames is blocked
/// for 2 s while frames go on arriving.
///
/// Verifies: TOR-CAPAG-019 (holds), TOR-CAPAG-022 (holds), TOR-CAPAG-027 (holds)
#[test]
fn the_last_pass_writes_what_waits_and_counts_every_drop_up_to_its_end() {
    let mut host = Host::new();
    host.slots = 100;
    let sent: Vec<(u64, Vec<u8>)> = (READY + 500 * US..)
        .step_by(1_000_000)
        .zip((0..6_000).map(k6))
        .collect();
    send_at(&mut host, &sent);
    let stop = READY + S;
    host.hold(stop - 50 * MS, 51 * MS);
    host.at(stop, Event::Stop);
    host.at(
        stop,
        Event::Change(|host| host.trouble(Call::Append(0), 0, Trouble::Takes(2 * S))),
    );
    let run = record(host);
    let capture = run.recorded();

    let last = |is_it: fn(&Call) -> bool| *run.times(is_it).last().unwrap() + STEP_NS;
    let taken_at = last(|call| *call == Call::Ready);
    let released_at = last(|call| matches!(call, Call::Release(_)));
    let read_at = last(|call| *call == Call::Drops);
    assert!(taken_at > stop && released_at > taken_at + 2 * S);
    let by = |time: u64| sent.iter().filter(|(at, _)| *at <= time).count();
    let frames: Vec<Vec<u8>> = sent.iter().map(|(_, frame)| frame.clone()).collect();
    capture.assert_frames(&frames[..by(taken_at)]);

    // No frame came between the release and the read, so each found the ring as during the write.
    assert_eq!(by(read_at), by(released_at));
    let waiting = by(taken_at) - by(stop - 50 * MS);
    let dropped = by(read_at) - by(taken_at) - (100 - waiting);
    assert!(waiting >= 50 && dropped > 1_000, "{waiting}, {dropped}");
    capture.assert_totals(0, u64::try_from(dropped).unwrap(), NO_LOSS);
}

/// Verifies: TOR-CAPAG-022 (holds), TOR-CAPAG-027 (holds)
#[test]
fn a_frame_that_comes_before_the_stop_request_is_recorded_at_every_step_of_a_pass() {
    let quiet = || {
        let mut host = Host::new();
        host.at(READY + S, Event::Stop);
        host
    };
    let begins = record(quiet()).times(|_| true);
    let mut steps = 0;
    for at in begins {
        if (READY..READY + 300 * MS).contains(&at) && (at < READY + 10 * MS || at % 7 == 0) {
            let mut host = quiet();
            host.at(at + 1, Event::Frame(k1(0)));
            host.at(at + 2, Event::Stop);
            record(host).recorded().assert_frames(&k1s(0..1));
            steps += 1;
        }
    }
    assert!(steps > 10, "{steps} steps");
}

/// TVP-CAPAG-051: the stop request comes in the bind, after the last look for it. The one pass that
/// finds it takes what came since the bind.
///
/// Verifies: TOR-CAPAG-003 (holds), TOR-CAPAG-005 (holds), TOR-CAPAG-024 (holds),
/// TOR-CAPAG-030 (holds), TOR-CAPAG-036 (holds)
#[test]
fn a_stop_request_in_the_bind_ends_a_recording() {
    const BIND_NS: u64 = 5 * S;
    for mode in [Mode::Adapter, Mode::Host] {
        let begin = |run: &Run, call: Call| run.times(|other| *other == call)[0];
        let mut quiet = Host::new();
        quiet.at(READY, Event::Stop);
        let bind_ns = begin(&run_with(quiet, Some(mode), CFG_1), Call::Bind);
        let stopped = |sent: &[(u64, Vec<u8>)]| {
            let mut host = Host::new();
            host.trouble(Call::Bind, 0, Trouble::Takes(BIND_NS));
            host.at(bind_ns + 2 * S, Event::Stop);
            send_at(&mut host, sent);
            let run = run_with(host, Some(mode), CFG_1);
            assert_eq!(run.end, End::Recorded);
            assert_eq!(begin(&run, Call::Bind), bind_ns);
            assert_eq!(passes(&window(&run)).len(), 1, "it ends at once");
            run
        };

        let run = stopped(&[]);
        let capture = run.recorded();
        assert_eq!(capture.packets, []);
        assert_eq!(capture.clocked, []);
        capture.assert_totals(0, 0, NO_LOSS);

        // Just after the bind and just before the frames are taken.
        let bound_ns = bind_ns + STEP_NS + BIND_NS;
        let taken_ns = begin(&run, Call::Ready);
        assert!(taken_ns > bound_ns);
        let capture = stopped(&[(bound_ns + 1, k1(0)), (taken_ns + 1, k1(1))]).recorded();
        capture.assert_frames(&k1s(0..2));
        assert_eq!(capture.marks(), []);
        capture.assert_totals(0, 0, NO_LOSS);
    }
}

/// The recorder's own change of the queues has taken the link away, and it is back neither after the
/// wait for it nor at the end read of a recording that the stop request in the bind ends.
///
/// Verifies: TOR-CAPAG-004 (holds), TOR-CAPAG-005 (fails), TOR-CAPAG-021 (fails),
/// TOR-CAPAG-034 (fails)
#[test]
fn a_stop_request_in_the_bind_without_the_link_aborts() {
    for mode in [Mode::Adapter, Mode::Host] {
        let mut host = Host::new();
        host.card.queues = 2;
        host.steering = vec![[0, 0]; 2];
        host.trouble(Call::Bind, 0, Trouble::Takes(S));
        // The set-up takes 3 s of this, its wait for the link, and the bind the rest.
        let stop_ns = 3_500 * MS;
        host.at(stop_ns, Event::Stop);
        host.link_up_ns = 8 * S;
        let run = run_with(host, Some(mode), CFG_1);
        let bind_ns = run.times(|call| *call == Call::Bind)[0];
        assert!((bind_ns..bind_ns + S).contains(&stop_ns), "{bind_ns}");
        let capture = run.aborted(&["the carrier is absent at the end read"]);
        assert_eq!(capture.packets, []);
        assert_eq!(run.host().card.restarts, 1);
    }
}

/// Each lets every read that needs the lock of the kernel wait for it so long.
const LOCK_WAITS: [Change; 4] = [
    |host| host.lock_wait_ns = |_, _| 30 * MS,
    |host| host.lock_wait_ns = |_, _| 90 * MS,
    |host| host.lock_wait_ns = |_, _| 150 * MS,
    |host| host.lock_wait_ns = |_, _| 400 * MS,
];

/// Records with `lock_wait` from the ready point on for 20 s, a frame coming every 2 ms, and asserts
/// that nothing is missing or marked. The calls while the reads waited.
fn recorded_with(lock_wait: Change) -> Vec<(u64, Call)> {
    let free: Change = |host| host.lock_wait_ns = |_, _| 0;
    let end = READY + 20 * S;
    let mut host = Host::new();
    host.at(READY, Event::Change(lock_wait));
    host.at(end, Event::Change(free));
    let sent = short(0..10_500);
    send(&mut host, READY, 2 * MS, &sent);
    host.at(READY + 23 * S, Event::Stop);
    let run = record(host);
    let capture = run.recorded();
    capture.assert_frames(&sent);
    assert_eq!(capture.marks(), []);
    capture.assert_totals(0, 0, NO_LOSS);
    let mut log = window(&run);
    log.retain(|(at, _)| (READY..end).contains(at));
    log
}

/// TVP-CAPAG-052, the first agent: a second one sets its port up, and while a change of that port
/// holds the lock of the kernel, the carrier and the driver do not answer. The loss count stays.
///
/// Verifies: TOR-CAPAG-005 (holds), TOR-CAPAG-027 (holds), TOR-CAPAG-030 (holds),
/// TOR-CAPAG-032 (holds)
#[test]
fn waits_for_the_lock_of_the_kernel_without_a_loss_change_nothing() {
    for lock_wait in LOCK_WAITS {
        let log = recorded_with(lock_wait);
        let reads = log.iter().filter(|(_, call)| *call == Call::Link);
        let begins: Vec<u64> = reads.map(|(at, _)| *at).collect();
        let long = begins
            .windows(2)
            .filter(|pair| pair[1] - pair[0] > 200 * MS);
        assert!(long.count() >= 5, "passes above 200 ms: {begins:?}");
    }
}

/// The most time without a good sample of the clock of the card that waits for the lock of the kernel
/// can make, each too short to be taken for time held (100 ms): up to a look just before the read of
/// the clock is due, then 99 ms to the next look, then 99 ms in the read of the counters before that
/// of the clock.
///
/// Verifies: TOR-CAPAG-032 (holds)
#[test]
fn waits_too_short_for_time_held_do_not_put_the_clock_off_for_500_ms() {
    let log = recorded_with(|host| {
        host.lock_wait_ns = |host, call| {
            let mut calls = host.log.iter().rev();
            let read = calls.find(|(_, call)| *call == Call::Clock).unwrap();
            let left_ns = (249 * MS).saturating_sub(host.now_ns - read.0);
            match call {
                Call::Link if left_ns > 0 => left_ns.min(95 * MS),
                Call::Link => 99 * MS,
                // One of the six waits of the read.
                Call::Card if left_ns == 0 => 99 * MS / 6,
                _ => 0,
            }
        }
    });
    let first = log.iter().position(|(_, call)| *call == Call::Clock);
    let gap = longest_gap(&log[first.unwrap()..], Call::Clock);
    assert!((440 * MS..500 * MS).contains(&gap), "{gap} ns");
}

/// The waits of `NS` for the lock of the kernel from the making of the file, which the start reads
/// follow, to the end of the first pass.
fn waits_at_the_start<const NS: u64>(host: &Host, _: Call) -> u64 {
    let calls = || host.log.iter().map(|(_, call)| *call);
    let since_file = calls().skip_while(|call| *call != Call::Create);
    let passes = since_file.filter(|call| *call == Call::Link).count();
    if calls().any(|call| call == Call::Create) && passes <= 1 {
        NS
    } else {
        0
    }
}

/// The start reads and the first pass wait while a second recorder sets its port up.
///
/// Verifies: TOR-CAPAG-024 (holds), TOR-CAPAG-027 (holds), TOR-CAPAG-032 (holds)
#[test]
fn waits_for_the_lock_of_the_kernel_at_the_start_change_nothing() {
    let waits: [(u64, LockWait); 4] = [
        (30 * MS, waits_at_the_start::<{ 30 * MS }>),
        (90 * MS, waits_at_the_start::<{ 90 * MS }>),
        (150 * MS, waits_at_the_start::<{ 150 * MS }>),
        (400 * MS, waits_at_the_start::<{ 400 * MS }>),
    ];
    for mode in [Mode::Adapter, Mode::Host] {
        for (wait_ns, lock_wait_ns) in waits {
            let mut host = Host::new();
            host.lock_wait_ns = lock_wait_ns;
            let begin = READY + 10 * S;
            send(&mut host, begin, MS, &k1s(0..210));
            host.at(begin + 2 * S, Event::Stop);
            let run = run_with(host, Some(mode), CFG_1);
            let capture = run.recorded();
            capture.assert_frames(&k1s(0..210));
            assert_eq!(capture.marks(), []);
            capture.assert_totals(0, 0, NO_LOSS);
            let first = |call: Call| run.times(|other| *other == call)[0];
            assert!(first(Call::Bind) - first(Call::Card) >= 6 * wait_ns);
            let mut calls = window(&run).into_iter();
            let (link_ns, _) = calls.find(|(_, call)| *call == Call::Link).unwrap();
            assert!(calls.next().unwrap().0 - link_ns >= wait_ns);
        }
    }
}

/// The neighbour of TVP-CAPAG-052: the link is lost while the reads wait, those of the counters and
/// that of the carrier one after the other, for more than 200 ms in all. The file has every frame
/// but those of the pass that finds the loss.
///
/// Verifies: TOR-CAPAG-004 (holds), TOR-CAPAG-046 (fails)
#[test]
fn a_loss_during_long_waits_for_the_lock_of_the_kernel_aborts() {
    for lock_wait in LOCK_WAITS {
        let mut host = Host::new();
        let sent = short(0..3_000);
        send(&mut host, READY, 2 * MS, &sent);
        host.at(READY, Event::Change(lock_wait));
        let cut_ns = READY + 3 * S;
        host.at(cut_ns, Event::Cut);
        host.at(READY + 15 * S, Event::Stop);
        let run = record(host);
        assert!(run.ended_before_the_stop());
        let capture = run.aborted(&["loss", "too late"]);
        assert!(matches!(run.end, End::Aborted(Abort::LossLate { .. })));
        assert_eq!(capture.marks(), []);
        let taken = run.times(|call| *call == Call::Ready);
        // The last two looks are those of the pass that found the loss.
        let written_until = taken[taken.len() - 3] + STEP_NS;
        let arrived = written_until.min(cut_ns) - READY;
        let count = usize::try_from(arrived / (2 * MS)).unwrap() + 1;
        assert!(count > 1, "a pass before the loss had frames");
        capture.assert_frames(&sent[..count]);
    }
}

/// Verifies: TOR-CAPAG-021 (fails), TOR-CAPAG-004 (holds)
#[test]
fn a_read_between_the_parts_of_a_ring_that_fails_aborts_with_the_parts_before_it() {
    let mut host = Host::new();
    host.hold(READY, S);
    let sent: Vec<Vec<u8>> = (0..32_768).map(k6).collect();
    send(&mut host, READY, 10 * US, &sent);
    host.at(
        READY + 900 * MS,
        Event::Change(|host| host.write_ns = 100 * MS),
    );
    host.at(
        READY + 2 * S,
        Event::Change(|host| host.unreadable = Some(Part::Statistics)),
    );
    let run = record(host);
    let capture = run.aborted(&["read failed", "Statistics"]);
    let written = capture.packets.len();
    assert!((1..sent.len()).contains(&written), "{written}");
    capture.assert_frames(&sent[..written]);
}
