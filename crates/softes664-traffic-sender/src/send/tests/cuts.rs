// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! Links that are lost during a sending: `link` alone on the network that was cut, no word on the
//! other, whatever happens to the frames in between.

use super::*;
use crate::sim::{TOLD_AFTER, Unread};

/// Frames for 7 s, one every 5 ms.
const COUNT: u64 = 1_400;
const EVERY: u64 = 5_000;

/// Whether the card takes the first frame whose time comes in the cut out of its ring and keeps it for the
/// time after the cut.
const HOLDS: [bool; 2] = [false, true];

/// `tx1` is cut at `at`.
fn cut(rig: Rig, at: Duration, holds: bool) -> Rig {
    rig.at(at, move |host| {
        host.port("tx1").wire.holds = holds;
        host.cut("tx1");
    })
}

/// The files of the test end with `link` alone on A and no word on B. Gives what is left out of A.
#[track_caller]
fn assert_link_alone(done: &Done, holds: bool, when: &str) -> Vec<u32> {
    let when = format!("{holds}, {when}: {:?}, {:?}", done.lines(), done.troubles);
    let [a, b] = &done.sent[..] else {
        panic!("{when}")
    };
    assert_eq!(a.faults, BTreeSet::from([Fault::Link]), "{when}");
    assert_eq!(
        (b.sent, &b.faults, b.first),
        (Some(b.frames), &[].into(), None),
        "{when}"
    );
    assert_eq!(done.restarts("tx2"), 0, "{when}");
    let out = done.out("tx1");
    // What went out between the last good look and the loss is not counted: 0.1 s of frames for each loss.
    let mut host = done.host.clone();
    let losses = u64::from(host.link_losses("tx1").unwrap());
    let left: Vec<i64> = host
        .port("tx1")
        .wire
        .out
        .iter()
        .map(|out| out.left_ns)
        .collect();
    let in_100_ms = |(at, first): (usize, &i64)| {
        left.partition_point(|left_ns| *left_ns <= first + 100_000_000) - at
    };
    let most = left.iter().enumerate().map(in_100_ms).max().unwrap_or(0) as u64;
    let short = left.len() as u64 - a.sent.unwrap();
    assert!(short <= losses * most, "{when}: {short} not counted");
    let frames = 0..u32::try_from(a.frames).unwrap();
    frames.filter(|place| !out.contains(place)).collect()
}

/// At times that lie differently between two looks.
fn times() -> impl Iterator<Item = Duration> {
    (0..20).map(|n| BEGIN + 1_500 * MS + n * 53 * MS)
}

/// Verifies: TOR-CAPAG-045
#[test]
fn a_cut_of_some_seconds() {
    for holds in HOLDS {
        for at in times() {
            let when = format!("{at:?}");
            let rig = Rig::new(both(COUNT, EVERY), 20 * MS);
            let rig = cut(rig, at, holds).at(at + 200 * MS, |host| host.join("tx1"));
            let done = rig.run();
            let missing = assert_link_alone(&done, holds, &when);
            // One gap: 3.2 s until the link, two looks at most and the lead.
            let (first, last) = (missing[0], *missing.last().unwrap());
            assert_eq!(missing, (first..=last).collect::<Vec<_>>(), "{when}");
            let ms = missing.len() as u64 * EVERY / 1_000;
            assert!((3_590..=3_810).contains(&ms), "{when}: {ms} ms");
            assert_eq!(done.out("tx1").last(), Some(&1_399), "{when}");
            // The driver has done so before, and it is done once more.
            assert_eq!(done.restarts("tx1"), 1, "{when}");
        }
    }
}

/// How long after the first turn at the time `back` the first frame of A leaves behind that.
#[track_caller]
fn first_after(done: &Done, back: Duration) -> Duration {
    let leaves = |place: u32| BEGIN + Duration::from_micros(u64::from(place) * EVERY);
    let mut later = done.out("tx1").into_iter().map(leaves);
    let first = later.find(|at| *at >= back);
    first
        .expect("a frame after the cut")
        .checked_sub(back)
        .unwrap()
}

/// Whoever restarts the card in a cut, and in which order: frames go by the line of the clock that was set last,
/// each at its time.
#[test]
fn a_cut_with_restarts_of_the_driver_and_of_the_sender() {
    /// The cut; a restart of the driver that comes later than the one it makes for the frames in the ring; how often
    /// the sender restarts the card.
    const CASES: [(&str, u32, Option<u32>, usize); 6] = [
        ("the driver alone", 80, None, 0),
        ("both, the driver first", 300, None, 1),
        ("both, the sender first", 300, Some(260), 1),
        ("both, for 1 s", 1_000, None, 1),
        ("both, the driver again", 1_000, Some(600), 1),
        ("one that ends when the link is back", 80, Some(150), 1),
    ];
    for (name, gone, restart, restarts) in CASES {
        for at in times() {
            let when = format!("{name}, {at:?}");
            let mut rig = Rig::new(both(COUNT, EVERY), 20 * MS);
            // The second restart can set the clock so near to its line that this goes on: 2 us in some 0.3 s, and
            // for the 0.4 s of the lead.
            rig.most_off_ns = 5_000;
            rig = cut(rig, at, false).at(at + gone * MS, |host| host.join_at_once("tx1"));
            // The driver restarts the card at the loss, and the link comes 0.1 s later at the soonest.
            let mut back = at + (gone * MS).max(TOLD_AFTER + 100 * MS);
            if let Some(restart) = restart {
                rig = rig.at(at + restart * MS, |host| host.restart("tx1"));
                if restart > gone {
                    // It takes the link once more.
                    back = at + (restart + 1_000) * MS;
                    rig = rig.at(back, |host| host.join_at_once("tx1"));
                }
            }
            let done = rig.run();
            assert_link_alone(&done, false, &when);
            assert_eq!(done.restarts("tx1"), restarts, "{when}");
            let within = if gone < 1_000 && restart.is_none_or(|at| at < gone) {
                1_500
            } else {
                700
            };
            // The clock that is set 0.4 s before the return has no line then.
            let within = if restart == Some(600) { 1_500 } else { within };
            let first = first_after(&done, back);
            assert!(first < within * MS, "{when}: {first:?}");
        }
    }
}

/// The clock cannot be read from the cut on, for so long: frames go only by a line that was read after the restart.
#[test]
fn a_cut_after_which_the_clock_cannot_be_read() {
    for unread in [150, 300, 700] {
        for at in times() {
            let when = format!("{unread}, {at:?}");
            let rig = Rig::new(both(COUNT, EVERY), 20 * MS);
            let rig = cut(rig, at, false)
                .at(at + MS, |host| {
                    host.port("tx1").unread = Some(Unread::Clock);
                })
                .at(at + 50 * MS, |host| host.join_at_once("tx1"))
                .at(at + unread * MS, |host| host.port("tx1").unread = None);
            let done = rig.run();
            let missing = assert_link_alone(&done, false, &when);
            assert!(!missing.is_empty(), "{when}");
            assert_eq!(done.out("tx1").last(), Some(&1_399), "{when}");
        }
    }
}

/// The look at A comes first, and waits while the card of B restarts: nothing is wrong with A.
#[test]
fn a_cut_of_the_second_network() {
    for at in times() {
        let when = format!("{at:?}");
        let rig = Rig::new(both(COUNT, EVERY), 20 * MS);
        let done = rig
            .at(at, |host| host.cut("tx2"))
            .at(at + 1_000 * MS, |host| host.join_at_once("tx2"))
            .run();
        assert_eq!(done.lines()[0], "A 1400 of 1400", "{when}");
        assert_eq!(done.sent[1].faults, [Fault::Link].into(), "{when}");
        assert!(done.sent[1].again.is_some(), "{when}");
        assert_eq!(done.troubles, [""; 0], "{when}");
    }
}

/// Each network has a cut of its own, the one of B so long after that of A: at once, while the card of A restarts,
/// and while A is away.
#[test]
fn a_cut_of_both() {
    for after in [0, 7, 30, 60, 110, 500] {
        for at in times() {
            let when = format!("{after}, {at:?}");
            let rig = Rig::new(both(COUNT, EVERY), 20 * MS);
            let rig = cut(rig, at, false)
                .at(at + 1_000 * MS, |host| host.join_at_once("tx1"))
                .at(at + after * MS, |host| host.cut("tx2"))
                .at(at + (after + 1_000) * MS, |host| {
                    host.join_at_once("tx2");
                });
            let done = rig.run();
            for (sent, name) in done.sent.iter().zip(["tx1", "tx2"]) {
                let when = format!("{when}, {name}: {:?}, {:?}", done.lines(), done.troubles);
                assert_eq!(sent.faults, [Fault::Link].into(), "{when}");
                let [first, again] = [sent.first, sent.again].map(|n| n.expect(&when).get());
                let out = done.out(name);
                let numbers = out.iter().map(|place| u64::from(*place) + 1);
                let behind: Vec<_> = numbers.skip_while(|number| *number < first).collect();
                assert_eq!(behind, (again..=COUNT).collect::<Vec<_>>(), "{when}");
                let short = out.len() as u64 - sent.sent.unwrap();
                // 0.1 s of frames, and those of a look that waits for the restart of the other card.
                assert!(short <= 40, "{when}: {short} not counted");
                assert_eq!(done.restarts(name), 1, "{when}");
            }
        }
    }
}

/// Nothing waits in the ring, so the driver restarts nothing.
#[test]
fn a_cut_with_a_restart_of_the_sender_alone() {
    for at in times() {
        let when = format!("{at:?}");
        // No frame is due from the cut on for 0.6 s.
        let due = u64::try_from(at.as_micros()).unwrap() - 400_000;
        let until = due / EVERY;
        let a = (0..COUNT).map(|n| n * EVERY + if n >= until { 600_000 } else { 0 });
        let b = file(Net::B, (0..COUNT).map(|n| n * EVERY));
        let rig = cut(Rig::new(vec![file(Net::A, a), b], 20 * MS), at, false)
            .at(at + 300 * MS, |host| host.join_at_once("tx1"));
        let done = rig.run();
        assert_link_alone(&done, false, &when);
        assert_eq!(done.restarts("tx1"), 1, "{when}");
        let out = done.out("tx1");
        let place = out
            .iter()
            .find(|place| u64::from(**place) >= until)
            .unwrap();
        let first = BEGIN + Duration::from_micros(u64::from(*place) * EVERY + 600_000);
        assert!(first < at + 1_800 * MS, "{when}: {first:?}");
    }
}

/// The card that restarts in the cut takes the system time of now, which is an hour off that of the beginning.
#[test]
fn a_system_time_that_is_set_before_a_cut() {
    let at = BEGIN + 1_500 * MS;
    let rig = Rig::new(both(COUNT, EVERY), 20 * MS).at(BEGIN + 500 * MS, |host| {
        host.system.step(-3_600_123_456_789);
    });
    let done = cut(rig, at, true)
        .at(at + 1_000 * MS, |host| host.join_at_once("tx1"))
        .run();
    assert_link_alone(&done, true, "set");
    assert!(first_after(&done, at + 1_000 * MS) < 700 * MS);
}

/// Shorter than the time between two looks: only the number of the losses tells it, and the port may be
/// back at the next look.
#[test]
fn a_cut_of_50_ms_between_two_looks() {
    for at in times() {
        let when = format!("{at:?}");
        let rig = Rig::new(both(COUNT, EVERY), 20 * MS);
        let rig = cut(rig, at, false).at(at + 50 * MS, |host| host.join_at_once("tx1"));
        let done = rig.run();
        let missing = assert_link_alone(&done, false, &when);
        assert!(!missing.is_empty(), "{when}");
        assert_eq!(done.out("tx1").last(), Some(&1_399), "{when}");
    }
}

/// The one frame in the card has left the ring when the driver sees the cut, so the driver restarts nothing.
/// The card would send it when the link is back.
#[test]
fn a_cut_leaves_nothing_of_before_in_the_card() {
    for at in times() {
        let when = format!("{at:?}");
        // The frame 100 is due 5 ms after the cut, the next one long after it.
        let due = u64::try_from(at.as_micros()).unwrap() - 395_000;
        let a = (0..200).map(|n| due - 1_000_000 + n * 10_000 + n / 101 * 6_000_000);
        let files = vec![file(Net::A, a), file(Net::B, [0, 9_000_000])];
        let rig = cut(Rig::new(files, 20 * MS), at, true)
            .at(at + 20 * MS, |host| {
                assert!(host.port("tx1").wire.has_held());
                assert!(host.port("tx1").wire.is_empty());
            })
            .at(at + 1_000 * MS, |host| host.join("tx1"));
        let done = rig.run();
        assert_eq!(assert_link_alone(&done, true, &when), [100], "{when}");
        assert_eq!(done.restarts("tx1"), 1, "{when}");
        // It was handed over, and nothing tells that it is missing but the count.
        assert_eq!(done.sent[0].first, None, "{when}");
    }
}

#[test]
fn a_cut_to_the_end() {
    for holds in HOLDS {
        let rig = Rig::new(both(COUNT, EVERY), 20 * MS);
        let done = cut(rig, BEGIN + 2_000 * MS, holds).run();
        let missing = assert_link_alone(&done, holds, "to the end");
        assert_eq!(missing.last(), Some(&1_399));
        // The first that is known to be missing: those that were in the ring are lost without a word.
        let first = done.sent[0].first.unwrap().get();
        assert!((480..=486).contains(&first), "{first}");
    }
}

#[test]
fn a_cut_before_the_first_frame() {
    for holds in HOLDS {
        let rig = Rig::new(both(COUNT, EVERY), 20 * MS);
        let rig = cut(rig, 300 * MS, holds).at(400 * MS, |host| host.join("tx1"));
        let done = rig.run();
        let missing = assert_link_alone(&done, holds, "before the first");
        assert_eq!(missing[0], 0);
        // Those of the first 0.3 s were with the card.
        let first = done.sent[0].first.unwrap().get();
        assert!((60..=66).contains(&first), "{first}");
        assert_eq!(done.out("tx1").last(), Some(&1_399));
    }
}

/// No frame is lost, and still the link was.
#[test]
fn a_cut_in_a_pause_of_the_file() {
    for holds in HOLDS {
        let a = file(Net::A, [0, 5_000, 6_000_000, 6_005_000]);
        let b = file(Net::B, (0..COUNT).map(|n| n * EVERY));
        let rig = Rig::new(vec![a, b], 20 * MS);
        let rig = cut(rig, BEGIN + 100 * MS, holds).at(BEGIN + 200 * MS, |host| host.join("tx1"));
        let done = rig.run();
        assert_eq!(assert_link_alone(&done, holds, "in a pause"), [0; 0]);
        assert_eq!(done.sent[0].first, None);
    }
}

/// After the last frame: the look that counts it comes 80 ms behind it.
#[test]
fn a_cut_before_the_last_count_and_after_it() {
    let run = |at| {
        let files = vec![file(Net::A, [0]), file(Net::B, [0, 500_000])];
        cut(Rig::new(files, 20 * MS), BEGIN + at, false).run()
    };
    for at in [5 * MS, 60 * MS] {
        let done = run(at);
        let missing = assert_link_alone(&done, false, "before the count");
        assert_eq!(missing, [0; 0]);
        assert_eq!(done.sent[0].sent, Some(0));
    }
    // The driver does not know of it yet at that look, or it is over: what the card has sent is known.
    for at in [70 * MS, 90 * MS] {
        let done = run(at);
        assert_eq!(done.lines()[0], "A 1 of 1 link", "{at:?}");
    }
}

/// The second one comes when the first is over, or while the port is still away.
#[test]
fn two_cuts() {
    for between in [1_000 * MS, 4_000 * MS] {
        for holds in HOLDS {
            let mut rig = Rig::new(both(2 * COUNT, EVERY), 20 * MS);
            for at in [1_500 * MS, 1_500 * MS + between] {
                rig = cut(rig, at, holds).at(at + 50 * MS, |host| host.join("tx1"));
            }
            let done = rig.run();
            assert_link_alone(&done, holds, &format!("{between:?}"));
            assert_eq!(done.out("tx1").last(), Some(&2_799));
        }
    }
}

/// A frame that is refused while the link is well, long before a cut or after the return.
#[test]
fn a_frame_lost_beside_a_cut_is_late_as_well() {
    let run = |place| {
        let mut rig = Rig::new(both(COUNT, EVERY), 20 * MS);
        rig.host.port("tx1").wire.refuses = vec![place];
        let rig = cut(rig, BEGIN + 1_500 * MS, false);
        rig.at(BEGIN + 1_600 * MS, |host| host.join("tx1")).run()
    };
    // Refused until 0.5 s; the last frame of all is far behind the return.
    let before = run(100);
    assert_eq!(before.sent[0].faults, [Fault::Link, Fault::Late].into());
    assert_eq!(before.sent[0].first, NonZeroU64::new(101));
    let frames = before.host.clone().port("tx1").wire.frames;
    let after = run(frames - 1);
    assert_eq!(after.sent[0].faults, [Fault::Link, Fault::Late].into());
    for done in [before, after] {
        assert!(done.sent[1].faults.is_empty());
    }
}

/// The next frame but one that is handed over to `tx1` is dropped by the driver.
fn drop_one(host: &mut SimHost) {
    let wire = &mut host.port("tx1").wire;
    wire.drops.push(wire.frames + 1);
}

/// A frame that the driver drops without a word 1 s before the cut, or 1 s after the return, or both.
#[test]
fn a_frame_dropped_beside_a_cut_is_counted() {
    for at in times() {
        for (before, after) in [(true, false), (false, true), (true, true)] {
            let when = format!("{at:?}, {before}, {after}");
            let back = at + 1_000 * MS;
            let rig = Rig::new(both(COUNT, EVERY), 20 * MS);
            let mut rig = cut(rig, at, false).at(back, |host| host.join_at_once("tx1"));
            // Each is handed over 0.4 s before its time.
            if before {
                rig = rig.at(at.checked_sub(1_400 * MS).unwrap(), drop_one);
            }
            if after {
                rig = rig.at(back + 1_000 * MS, drop_one);
            }
            let done = rig.run();
            let faults = [Fault::Link, Fault::Count].into();
            assert_eq!(done.sent[0].faults, faults, "{when}: {:?}", done.lines());
            assert_eq!(done.lines()[1], "B 1400 of 1400", "{when}");
            assert!(done.troubles[0].contains("network A"), "{when}");
        }
    }
}

/// Frames that ran out of time at the cut are told as the cut, so the words for people are those of what was wrong
/// beside it: a frame that the driver drops 1 s after the return.
#[test]
fn the_words_are_of_the_fault_that_is_told() {
    let at = BEGIN + 200 * MS;
    let back = at + 1_000 * MS;
    let a = || file(Net::A, (0..60_000).map(|n| n * 50));
    let run = |drops: bool| {
        let mut rig = Rig::new(vec![a(), file(Net::B, [0, 500_000])], 20 * MS);
        // The look that finds the loss comes later than the lead of the first refused frames.
        rig.looks_stall = Some((at.checked_sub(LOOK_EVERY).unwrap(), 60 * MS));
        rig = cut(rig, at, false).at(back, |host| host.join_at_once("tx1"));
        if drops {
            rig = rig.at(back + 1_000 * MS, drop_one);
        }
        rig.run()
    };
    let alone = run(false);
    assert_eq!(alone.sent[0].faults, [Fault::Link].into());
    assert!(alone.troubles[0].starts_with("network A: frame "));
    let both = run(true);
    assert_eq!(both.sent[0].faults, [Fault::Link, Fault::Count].into());
    let words = "network A: the card has counted ";
    assert!(both.troubles[0].starts_with(words), "{:?}", both.troubles);
}

/// Until the look at the links finds the cut, the frames are refused, and with a frame every 35 us, of which the ring
/// holds 66 ms, the time of some comes before that. They belong to the cut.
#[test]
fn a_frame_that_is_refused_at_a_cut_is_no_other_fault() {
    let mut refused = 0;
    for n in 0..10 {
        let at = BEGIN + 200 * MS + n * 10 * MS;
        let a = (0..14_000).map(|n| n * 35);
        let files = vec![file(Net::A, a), file(Net::B, [0, 500_000])];
        let done = cut(Rig::new(files, 20 * MS), at, false).run();
        assert_link_alone(&done, false, &format!("{at:?}"));
        refused += done.troubles.len();
    }
    assert!((1..10).contains(&refused), "{refused}");
}

/// The look with the number `look` finds the link of `port` gone.
fn lose(host: &mut SimHost, port: &mut PortState, look: u64) {
    let at_ns = host.raw_ns();
    port.line = None;
    port.parts.last_mut().unwrap().loss = Some(Loss { look, at_ns });
    port.faults = [Fault::Link].into();
}

/// The frames that are nearer than the lead at the return are left out, the next one is not.
#[test]
fn a_frame_due_sooner_than_the_lead_after_the_return_is_left_out() {
    // The return is 1080 ms after the time 0.
    let times = [0, 1_085_000, 1_479_999, 1_480_000, 1_500_000];
    let mut host = SimHost::new();
    host.port("tx1").set_for_sending();
    let mut look = Look::default();
    look.state.ports = vec![port_state(&mut host, "tx1")];
    let mut sending = Sending::prepare(vec![file(Net::A, times)], &mut host).unwrap();
    sending.begin(&look.state);
    assert!(sending.turn(&look, &mut host).is_some());
    look.state.looks = 1;
    lose(&mut host, &mut look.state.ports[0], 1);
    host.wait(BEGIN + 1_000 * MS);
    assert!(sending.turn(&look, &mut host).is_some());
    host.wait(80 * MS);
    look.state.looks = 2;
    let back = port_state(&mut host, "tx1");
    look.state.ports[0].line = back.line;
    look.state.ports[0].parts.extend(back.parts);
    sending.turn(&look, &mut host).unwrap();
    let fates = &sending.ports[0].fates;
    let expected = [
        Fate::Handed,
        Fate::LeftOut,
        Fate::LeftOut,
        Fate::Handed,
        Fate::Open,
    ];
    assert_eq!(fates[..], expected);
    let before_ns = host.port("tx1").wire.handed[1].1;
    assert!((before_ns - LEAD_NS).abs() < 10, "{before_ns}");
}

/// The cut is over at the look that finds it, so that only the number of the cuts tells it.
#[test]
fn a_cut_that_is_over_before_it_is_seen() {
    let mut host = SimHost::new();
    host.port("tx1").set_for_sending();
    let files = vec![file(Net::A, [0, 1_000, 500_000])];
    let mut look = Look::default();
    look.state.ports = vec![port_state(&mut host, "tx1")];
    let mut sending = Sending::prepare(files, &mut host).unwrap();
    sending.begin(&look.state);
    let mut wait = Duration::ZERO;
    while host.port("tx1").wire.handed.len() < 2 {
        host.wait(wait);
        wait = sending.turn(&look, &mut host).unwrap();
        if host.port("tx1").wire.handed.len() == 1 {
            // Refused as there is no link, and the first frame is lost in the ring.
            host.cut("tx1");
            host.wait(TOLD_AFTER / 2);
            host.port("tx1").wire.refuses = vec![1];
        }
    }
    host.join_at_once("tx1");
    lose(&mut host, &mut look.state.ports[0], 1);
    let back = port_state(&mut host, "tx1");
    look.state.ports[0].line = back.line;
    look.state.ports[0].parts.extend(back.parts);
    while let Some(wait) = sending.turn(&look, &mut host) {
        host.wait(wait);
        // More looks than there are, so that whatever is not excused is judged.
        look.state.looks += 1;
        let looks = look.state.looks;
        count(&mut host, "tx1", &mut look.state.ports[0], looks);
    }
    let sent = &sending.into_sent()[0];
    assert_eq!((sent.sent, &sent.faults), (Some(1), &[Fault::Link].into()));
    assert_eq!(sent.first, NonZeroU64::new(2));
}

/// The sending thread was held up and hears of a loss only then: a frame that was lost before is told as that when
/// two looks lie between.
#[test]
fn a_loss_that_is_heard_of_late() {
    for (look_of_loss, is_late) in [(2, false), (3, true)] {
        let mut host = SimHost::new();
        host.port("tx1").set_for_sending();
        host.port("tx1").wire.refuses = vec![0];
        let mut look = Look::default();
        look.state.ports = vec![port_state(&mut host, "tx1")];
        let files = vec![file(Net::A, [0, 3_000_000])];
        let mut sending = Sending::prepare(files, &mut host).unwrap();
        sending.begin(&look.state);
        for _ in 0..1_000 {
            let wait = sending.turn(&look, &mut host).unwrap();
            host.wait(wait);
            if sending.ports[0].next == 1 {
                break;
            }
        }
        assert_eq!(sending.ports[0].fates, [Fate::Lost, Fate::Open]);
        look.state.looks = look_of_loss;
        lose(&mut host, &mut look.state.ports[0], look_of_loss);
        sending.turn(&look, &mut host).unwrap();
        let faults = &sending.ports[0].faults;
        assert_eq!(faults.contains(&Fault::Late), is_late, "{look_of_loss}");
    }
}
