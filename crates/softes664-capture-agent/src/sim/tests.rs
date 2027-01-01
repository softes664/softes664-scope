// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The simulated host against what the sources of Linux 7.0 say (the module comments name them): the
//! tests of the set-up and of the recording are worth as much as this.

use super::*;
use crate::ethtool;
use crate::output::Output;
use crate::system::{Refresh, Stamp};

/// A frame without a tag, of `bytes` bytes.
fn frame(bytes: usize) -> Vec<u8> {
    let mut frame = vec![0x5A; bytes];
    frame[12..14].copy_from_slice(&[0x08, 0x00]);
    frame
}

const SOME: Counts = Counts {
    missed: 1,
    errors: 2,
    rfc: 3,
    rjc: 4,
};

/// Opens and binds the socket of `sim` for `mode`.
fn open(sim: &mut Sim, mode: Mode) {
    sim.open_socket().unwrap();
    sim.ask_promiscuous().unwrap();
    sim.ask_stamps(mode).unwrap();
    sim.make_ring().unwrap();
    assert_eq!(sim.ignore_outgoing(), Ok(true));
    sim.bind().unwrap();
}

/// The counters in a read of the card.
fn counters(read: &CardRead) -> (u64, u64, u32, u32) {
    (read.missed, read.errors, read.rfc, read.rjc)
}

#[test]
fn the_counters_are_refreshed_only_while_the_driver_knows_a_link_speed() {
    let mut host = Host::new();
    host.at(MS, Event::Counted(SOME));
    host.at(10 * MS, Event::Cut);
    host.at(14 * MS, Event::Counted(SOME));
    host.at(100 * MS, Event::Plug);
    let (mut sim, ..) = host.run();
    let start = sim.card(KnownDriver::Igb).unwrap();
    assert_eq!(counters(&start), (0, 0, 0, 0));
    assert_eq!(start.refresh, Refresh::Done);
    sim.sleep_ns(2 * MS);
    assert_eq!(counters(&sim.card(KnownDriver::Igb).unwrap()), (1, 2, 3, 4));
    sim.sleep_ns(20 * MS);
    let cut = sim.card(KnownDriver::Igb).unwrap();
    assert_eq!(counters(&cut), (1, 2, 3, 4), "nothing is read");
    assert_eq!((cut.refresh, cut.link.count), (Refresh::NoCarrier, 2));
    sim.sleep_ns(2_200 * MS);
    let back = sim.card(KnownDriver::Igb).unwrap();
    assert_eq!(counters(&back), (2, 4, 6, 8));
    assert_eq!(back.refresh, Refresh::Done);
}

#[test]
fn the_link_speed_goes_before_the_carrier() {
    let mut host = Host::new();
    host.at(MS, Event::Cut);
    let (mut sim, _, host) = host.run();
    sim.sleep_ns(MS + MS / 2);
    let cut = sim.card(KnownDriver::Igb).unwrap();
    assert_eq!(
        (cut.link.carrier, cut.refresh),
        (true, Refresh::SpeedUnknown)
    );
    assert_eq!(host.borrow().card.link_speed, 1000, "not seen yet");
    sim.sleep_ns(2 * MS);
    let card = host.borrow().card.clone();
    assert_eq!((card.link_speed, card.carrier, card.losses), (0, true, 1));
    sim.sleep_ns(MS);
    let link = sim.link().unwrap();
    assert_eq!((link.carrier, link.count), (false, 2));
}

#[test]
fn the_register_dump_has_the_version_word_of_igb_and_needs_the_right() {
    let mut host = Host::new();
    host.card.read = SOME;
    let dump = host
        .ask(
            Call::Card,
            ethtool::registers_request(KnownDriver::Igb.register_dump()),
        )
        .unwrap();
    assert_eq!(dump.bytes()[4..8], 0x0101_1521_u32.to_ne_bytes());
    assert_eq!(dump.bytes()[12 + 4 * 90..][..4], 3_u32.to_ne_bytes());
    assert_eq!(dump.bytes()[12 + 4 * 92..][..4], 4_u32.to_ne_bytes());
    host.net_admin = false;
    assert!(
        host.ask(
            Call::Card,
            ethtool::registers_request(KnownDriver::Igb.register_dump())
        )
        .is_err()
    );
    assert!(host.ask(Call::Card, ethtool::channels_request()).is_ok());
}

/// The port restarts: the link goes and is counted, the clock of the card begins anew.
#[test]
fn a_change_of_the_queues_restarts_the_port() {
    let mut host = Host::new();
    host.card.queues = 2;
    host.steering = vec![[0, 0]; 2];
    let (mut sim, _, host) = host.run();
    let ahead_ns = |host: &Host| host.card.clock.at(host.now_ns) - host.system_time_ns();
    assert_eq!(sim.is_right(Setting::Queues), Ok(false));
    assert!(ahead_ns(&host.borrow()) > 9_000 * MS.cast_signed());
    sim.correct(KnownDriver::Igb, Setting::Queues).unwrap();
    assert_eq!(sim.is_right(Setting::Queues), Ok(true));
    assert!(ahead_ns(&host.borrow()).abs() < MS.cast_signed());
    assert_eq!(host.borrow().steering.len(), 1);
    let link = sim.link().unwrap();
    assert_eq!((link.carrier, link.count), (false, 2));
    sim.correct(KnownDriver::Igb, Setting::Queues).unwrap();
    assert_eq!(
        host.borrow().card.restarts,
        1,
        "an equal count is no change"
    );
    sim.sleep_ns(2_100 * MS);
    assert!(sim.link().unwrap().carrier);
}

/// `igb_set_channels` wants `other_count` 1; without MSI-X igb reports 0 at most.
#[test]
fn igb_refuses_a_change_of_the_queues_without_msi_x() {
    let mut host = Host::new();
    (host.card.msix, host.card.queues) = (false, 2);
    let (mut sim, _, host) = host.run();
    assert!(sim.correct(KnownDriver::Igb, Setting::Queues).is_err());
    let card = &host.borrow().card;
    assert_eq!((card.queues, card.restarts), (2, 0));
}

#[test]
fn the_statistics_have_those_of_every_queue() {
    let mut card = Igb::new(0);
    let one = card.names(1);
    assert_eq!(one.len(), 42 + 9 + 3 + 5);
    assert_eq!((&*one[42], &*one[51]), ("rx_errors", "tx_queue_0_packets"));
    card.queues = 8;
    assert_eq!(card.names(1).len(), 42 + 9 + 8 * (3 + 5));
}

#[test]
fn a_fixed_feature_stays_without_an_error_and_rx_all_restarts_the_port() {
    let mut host = Host::new();
    host.card
        .on
        .extend(["rx-gro", "rx-lro", "rx-vlan-hw-parse", "rx-fcs", "rx-all"]);
    let (mut sim, _, host) = host.run();
    for (setting, right, restarts) in [
        (Setting::Gro, true, 0),
        (Setting::Lro, false, 0),
        (Setting::VlanStrip, true, 0),
        (Setting::RxFcs, false, 0),
        (Setting::RxAll, true, 1),
    ] {
        assert_eq!(sim.is_right(setting), Ok(false), "{setting:?}");
        assert_eq!(
            sim.correct(KnownDriver::Igb, setting),
            Ok(()),
            "{setting:?}"
        );
        assert_eq!(sim.is_right(setting), Ok(right), "{setting:?}");
        assert_eq!(host.borrow().card.restarts, restarts, "{setting:?}");
    }
    assert!(
        host.borrow().card.on.contains(&"rx-checksum"),
        "others stay"
    );
}

/// Only the superuser writes these files. A queue that comes has the default of the system.
#[test]
fn the_packet_steering_belongs_to_the_superuser_and_to_the_queue() {
    let mut host = Host::new();
    (host.steering, host.new_queue_cpus) = (vec![[0, 1]], 5);
    let (mut sim, _, host) = host.run();
    assert_eq!(sim.is_right(Setting::RpsCpus), Ok(true));
    assert_eq!(sim.is_right(Setting::RpsFlowCnt), Ok(false));
    assert!(sim.correct(KnownDriver::Igb, Setting::RpsFlowCnt).is_err());
    host.borrow_mut().superuser = true;
    sim.correct(KnownDriver::Igb, Setting::RpsFlowCnt).unwrap();
    assert_eq!(sim.is_right(Setting::RpsFlowCnt), Ok(true));
    host.borrow_mut().card.queues = 2;
    host.borrow_mut().steering.clear();
    sim.correct(KnownDriver::Igb, Setting::Queues).unwrap();
    assert_eq!(host.borrow().steering, [[5, 0]]);
}

#[test]
fn a_change_can_be_accepted_without_effect() {
    let mut host = Host::new();
    host.not_kept = vec![Setting::Gro];
    host.card.on.push("rx-gro");
    let (mut sim, ..) = host.run();
    assert_eq!(sim.correct(KnownDriver::Igb, Setting::Gro), Ok(()));
    assert_eq!(sim.is_right(Setting::Gro), Ok(false));
}

#[test]
fn the_stamp_filter_is_what_the_driver_sets() {
    let mut host = Host::new();
    host.card.tx_type = 1;
    let (mut sim, _, host) = host.run();
    assert_eq!(sim.stamp_filter_is_all(), Ok(false));
    sim.set_stamp_filter_all().unwrap();
    assert_eq!(sim.stamp_filter_is_all(), Ok(true));
    assert_eq!(host.borrow().card.tx_type, 1, "the transmit stamps stay");
    host.borrow_mut().card.grants = Some(12);
    sim.set_stamp_filter_all().unwrap();
    assert_eq!(sim.stamp_filter_is_all(), Ok(false));
    host.borrow_mut().card.grants = None;
    assert!(
        sim.set_stamp_filter_all()
            .unwrap_err()
            .why
            .contains("range")
    );
    host.borrow_mut().net_admin = false;
    let error = sim.set_stamp_filter_all().unwrap_err();
    assert_eq!(error.why, igb::NOT_PERMITTED);
}

/// How far the clock of the card is ahead of that of the host in a sample.
fn offset(sample: &ClockSample) -> i128 {
    let middle_ns = u64::midpoint(sample.host_before_ns, sample.host_after_ns);
    i128::from(sample.card_ns) - i128::from(middle_ns)
}

#[test]
fn the_clock_of_the_card_has_a_rate_and_is_set_by_a_restart() {
    let mut host = Host::new();
    host.card.clock.rate_ppb = 50_000;
    host.at(1_500 * MS, Event::ClockStep(-7_000));
    host.at(2_500 * MS, Event::TxTimeout);
    let (mut sim, _, host) = host.run();
    let start = offset(&sim.clock().unwrap()[0]);
    sim.sleep_ns(1_000 * MS);
    let ran = offset(&sim.clock().unwrap()[0]) - start;
    assert!((50_000..50_010).contains(&ran), "{ran}");
    sim.sleep_ns(1_000 * MS);
    let stepped = offset(&sim.clock().unwrap()[0]) - start;
    assert!((92_990..93_010).contains(&stepped), "{stepped}");
    assert_eq!(sim.tx_timeouts(KnownDriver::Igb), Ok(0));
    sim.sleep_ns(1_000 * MS);
    assert!(offset(&sim.clock().unwrap()[0]) - start < -9_999_000_000);
    assert_eq!(sim.tx_timeouts(KnownDriver::Igb), Ok(1));
    assert_eq!(sim.link().unwrap().count, 2);
    assert_eq!(host.borrow().card.restarts, 1);
}

#[test]
fn a_read_of_the_clock_can_have_wide_samples_or_no_clock() {
    let mut host = Host::new();
    host.wide_clock_reads = 1;
    let (mut sim, ..) = host.run();
    for width_ns in [12_000, 2_000] {
        for sample in sim.clock().unwrap() {
            assert_eq!(sample.host_after_ns - sample.host_before_ns, width_ns);
        }
    }
    let mut host = Host::new();
    host.card.clock_index = -1;
    let (mut sim, ..) = host.run();
    assert!(sim.clock().is_err());
}

#[test]
fn a_full_ring_drops_and_the_count_is_read_once() {
    let mut host = Host::new();
    host.slots = 2;
    for ns in 1..=5_u8 {
        let bytes = 60 + usize::from(ns);
        host.at(10 * MS + u64::from(ns), Event::Frame(frame(bytes)));
    }
    let (mut sim, ..) = host.run();
    open(&mut sim, Mode::Adapter);
    assert_eq!(sim.ready(), 0);
    sim.sleep_ns(20 * MS);
    assert_eq!(sim.ready(), 2);
    assert_eq!(sim.frame(0).unwrap().wire_bytes, 61);
    sim.release(1);
    assert_eq!(sim.frame(0).unwrap().wire_bytes, 62);
    assert_eq!((sim.drops(), sim.drops()), (Ok(3), Ok(0)));
    assert_eq!(sim.ready(), 1);
}

#[test]
fn only_received_frames_reach_a_bound_socket() {
    let mut host = Host::new();
    host.at(MS, Event::Frame(frame(60)));
    host.at(20 * MS, Event::OwnFrame(frame(61)));
    host.at(21 * MS, Event::Frame(frame(62)));
    host.at(22 * MS, Event::Cut);
    host.at(23 * MS, Event::Frame(frame(63)));
    let (mut sim, _, host) = host.run();
    sim.sleep_ns(10 * MS);
    open(&mut sim, Mode::Adapter);
    assert!(host.borrow().socket.as_ref().unwrap().receives);
    sim.sleep_ns(100 * MS);
    assert_eq!(sim.ready(), 1);
    assert_eq!(sim.frame(0).unwrap().wire_bytes, 62);
}

/// Without promiscuous mode the card filters the frames for others.
#[test]
fn a_socket_with_no_options_sees_the_frames_the_host_sends() {
    let mut host = Host::new();
    host.outgoing_not_ignored = true;
    host.at(20 * MS, Event::OwnFrame(frame(61)));
    host.at(21 * MS, Event::Frame(frame(62)));
    let (mut sim, ..) = host.run();
    sim.open_socket().unwrap();
    sim.make_ring().unwrap();
    assert_eq!(sim.ignore_outgoing(), Ok(false));
    sim.bind().unwrap();
    sim.sleep_ns(100 * MS);
    assert_eq!(sim.ready(), 1);
    assert_eq!(sim.frame(0).unwrap().wire_bytes, 61);
}

#[test]
fn a_frame_comes_without_its_tag_and_as_far_as_a_slot_holds() {
    let mut tagged = frame(60);
    tagged.splice(12..12, [0x88, 0xA8, 0x20, 0x05]);
    let mut host = Host::new();
    host.at(10 * MS, Event::Frame(tagged));
    host.at(11 * MS, Event::Frame(frame(9_000)));
    let (mut sim, ..) = host.run();
    open(&mut sim, Mode::Adapter);
    sim.sleep_ns(20 * MS);
    assert_eq!(sim.ready(), 2);
    let first = sim.frame(0).unwrap();
    let tag = first.tag.unwrap();
    assert_eq!((tag.tpid, tag.tci), (0x88A8, 0x2005));
    assert_eq!((first.wire_bytes, first.data), (60, &frame(60)[..]));
    let long = sim.frame(1).unwrap();
    assert_eq!((long.wire_bytes, long.data.len()), (9_000, 1_982));
    assert!(long.tag.is_none());
}

/// The card stamps with its filter at all frames, the kernel a little after it was asked.
#[test]
fn a_frame_has_the_stamp_asked_for_or_none() {
    let mut host = Host::new();
    host.at(10 * MS, Event::Frame(frame(60)));
    host.at(20 * MS, Event::StampFilter(0));
    host.at(30 * MS, Event::Frame(frame(60)));
    let (mut sim, _, host) = host.run();
    sim.set_stamp_filter_all().unwrap();
    open(&mut sim, Mode::Adapter);
    sim.sleep_ns(40 * MS);
    assert_eq!(sim.ready(), 2);
    let card_ns = host.borrow().card.clock.at(10 * MS).cast_unsigned();
    assert_eq!(sim.frame(0).unwrap().stamp, Stamp::RawHardware(card_ns));
    assert_eq!(sim.frame(1).unwrap().stamp, Stamp::None);

    let mut host = Host::new();
    host.at(10 * MS, Event::Frame(frame(60)));
    host.at(90 * MS, Event::Frame(frame(60)));
    let (mut sim, ..) = host.run();
    open(&mut sim, Mode::Host);
    sim.sleep_ns(100 * MS);
    assert_eq!(sim.ready(), 2);
    assert_eq!(sim.frame(0).unwrap().stamp, Stamp::None);
    let system_ns = SYSTEM_BEGIN_NS.cast_unsigned() + 90 * MS;
    assert_eq!(sim.frame(1).unwrap().stamp, Stamp::Software(system_ns));
}

#[test]
fn a_wait_ends_with_what_comes_first() {
    let mut host = Host::new();
    host.at(10 * MS, Event::Frame(frame(60)));
    host.at(20 * MS, Event::SetDown);
    host.at(30 * MS, Event::Stop);
    let (mut sim, _, host) = host.run();
    let now_ms = || host.borrow().now_ns / MS;
    open(&mut sim, Mode::Adapter);
    sim.wait(4).unwrap();
    assert_eq!(now_ms(), 4);
    sim.wait(100).unwrap();
    assert_eq!((now_ms(), sim.ready()), (10, 1));
    sim.release(1);
    assert_eq!(sim.socket_error(), Ok(()));
    assert!(sim.wait(100).is_err());
    assert_eq!(now_ms(), 20);
    assert_eq!(sim.socket_error(), Ok(()), "the error is read once");
    assert!(sim.link().is_err(), "the carrier cannot be read");
    assert_eq!(sim.stop_requested(), Ok(false));
    sim.wait(100).unwrap();
    assert_eq!((now_ms(), sim.stop_requested()), (30, Ok(true)));
}

#[test]
fn a_bind_to_an_interface_that_is_down_is_an_error_of_the_socket() {
    let mut host = Host::new();
    host.up = false;
    let (mut sim, ..) = host.run();
    open(&mut sim, Mode::Adapter);
    assert!(!sim.link_state().unwrap().unwrap().up);
    assert!(sim.socket_error().is_err());
}

/// Another interface is changed meanwhile. A read of the counters asks the driver three times once it
/// knows the names and the size of the masks, and reads the carrier twice and the state once.
#[test]
fn what_takes_the_lock_of_the_kernel_waits_for_it() {
    let mut host = Host::new();
    host.lock_wait_ns = |_, _| 10 * MS;
    let (mut sim, _, host) = host.run();
    let link = sim.link().unwrap();
    assert!(link.after_ns - link.before_ns < MS, "the loss count");
    assert_eq!((link.carrier_after_ns - link.after_ns) / MS, 10);
    sim.card(KnownDriver::Igb).unwrap();
    let took_ms = |sim: &mut Sim| {
        let before_ns = sim.now_ns();
        sim.card(KnownDriver::Igb).unwrap();
        (sim.now_ns() - before_ns) / MS
    };
    assert_eq!(took_ms(&mut sim), 60);
    host.borrow_mut().lock_wait_ns = |_, _| 0;
    assert_eq!(took_ms(&mut sim), 0);
}

/// A trouble comes once, after as many calls of its kind as it says.
#[test]
fn the_host_goes_on_while_the_program_does_not() {
    let mut host = Host::new();
    host.hold(5 * MS, 50 * MS);
    host.at(30 * MS, Event::Restart);
    host.trouble(Call::Link, 1, Trouble::Fails);
    host.trouble(Call::Append(0), 0, Trouble::Takes(700 * MS));
    let (mut sim, mut file, host) = host.run();
    assert!(sim.link().unwrap().carrier);
    assert!(sim.link().is_err());
    sim.sleep_ns(6 * MS);
    assert_eq!(sim.now_ns(), 55 * MS);
    assert!(!sim.link().unwrap().carrier);
    file.create().unwrap();
    file.append(b"abc").unwrap();
    assert!(sim.now_ns() > 755 * MS);
    file.append(b"def").unwrap();
    assert!(sim.now_ns() < 756 * MS);
    let host = host.borrow();
    assert_eq!(host.written(), b"abcdef");
    let appends = [Call::Create, Call::Append(3), Call::Append(3)];
    assert_eq!(host.calls()[4..], appends);
    assert_eq!(host.log[1].0, 3 * STEP_NS);
}

#[test]
fn every_step_of_the_file_can_fail() {
    let mut host = Host::new();
    host.trouble(Call::Append(0), 1, Trouble::FailsAfter(2));
    host.trouble(Call::Append(0), 2, Trouble::Fails);
    for call in [Call::Sync, Call::CutBack(0), Call::Close] {
        host.trouble(call, 0, Trouble::Fails);
    }
    let (_, mut file, host) = host.run();
    file.look().unwrap();
    assert!(file.append(b"x").is_err(), "not open");
    file.create().unwrap();
    assert!(file.append(b"defg").is_err());
    assert_eq!(host.borrow().written(), b"de");
    assert!(file.append(b"hi").is_err());
    file.append(b"j").unwrap();
    assert!(file.sync().is_err());
    file.sync().unwrap();
    assert!(file.cut_back(2).is_err());
    file.cut_back(2).unwrap();
    assert_eq!(host.borrow().written(), b"de");
    assert!(file.close().is_err());
    assert!(file.append(b"k").is_err(), "closed whatever the answer");
    file.cut_back(1).unwrap();
    host.borrow_mut().there = There::Other(b"another".to_vec());
    assert!(file.cut_back(0).is_err());
    file.remove().unwrap();
    assert_eq!(host.borrow().there, There::Other(b"another".to_vec()));
    assert_eq!(host.borrow().written(), b"d");
}

#[test]
fn a_file_is_made_only_where_nothing_is() {
    let mut host = Host::new();
    host.at(MS, Event::FileAppears(b"theirs".to_vec()));
    let (mut sim, mut file, host) = host.run();
    file.look().unwrap();
    sim.sleep_ns(2 * MS);
    let there = std::io::ErrorKind::AlreadyExists;
    assert_eq!(file.look().unwrap_err().kind(), there);
    assert_eq!(file.create().unwrap_err().kind(), there);
    host.borrow_mut().there = There::Nothing;
    host.borrow_mut().folder = false;
    let nowhere = std::io::ErrorKind::NotFound;
    assert_eq!(file.create().unwrap_err().kind(), nowhere);
    host.borrow_mut().folder = true;
    file.create().unwrap();
    assert_eq!(host.borrow().there, There::Own);
    file.remove().unwrap();
    assert_eq!(host.borrow().there, There::Nothing);
}

/// The socket gets the frame later than the card stamps it, though the link is gone then.
#[test]
fn a_late_frame_has_the_stamp_of_its_arrival_at_the_card() {
    let mut host = Host::new();
    host.at(10 * MS, Event::Late(frame(60), 50 * MS));
    host.at(20 * MS, Event::Cut);
    host.at(30 * MS, Event::Late(frame(60), MS));
    let stamp_ns = host.card.clock.at(10 * MS).cast_unsigned();
    let (mut sim, _, host) = host.run();
    open(&mut sim, Mode::Adapter);
    sim.set_stamp_filter_all().unwrap();
    sim.sleep_ns(40 * MS);
    assert_eq!(sim.ready(), 0);
    sim.wait(100).unwrap();
    assert_eq!(host.borrow().now_ns, 60 * MS);
    assert_eq!(sim.ready(), 1);
    assert_eq!(sim.frame(0).unwrap().stamp, Stamp::RawHardware(stamp_ns));
}

/// The signal of the stop request is read once, and no wait ends for it after that.
#[test]
fn a_stop_request_that_was_told_ends_no_wait() {
    let mut host = Host::new();
    host.at(10 * MS, Event::Stop);
    let (mut sim, _, host) = host.run();
    let now_ms = || host.borrow().now_ns / MS;
    open(&mut sim, Mode::Adapter);
    sim.wait(100).unwrap();
    sim.wait(100).unwrap();
    assert_eq!((now_ms(), sim.stop_requested()), (10, Ok(true)));
    sim.wait(100).unwrap();
    assert_eq!((now_ms(), sim.stop_requested()), (110, Ok(true)));
}

#[test]
fn the_raw_clock_is_that_of_the_samples() {
    let (mut sim, ..) = Host::new().run();
    let before_ns = sim.raw_ns().unwrap();
    let samples = sim.clock().unwrap();
    let after_ns = sim.raw_ns().unwrap();
    assert!(before_ns < samples[0].host_before_ns);
    assert!(samples[CLOCK_SAMPLES - 1].host_after_ns < after_ns);
    assert!(after_ns - before_ns < MS);
}
