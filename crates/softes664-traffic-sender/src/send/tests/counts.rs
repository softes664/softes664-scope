// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! What the card has counted at each look, held against the frames that were handed over: what is told as `count`,
//! what is not, and when.

use super::*;
use crate::sim::Unread;

/// The time from the first turn to a look, when that is 20 ms after the one before.
const LOOK: Duration = Duration::from_millis(80);

/// The count of `tx1` cannot be read.
fn unread(host: &mut SimHost) {
    host.port("tx1").unread = Some(Unread::Count);
}

/// Another program has its card send a frame.
fn send_another(host: &mut SimHost) {
    host.port("tx1").wire.counted += 1;
}

/// The driver tells of the loss 15 ms later. Until then the link is there and the count too low.
#[test]
fn a_look_before_the_driver_sees_the_loss_accuses_nobody() {
    let look = LOOK + 1_500 * MS;
    for before in [3 * MS, 8 * MS, 14 * MS] {
        // At its end as well: the last frame does not leave any more.
        for count in [3_000, 1_179] {
            let rig = Rig::new(both(count, 1_000), 20 * MS);
            let at = look.checked_sub(before).unwrap();
            let done = rig.at(at, |host| host.cut("tx1")).run();
            let when = format!("{before:?}, {count}: {:?}", done.lines());
            assert_eq!(done.sent[0].faults, [Fault::Link].into(), "{when}");
            assert_eq!(done.troubles, [""; 0], "{when}");
            assert!(done.sent[1].faults.is_empty(), "{when}");
            // That look counts all that has left.
            let out = done.out("tx1").len() as u64;
            assert_eq!(done.sent[0].sent, Some(out), "{when}");
        }
    }
}

/// A frame that the driver drops, with none so near to the look that it may not be counted yet, is told, as soon as
/// two looks have found no loss: also when the link is lost after that, but not when it is lost before.
#[test]
fn a_wrong_count_is_told_after_two_looks_without_a_loss() {
    // The first look that lacks the frame, and those that follow.
    let look = LOOK + 1_500 * MS;
    for (looks, is_told) in [(1, false), (2, false), (3, true)] {
        let mut rig = Rig::new(both(600, 5_000), 20 * MS);
        rig.host.port("tx1").wire.drops = vec![230];
        // Found at the look so many behind that one.
        let at = look + (2 * looks - 1) * LOOK_EVERY / 2;
        let done = rig.at(at, |host| host.cut("tx1")).run();
        let is_count = done.sent[0].faults.contains(&Fault::Count);
        assert_eq!(is_count, is_told, "{looks}: {:?}", done.lines());
        assert!(done.sent[0].faults.contains(&Fault::Link));
        assert_eq!(done.troubles.len(), usize::from(is_told));
    }
}

/// The last count does not agree: two looks more, and it is told.
#[test]
fn a_last_count_that_does_not_agree() {
    let mut rig = Rig::new(both(50, 1_000), 20 * MS);
    rig.host.port("tx2").wire.drops = vec![49];
    let done = rig.run();
    assert_eq!(done.lines(), ["A 50 of 50", "B 49 of 50 count"]);
    let trouble = "network B: the card has counted 49 frames, not 50";
    assert_eq!(done.troubles, [trouble]);
    let over = LOOK + 600 * MS;
    assert!(
        (over..over + 2 * REST).contains(&done.passed),
        "{:?}",
        done.passed
    );
}

/// The thread of the looks is held up behind the last frames.
#[test]
fn the_last_look_comes_late_or_never() {
    for (late, line, clock) in [
        (850 * MS, "50 of 50", ""),
        (1_500 * MS, "50 of 50", " clock"),
        (Duration::from_hours(1), "unknown of 50 count", ",clock"),
    ] {
        let mut rig = Rig::new(both(50, 1_000), 20 * MS);
        rig.looks_stall = Some((BEGIN, late));
        // The last one before is at 480 ms, behind the last frame.
        rig.files[0].traffic.frames[49].t_ns = 90_000_000;
        rig.files[1].traffic.frames[49].t_ns = 90_000_000;
        let done = rig.run();
        let lines = ["A", "B"].map(|net| format!("{net} {line}{clock}"));
        assert_eq!(done.lines(), lines, "{late:?}");
        assert!(done.passed < BEGIN + 2_150 * MS, "{:?}", done.passed);
    }
}

/// Only what was sent within 0.5 s of the loss may be unknown.
#[test]
fn no_good_look_for_half_a_second_before_a_loss() {
    let at = LOOK + 2_050 * MS;
    let faults = |rig: Rig| {
        let done = rig.at(at, |host| host.cut("tx1")).run();
        let words: Vec<_> = done.sent[0].faults.iter().map(Fault::to_string).collect();
        assert!(
            done.sent[1]
                .faults
                .iter()
                .all(|fault| *fault == Fault::Clock)
        );
        assert!(done.sent[0].sent.is_some() && done.sent[0].first.is_some());
        words.join(",")
    };
    let rig = || Rig::new(both(4_000, 1_000), 20 * MS);
    // The loss is found 50 ms after it.
    for (ms, words) in [(600, "link,count"), (400, "link")] {
        let from = at.checked_sub(ms * MS).unwrap();
        assert_eq!(faults(rig().at(from, unread)), words, "{ms}");
    }
    let mut stalled = rig();
    stalled.looks_stall = Some((at.checked_sub(460 * MS).unwrap(), 500 * MS));
    assert_eq!(faults(stalled), "link,count");
}

/// The port goes on once the count can be read, as nobody could judge what it sends before that.
#[test]
fn a_count_that_cannot_be_read_when_the_link_is_back() {
    let at = LOOK + 1_550 * MS;
    let rig = Rig::new(both(5_000, 1_000), 20 * MS)
        .at(at, |host| host.cut("tx1"))
        .at(at + 300 * MS, unread)
        .at(at + 1_000 * MS, |host| host.join_at_once("tx1"))
        .at(at + 2_000 * MS, |host| host.port("tx1").unread = None);
    let done = rig.run();
    assert_eq!(done.sent[0].faults, [Fault::Link].into());
    let again = done.sent[0].again.unwrap().get();
    let first = BEGIN + Duration::from_millis(again - 1);
    let after = first.checked_sub(at + 2_000 * MS).unwrap();
    assert!((400 * MS..520 * MS).contains(&after), "{after:?}");
}

/// Handed over just before its time or 10 ms after it, as the last one or before others. It leaves when the card gets
/// it, and is counted.
#[test]
fn a_frame_told_as_late_that_leaves_late() {
    for times in [vec![0], vec![0, 100, 500_000]] {
        for after in (0..100).step_by(7) {
            for held in [399_500, 410_000] {
                let files = vec![file(Net::A, times.clone()), file(Net::B, [0])];
                let mut rig = Rig::new(files, after * MS);
                rig.most_off_ns = 10_100_000;
                rig.least_ns = LEAD_NS - i64::try_from(held).unwrap() * 1_000 - 2_000;
                rig.host.held_up = Some(HeldUp {
                    port: "tx1",
                    place: 0,
                    before: Duration::from_micros(held),
                    behind: Duration::ZERO,
                });
                let done = rig.run();
                let faults = &done.sent[0].faults;
                assert_eq!(*faults, [Fault::Late].into(), "{after}: {:?}", done.lines());
                let is_lost = |place| !done.out("tx1").contains(&place);
                let lost = (0..u32::try_from(times.len()).unwrap()).filter(|p| is_lost(*p));
                let sent = times.len() as u64 - lost.count() as u64;
                assert_eq!(done.sent[0].sent, Some(sent));
            }
        }
    }
}

/// Nor does one that is late count as sent when the driver drops it.
#[test]
fn a_frame_told_as_late_that_is_dropped() {
    let mut rig = Rig::new(vec![file(Net::A, [0]), file(Net::B, [0])], 20 * MS);
    rig.host.port("tx1").wire.drops = vec![0];
    rig.host.held_up = Some(HeldUp {
        port: "tx1",
        place: 0,
        before: Duration::from_micros(399_500),
        behind: Duration::ZERO,
    });
    let done = rig.run();
    assert_eq!(done.sent[0].sent, Some(0));
    assert_eq!(done.sent[0].faults, [Fault::Late, Fault::Count].into());
}

/// Rows of 64 of the shortest frames and single ones of the longest, whatever part of them lies at a look.
#[test]
fn a_row_right_at_a_look() {
    let row = |us: u64| (0..40_u64).flat_map(move |n| (0..64).map(move |k| n * 128_000 + k * us));
    let long = || (0..1_500).map(|n| n * 2_300);
    for after in 0..10 {
        for (speed, times, length) in [
            (100, row(7).collect::<Vec<_>>(), 60),
            (10, row(70).collect(), 60),
            (10, long().collect(), 1_514),
        ] {
            let mut files = vec![file(Net::A, times.clone()), file(Net::B, times)];
            for frame in files.iter_mut().flat_map(|file| &mut file.traffic.frames) {
                frame.bytes.resize(length, 0);
            }
            let whole = files[0].traffic.frames.len();
            let mut rig = Rig::new(files, after * Duration::from_micros(470));
            for port in ["tx1", "tx2"] {
                rig.host.port(port).fix_speed(speed);
            }
            let done = rig.run();
            let lines = ["A", "B"].map(|net| format!("{net} {whole} of {whole}"));
            assert_eq!(done.lines(), lines, "{after}, {speed}: {:?}", done.troubles);
        }
    }
}

/// The restart of another card holds the lock that a read of the count waits for.
#[test]
fn a_read_that_is_held_up_accuses_nobody() {
    for count_waits in [[48 * MS, Duration::ZERO], [Duration::ZERO, 48 * MS]] {
        let mut rig = Rig::new(both(3_000, 1_000), 20 * MS);
        rig.host.count_waits = count_waits;
        let done = rig.run();
        assert_eq!(done.lines(), ["A 3000 of 3000", "B 3000 of 3000"]);
        assert_eq!(done.troubles, [""; 0]);
    }
}

/// At any time, also beside a cut. No frame of the sending leaves right at a look, which could hide it there.
#[test]
fn a_foreign_frame_that_gets_out_is_told() {
    for cut in [false, true] {
        for ms in [100, 500, 1_000, 3_500, 4_400] {
            let mut rig = Rig::new(both(5_000, 1_000), Duration::from_micros(20_500));
            if cut {
                rig = rig
                    .at(BEGIN + 1_500 * MS, |host| host.cut("tx1"))
                    .at(BEGIN + 2_000 * MS, |host| host.join_at_once("tx1"));
            }
            let done = rig.at(BEGIN + ms * MS, send_another).run();
            let link = cut.then_some(Fault::Link);
            let faults: BTreeSet<_> = link.into_iter().chain([Fault::Count]).collect();
            assert_eq!(done.sent[0].faults, faults, "{ms}: {:?}", done.lines());
            assert!(done.sent[1].faults.is_empty());
        }
    }
}

/// What a network has sent is settled behind its own last frame: a cut after that takes nothing from it.
#[test]
fn a_cut_behind_the_last_count_of_a_network() {
    let files = vec![file(Net::A, [0]), file(Net::B, [0, 2_000_000])];
    let rig = Rig::new(files, 20 * MS).at(BEGIN + 1_000 * MS, |host| host.cut("tx1"));
    assert_eq!(rig.run().lines(), ["A 1 of 1 link", "B 2 of 2"]);
}

/// The last frames went out by a clock that is not known to be right until it was read after them.
#[test]
fn the_last_look_reads_the_clock_as_well() {
    let last = BEGIN + 49 * MS;
    for (back, over, line) in [
        (Some(300 * MS), LOOK + 700 * MS, "A 50 of 50"),
        // The clock itself tells it then.
        (None, last + 2_000 * MS, "A 50 of 50 clock"),
    ] {
        let mut rig = Rig::new(both(50, 1_000), 20 * MS).at(BEGIN, |host| {
            host.port("tx1").unread = Some(Unread::Clock);
        });
        if let Some(back) = back {
            rig = rig.at(BEGIN + back, |host| host.port("tx1").unread = None);
        }
        let done = rig.run();
        assert_eq!(done.lines(), [line, "B 50 of 50"]);
        let is_over = over..over + 2 * REST;
        assert!(is_over.contains(&done.passed), "{line}: {:?}", done.passed);
    }
}

/// The look that counts the last frames has no reading of the clock. The next one has, or it does not come: nobody
/// knows then by which clock they went out.
#[test]
fn the_look_that_counts_the_last_frames_lacks_the_clock() {
    let look = LOOK + 400 * MS;
    for (is_unread, next, a, over) in [
        (false, Duration::ZERO, "A 50 of 50", look),
        (true, Duration::ZERO, "A 50 of 50", look + LOOK_EVERY),
        (
            true,
            Duration::from_hours(1),
            "A 50 of 50 clock",
            BEGIN + 2_049 * MS,
        ),
    ] {
        let mut rig = Rig::new(both(50, 1_000), 20 * MS);
        rig.looks_stall = Some((look, next));
        if is_unread {
            let unread = |host: &mut SimHost| host.port("tx1").unread = Some(Unread::Clock);
            rig = rig
                .at(look.checked_sub(10 * MS).unwrap(), unread)
                .at(look + 10 * MS, |host| host.port("tx1").unread = None);
        }
        let done = rig.run();
        assert_eq!(done.lines(), [a, "B 50 of 50"], "{next:?}");
        assert_eq!(done.troubles.len(), usize::from(a.ends_with("clock")));
        let is_over = over..over + 2 * REST;
        assert!(is_over.contains(&done.passed), "{a}: {:?}", done.passed);
    }
}

/// The thread that looks has failed: nothing more is handed over, and nobody waits for a look.
#[test]
fn nobody_looks_any_more() {
    let mut host = SimHost::new();
    host.port("tx1").set_for_sending();
    let mut look = Look::default();
    look.state.ports = vec![port_state(&mut host, "tx1")];
    let files = vec![file(Net::A, [0, 1_000_000])];
    let mut sending = Sending::prepare(files, &mut host).unwrap();
    sending.begin(&look.state);
    let wait = sending.turn(&look, &mut host).unwrap();
    host.wait(wait);
    look.state.end_now = true;
    look.state.ports[0].line = None;
    look.state.ports[0].faults = [Fault::Clock].into();
    assert!(sending.turn(&look, &mut host).is_none());
    let sent = &sending.into_sent()[0];
    assert_eq!((sent.sent, sent.first), (None, NonZeroU64::new(2)));
    assert_eq!(sent.faults, [Fault::Count, Fault::Clock].into());
}
