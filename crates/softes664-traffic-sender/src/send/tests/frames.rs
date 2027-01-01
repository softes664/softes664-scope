// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! Which frame is handed over when, and what is said of refused, dropped and miscounted ones, of a full
//! ring and of a stop. No link is lost here.

use super::*;
use crate::kernel::Part;
use crate::sim::{Unread, os_error};

#[test]
fn both_files_go_out_whole_by_one_beginning() {
    let done = Rig::new(both(200, 1_000), 40 * MS).run();
    assert_eq!(done.lines(), ["A 200 of 200", "B 200 of 200"]);
    let mut host = done.host.clone();
    for port in ["tx1", "tx2"] {
        assert_eq!(done.out(port), (0..200).collect::<Vec<_>>());
        // Handed over 0.4 s before its time, up to what the waits are rounded by.
        let handed = &host.port(port).wire.handed;
        assert!(handed.iter().all(|(_, before)| *before > LEAD_NS - 10_000));
    }
    for least_us in done.least_ahead_us() {
        assert!((399_980..=400_001).contains(&least_us.unwrap()));
    }
    done.assert_nothing_set();
    assert_eq!(done.troubles, [""; 0]);
    let last = BEGIN + Duration::from_micros(199_300);
    assert_over_after(&done, last);
}

/// The first look that began 2 ms after the last frame, which left at `last`, has settled everything.
#[track_caller]
fn assert_over_after(done: &Done, last: Duration) {
    let over = last + 2 * MS..=last + 2 * MS + LOOK_EVERY + 2 * REST;
    assert!(over.contains(&done.passed), "{:?}", done.passed);
}

/// 64 frames of the shortest length on each network, 7 us from start to start, every 128 ms: they are due
/// faster than they are handed over, and the lead has room for it.
#[test]
fn a_row_of_the_shortest_frames_goes_out_whole() {
    let row = || (0..640).map(|n| n / 64 * 128_000 + n % 64 * 7);
    let mut rig = Rig::new(vec![file(Net::A, row()), file(Net::B, row())], 40 * MS);
    rig.turn_takes = Duration::from_micros(50);
    let mut done = rig.run();
    assert_eq!(done.lines(), ["A 640 of 640", "B 640 of 640"]);
    assert_eq!(done.troubles, [""; 0]);
    let handed = &done.host.port("tx2").wire.handed;
    let latest = handed.iter().map(|(_, before)| *before).min().unwrap();
    // 128 turns are behind the last frame of a row, which is due 441 us after the first one.
    assert!(
        (LEAD_NS - 6_400_000..LEAD_NS - 5_600_000).contains(&latest),
        "{latest}"
    );
}

#[test]
fn the_ports_are_those_of_the_files() {
    let done = Rig::new(both(1, 1), Duration::ZERO).run();
    let told = |port: &SentPort| (port.port.clone(), port.network, port.file_sha256.clone());
    let told: Vec<_> = done.sent.iter().map(told).collect();
    let of = |port: &str, network| (port.to_owned(), network, port.repeat(20));
    assert_eq!(told, [of("tx1", Network::A), of("tx2", Network::B)]);
}

/// The frames of both networks are handed over in the order of their times, at one time that of the
/// first network first.
#[test]
fn the_frames_are_handed_over_in_the_order_of_their_times() {
    let files = vec![
        file(Net::B, [0, 7, 8, 5_000]),
        file(Net::A, [0, 1, 7, 9, 4_000, 6_000]),
    ];
    let mut host = SimHost::new();
    let mut look = Look::default();
    look.state.ports = ["tx2", "tx1"]
        .map(|port| port_state(&mut host, port))
        .into();
    let mut sending = Sending::prepare(files, &mut host).unwrap();
    sending.begin(&look.state);
    let mut order = Vec::new();
    let mut before = [0, 0];
    while order.len() < 10 {
        let wait = sending.turn(&look, &mut host).unwrap();
        let now = ["tx2", "tx1"].map(|port| host.port(port).wire.handed.len());
        assert!(now[0] + now[1] <= before[0] + before[1] + 1);
        for (at, name) in ["B", "A"].into_iter().enumerate() {
            if now[at] > before[at] {
                order.push(name);
            }
        }
        before = now;
        host.wait(wait);
    }
    assert_eq!(order.concat(), "BAABABAABA");
}

#[test]
fn a_file_without_a_frame_and_a_network_alone() {
    let done = Rig::new(vec![file(Net::A, []), file(Net::B, [0, 500])], MS).run();
    assert_eq!(done.lines(), ["A 0 of 0", "B 2 of 2"]);
    let done = Rig::new(vec![file(Net::B, [0, 500])], MS).run();
    assert_eq!(done.lines(), ["B 2 of 2"]);
    let done = Rig::new(vec![file(Net::A, []), file(Net::B, [])], MS).run();
    assert_eq!(done.lines(), ["A 0 of 0", "B 0 of 0"]);
    assert_eq!(done.least_ahead_us(), [None; 2]);
}

/// A refused frame is named. Of one that the driver has taken and dropped the count alone tells.
#[test]
fn a_refused_frame_is_named_and_a_dropped_one_is_counted() {
    for (refuses, drops, line) in [
        (vec![0], vec![], "A 49 of 50 late first=1"),
        (vec![3, 7], vec![], "A 48 of 50 late first=4"),
        (vec![49], vec![], "A 49 of 50 late first=50"),
        (vec![], vec![0], "A 49 of 50 count"),
        (vec![], vec![5, 49], "A 48 of 50 count"),
        (vec![9], vec![5], "A 48 of 50 late,count first=10"),
    ] {
        let mut rig = Rig::new(both(50, 1_000), 70 * MS);
        let wire = &mut rig.host.port("tx1").wire;
        wire.refuses = refuses;
        wire.drops = drops;
        let done = rig.run();
        assert_eq!(done.lines(), [line, "B 50 of 50"]);
        assert_eq!(done.troubles.len(), 1);
    }
}

/// A frame every 40 us on A: 1900 of them are 76 ms.
#[test]
fn the_ring_bounds_the_lead() {
    let a = (0..12_500).map(|n| n * 40);
    let b = (0..100).map(|n| n * 5_000);
    let mut done = Rig::new(vec![file(Net::A, a), file(Net::B, b)], MS).run();
    assert_eq!(done.lines(), ["A 12500 of 12500", "B 100 of 100"]);
    let least_us = done.least_ahead_us();
    assert!(
        (75_990..=76_000).contains(&least_us[0].unwrap()),
        "{least_us:?}"
    );
    assert!(
        (399_980..=400_001).contains(&least_us[1].unwrap()),
        "{least_us:?}"
    );
    // The frames whose time has not come yet when one of them is handed over, itself included.
    let handed = &done.host.port("tx1").wire.handed;
    let mut left = 0;
    let mut most = 0;
    for (place, (launch_ns, before_ns)) in handed.iter().enumerate() {
        // The line of the clock is known within some 100 ns.
        let now_ns = launch_ns - before_ns + 1_000;
        while handed[left].0 <= now_ns {
            left += 1;
        }
        most = most.max(place + 1 - left);
    }
    assert_eq!(most, 1_900);
}

/// A frame of A that finds no place in a small ring waits for one, and nothing is lost. B goes on meanwhile.
#[test]
fn a_full_ring_is_tried_again() {
    let mut rig = Rig::new(both(300, 1_000), MS);
    rig.host.port("tx1").parts.get_mut(&Part::Ring).unwrap()[8] = 256;
    let done = rig.run();
    assert_eq!(done.lines(), ["A 300 of 300", "B 300 of 300"]);
    assert_eq!(done.troubles, [""; 0]);
    // Of the 255 places that a frame can have, 118 frames leave less than the driver wants for the next.
    let least_us = done.least_ahead_us();
    assert!(
        (100_000..118_000).contains(&least_us[0].unwrap()),
        "{least_us:?}"
    );
    assert!(least_us[1].unwrap() > 399_000, "{least_us:?}");
    assert!(done.tries("tx1") > 500 && done.tries("tx2") == 300);
}

/// It is tried every ms, and the reason is the one that the system gave. The frames behind it are in time.
#[test]
fn a_frame_that_is_refused_until_its_time_is_lost() {
    let mut rig = Rig::new(both(50, 10_000), MS);
    rig.host.port("tx1").wire.refuses = vec![3];
    let done = rig.run();
    assert_eq!(done.lines(), ["A 49 of 50 late first=4", "B 50 of 50"]);
    let trouble = format!("network A: frame 4: {}", os_error());
    assert_eq!(done.troubles, [trouble]);
    let tries = done.tries("tx1") - 49;
    assert!((398..=401).contains(&tries), "{tries}");
    // The next one is due 10 ms later.
    let least_us = done.least_ahead_us()[0].unwrap();
    assert!((9_000..=11_000).contains(&least_us), "{least_us}");
}

/// By somebody, while frames are sent: they are refused, and the other network goes on.
#[test]
fn a_port_that_is_switched_off_takes_no_frame() {
    let rig = Rig::new(both(1_000, 1_000), 30 * MS);
    let done = rig
        .at(BEGIN + 500 * MS, |host| host.switch_off("tx1"))
        .run();
    // Up to the last look before it, 0.1 s at most.
    let sent = done.sent[0].sent.unwrap();
    assert!((398..=501).contains(&sent), "{sent}");
    // Those that were in the ring are lost without a word.
    let first = done.sent[0].first.unwrap().get();
    assert!((900..=903).contains(&first), "{first}");
    assert_eq!(done.sent[0].faults, [Fault::Link].into());
    assert_eq!(done.lines()[1], "B 1000 of 1000");
}

#[test]
fn a_count_that_is_wrong_is_a_fault_without_a_frame() {
    for (add, line) in [(-1, "B 49 of 50 count"), (1, "B 51 of 50 count")] {
        let rig = Rig::new(both(50, 1_000), MS).at(BEGIN + 60 * MS, move |host| {
            let counted = &mut host.port("tx2").wire.counted;
            *counted = counted.strict_add_signed(add);
        });
        assert_eq!(rig.run().lines(), ["A 50 of 50", line]);
    }
}

#[test]
fn a_count_that_cannot_be_read() {
    let rig = Rig::new(both(50, 1_000), MS);
    let rig = rig.at(BEGIN, |host| host.port("tx1").unread = Some(Unread::Count));
    let done = rig.run();
    assert_eq!(done.lines(), ["A unknown of 50 count", "B 50 of 50"]);
    // It is waited for 2 s.
    let last = BEGIN + 49 * MS;
    let over = last + 2_000 * MS..last + 2_050 * MS;
    assert!(over.contains(&done.passed), "{:?}", done.passed);

    let rig = Rig::new(both(0, 1), MS).at(MS, |host| {
        for name in ["tx1", "tx2"] {
            host.port(name).unread = Some(Unread::Count);
        }
    });
    let lines = ["A unknown of 0 count", "B unknown of 0 count"];
    assert_eq!(rig.run().lines(), lines, "files without a frame");
}

/// Handed over with the four wrong bytes ([`assert_right`]), and counted as the others.
#[test]
fn a_frame_with_a_wrong_fcs_goes_out_with_it() {
    let mut files = both(20, 1_000);
    files[1].traffic.frames[4].bad_fcs = true;
    let mut done = Rig::new(files, MS).run();
    assert_eq!(done.lines(), ["A 20 of 20", "B 20 of 20"]);
    let lengths = |out: &crate::sim::wire::Out| out.bytes.len();
    let lengths: Vec<_> = done.host.port("tx2").wire.out.iter().map(lengths).collect();
    assert_eq!(lengths.iter().filter(|length| **length == 64).count(), 1);
    assert_eq!(lengths[4], 64);
}

/// The thread does not run for 300 ms: that is less than the lead.
#[test]
fn a_thread_held_up_for_300_ms_sends_every_frame_in_time() {
    let mut rig = Rig::new(both(1_000, 1_000), MS);
    rig.stall = Some((BEGIN + 200 * MS, 300 * MS));
    let done = rig.run();
    assert_eq!(done.lines(), ["A 1000 of 1000", "B 1000 of 1000"]);
    assert_eq!(done.troubles, [""; 0]);
    for least_us in done.least_ahead_us() {
        assert!(
            (98_900..=101_000).contains(&least_us.unwrap()),
            "{least_us:?}"
        );
    }
}

/// For 450 ms it does not. No frame is handed over with a time that is past or so near that the card would get
/// it too late ([`assert_right`]).
#[test]
fn a_frame_whose_time_has_come_is_not_handed_over() {
    let mut rig = Rig::new(both(1_000, 1_000), MS);
    rig.stall = Some((BEGIN + 200 * MS, 450 * MS));
    let done = rig.run();
    for (port, (line, name)) in done
        .sent
        .iter()
        .zip(done.lines().iter().zip(["tx1", "tx2"]))
    {
        let out = done.out(name);
        let missing: Vec<u32> = (0..1_000).filter(|place| !out.contains(place)).collect();
        // 50 ms and the least that is left.
        assert!((50..=52).contains(&missing.len()), "{line}: {missing:?}");
        let first = missing[0];
        assert!(missing.iter().copied().eq((first..).take(missing.len())));
        let (net, sent) = (port.network, 1_000 - missing.len());
        let said = format!("{net:?} {sent} of 1000 late first={}", first + 1);
        assert_eq!(*line, said);
        let least_us = port.least_ahead_us.unwrap();
        assert!((1_000..=2_100).contains(&least_us), "{least_us}");
    }
    assert!(
        done.troubles[0].contains("its time had come"),
        "{:?}",
        done.troubles
    );
}

/// The thread is held up in the call that hands the first frame of A over, until 0.5 ms before its time or until 10 ms
/// after it. Whether the card has got the frame before that, only a recording can tell.
#[test]
fn a_frame_that_was_too_late_with_the_card_is_told() {
    let none = Duration::ZERO;
    for (held, ahead_us) in [(399_500, 500), (410_000, -10_000)] {
        let held = Duration::from_micros(held);
        for (before, behind) in [(held, none), (none, held)] {
            let a = file(Net::A, [0, 600_000, 601_000]);
            let mut rig = Rig::new(vec![a, file(Net::B, [700_000])], MS);
            rig.host.held_up = Some(HeldUp {
                port: "tx1",
                place: 0,
                before,
                behind,
            });
            if ahead_us < 0 && !before.is_zero() {
                // It leaves when the card gets it.
                rig.most_off_ns += 10_000_000;
            }
            if !before.is_zero() {
                rig.least_ns = ahead_us * 1_000 - 2_000;
            }
            let done = rig.run();
            let when = format!("{before:?}, {behind:?}");
            assert_eq!(
                done.lines(),
                ["A 3 of 3 late first=1", "B 1 of 1"],
                "{when}"
            );
            let least_us = done.least_ahead_us();
            let a_us = least_us[0].unwrap();
            assert!((a_us - ahead_us).abs() <= 6, "{when}: {a_us}");
            assert!(least_us[1].unwrap() > 399_000, "{when}: {least_us:?}");
        }
    }
}

/// What is said of the one frame of A when the thread is held up for `before` ahead of the turn that hands it over,
/// and for `behind` in the call.
fn sent_alone(before: Duration, behind: Duration) -> SentPort {
    let mut host = SimHost::new();
    host.port("tx1").set_for_sending();
    host.held_up = Some(HeldUp {
        port: "tx1",
        place: 0,
        before: Duration::ZERO,
        behind,
    });
    let mut look = Look::default();
    look.state.ports = vec![port_state(&mut host, "tx1")];
    // It is due 1 ms after the first turn.
    let mut sending = Sending::prepare(vec![file(Net::A, [1_000])], &mut host).unwrap();
    sending.begin(&look.state);
    assert_eq!(sending.turn(&look, &mut host), Some(MS));
    host.wait(MS + before);
    while let Some(wait) = sending.turn(&look, &mut host) {
        host.wait(wait);
        look.state.looks += 1;
        let looks = look.state.looks;
        count(&mut host, "tx1", &mut look.state.ports[0], looks);
    }
    sending.into_sent().remove(0)
}

/// 1 ns after its time is told as 1 us after it: the number is rounded down.
#[test]
fn the_least_time_ahead_is_rounded_down() {
    let sent = sent_alone(Duration::ZERO, LEAD + Duration::from_nanos(1));
    assert_eq!(sent.least_ahead_us, Some(-1));
}

/// 1 ms before its time is in time, and 1 ns less is not: for the hand-over and for the return from it.
#[test]
fn a_frame_is_in_time_until_1_ms_before_its_time() {
    let none = Duration::ZERO;
    let in_time = Duration::from_millis(399);
    let too_late = Duration::from_nanos(399_000_001);
    let late = BTreeSet::from([Fault::Late]);
    for (before, behind, faults, least_us) in [
        (in_time, none, &BTreeSet::new(), Some(1_000)),
        // Not handed over at all.
        (too_late, none, &late, None),
        (none, in_time, &BTreeSet::new(), Some(1_000)),
        (none, too_late, &late, Some(999)),
    ] {
        let sent = sent_alone(before, behind);
        let when = format!("{before:?}, {behind:?}");
        assert_eq!(sent.faults, *faults, "{when}");
        assert_eq!(sent.least_ahead_us, least_us, "{when}");
    }
}

#[test]
fn a_stop_ends_it_within_100_ms_on_both_networks() {
    let mut rig = Rig::new(
        vec![file(Net::A, [0, 1_000]), file(Net::B, [0, 30_000_000])],
        MS,
    );
    rig.stop_at = Some(BEGIN + 600 * MS);
    let done = rig.run();
    let lines = ["A 2 of 2 stopped", "B 1 of 2 stopped first=2"];
    assert_eq!(done.lines(), lines);
    // Nothing was in the cards any more.
    assert!(done.passed < BEGIN + 1_150 * MS, "{:?}", done.passed);

    let mut rig = Rig::new(both(2_000, 1_000), MS);
    rig.stop_at = Some(BEGIN + 500 * MS);
    let done = rig.run();
    // What was in the cards goes out.
    let sent = done.sent[0].sent.unwrap();
    assert!((900..=1_002).contains(&sent), "{sent}");
    assert_over_after(&done, BEGIN + Duration::from_millis(sent - 1));
    let first = sent + 1;
    assert_eq!(
        done.lines()[0],
        format!("A {sent} of 2000 stopped first={first}")
    );

    let mut rig = Rig::new(both(2, 1_000), MS);
    rig.stop_at = Some(Duration::ZERO);
    let done = rig.run();
    let lines = ["A 0 of 2 stopped first=1", "B 0 of 2 stopped first=1"];
    assert_eq!(done.lines(), lines, "before the first frame");
}

/// All frames are on their way: there is nothing to stop any more.
#[test]
fn a_stop_after_the_last_frame_is_none() {
    for files in [both(50, 1_000), both(0, 1)] {
        let mut rig = Rig::new(files, MS);
        rig.stop_at = Some(BEGIN + 51 * MS);
        let done = rig.run();
        assert!(
            done.sent
                .iter()
                .all(|port| port.faults.is_empty() && port.first.is_none())
        );
    }
}

/// The latest time that a file can have, and later than any clock tells: it never comes.
#[test]
fn a_time_beyond_all_others_is_waited_for() {
    let mut files = both(2, 1);
    for (file, t_ns) in files.iter_mut().zip([1 << 62, u64::MAX]) {
        file.traffic.frames[1].t_ns = t_ns;
    }
    let mut rig = Rig::new(files, MS);
    rig.stop_at = Some(Duration::from_secs(30));
    let lines = ["A 1 of 2 stopped first=2", "B 1 of 2 stopped first=2"];
    assert_eq!(rig.run().lines(), lines);
}
