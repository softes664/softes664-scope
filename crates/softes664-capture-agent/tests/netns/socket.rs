// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The packet socket, its ring, the state and the settings of the interface by rtnetlink and
//! ethtool, and signals. None of these tests needs `/sys`.

use std::sync::atomic::{AtomicBool, Ordering};

use softes664_capture_agent::driver::KnownDriver;
use softes664_capture_agent::ethtool::{self, LinkSettings, MaskWords};
use softes664_capture_agent::slots::SLOTS;
use softes664_capture_agent::system::Setting;

use super::calls::{Sender, ethtool as ask_driver, let_sigusr1_interrupt, signal, thread_number};
use super::*;

/// Verifies: TOR-CAPAG-024 (holds)
#[test]
#[ignore = "needs a network namespace: tools/test-recorder-netns.sh"]
fn nothing_is_received_before_the_bind() {
    let _pair = Pair::new();
    let sender = Sender::new(PEER);
    let mut system = unbound(Mode::Adapter);
    for number in 0..10 {
        sender.send(&frame(number, 60));
    }
    assert_nothing(&mut system, "before the bind");
    worked("bind", system.bind());
    assert_nothing(&mut system, "frames sent before the bind, after it");
    sender.send(&frame(10, 60));
    let got = receive(&mut system, 1);
    let numbers: Vec<_> = got.iter().map(Got::number).collect();
    assert_eq!(numbers, [Some(10)], "the first frame after the bind");
}

/// Verifies: TOR-CAPAG-022 (holds), TOR-CAPAG-025 (holds)
#[test]
#[ignore = "needs a network namespace: tools/test-recorder-netns.sh"]
fn frames_of_every_size_come_whole_and_in_order() {
    let _pair = Pair::new();
    let sender = Sender::new(PEER);
    let mut system = bound(Mode::Adapter);
    let sent: Vec<Vec<u8>> = (60_u32..=1514)
        .map(|bytes| frame(bytes, usize::try_from(bytes).unwrap()))
        .collect();
    let mut got = Vec::new();
    for part in sent.chunks(100) {
        for frame in part {
            sender.send(frame);
        }
        got.extend(receive(&mut system, part.len()));
    }
    assert_eq!(got.len(), sent.len(), "frames received and sent");
    for (got, sent) in got.iter().zip(&sent) {
        assert_eq!(got.data, *sent, "the frame of {} bytes", sent.len());
        assert_eq!(got.wire_bytes, sent.len(), "tp_len");
        assert_eq!(got.tag, None, "the tag of a frame without one");
    }
    let drops = worked("drops", system.drops());
    assert_eq!(drops, 0, "drops of a ring never full");
}

/// Verifies: TOR-CAPAG-026 (holds)
#[test]
#[ignore = "needs a network namespace: tools/test-recorder-netns.sh"]
fn a_tag_is_taken_out_of_the_frame_and_given_with_its_tpid() {
    let _pair = Pair::new();
    let sender = Sender::new(PEER);
    let mut system = bound(Mode::Adapter);
    // 1518 bytes with the tag, the longest frame of a recording; the kernel sends one above 1514
    // only with a tag of 802.1Q.
    for (number, bytes, tpid, tci) in [(1, 1514, 0x8100_u16, 0xA00B_u16), (2, 1510, 0x88A8, 0x0001)]
    {
        let without = frame(number, bytes);
        let mut with = without.clone();
        let tag = tpid.to_be_bytes().into_iter().chain(tci.to_be_bytes());
        with.splice(12..12, tag);
        sender.send(&with);
        let got = receive(&mut system, 1).remove(0);
        assert_eq!(got.tag, Some(Tag { tpid, tci }), "TPID {tpid:#06x}");
        assert_eq!(got.data, without, "the frame without the tag {tpid:#06x}");
        assert_eq!(got.wire_bytes, without.len(), "tp_len, TPID {tpid:#06x}");
    }
}

/// Verifies: TOR-CAPAG-022 (fails)
#[test]
#[ignore = "needs a network namespace: tools/test-recorder-netns.sh"]
fn a_frame_above_the_slot_is_reported_cut() {
    let _pair = Pair::new();
    for name in [PEER, OWN] {
        ip(&format!("link set {name} mtu 4000"));
    }
    let sender = Sender::new(PEER);
    let mut system = bound(Mode::Adapter);
    let sent = frame(1, 3000);
    sender.send(&sent);
    let got = receive(&mut system, 1).remove(0);
    assert_eq!(got.wire_bytes, 3000, "tp_len of a frame of 3000 bytes");
    // The slot of 2048 bytes less the 66 before the frame.
    assert_eq!(got.data.len(), 1982, "tp_snaplen of a frame of 3000 bytes");
    assert_eq!(got.data, sent[..1982], "the bytes before the cut");
}

/// Verifies: TOR-CAPAG-017 (holds)
#[test]
#[ignore = "needs a network namespace: tools/test-recorder-netns.sh"]
fn own_frames_are_not_seen_once_they_are_ignored() {
    let _pair = Pair::new();
    let own = Sender::new(OWN);
    let peer = Sender::new(PEER);

    // Without the option the socket does see them, so the test can tell.
    let mut system = system();
    worked("socket", system.open_socket());
    worked("ring", system.make_ring());
    worked("bind", system.bind());
    own.send(&frame(1, 60));
    let got = receive(&mut system, 1);
    assert_eq!(got[0].number(), Some(1), "an own frame, not ignored");
    drop(system);

    let mut system = bound(Mode::Adapter);
    own.send(&frame(2, 60));
    assert_nothing(&mut system, "an own frame, ignored");
    peer.send(&frame(3, 60));
    let got = receive(&mut system, 1);
    assert_eq!(got[0].number(), Some(3), "a frame of the peer");
}

/// Verifies: TOR-CAPAG-019 (holds), TOR-CAPAG-022 (holds)
#[test]
#[ignore = "needs a network namespace: tools/test-recorder-netns.sh"]
fn frames_above_the_ring_are_counted_as_drops_and_the_count_begins_again() {
    let _pair = Pair::new();
    let sender = Sender::new(PEER);
    let mut system = bound(Mode::Adapter);
    let sent = SLOTS + 1000;
    for number in 0..sent {
        sender.send(&frame(u32::try_from(number).unwrap(), 60));
        if number % 200 == 0 {
            // The queue between the two interfaces holds 1000 frames and must not be the one
            // that loses some.
            thread::sleep(Duration::from_millis(1));
        }
    }
    thread::sleep(NOTHING);
    let ready = system.ready();
    let drops = worked("drops", system.drops());
    assert_eq!(ready, SLOTS, "frames in the full ring; drops {drops}");
    assert_eq!(
        ready + usize::try_from(drops).unwrap(),
        sent,
        "frames received ({ready}) and dropped ({drops}) against those sent"
    );
    let numbers: Vec<_> = take(&mut system).iter().map(Got::number).collect();
    let expected: Vec<_> = (0..u32::try_from(SLOTS).unwrap()).map(Some).collect();
    assert!(
        numbers == expected,
        "the frames in the ring are not the first {SLOTS} in order: the first wrong one at {:?}",
        numbers
            .iter()
            .zip(&expected)
            .position(|(got, sent)| got != sent)
    );
    let drops = worked("drops", system.drops());
    assert_eq!(drops, 0, "drops since the read before");

    // The ring goes on from its begin.
    sender.send(&frame(7, 60));
    let got = receive(&mut system, 1);
    assert_eq!(
        got[0].number(),
        Some(7),
        "the first frame after the overflow"
    );
}

/// Verifies: TOR-CAPAG-008 (fails), TOR-CAPAG-016 (fails)
#[test]
#[ignore = "needs a network namespace: tools/test-recorder-netns.sh"]
fn a_card_without_a_clock_grants_no_stamp_and_no_frame_has_one() {
    let _pair = Pair::new();
    let sender = Sender::new(PEER);
    let mut system = bound(Mode::Adapter);
    assert_errno(
        "stamp filter of a veth",
        system.set_stamp_filter_all(),
        libc::EOPNOTSUPP,
    );
    let answer = system.clock();
    assert!(
        answer
            .as_ref()
            .is_err_and(|error| error.why.contains("no clock")),
        "clock of a veth: expected that it has none, got {answer:?}"
    );
    for number in 0..100 {
        sender.send(&frame(number, 60));
    }
    for got in receive(&mut system, 100) {
        assert!(
            !matches!(got.stamp, Stamp::RawHardware(_)),
            "frame {:?}: expected no stamp of the card, got {:?}",
            got.number(),
            got.stamp
        );
    }
}

/// Verifies: TOR-CAPAG-023 (holds)
#[test]
#[ignore = "needs a network namespace: tools/test-recorder-netns.sh"]
fn in_mode_host_every_frame_from_the_first_has_a_stamp_of_the_kernel() {
    let _pair = Pair::new();
    let sender = Sender::new(PEER);
    let mut system = bound(Mode::Host);
    for number in 0..100 {
        sender.send(&frame(number, 60));
    }
    // 2026-01-01T00:00:00Z.
    let mut before = 1_767_225_600_000_000_000;
    for got in receive(&mut system, 100) {
        let Stamp::Software(ns) = got.stamp else {
            panic!(
                "frame {:?}: expected a stamp of the kernel, got {:?}",
                got.number(),
                got.stamp
            );
        };
        assert!(
            ns >= before,
            "frame {:?}: expected a stamp from {before} on, got {ns}",
            got.number()
        );
        before = ns;
    }
}

/// Verifies: TOR-CAPAG-011 (holds), TOR-CAPAG-011 (fails)
#[test]
#[ignore = "needs a network namespace: tools/test-recorder-netns.sh"]
fn the_state_of_the_interface_follows_what_is_done_to_it() {
    let pair = Pair::new();
    let state = |system: &mut Linux| worked("state", system.link_state());
    let there = |system: &mut Linux| state(system).unwrap_or_else(|| panic!("{OWN} is not there"));
    let mut looker = system();
    let first = there(&mut looker);
    assert!(first.up, "a new interface set up: {first:?}");
    assert_eq!(first.promiscuity, 0, "nobody has asked yet: {first:?}");
    assert!(!first.xdp, "no program is attached: {first:?}");

    let mut system = system();
    worked("socket", system.open_socket());
    worked("promiscuous mode", system.ask_promiscuous());
    let asked = there(&mut looker);
    assert_eq!(asked.promiscuity, 1, "after the request: {asked:?}");
    drop(system);
    let after = there(&mut looker);
    assert_eq!(
        after.promiscuity, 0,
        "after the socket is closed: {after:?}"
    );

    ip(&format!("link set {OWN} down"));
    let down = there(&mut looker);
    assert!(!down.up, "set down: {down:?}");

    drop(pair);
    let gone = state(&mut looker);
    assert_eq!(gone, None, "the interface removed");
    let _pair = Pair::new();
    let answer = looker.link_state();
    assert!(
        answer
            .as_ref()
            .is_err_and(|error| error.why.contains("another interface")),
        "an interface made again: expected an error, got {answer:?}"
    );
}

/// `ETHTOOL_SGRO` with 1, a request the program never makes.
fn switch_gro_on() {
    let mut request = [0x2C_u32.to_ne_bytes(), 1_u32.to_ne_bytes()].concat();
    ask_driver(OWN, &mut request);
}

/// `ETHTOOL_GGRO`, another way to the feature than that of the program.
fn gro_is_on() -> bool {
    let mut request = [0x2B_u32.to_ne_bytes(), 0_u32.to_ne_bytes()].concat();
    ask_driver(OWN, &mut request);
    request[4..] != [0; 4]
}

/// Verifies: TOR-CAPAG-017 (holds)
#[test]
#[ignore = "needs a network namespace: tools/test-recorder-netns.sh"]
fn gro_is_switched_off_and_read_back() {
    let _pair = Pair::new();
    let mut system = system();
    let is_right = |system: &mut Linux| worked("read of GRO", system.is_right(Setting::Gro));
    switch_gro_on();
    assert!(
        gro_is_on(),
        "GRO switched on by the test: expected 1, got 0"
    );
    assert!(
        !is_right(&mut system),
        "GRO on: expected it to be found wrong"
    );
    worked(
        "change of GRO",
        system.correct(KnownDriver::Igb, Setting::Gro),
    );
    assert!(!gro_is_on(), "GRO after the change: expected 0, got 1");
    assert!(
        is_right(&mut system),
        "GRO off: expected it to be found right"
    );
}

/// The answer to such a change is above 0, which is no error.
///
/// Verifies: TOR-CAPAG-017 (holds)
#[test]
#[ignore = "needs a network namespace: tools/test-recorder-netns.sh"]
fn a_change_the_driver_does_not_offer_is_shown_by_the_read_alone() {
    let _pair = Pair::new();
    let mut system = system();
    worked(
        "change of rx-fcs",
        system.correct(KnownDriver::Igb, Setting::RxFcs),
    );
    let right = worked("read of rx-fcs", system.is_right(Setting::RxFcs));
    assert!(right, "rx-fcs of a veth: expected off as before");
}

/// Verifies: TOR-CAPAG-014 (holds), TOR-CAPAG-017 (holds), TOR-CAPAG-034 (holds)
#[test]
#[ignore = "needs a network namespace: tools/test-recorder-netns.sh"]
fn the_answers_of_a_real_driver_have_the_form_expected() {
    let _pair = Pair::new();
    let mut system = system();
    let driver = worked("driver", system.driver());
    assert_eq!(driver.name, "veth", "{driver:?}");
    // A veth has these off, and one channel to receive.
    for setting in [
        Setting::Queues,
        Setting::Lro,
        Setting::RxFcs,
        Setting::RxAll,
    ] {
        let right = worked("setting", system.is_right(setting));
        assert!(right, "{setting:?}: expected it to be found right");
    }
    // Its statistics have names, but not those of the counters of a card.
    let answer = system.tx_timeouts(KnownDriver::Igb);
    assert!(
        answer
            .as_ref()
            .is_err_and(|error| error.why.contains("rx_missed_errors")),
        "statistics of a veth: expected that a counter is missing, got {answer:?}"
    );

    let ask = |words| {
        let mut request = ethtool::link_settings_request(words).bytes().to_vec();
        ask_driver(OWN, &mut request);
        worked("link settings", ethtool::link_settings(&request, words))
    };
    let first = ask(MaskWords::NONE);
    let LinkSettings::MaskWords(words) = first else {
        panic!("first answer: expected the size of the masks, got {first:?}");
    };
    // `veth_get_link_ksettings` gives SPEED_10000.
    let second = ask(words);
    assert_eq!(second, LinkSettings::Speed(Some(10_000)), "second answer");
}

/// Verifies: TOR-CAPAG-021 (fails)
#[test]
#[ignore = "needs a network namespace: tools/test-recorder-netns.sh"]
fn an_interface_set_down_is_an_error_of_the_socket() {
    let _pair = Pair::new();
    let mut system = bound(Mode::Adapter);
    worked("wait on a quiet socket", system.wait(1));
    worked("a quiet socket", system.socket_error());
    ip(&format!("link set {OWN} down"));
    assert_errno("wait after the down", system.wait(1000), libc::ENETDOWN);
    worked("the error read once", system.socket_error());
    drop(system);

    // A bind to an interface that is down works, and the socket has the error.
    let mut system = bound(Mode::Adapter);
    assert_errno("bind while down", system.socket_error(), libc::ENETDOWN);
}

/// Runs `during` while another thread sends `number` to this one, first after 100 ms, then every
/// `pause` until `during` has ended; how long `during` took.
fn while_signalled(number: i32, pause: Duration, during: impl FnOnce()) -> Duration {
    let target = thread_number();
    let ended = AtomicBool::new(false);
    thread::scope(|scope| {
        scope.spawn(|| {
            thread::sleep(Duration::from_millis(100));
            while !ended.load(Ordering::Relaxed) {
                signal(target, number);
                thread::sleep(pause);
            }
        });
        let begin = Instant::now();
        // A failed assertion must end the other thread too, or the scope waits for it.
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(during));
        let took = begin.elapsed();
        ended.store(true, Ordering::Relaxed);
        if let Err(panic) = result {
            std::panic::resume_unwind(panic);
        }
        took
    })
}

/// A wait of 5 s that a signal has to end.
const LONG_WAIT_MS: u32 = 5000;

/// Asserts that a wait ended by the signal sent after 100 ms.
fn assert_ended_early(took: Duration) {
    let early = Duration::from_millis(50)..Duration::from_secs(4);
    assert!(
        early.contains(&took),
        "a wait of {LONG_WAIT_MS} ms with a signal after 100 ms: expected its end in {early:?}, \
         got {took:?}"
    );
}

/// Verifies: TOR-CAPAG-003 (holds)
#[test]
#[ignore = "needs a network namespace: tools/test-recorder-netns.sh"]
fn a_stop_signal_ends_the_wait_and_is_kept() {
    let _pair = Pair::new();
    for number in [libc::SIGTERM, libc::SIGINT] {
        let mut system = bound(Mode::Adapter);
        let stop = worked("stop request", system.stop_requested());
        assert!(!stop, "before signal {number}: expected no stop request");
        let took = while_signalled(number, Duration::from_secs(1), || {
            worked("wait", system.wait(LONG_WAIT_MS));
        });
        assert_ended_early(took);
        for read in 1..=2 {
            let stop = worked("stop request", system.stop_requested());
            assert!(
                stop,
                "read {read} after signal {number}: expected a stop request"
            );
        }
    }
}

/// Verifies: TOR-CAPAG-021 (holds)
#[test]
#[ignore = "needs a network namespace: tools/test-recorder-netns.sh"]
fn a_signal_that_interrupts_a_wait_is_no_error() {
    let _pair = Pair::new();
    let_sigusr1_interrupt();
    let mut system = bound(Mode::Adapter);
    let took = while_signalled(libc::SIGUSR1, Duration::from_secs(1), || {
        worked("wait interrupted by a signal", system.wait(LONG_WAIT_MS));
    });
    assert_ended_early(took);
    assert_eq!(system.ready(), 0, "frames after an interrupted wait");
}

/// Verifies: TOR-CAPAG-021 (holds)
#[test]
#[ignore = "needs a network namespace: tools/test-recorder-netns.sh"]
fn reads_among_signals_all_answer() {
    let _pair = Pair::new();
    let_sigusr1_interrupt();
    let mut system = bound(Mode::Adapter);
    while_signalled(libc::SIGUSR1, Duration::from_micros(50), || {
        let begin = Instant::now();
        while begin.elapsed() < Duration::from_millis(600) {
            let state = worked("state", system.link_state());
            assert!(state.is_some(), "{OWN} is there, got {state:?}");
            worked("read of GRO", system.is_right(Setting::Gro));
            worked("drops", system.drops());
            worked("socket error", system.socket_error());
            worked("stop request", system.stop_requested());
        }
    });
}
