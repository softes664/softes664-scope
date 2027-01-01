// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The mode obtained, the line of the configuration file it chooses, and the start reads.

use super::*;
use crate::clock::Reading;
use crate::driver::KnownDriver;
use crate::pcapng::walk;
use crate::sim::{Event, FILTER_ALL, MS, Trouble};
use crate::system::Stamp;

/// A filter of PTP frames alone (`HWTSTAMP_FILTER_PTP_V2_EVENT`).
const FILTER_PTP: i32 = 12;

/// The set-up line of the recording that `run` began.
fn set_up_line(run: &Run) -> String {
    walk::walk(&run.recording().first_blocks).unwrap()[1].text(1)
}

/// Verifies: TOR-CAPAG-008 (holds), TOR-CAPAG-010 (holds), TOR-CAPAG-015 (holds)
#[test]
fn a_card_that_stamps_all_frames_gives_mode_adapter() {
    for mode in [None, Some(Mode::Adapter)] {
        let run = run(Host::new(), mode);
        assert_eq!(run.recording().mode, Mode::Adapter);
        assert_eq!(run.host().card.filter, FILTER_ALL);
        assert!(run.has(Call::AskStamps(Mode::Adapter)));
        assert!(!run.has(Call::AskStamps(Mode::Host)));
        let line = set_up_line(&run);
        assert!(line.contains("mode=adapter stamp_acc_ns=2000 "), "{line}");
    }
}

/// TVP-CAPAG-012, where the program has no right to ask for the stamps, and a card without them.
///
/// Verifies: TOR-CAPAG-008 (fails), TOR-CAPAG-003 (holds)
#[test]
fn mode_adapter_named_and_not_granted_refuses() {
    let mut no_right = Host::new();
    no_right.net_admin = false;
    let mut no_stamps = Host::new();
    no_stamps.card.grants = None;
    for (host, why) in [(no_right, "not permitted"), (no_stamps, "out of range")] {
        let run = run(host, Some(Mode::Adapter));
        run.assert_refused(&["adapter", "host", why]);
        assert!(!run.has(Call::Create));
        assert!(!run.has(Call::Card), "it needs the same right");
    }
}

/// Verifies: TOR-CAPAG-008 (holds), TOR-CAPAG-010 (holds)
#[test]
fn no_mode_named_takes_mode_host_when_the_card_does_not_stamp() {
    let mut host = Host::new();
    host.card.grants = None;
    let run = run(host, None);
    assert_eq!(run.recording().mode, Mode::Host);
    assert!(run.has(Call::AskStamps(Mode::Host)));
    assert!(!run.has(Call::AskStamps(Mode::Adapter)));
    assert!(!run.has(Call::Clock));
    let line = set_up_line(&run);
    assert!(line.contains("mode=host stamp_acc_ns=50000 "), "{line}");
}

/// The line also says why the mode is not adapter.
///
/// Verifies: TOR-CAPAG-010 (fails), TOR-CAPAG-003 (holds)
#[test]
fn no_mode_named_and_no_line_for_host_names_both_modes() {
    let mut host = Host::new();
    host.card.grants = None;
    let run = run_with(host, None, &lines(0, 1));
    run.assert_refused(&[CARD, "host", "adapter", "out of range"]);
}

/// Verifies: TOR-CAPAG-008 (holds), TOR-CAPAG-032 (holds)
#[test]
fn mode_host_named_leaves_the_stamping_of_the_card_alone() {
    let mut host = Host::new();
    host.card.filter = FILTER_PTP;
    let run = run(host, Some(Mode::Host));
    assert_eq!(run.recording().mode, Mode::Host);
    assert_eq!(run.host().card.filter, FILTER_PTP);
    for call in [Call::SetStampFilterAll, Call::StampFilterIsAll, Call::Clock] {
        assert!(!run.has(call), "{call:?}");
    }
    assert!(run.recording().clock.is_none());
    let line = set_up_line(&run);
    assert!(line.contains("mode=host stamp_acc_ns=50000 "), "{line}");
}

/// The kernel begins to stamp some time after it is asked; the first frame has a stamp all the same.
///
/// Verifies: TOR-CAPAG-023 (holds), TOR-CAPAG-024 (holds)
#[test]
fn mode_host_waits_for_the_stamps_of_the_kernel() {
    let mut run = run(Host::new(), Some(Mode::Host));
    run.recording();
    let asked = run.place(Call::AskStamps(Mode::Host));
    assert_eq!(run.calls()[asked + 1], Call::Sleep(100 * MS));
    let now_ns = run.host().now_ns;
    let frame = Event::Frame(vec![0; 60]);
    run.host.borrow_mut().at(now_ns, frame);
    run.sim.wait(4).unwrap();
    assert_eq!(run.sim.ready(), 1);
    let stamp = run.sim.frame(0).unwrap().stamp;
    assert!(matches!(stamp, Stamp::Software(_)), "{stamp:?}");
}

/// A driver may grant another filter than the one asked for.
///
/// Verifies: TOR-CAPAG-015 (fails), TOR-CAPAG-003 (holds)
#[test]
fn stamps_of_some_frames_only_refuse() {
    for mode in [None, Some(Mode::Adapter)] {
        let mut host = Host::new();
        host.card.grants = Some(FILTER_PTP);
        let run = run(host, mode);
        run.assert_refused(&["p1a", "stamp", "all frames"]);
        assert!(!run.has(Call::Create));
    }
}

/// TVP-CAPAG-050 for the clock.
///
/// Verifies: TOR-CAPAG-024 (fails), TOR-CAPAG-003 (holds)
#[test]
fn a_start_read_that_fails_refuses_and_takes_the_file_away() {
    for call in [Call::Card, Call::Clock] {
        let mut host = Host::new();
        host.trouble(call, 0, Trouble::Fails);
        let run = run(host, None);
        run.assert_refused(&["start read", &format!("{call:?}")]);
        assert!(run.place(Call::Create) < run.place(Call::Remove));
        assert_eq!(run.host().there, There::Nothing);
    }
}

/// Verifies: TOR-CAPAG-024 (fails), TOR-CAPAG-003 (holds)
#[test]
fn a_card_without_a_clock_refuses() {
    let mut host = Host::new();
    host.card.clock_index = -1;
    run(host, None).assert_refused(&["start read", "clock"]);
}

/// Each counter was read, so the line does not say that a read failed.
///
/// Verifies: TOR-CAPAG-024 (fails), TOR-CAPAG-003 (holds)
#[test]
fn counters_without_a_sum_refuse() {
    let mut host = Host::new();
    (host.card.read.errors, host.card.read.rfc) = (u64::MAX, 1);
    let run = run(host, None);
    run.assert_refused(&["counters of the card", "64 bits"]);
    let line = run.answer.as_ref().unwrap_err().to_string();
    assert!(!line.contains("read"), "{line}");
}

/// The carrier does not come back from the restart of the port in the wait for it: the recording begins inside a loss window.
///
/// Verifies: TOR-CAPAG-024 (holds), TOR-CAPAG-034 (holds), TOR-CAPAG-011 (holds)
#[test]
fn a_start_read_that_is_not_refreshed_is_taken() {
    let mut host = Host::new();
    host.card.on.push("rx-all");
    host.link_up_ns = 4_000 * MS;
    let mut run = run(host, None);
    run.recording();
    assert!(!run.host().card.carrier);
    run.host.borrow_mut().card.waiting.errors = 5;
    run.sim.sleep_ns(2_500 * MS);
    let end = run.sim.card(KnownDriver::Igb).unwrap();
    let totals = run.answer.unwrap().windows.end(&end, false).unwrap();
    assert_eq!((totals.drops, totals.damaged), (0, 5));
}

/// Verifies: TOR-CAPAG-032 (holds), TOR-CAPAG-024 (fails)
#[test]
fn the_start_read_of_the_clock_is_repeated_for_a_close_sample() {
    for (wide, reads) in [(0, 1), (3, 4), (100, 101), (101, 101)] {
        let mut host = Host::new();
        host.wide_clock_reads = wide;
        let run = run(host, None);
        let clock_reads = run.calls().iter().filter(|c| **c == Call::Clock).count();
        assert_eq!(clock_reads, reads, "{wide}");
        if wide <= 100 {
            run.recording();
        } else {
            run.assert_refused(&["start read", "clock of the card"]);
        }
    }
}

/// A clock before its zero has no time for the file.
///
/// Verifies: TOR-CAPAG-024 (fails), TOR-CAPAG-035 (fails)
#[test]
fn a_clock_of_the_card_below_0_at_the_start_read_refuses() {
    let mut host = Host::new();
    host.card.clock.set(-1_000_000 * MS.cast_signed(), 0);
    run(host, None).assert_refused(&["start read", "clock of the card below 0"]);
}

/// With the 5000 ppb of the line the limit after 10 s is 10 us + 55000 ppb of 10 s, 560 us.
///
/// Verifies: TOR-CAPAG-032 (holds), TOR-CAPAG-032 (fails)
#[test]
fn the_check_of_the_clock_begins_with_the_start_reads() {
    for (rate_ppb, holds) in [(54_000, true), (57_000, false)] {
        let mut host = Host::new();
        host.card.clock.rate_ppb = rate_ppb;
        host.card.tx_timeouts = 3;
        let mut run = run(host, None);
        run.recording();
        run.sim.sleep_ns(10_000 * MS);
        let samples = run.sim.clock().unwrap();
        let reading = Reading::of(&samples, KnownDriver::Igb).unwrap();
        let mut clock = run.answer.unwrap().clock.unwrap();
        assert_eq!(clock.follow(reading).is_ok(), holds, "{rate_ppb}");
        assert_eq!(clock.tx_timeouts(3), Ok(()));
        assert!(clock.tx_timeouts(4).is_err());
    }
}
