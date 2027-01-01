// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! Recordings without a loss: every frame whole, in order, with its stamp, and every frame that is
//! not in the file counted.

use std::io;

use super::*;
use crate::output::OutputFile;
use crate::sha256;
use crate::sim::{FILTER_ALL, SYSTEM_BEGIN_NS, SimFile, Trouble};
use crate::system::Setting;
use crate::test_util::OS_WITHOUT_VERSION;

/// The stamps that the clock of the card of `host` gives at `times`.
fn card_stamps(host: &Host, times: impl Iterator<Item = u64>) -> Vec<u64> {
    let clock = host.card.clock;
    times.map(|at| clock.at(at).cast_unsigned()).collect()
}

fn stamps(capture: &Capture) -> Vec<u64> {
    capture.packets.iter().map(|p| p.stamp_ns).collect()
}

/// The set-up line that TOR-CAPAG-013 asks for with the first line of `config`.
fn set_up_line(config: &str) -> String {
    format!(
        "softes664-capture/1 {} agent={} config_sha256={}",
        config.lines().next().unwrap(),
        env!("CARGO_PKG_VERSION"),
        sha256::hex(&sha256::digest(config.as_bytes())),
    )
}

/// Asserts that `run` recorded K1 whole, as TVP-CAPAG-001.
fn assert_k1(run: &Run) -> Capture {
    let capture = run.recorded();
    capture.assert_frames(&k1s(0..210));
    assert_eq!(capture.marks(), []);
    capture.assert_totals(0, 0, NO_LOSS);
    let rising = stamps(&capture).windows(2).all(|pair| pair[0] < pair[1]);
    assert!(rising, "the stamps rise in the order of the file");
    capture
}

/// TVP-CAPAG-001 and 015.
///
/// Verifies: TOR-CAPAG-001 (holds), TOR-CAPAG-005 (holds), TOR-CAPAG-012 (holds),
/// TOR-CAPAG-013 (holds), TOR-CAPAG-014 (holds), TOR-CAPAG-015 (holds), TOR-CAPAG-016 (holds),
/// TOR-CAPAG-019 (holds), TOR-CAPAG-020 (holds), TOR-CAPAG-022 (holds), TOR-CAPAG-025 (holds),
/// TOR-CAPAG-026 (holds), TOR-CAPAG-029 (holds), TOR-CAPAG-030 (holds)
#[test]
fn every_frame_is_recorded_whole_with_the_stamp_of_the_card() {
    let mut host = Host::new();
    assert_ne!(host.card.filter, FILTER_ALL, "only the recorder sets it");
    k1_recording(&mut host);
    let expected = card_stamps(&host, (0..210).map(|i| READY + i * MS));
    let run = record(host);
    let capture = assert_k1(&run);
    assert_eq!(stamps(&capture), expected);
    assert_eq!(capture.set_up, set_up_line(CFG_1));
    for word in ["Test Linux 26.04 LTS", "7.0.0-5-generic", "igb", "1.63"] {
        assert!(capture.system.contains(word), "{:?}", capture.system);
    }
    assert_eq!(run.host().card.filter, FILTER_ALL);
}

/// The two blocks say that the recording has begun, so they are not there before the bind.
///
/// Verifies: TOR-CAPAG-012 (holds), TOR-CAPAG-024 (holds)
#[test]
fn the_first_two_blocks_are_the_first_write_and_come_after_the_bind() {
    for mode in [Mode::Adapter, Mode::Host] {
        let mut host = Host::new();
        host.at(READY, Event::Stop);
        let run = run_with(host, Some(mode), CFG_1);
        run.recorded();
        let calls = run.calls();
        let bind = calls.iter().position(|call| *call == Call::Bind).unwrap();
        let is_write = |call: &Call| matches!(call, Call::Append(_));
        let first = calls.iter().position(is_write).unwrap();
        assert_eq!(first, bind + 1, "{:?}", &calls[bind..=first]);
        let host = run.host();
        let blocks = walk::walk(host.written()).unwrap();
        let kinds: Vec<u32> = blocks.iter().map(|block| block.kind).collect();
        assert_eq!(kinds[..2], [0x0A0D_0D0A, 1]);
        assert!(kinds[2..].iter().all(|kind| *kind == 5), "{kinds:?}");
        // The write has the first two: the length of a block lies behind its type.
        let two = whole_bytes_of(host.written(), 2);
        assert_eq!(calls[first], Call::Append(two));
    }
}

/// TVP-CAPAG-003: the line used has the largest values of the form, then the smallest.
///
/// Verifies: TOR-CAPAG-010 (holds), TOR-CAPAG-013 (holds)
#[test]
fn the_set_up_line_repeats_the_line_of_the_file_used() {
    let first = CFG_1.lines().next().unwrap();
    let evidence = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvw0123456789._:/-";
    for values in [
        format!("stamp_acc_ns=1000000 timebase_ppb=100000 evidence={evidence}"),
        "stamp_acc_ns=0 timebase_ppb=0 evidence=TVP-CAPAG/test".to_owned(),
    ] {
        let line = format!("card=8086:1521 mode=adapter {values}");
        let config = CFG_1.replacen(first, &line, 1);
        let mut host = Host::new();
        k1_recording(&mut host);
        let capture = assert_k1(&run_with(host, Some(Mode::Adapter), &config));
        assert_eq!(capture.set_up, set_up_line(&config));
        assert!(capture.set_up.contains(&values));
    }
}

/// TVP-CAPAG-011.
///
/// Verifies: TOR-CAPAG-002 (holds), TOR-CAPAG-008 (holds)
#[test]
fn a_request_without_a_mode_records_in_mode_adapter() {
    let mut host = Host::new();
    k1_recording(&mut host);
    let capture = assert_k1(&run_with(host, None, CFG_1));
    assert!(capture.set_up.contains(" mode=adapter "));
}

/// TVP-CAPAG-016 (a) and (c), and 032 right after them: the settings are right then and stay.
///
/// Verifies: TOR-CAPAG-017 (holds)
#[test]
fn settings_put_right_give_a_recording() {
    let corrections = |run: &Run| -> Vec<Call> {
        let calls = run.calls().into_iter();
        calls.filter(|c| matches!(c, Call::Correct(_))).collect()
    };
    for (name, setting) in [
        ("rx-gro", Setting::Gro),
        ("rx-vlan-hw-parse", Setting::VlanStrip),
    ] {
        let mut host = Host::new();
        host.card.on.push(name);
        k1_recording(&mut host);
        let first = record(host);
        assert_k1(&first);
        assert_eq!(corrections(&first), [Call::Correct(setting)]);

        let mut host = Host::new();
        host.card = first.host().card.clone();
        assert!(!host.card.on.contains(&name));
        // The clock of the second host begins again, and so does that of its card.
        host.card.clock = Host::new().card.clock;
        k1_recording(&mut host);
        let second = record(host);
        assert_k1(&second);
        assert_eq!(corrections(&second), []);
    }
}

/// TVP-CAPAG-019.
///
/// Verifies: TOR-CAPAG-017 (holds), TOR-CAPAG-022 (holds)
#[test]
fn frames_that_the_host_sends_are_not_recorded() {
    let mut host = Host::new();
    k1_recording(&mut host);
    for i in 0..10 {
        let own = known(i, 60, [0x03, 0, 0, 0, 0, 0x01], &[]);
        host.at(
            READY + 50 * MS + u64::from(i) * 100 * US,
            Event::OwnFrame(own),
        );
    }
    assert_k1(&record(host));
}

/// Asserts that the frames of `capture` are some of `sent` in their order, and gives their number.
fn assert_subsequence(capture: &Capture, sent: &[Vec<u8>]) -> u64 {
    let mut rest = sent.iter();
    for (i, data) in capture.data().iter().enumerate() {
        assert!(rest.any(|frame| frame == data), "frame {i} is out of order");
    }
    u64::try_from(capture.packets.len()).unwrap()
}

/// TVP-CAPAG-020 and 028, with a ring of 100 slots and two overloads of 250 frames: between them
/// the drops are read more than once, and each read sets the count back.
///
/// Verifies: TOR-CAPAG-019 (holds), TOR-CAPAG-027 (holds)
#[test]
fn every_frame_that_the_full_ring_drops_is_counted() {
    let mut host = Host::new();
    host.slots = 100;
    let sent: Vec<Vec<u8>> = (0..500).map(k6).collect();
    let second = READY + 73 * S;
    for (begin, frames) in [(READY, &sent[..250]), (second, &sent[250..])] {
        host.hold(begin, 3 * S);
        send(&mut host, begin + S, 10 * US, frames);
    }
    host.at(second + 5 * S, Event::Stop);
    let run = record(host);
    let capture = run.recorded();
    let records = assert_subsequence(&capture, &sent);
    // The ring keeps the first 100 frames of each overload.
    assert_eq!(records, 200);
    capture.assert_totals(0, 300, NO_LOSS);
    let reads = run.times(|call| *call == Call::Drops);
    let between = reads
        .iter()
        .filter(|at| (READY + 4 * S..second).contains(at));
    assert!(between.count() > 1, "reads of the drops {reads:?}");
}

/// TVP-CAPAG-021: the card has no buffer for some frames.
///
/// Verifies: TOR-CAPAG-020 (holds)
#[test]
fn frames_that_the_card_misses_are_counted() {
    let mut host = Host::new();
    k1_recording(&mut host);
    for (at, missed) in [(READY + 20 * MS, 7), (READY + S, 4)] {
        let counts = Counts {
            missed,
            ..Counts::default()
        };
        host.at(at, Event::Counted(counts));
    }
    let capture = record(host).recorded();
    capture.assert_frames(&k1s(0..210));
    capture.assert_totals(11, 0, NO_LOSS);
}

/// The end read is made 1 s after the stop: what the card counts until then is in the total.
///
/// Verifies: TOR-CAPAG-020 (holds)
#[test]
fn a_counter_that_rises_up_to_a_second_after_the_stop_is_counted() {
    let mut host = Host::new();
    host.at(READY, Event::Stop);
    let counts = Counts {
        missed: 1,
        errors: 1,
        rfc: 1,
        rjc: 1,
    };
    host.at(READY + 999 * MS, Event::Counted(counts));
    let run = record(host);
    run.recorded().assert_totals(4, 0, NO_LOSS);
    let last = |call: Call| *run.times(|other| *other == call).last().unwrap();
    assert!(last(Call::Card) >= last(Call::Drops) + S);
}

/// TVP-CAPAG-022: the frames that wait at the stop go into the file, with the stamps of their
/// arrival.
///
/// Verifies: TOR-CAPAG-016 (holds), TOR-CAPAG-019 (holds), TOR-CAPAG-027 (holds)
#[test]
fn the_frames_that_wait_at_the_stop_are_recorded() {
    for slots in [32_768, 150] {
        let mut host = Host::new();
        host.slots = slots;
        host.hold(READY, 3 * S);
        send(&mut host, READY + 100 * MS, MS, &k1s(0..210));
        host.at(READY + 1310 * MS, Event::Stop);
        let all = card_stamps(&host, (0..210).map(|i| READY + (100 + i) * MS));
        let capture = record(host).recorded();
        let held = slots.min(210);
        capture.assert_frames(&k1s(0..210)[..held]);
        assert_eq!(stamps(&capture), all[..held]);
        let dropped = u64::try_from(210 - held).unwrap();
        capture.assert_totals(0, dropped, NO_LOSS);
    }
}

/// TVP-CAPAG-024: two runs give one capture but for the stamps.
///
/// Verifies: TOR-CAPAG-001 (holds), TOR-CAPAG-014 (holds)
#[test]
fn a_second_run_gives_the_same_capture_but_for_its_stamps() {
    let [first, second] = [0, 77_000].map(|later_ns| {
        let mut host = Host::new();
        host.card.clock.set(1_000_000_000_000 + later_ns, 0);
        k1_recording(&mut host);
        assert_k1(&record(host))
    });
    assert_eq!(first.data(), second.data());
    assert_eq!((first.system, first.set_up), (second.system, second.set_up));
    assert_ne!(first.packets[0].stamp_ns, second.packets[0].stamp_ns);
}

/// TVP-CAPAG-031: the frames of K1, but frame 50 is too long: the card discards and counts it.
///
/// Verifies: TOR-CAPAG-020 (holds), TOR-CAPAG-028 (holds), TOR-CAPAG-030 (holds)
#[test]
fn a_damaged_frame_without_a_loss_is_a_drop_of_the_card() {
    let long = Counts {
        errors: 1,
        ..Counts::default()
    };
    let mut host = Host::new();
    let mut sent = k1s(0..210);
    send(&mut host, READY, MS, &sent[..50]);
    host.at(READY + 50 * MS, Event::Counted(long));
    send(&mut host, READY + 51 * MS, MS, &sent[51..]);
    host.at(READY + 4 * S, Event::Stop);
    sent.remove(50);
    let capture = record(host).recorded();
    capture.assert_frames(&sent);
    capture.assert_totals(1, 0, NO_LOSS);
}

/// TVP-CAPAG-043.
///
/// Verifies: TOR-CAPAG-012 (holds), TOR-CAPAG-030 (holds)
#[test]
fn a_recording_without_a_frame_has_a_statistics_block_of_time_0() {
    let mut host = Host::new();
    host.at(READY + 2 * S, Event::Stop);
    let capture = record(host).recorded();
    assert_eq!(capture.packets, []);
    assert_eq!(capture.statistics.as_ref().unwrap().stamp_ns, 0);
    capture.assert_totals(0, 0, NO_LOSS);
}

/// TVP-CAPAG-044 (a).
///
/// Verifies: TOR-CAPAG-014 (holds)
#[test]
fn a_version_that_the_system_does_not_name_is_left_out() {
    let mut host = Host::new();
    host.os_release = OS_WITHOUT_VERSION.into();
    k1_recording(&mut host);
    let system = assert_k1(&record(host)).system;
    assert!(system.starts_with("TVP Linux; "), "{system}");
    assert!(system.contains("7.0.0-5-generic"), "{system}");
    assert!(!system.contains("99.98"), "{system}");
}

/// TVP-CAPAG-045: a write that the system blocks for 3 s is time held, no fault.
///
/// Verifies: TOR-CAPAG-027 (holds), TOR-CAPAG-028 (holds), TOR-CAPAG-032 (holds),
/// TOR-CAPAG-033 (holds)
#[test]
fn a_write_that_is_blocked_for_seconds_is_no_abort() {
    let mut host = Host::new();
    let sent = k6_during(READY..READY + 6 * S);
    send_at(&mut host, &sent);
    host.at(
        READY + 2 * S,
        Event::Change(|host| host.trouble(Call::Append(0), 0, Trouble::Takes(3 * S))),
    );
    host.at(READY + 8 * S, Event::Stop);
    let run = record(host);
    let capture = run.recorded();
    let frames: Vec<Vec<u8>> = sent.into_iter().map(|(_, frame)| frame).collect();
    capture.assert_frames(&frames);
    capture.assert_totals(0, 0, NO_LOSS);
    let reads = run.times(|call| *call == Call::Clock);
    let longest = reads.windows(2).map(|pair| pair[1] - pair[0]).max();
    assert!(longest.unwrap() > 3 * S, "the write was not blocked");
}

/// TVP-CAPAG-049 (a): r is -22.7 ppm in the simulation, and the step goes the same way.
///
/// Verifies: TOR-CAPAG-032 (holds)
#[test]
fn a_step_of_the_clock_within_the_limit_is_no_abort() {
    let mut host = Host::new();
    k1_recording(&mut host);
    host.at(READY + 1209 * MS, Event::ClockStep(-15_000));
    assert_k1(&record(host));
}

/// Mode host, in which no test case records (TVP-CAPAG-026).
///
/// Verifies: TOR-CAPAG-023 (holds), TOR-CAPAG-008 (holds)
#[test]
fn mode_host_records_the_stamps_of_the_kernel_and_leaves_the_clock_of_the_card_alone() {
    let mut host = Host::new();
    // Neither a step of that clock nor a loss of time matters here.
    host.at(READY + 300 * MS, Event::ClockStep(1_000_000_000));
    k1_recording(&mut host);
    let run = run_with(host, Some(Mode::Host), CFG_1);
    let capture = assert_k1(&run);
    assert!(capture.set_up.contains(" mode=host "), "{}", capture.set_up);
    let expected: Vec<u64> = (0..210)
        .map(|i| SYSTEM_BEGIN_NS.cast_unsigned() + READY + i * MS)
        .collect();
    assert_eq!(stamps(&capture), expected);
    let calls = run.calls();
    let of_the_card = [Call::Clock, Call::TxTimeouts];
    assert!(!calls.iter().any(|call| of_the_card.contains(call)));
}

/// The file of the simulation, whose calls take their time, and a real one that gets the same.
struct Both {
    simulated: SimFile,
    real: OutputFile,
}

impl Output for Both {
    fn look(&mut self) -> io::Result<()> {
        self.simulated.look().and_then(|()| self.real.look())
    }
    fn create(&mut self) -> io::Result<()> {
        self.simulated.create().and_then(|()| self.real.create())
    }
    fn remove(&mut self) -> io::Result<()> {
        self.simulated.remove().and_then(|()| self.real.remove())
    }
    fn append(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.simulated.append(bytes)?;
        self.real.append(bytes)
    }
    fn sync(&mut self) -> io::Result<()> {
        self.simulated.sync().and_then(|()| self.real.sync())
    }
    fn cut_back(&mut self, bytes: u64) -> io::Result<()> {
        self.simulated.cut_back(bytes)?;
        self.real.cut_back(bytes)
    }
    fn close(&mut self) -> io::Result<()> {
        self.simulated.close().and_then(|()| self.real.close())
    }
}

/// TVP-CAPAG-041 (b): the file of the simulation and a real one get the same bytes.
///
/// Verifies: TOR-CAPAG-005 (holds), TOR-CAPAG-033 (holds)
#[test]
fn a_real_file_gets_the_same_capture() {
    let mut host = Host::new();
    k1_recording(&mut host);
    let (mut sim, simulated, host) = host.run();
    let (end, real) = with_request(Some(Mode::Adapter), CFG_1, |request| {
        let real = OutputFile::new(&request.output);
        let end = run(request, &mut sim, &mut Both { simulated, real });
        (end, fs::read(&request.output).unwrap())
    });
    let simulated = Run { end, host };
    assert_k1(&simulated);
    assert!(real == simulated.host().written(), "the two files differ");
}
