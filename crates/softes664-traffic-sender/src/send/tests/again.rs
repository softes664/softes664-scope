// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The first frame after a cut, `again`: told when one cut has left out one gap of the file and nothing else was
//! wrong with a frame, and only then.

use super::*;
use crate::sim::Unread;

/// Frames for 7 s, one every 5 ms.
const COUNT: u64 = 1_400;
const EVERY: u64 = 5_000;
/// The cut, and the return of the link.
const CUT: Duration = Duration::from_millis(1_930);
const BACK: Duration = Duration::from_millis(2_930);

/// `tx1` is cut at `at` and has its link again at `back`.
fn cut(rig: Rig, at: Duration, back: Duration) -> Rig {
    rig.at(at, |host| host.cut("tx1"))
        .at(back, |host| host.join_at_once("tx1"))
}

/// Both files with one cut.
fn one_cut() -> Rig {
    cut(Rig::new(both(COUNT, EVERY), 20 * MS), CUT, BACK)
}

/// `first` and `again` of A; B is always right.
#[track_caller]
fn told(done: &Done) -> [Option<u64>; 2] {
    let [a, b] = &done.sent[..] else { panic!() };
    assert_eq!((b.first, b.again), (None, None));
    [a.first, a.again].map(|number| number.map(NonZeroU64::get))
}

/// The frames from the one up to the other are missing, and those from `again` on are all there.
#[test]
fn one_cut_tells_both_ends_of_its_gap() {
    for n in 0..20 {
        let at = CUT + n * 53 * MS;
        let rig = Rig::new(both(COUNT, EVERY), 20 * MS);
        let done = cut(rig, at, at + 1_000 * MS).run();
        let [Some(first), Some(again)] = told(&done) else {
            panic!("{at:?}: {:?}", done.lines())
        };
        assert_eq!(done.sent[0].faults, [Fault::Link].into());
        let out = done.out("tx1");
        let is_out = |number: u64| out.contains(&u32::try_from(number - 1).unwrap());
        assert!(!(first..again).any(is_out), "{at:?}");
        assert!((again..=COUNT).all(is_out), "{at:?}");
        // At 200 frames in a second: the cut, the way back and the lead of the last frames before it.
        assert!((180..=400).contains(&(again - first)), "{first}, {again}");
    }
}

/// Neither depends on a count that can be read.
#[test]
fn both_are_there_without_a_count() {
    let unread = |host: &mut SimHost| host.port("tx1").unread = Some(Unread::Count);
    let done = one_cut().at(BACK + 1_000 * MS, unread).run();
    assert_eq!(done.sent[0].sent, None);
    assert_eq!(done.sent[0].faults, [Fault::Link, Fault::Count].into());
    let [Some(first), Some(again)] = told(&done) else {
        panic!("{:?}", done.lines())
    };
    assert!(first < again);
}

/// With a gap each, and with the second one behind the last frame that was handed over, which leaves out none but
/// empties the card.
#[test]
fn two_cuts_tell_the_first_alone() {
    for at in [4_500 * MS, BEGIN + 6_900 * MS] {
        let done = cut(one_cut(), at, at + 1_000 * MS).run();
        assert_eq!(done.sent[0].faults, [Fault::Link].into());
        let [first, again] = told(&done);
        assert!(first.is_some() && again.is_none(), "{:?}", done.lines());
    }
}

#[test]
fn a_cut_to_the_end_tells_the_first_alone() {
    let rig = Rig::new(both(COUNT, EVERY), 20 * MS);
    let done = rig.at(CUT, |host| host.cut("tx1")).run();
    let [first, again] = told(&done);
    assert!(first.is_some() && again.is_none(), "{:?}", done.lines());
}

/// Refused until its time, long before the cut and long after it.
#[test]
fn a_lost_frame_beside_the_cut() {
    for at in [BEGIN + 200 * MS, BACK + 1_500 * MS] {
        let refuse_one = |host: &mut SimHost| {
            let wire = &mut host.port("tx1").wire;
            wire.refuses.push(wire.frames + 1);
        };
        let done = one_cut().at(at, refuse_one).run();
        assert_eq!(done.sent[0].faults, [Fault::Link, Fault::Late].into());
        let [first, again] = told(&done);
        assert!(first.is_some() && again.is_none(), "{:?}", done.lines());
    }
}

/// The thread is held up in the call that hands a frame over, up to 0.5 ms before its time, and the link is lost
/// right then: the cut has not held it up.
#[test]
fn a_frame_too_late_right_before_the_cut() {
    let place = 300;
    // It is due 0.4 s before its time.
    let handed = Duration::from_millis(5 * place);
    let a = file(Net::A, (0..COUNT).map(|n| n * EVERY));
    let files = vec![a, file(Net::B, [0, 5_000_000])];
    let mut rig = cut(Rig::new(files, 20 * MS), handed + 390 * MS, BACK);
    rig.host.held_up = Some(HeldUp {
        port: "tx1",
        place: usize::try_from(place).unwrap(),
        before: Duration::ZERO,
        behind: Duration::from_micros(399_500),
    });
    // The simulated card goes by one rate through all of that time.
    rig.most_off_ns = 15_000;
    let done = rig.run();
    assert_eq!(done.sent[0].faults, [Fault::Link, Fault::Late].into());
    assert!(
        done.troubles[0].contains("frame 301"),
        "{:?}",
        done.troubles
    );
    assert_eq!(told(&done), [Some(place + 1), None]);
}

/// `done` tells `link` alone and one gap of A: nothing of it went out, everything behind it did.
#[track_caller]
fn assert_one_gap(done: &Done, when: &str) -> [u64; 2] {
    let when = format!("{when}: {:?}, {:?}", done.lines(), done.troubles);
    assert_eq!(done.sent[0].faults, [Fault::Link].into(), "{when}");
    let [Some(first), Some(again)] = told(done) else {
        panic!("{when}")
    };
    let out = done.out("tx1");
    let behind = out.partition_point(|place| u64::from(*place) + 1 < first);
    let all_behind: Vec<_> = (again..=done.sent[0].frames).collect();
    let numbers = out[behind..].iter().map(|place| u64::from(*place) + 1);
    assert_eq!(numbers.collect::<Vec<_>>(), all_behind, "{when}");
    [first, again]
}

/// The look behind the one at 1.88 s comes `late`; A, with frames at `times`, is cut `after` that one for 2 s.
fn cut_at_a_late_look(
    times: impl IntoIterator<Item = u64>,
    after: Duration,
    late: Duration,
) -> Done {
    let look = 1_880 * MS;
    let b = file(Net::B, (0..COUNT).map(|n| n * EVERY));
    let mut rig = Rig::new(vec![file(Net::A, times), b], 20 * MS);
    rig.looks_stall = Some((1_850 * MS, late));
    cut(rig, look + after, look + after + 2_000 * MS).run()
}

/// The look that finds the loss comes later than the lead of the frames: the first ones that were refused have run
/// out of time by then. They belong to the gap.
#[test]
fn frames_that_run_out_of_time_until_a_late_look() {
    for n in 1..12 {
        let after = n * 5 * MS;
        let done = cut_at_a_late_look((0..COUNT).map(|n| n * EVERY), after, 380 * MS);
        assert_eq!(done.troubles.len(), 1, "{after:?}");
        assert_one_gap(&done, &format!("{after:?}"));
    }
}

/// With 1900 frames in 0.095 s, or in 0.067 s, some run out of time until a look that is in time or a little late.
#[test]
fn frames_that_run_out_of_time_in_dense_traffic() {
    for every in [50, 35] {
        for late in [0, 60] {
            let mut lost = 0;
            for n in 0..10 {
                let at = BEGIN + 200 * MS + n * 10 * MS;
                let a = (0..2_100_000 / every).map(|n| n * every);
                let files = vec![file(Net::A, a), file(Net::B, [0, 500_000])];
                let mut rig = Rig::new(files, 20 * MS);
                rig.looks_stall = Some((at.saturating_sub(LOOK_EVERY), late * MS));
                let done = cut(rig, at, at + 500 * MS).run();
                assert_one_gap(&done, &format!("{every}, {late}, {at:?}"));
                lost += done.troubles.len();
            }
            assert!(lost > 0, "{every}, {late}");
        }
    }
}

/// The file has a pause behind the frames that have run out of time, so no other one is left out.
#[test]
fn a_gap_of_frames_that_ran_out_of_time_alone() {
    // The last one before the pause is due at 2.34 s, the look comes at 2.36 s.
    let before = 1_940_000 / EVERY + 1;
    let times = (0..before + 200).map(|n| n * EVERY + if n < before { 0 } else { 2_500_000 });
    let done = cut_at_a_late_look(times, 5 * MS, 380 * MS);
    assert_eq!(done.troubles.len(), 1);
    let [first, again] = assert_one_gap(&done, "a pause");
    assert_eq!(again, before + 1);
    assert!((3..=10).contains(&(again - first)), "{first}, {again}");
}

/// The count is told as well when no look was made for more than 0.5 s.
#[test]
fn frames_that_run_out_of_time_beside_a_count_that_is_told() {
    let done = cut_at_a_late_look((0..COUNT).map(|n| n * EVERY), 5 * MS, 500 * MS);
    assert_eq!(done.sent[0].faults, [Fault::Link, Fault::Count].into());
    let [first, again] = told(&done);
    assert!(first.is_some() && again.is_none(), "{:?}", done.lines());
}

/// The thread was held up until some frames had run out of time, and finds the link gone before a look does. The
/// first of them would have left before the cut.
#[test]
fn frames_lost_in_a_hold_up_right_before_the_cut() {
    let a = file(Net::A, (0..COUNT).map(|n| n * EVERY));
    // None of B is due then.
    let files = vec![a, file(Net::B, [0, 6_000_000])];
    let mut rig = Rig::new(files, 20 * MS);
    rig.stall = Some((1_900 * MS, 460 * MS));
    let done = cut(rig, 2_340 * MS, 3_340 * MS).run();
    assert!(done.troubles[0].contains("its time had come"));
    assert_eq!(done.sent[0].faults, [Fault::Link, Fault::Late].into());
    // It is due at 2.3 s or a little later.
    let [first, again] = told(&done);
    assert!((380..=384).contains(&first.unwrap()), "{first:?}");
    assert_eq!(again, None, "{:?}", done.lines());
}

/// The thread is held up in dense traffic, until some frames have run out of time that it has not tried, and the link
/// is lost after that. It wakes before a look finds that, or behind it. That a frame was refused for a moment before
/// it all makes no difference.
#[test]
fn frames_lost_in_a_hold_up_behind_a_refused_one() {
    // The next look but one is at 0.88 s. A frame is handed over 95 ms before its time.
    let from = BEGIN + 300 * MS;
    for (stall, cut_at) in [(150, 140), (200, 130)] {
        for is_refused in [true, false] {
            let a = file(Net::A, (0..42_000).map(|n| n * 50));
            let mut rig = Rig::new(vec![a, file(Net::B, [0, 2_500_000])], 20 * MS);
            rig.stall = Some((from + 2 * MS, stall * MS));
            if is_refused {
                rig = rig
                    .at(from, |host| {
                        let wire = &mut host.port("tx1").wire;
                        wire.refuses.push(wire.frames);
                    })
                    .at(from + 10 * MS, |host| {
                        host.port("tx1").wire.refuses.clear();
                    });
            }
            let done = cut(rig, from + cut_at * MS, from + 1_000 * MS).run();
            let when = format!("{stall}, {is_refused}: {:?}", done.lines());
            let faults = [Fault::Link, Fault::Late].into();
            assert_eq!(done.sent[0].faults, faults, "{when}");
            assert_eq!(told(&done)[1], None, "{when}");
            let words = &done.troubles[0];
            assert!(words.contains("its time had come"), "{when}: {words}");
        }
    }
}

/// The thread is held up from the cut on for longer than the lead: the loss was found before the time of the first
/// frame that is left out.
#[test]
fn a_hold_up_behind_the_cut() {
    let a = file(Net::A, (0..COUNT).map(|n| n * EVERY));
    // None of B is due then.
    let mut rig = Rig::new(vec![a, file(Net::B, [0, 6_000_000])], 20 * MS);
    rig.stall = Some((CUT + 5 * MS, 500 * MS));
    let done = cut(rig, CUT, BACK).run();
    assert_eq!(done.troubles, [""; 0]);
    assert_one_gap(&done, "held up behind the cut");
}

/// Refused until its time in dense traffic, and the port takes the next ones before the cut: it was not that.
#[test]
fn a_lost_frame_with_others_taken_before_the_cut() {
    let from = BEGIN + 300 * MS;
    let a = file(Net::A, (0..42_000).map(|n| n * 50));
    let rig = Rig::new(vec![a, file(Net::B, [0, 2_500_000])], 20 * MS).at(from, |host| {
        let wire = &mut host.port("tx1").wire;
        wire.refuses.push(wire.frames);
    });
    // The loss is found at the second look after the first refusal.
    let done = cut(rig, from + 130 * MS, from + 1_000 * MS).run();
    let faults = [Fault::Link, Fault::Late].into();
    assert_eq!(done.sent[0].faults, faults, "{:?}", done.lines());
    assert_eq!(told(&done)[1], None);
}

/// The system refuses a frame for 0.37 s while the link is there, and the cut comes just before the frame's time.
#[test]
fn a_frame_refused_long_before_the_cut() {
    let from = BEGIN + 1_000 * MS;
    let refuse_one = |host: &mut SimHost| {
        let wire = &mut host.port("tx1").wire;
        wire.refuses.push(wire.frames);
    };
    let rig = Rig::new(both(COUNT, EVERY), 20 * MS).at(from, refuse_one);
    let done = cut(rig, from + 370 * MS, from + 1_370 * MS).run();
    assert_eq!(done.troubles.len(), 1);
    assert_eq!(done.sent[0].faults, [Fault::Link, Fault::Late].into());
    let [first, again] = told(&done);
    assert!(first.is_some() && again.is_none(), "{:?}", done.lines());
}

/// It was handed over all the same, some 50 ms before the cut: the gap is that of a cut alone.
#[test]
fn a_frame_refused_for_a_moment_before_the_cut() {
    let from = CUT.checked_sub(50 * MS).unwrap();
    let refuse_one = |host: &mut SimHost| {
        let wire = &mut host.port("tx1").wire;
        wire.refuses.push(wire.frames);
    };
    let take_it = |host: &mut SimHost| host.port("tx1").wire.refuses.clear();
    let done = one_cut()
        .at(from, refuse_one)
        .at(from + 8 * MS, take_it)
        .run();
    let alone = one_cut().run();
    assert!(done.tries("tx1") > alone.tries("tx1") + 2);
    assert_eq!(told(&done), told(&alone));
    assert_one_gap(&done, "refused for a moment");
}

/// Also when every frame of A was handed over before the stop, which is told on both networks.
#[test]
fn a_sending_that_was_stopped() {
    for count in [COUNT, 1_000] {
        let a = file(Net::A, (0..count).map(|n| n * EVERY));
        let b = file(Net::B, (0..COUNT).map(|n| n * EVERY));
        let mut rig = cut(Rig::new(vec![a, b], 20 * MS), CUT, BACK);
        rig.stop_at = Some(BEGIN + 5_500 * MS);
        let done = rig.run();
        let [a, b] = &done.sent[..] else { panic!() };
        assert_eq!(a.faults, [Fault::Link, Fault::Stopped].into());
        assert!(a.first.is_some() && a.again.is_none(), "{:?}", done.lines());
        assert!(b.first.is_some() && b.again.is_none());
    }
}

/// A frame that is refused at the stop was not late yet.
#[test]
fn a_stop_while_a_frame_is_refused() {
    let from = BEGIN + 1_000 * MS;
    let mut rig = Rig::new(both(COUNT, EVERY), 20 * MS).at(from, |host| {
        let wire = &mut host.port("tx1").wire;
        wire.refuses.push(wire.frames);
    });
    rig.stop_at = Some(from + 50 * MS);
    let done = rig.run();
    assert_eq!(done.sent[0].faults, [Fault::Stopped].into());
    assert_eq!(done.troubles, [""; 0]);
}

/// In a pause of the file, and without a cut.
#[test]
fn no_frame_left_out() {
    let a = file(Net::A, [0, 5_000, 6_000_000, 6_005_000]);
    let b = file(Net::B, (0..COUNT).map(|n| n * EVERY));
    let done = cut(Rig::new(vec![a, b], 20 * MS), CUT, BACK).run();
    assert_eq!(done.sent[0].faults, [Fault::Link].into());
    assert_eq!(told(&done), [None; 2]);
    let done = Rig::new(both(10, EVERY), 20 * MS).run();
    assert_eq!(told(&done), [None; 2]);
}
