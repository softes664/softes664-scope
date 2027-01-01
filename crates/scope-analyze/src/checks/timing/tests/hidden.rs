// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! A step that could hide a missing frame (109): single steps at the bounds, random captures
//! against the text, and captures of an End System with frames left out.
//!
//! The table of the single steps has a J of 500 000 ns. VL 17 is sent every ms from 0 on, VL 18 at
//! 2.5 ms, VL 19 at 3.5 and 67.5 ms: 131 entries in a period, the positions 0 to 5 at 0, 1, 2, 2.5,
//! 3 and 3.5 ms.

use std::ops::Range;

use scope_decode::table::{ACT_TX, Entry, NETWORK_A, PortDef, VlDef};

use super::super::hidden::{hiding_step, next_ns, previous_ns};
use super::*;
use crate::checks::placement::placed;
use crate::checks::testkit::{
    Random, T0_NS, decoded, frame, least_step_ns, marked_capture, rec, recs, run, sample,
    sample_most_jitter, set_clock, with_given, with_tx100,
};
use crate::checks::{Inputs, Placement};
use crate::result::reasons::Reasons;

/// The largest error of a stamp, ns, and of the rate of the clock of the stamps, ppb.
type Clock = (i64, i64);

/// The clock of the kit's stamps with a rate error of 10 ppb, which lets a time of the table shrink
/// to its 0.9999 exactly: (10^9 + 10^5) x 9999 = 10^4 x (10^9 - 10).
const CLOCK: Clock = (2000, 10);

/// A capture of `recs` by a clock of the errors `clock`, losses marked on some of them.
fn file_of(recs: &[Rec], marks: &[(usize, u32)], (acc_ns, t_ppb): Clock) -> Vec<u8> {
    let mut capture = marked_capture(recs, marks);
    set_clock(&mut capture, acc_ns, t_ppb);
    capture.bytes()
}

/// The record numbers of the step found in `inputs`.
fn found(inputs: &Inputs<'_>) -> Option<(u64, u64)> {
    hiding_step(inputs, &mut Reasons::default()).map(|step| (step.before_record, step.after_record))
}

/// The frames on the entries at `positions` of the table of the single steps, each on time but that
/// `steps` gives the time from the record before to the record of an index, ns, and the later
/// records keep their distance from it.
fn stepping(positions: Range<usize>, steps: &[(usize, i64)]) -> Vec<Rec> {
    let mut recs = recs(&run(&sample_most_jitter(), 3))[positions].to_vec();
    for &(record, step_ns) in steps {
        let late_ns = recs[record - 1].stamp_ns + step_ns - recs[record].stamp_ns;
        for rec in &mut recs[record..] {
            rec.stamp_ns += late_ns;
        }
    }
    recs
}

/// The step found in the capture of [`stepping`] by a clock of the errors `clock`.
fn judged(positions: Range<usize>, steps: &[(usize, i64)], clock: Clock) -> Option<(u64, u64)> {
    let opening = positions.start;
    let file = file_of(&stepping(positions, steps), &[], clock);
    with_given(&sample_most_jitter(), &file, (opening, &[]), found)
}

/// Verifies TOR-TXCAP-109: a step at each of the two bounds is found and one 1 ns shorter is not.
#[test]
fn tor_txcap_109_a_step_at_a_bound_is_found() {
    // (e' - e) x 0.9999 - 500 000 - 2 x 2000 ns.
    for (after, least_ns, bound) in [
        // VL 17 at 2 ms and VL 18: the entry of VL 17 at 1 ms.
        (3, 995_850, "that before frame i alone"),
        // VL 18 and VL 17 at 3 ms: the entry of VL 17 at 4 ms.
        (4, 995_850, "that after frame i + 1 alone"),
        // VL 17 at 1 and 2 ms: those at 0 and 3 ms.
        (2, 1_495_800, "both"),
    ] {
        let pair = Some((
            u64::try_from(after).unwrap(),
            u64::try_from(after + 1).unwrap(),
        ));
        assert_eq!(judged(0..8, &[(after, least_ns)], CLOCK), pair, "{bound}");
        assert_eq!(
            judged(0..8, &[(after, least_ns - 1)], CLOCK),
            None,
            "{bound}"
        );
    }
}

/// Verifies TOR-TXCAP-109: the bounds of a clock without an error, of the least accurate one and of
/// the example of the requirement.
#[test]
fn tor_txcap_109_the_error_of_the_clock_lowers_the_bound() {
    for (clock, near_ns, far_ns) in [
        // 1.5 and 2 x 10^6 x 10^9 / (10^9 + 10^5): 1 499 850.01 and 1 999 800.02.
        ((0, 0), 999_851, 1_499_801),
        ((2000, 0), 995_851, 1_495_801),
        // By 10^9 - 10^5: 1 499 700.03 and 1 999 600.04.
        ((0, 100_000), 999_701, 1_499_601),
        ((100_000, 100_000), 799_701, 1_299_601),
        // By 10^9 - 20 000: 1 499 820.01 and 1 999 760.02.
        ((0, 20_000), 999_821, 1_499_761),
    ] {
        for (after, least_ns) in [(3, near_ns), (4, near_ns), (2, far_ns)] {
            assert_ne!(
                judged(0..8, &[(after, least_ns)], clock),
                None,
                "{clock:?} {after}"
            );
            let shorter = judged(0..8, &[(after, least_ns - 1)], clock);
            assert_eq!(shorter, None, "{clock:?} {after}");
        }
    }
    // "J 500000 ns, acc 0, t 20000 ppb, a step of 1.5 ms at a BAG of 1 ms".
    assert_eq!(judged(0..8, &[(2, 1_500_000)], (0, 20_000)), Some((2, 3)));
}

/// Verifies TOR-TXCAP-109: the first and the last step of a capture are judged, and one over the
/// end of a period.
#[test]
fn tor_txcap_109_every_step_is_judged() {
    // The entries of VL 17 at 0, 1 and 2 ms, at 126, 127, 128 and 129 ms.
    for (positions, record) in [
        (0..3, 1),
        (0..3, 2),
        (129..133, 1),
        (129..133, 2),
        (130..133, 1),
    ] {
        let pair = Some((
            u64::try_from(record).unwrap(),
            u64::try_from(record + 1).unwrap(),
        ));
        let at = |step_ns| judged(positions.clone(), &[(record, step_ns)], CLOCK);
        assert_eq!(at(1_495_800), pair, "{positions:?} {record}");
        assert_eq!(at(1_495_799), None, "{positions:?} {record}");
    }
}

/// Verifies TOR-TXCAP-109: of several such steps the first is named, by record numbers, which count
/// the records that are no ES frames too.
#[test]
fn tor_txcap_109_the_first_step_is_named_by_its_records() {
    assert_eq!(
        judged(0..12, &[(4, 1_000_000), (3, 1_000_000)], CLOCK),
        Some((3, 4))
    );
    let mut recs = stepping(0..12, &[(4, 1_000_000), (8, 1_600_000)]);
    // The sender of another station, before the first ES frame and inside the step.
    for at in [4, 0] {
        let mut other = recs[at].clone();
        other.data[6] = 0;
        recs.insert(at, other);
    }
    let file = file_of(&recs, &[], CLOCK);
    let step = with_given(&sample_most_jitter(), &file, (0, &[]), found);
    assert_eq!(step, Some((5, 7)));
}

/// Verifies TOR-TXCAP-109: the step over a pause is not judged, those beside it are.
#[test]
fn tor_txcap_109_the_step_over_a_pause_is_not_judged() {
    let judged = |steps: &[(usize, i64)], marks: &[(usize, u32)], sizes: &[u64]| {
        let file = file_of(&stepping(0..12, steps), marks, CLOCK);
        with_given(&sample_most_jitter(), &file, (0, sizes), found)
    };
    let long = 1_600_000;
    assert_eq!(judged(&[(7, long)], &[], &[]), Some((7, 8)));
    // Losses, but no entry that went by.
    assert_eq!(judged(&[(7, long)], &[(7, 1)], &[0]), None);
    assert_eq!(judged(&[(7, long)], &[(7, 1), (9, 5)], &[0, 131]), None);
    assert_eq!(
        judged(&[(7, long), (8, long)], &[(7, 1)], &[0]),
        Some((8, 9))
    );
    assert_eq!(
        judged(&[(6, long), (7, long)], &[(7, 1)], &[0]),
        Some((6, 7))
    );
}

/// Verifies TOR-TXCAP-109: a capture of one frame has no step, one without an ES frame no line.
#[test]
fn tor_txcap_109_no_step_is_found_without_two_frames() {
    assert_eq!(judged(5..6, &[], CLOCK), None);
    let file = marked_file(&[], &[]);
    assert_eq!(testkit::with_placed(&sample(), &file, found), None);
}

#[test]
fn tor_txcap_109_the_bench_frames_have_no_such_step() {
    assert_eq!(with_tx100(found), None);
}

/// A step that cannot be judged, which no placement gives, is not passed over.
#[test]
fn a_frame_on_an_entry_out_of_the_table_is_not_passed_over() {
    let file = file_of(&stepping(0..5, &[]), &[], CLOCK);
    let step = with_given(&sample_most_jitter(), &file, (0, &[]), |i| {
        let mut inputs = i.clone();
        let Placement::Placed(pauses) = &mut inputs.placement else {
            panic!("no placement");
        };
        pauses.frames[2].entry.vl = 99;
        found(&inputs)
    });
    assert_eq!(step, Some((2, 3)));
}

/// A table of 1 to 3 transmit VLs of network A of BAGs of 1 to 128 ms, their first entries anywhere
/// in the BAG, with a J from 141 600 to 500 000 ns.
fn random_table(random: &mut Random) -> Table {
    let mut t = sample();
    let (vl, port) = (t.vls[0], t.ports[0]);
    t.speed_mbps = 10;
    loop {
        (t.vls, t.ports, t.entries) = (Vec::new(), Vec::new(), Vec::new());
        for record in 0..=u16::try_from(random.below(3)).unwrap() {
            // Seldom a BAG of 1 ms, which makes a period of 128 entries and more.
            let least = [0, 3, 3, 5, 5, 5, 5, 5][usize::try_from(random.below(8)).unwrap()];
            let bag_ms = 1 << (least + random.below(8 - least));
            t.vls.push(VlDef {
                vl_id: 17 + record,
                lmax: [107, 1518][usize::try_from(random.below(2)).unwrap()],
                bag_ms: u8::try_from(bag_ms).unwrap(),
                networks: NETWORK_A,
                ..vl
            });
            t.ports.push(PortDef { vl: record, ..port });
            let first_us = random.below(1000 * bag_ms);
            t.entries.extend((0..128 / bag_ms).map(|i| Entry {
                time_us: first_us + 1000 * bag_ms * i,
                vl: record,
                action: ACT_TX,
            }));
        }
        t.entries.sort_by_key(|e| e.time_us);
        if t.entries.windows(2).all(|w| w[0].time_us < w[1].time_us) {
            return decoded(&t).table;
        }
    }
}

/// The TX entries of `t`, a table of [`random_table`], over `periods` periods: the time of each,
/// ns, and its VL record.
fn walked(t: &Table, periods: usize) -> Vec<(i64, usize)> {
    let period = |p: usize| {
        let start_ns = 128_000_000 * i64::try_from(p).unwrap();
        let entries = t.entries.iter();
        entries.map(move |e| (start_ns + 1000 * i64::from(e.time_us), usize::from(e.vl)))
    };
    (0..periods).flat_map(period).collect()
}

/// The time of the entry of `walk` next after that at `at` of the same VL.
fn next_in(walk: &[(i64, usize)], at: usize) -> i64 {
    let mut later = walk[at + 1..].iter();
    later.find(|e| e.1 == walk[at].1).unwrap().0
}

/// The time of the entry of `walk` next before that at `at` of the same VL.
fn previous_in(walk: &[(i64, usize)], at: usize) -> i64 {
    let mut earlier = walk[..at].iter();
    earlier.rfind(|e| e.1 == walk[at].1).unwrap().0
}

/// A step from the entry at `before` of a walk to that at `after`: the distances e' - e(i) and
/// e(i + 1) - e'' of TOR-TXCAP-109, ns.
fn distances(walk: &[(i64, usize)], (before, after): (usize, usize)) -> [i64; 2] {
    [
        next_in(walk, after) - walk[before].0,
        walk[after].0 - previous_in(walk, before),
    ]
}

/// W and the time it is judged against for a step of `step_ns` and the `distance_ns`, by the text
/// of TOR-TXCAP-109.
fn sides(step_ns: i64, distance_ns: i64, j_ns: i64, (acc_ns, t_ppb): Clock) -> (i128, i128) {
    let w = i128::from(step_ns + j_ns + 2 * acc_ns) * (1_000_000_000 + 100_000);
    (
        w,
        i128::from(distance_ns) * (1_000_000_000 - i128::from(t_ppb)),
    )
}

/// J of `t`, a table of 10 Mb/s, ns (HLR-CFG-027).
fn j_ns(t: &Table) -> i64 {
    let bytes: i64 = t.vls.iter().map(|v| i64::from(v.lmax) + 20).sum();
    (40_000 + 800 * bytes).min(500_000)
}

/// A frame of each VL of `t`; the check reads no more of it than its VL.
fn frames_of(t: &Table) -> Vec<Vec<u8>> {
    let ports = 0..t.vls.len();
    ports
        .map(|port| frame(t, port, &[0; 26], 0, 0, 0))
        .collect()
}

/// A clock of random errors that keeps Ls below 1 ms.
fn random_clock(random: &mut Random) -> Clock {
    let mut one_of = |of: [i64; 4]| of[usize::try_from(random.below(4)).unwrap()];
    (
        one_of([0, 1, 2000, 100_000]),
        one_of([0, 10, 5000, 100_000]),
    )
}

/// Verifies TOR-TXCAP-109 against its text on random captures: e' and e'' found by a walk over the
/// schedule, the steps on the two bounds, 1 ns below them or anywhere.
#[test]
fn tor_txcap_109_random_captures_have_the_step_of_the_text() {
    // The step found on the bound of e' alone, of e'' alone, over both; 1 ns below each bound;
    // found over the end of a period, after the first step, a long one over a pause before it, with
    // one entry a period; a second such step.
    let mut kinds = [0; 10];
    for seed in 0..5000 {
        let mut random = Random(seed);
        let t = random_table(&mut random);
        let (n, j_ns, clock) = (t.entries.len(), j_ns(&t), random_clock(&mut random));
        let mut below = |n: u32| random.below(n);
        // The positions of the frames in the walk, from its second period on.
        let opening = usize::try_from(below(u32::try_from(n).unwrap())).unwrap();
        let mut positions = vec![n + opening];
        let (mut marks, mut sizes) = (Vec::new(), Vec::new());
        for record in 1..2 + usize::try_from(below(8)).unwrap() {
            let mut size = 0;
            if below(5) == 0 {
                size = below(6);
                marks.push((record, 1));
                sizes.push(u64::from(size));
            }
            let last = positions[record - 1];
            positions.push(last + 1 + usize::try_from(size).unwrap());
        }
        let walk = walked(&t, positions.last().unwrap() / n + 2);
        let frames = frames_of(&t);
        let mut recs = vec![rec(T0_NS, &frames[walk[positions[0]].1])];
        let mut want = None;
        for (i, step) in positions.windows(2).map(|w| (w[0], w[1])).enumerate() {
            let on_time_ns = walk[step.1].0 - walk[step.0].0;
            let [after, before] = distances(&walk, step);
            let draw = below(8);
            let step_ns = match draw {
                0 => least_step_ns(after, j_ns, clock),
                1 => least_step_ns(after, j_ns, clock) - 1,
                2 => least_step_ns(before, j_ns, clock),
                3 => least_step_ns(before, j_ns, clock) - 1,
                _ => on_time_ns + i64::from(below(100_000)),
            };
            let reaches = [after, before].map(|distance_ns| {
                let (w, time) = sides(step_ns, distance_ns, j_ns, clock);
                w >= time
            });
            let is_pause = marks.iter().any(|m| m.0 == i + 1);
            let hides = reaches != [false; 2];
            let is_first = want.is_none() && hides && !is_pause;
            let kind = [
                is_first && draw == 0 && reaches == [true, false],
                is_first && draw == 2 && reaches == [false, true],
                is_first && reaches == [true; 2],
                !is_pause && draw == 1 && !hides,
                !is_pause && draw == 3 && !hides,
                is_first && step.0 / n < step.1 / n,
                is_first && i > 0,
                want.is_none() && hides && is_pause,
                is_first && n == 1,
                want.is_some() && hides && !is_pause,
            ];
            for (count, is_kind) in kinds.iter_mut().zip(kind) {
                *count += usize::from(is_kind);
            }
            if is_first {
                let number = u64::try_from(i + 1).unwrap();
                want = Some((number, number + 1));
            }
            let stamp_ns = recs[i].stamp_ns + step_ns;
            recs.push(rec(stamp_ns, &frames[walk[step.1].1]));
        }
        let file = file_of(&recs, &marks, clock);
        with_given(&t, &file, (opening, &sizes), |i| {
            assert_eq!(i.limits.j_ns, j_ns, "{seed}");
            assert_eq!(found(i), want, "{seed}");
            for (on, &at) in placed(i).unwrap().frames.iter().zip(&positions) {
                let from_opening = |ns: i64| Some(i128::from(ns - walk[positions[0]].0));
                assert_eq!(next_ns(&t, on), from_opening(next_in(&walk, at)), "{seed}");
                let previous = from_opening(previous_in(&walk, at));
                assert_eq!(previous_ns(&t, on), previous, "{seed}");
            }
        });
    }
    assert!(kinds.iter().all(|&kind| kind > 100), "{kinds:?}");
}

/// The number of entries of `walk`, two periods of `n` entries or more, after which the same VLs
/// come at the same distances again.
fn repeat_of(walk: &[(i64, usize)], n: usize) -> usize {
    let repeats = |&by: &usize| {
        let mut entries = walk[..n].iter().zip(&walk[by..]);
        entries.all(|(e, later)| later.1 == e.1 && later.0 - e.0 == walk[by].0 - walk[0].0)
    };
    (1..=n).find(repeats).unwrap()
}

/// An End System that left out entries.
struct LeftOut {
    /// The positions of the entries it sent a frame for, in a walk over the schedule.
    positions: Vec<usize>,
    /// The first frame after each place with entries left out, and the number of these.
    holes: Vec<(usize, usize)>,
}

/// Such an End System on a schedule of `n` entries that repeats after `repeat`: `n` to `n` + 3
/// frames, two at least, with one to three holes, often near an end of them.
fn left_out(random: &mut Random, n: usize, repeat: usize) -> LeftOut {
    let mut below = |n: usize| usize::try_from(random.below(u32::try_from(n).unwrap())).unwrap();
    let count = (n + below(4)).max(2);
    let mut holes: Vec<(usize, usize)> = Vec::new();
    for _ in 0..=below(3) {
        let near = below(4.min(count - 1));
        let after = [1 + near, count - 1 - near, 1 + below(count - 1)][below(3)];
        let size = [repeat, 2 * repeat, 1, 2, 3][below(5)];
        if holes.iter().all(|h| h.0 != after) {
            holes.push((after, size));
        }
    }
    let mut positions = vec![below(n)];
    for frame in 1..count {
        let hole = holes.iter().find(|h| h.0 == frame).map_or(0, |h| h.1);
        positions.push(positions[frame - 1] + 1 + hole);
    }
    LeftOut { positions, holes }
}

/// The stamps, from [`T0_NS`], of frames due at `due_ns` by the clock of their End System: that
/// clock up to 100 ppm off, each start within J of its due time and none before the one before it,
/// the clock of the stamps and each stamp within the errors `clock`. In half of the captures every
/// one of these is at an end of its range, those beside `holes` where the step is the shortest.
fn stamps_of(
    random: &mut Random,
    (due_ns, holes): (&[i64], &[(usize, usize)]),
    j_ns: i64,
    (acc_ns, t_ppb): Clock,
) -> Vec<i64> {
    let mut up_to = |most: i64| i64::from(random.below(u32::try_from(most + 1).unwrap()));
    let is_extreme = up_to(1) == 0;
    let (fast_ppb, slow_ppb) = match (acc_ns, is_extreme) {
        // Whole ns: only exact clocks let every stamp have no error.
        (0, _) => (0, 0),
        (_, true) => (100_000, t_ppb),
        (_, false) => (up_to(200_000) - 100_000, up_to(2 * t_ppb) - t_ppb),
    };
    let one = 1_000_000_000_i128;
    let rate = one + i128::from(fast_ppb);
    let after_hole = |frame: usize| holes.iter().any(|h| h.0 == frame);
    // The last start, in ns divided by `rate`.
    let mut start = 0;
    let mut stamps = Vec::new();
    for (frame, &due_ns) in due_ns.iter().enumerate() {
        let is_late = match (after_hole(frame + 1), after_hole(frame)) {
            (true, false) => true,
            (false, true) => false,
            _ => up_to(1) == 0,
        };
        let late_ns = match (is_extreme, is_late) {
            (true, true) => j_ns,
            (true, false) => 0,
            (false, _) => up_to(j_ns),
        };
        start = start.max(i128::from(due_ns) * one + i128::from(late_ns) * rate);
        let shown = start * (one - i128::from(slow_ppb));
        let unit = rate * one;
        // The whole ns within `acc_ns` of the time shown.
        let least = i64::try_from((shown + unit - 1) / unit).unwrap() - acc_ns;
        let most = i64::try_from(shown / unit).unwrap() + acc_ns;
        stamps.push(match (is_extreme, is_late) {
            (true, true) => most,
            (true, false) => least,
            (false, _) => least + up_to(most - least),
        });
    }
    stamps
}

/// By the text of TOR-TXCAP-109 how far W is above what it is judged against, over 10^9 + 10^5: in
/// ns, rounded down, the larger one of the two comparisons for a step of `step_ns` between two
/// entries of `walk`; below 0 when neither is reached.
fn above_ns(
    walk: &[(i64, usize)],
    step: (usize, usize),
    step_ns: i64,
    j_ns: i64,
    clock: Clock,
) -> i128 {
    let above = |distance_ns| {
        let (w, time) = sides(step_ns, distance_ns, j_ns, clock);
        (w - time).div_euclid(1_000_100_000)
    };
    distances(walk, step).map(above).into_iter().max().unwrap()
}

/// Verifies TOR-TXCAP-109 with 110: an End System that left out entries inside a segment of at
/// least n frames, n the entries of a period, leaves a step that 109 finds, wherever its frames
/// find consecutive entries of their VLs.
///
/// It is a statement about an End System that sends each frame for an entry of its own, in order,
/// within J, with its clock and those of the capture within the allowances of 091 and the set-up.
/// Not reached: frames sent twice, for no entry or out of order; a clock that changes its rate; a
/// hole at a pause; segments of fewer than n frames or more than n + 3; captures of several
/// segments; schedules of more than three VLs. Placements with a frame on an entry of another VL
/// fail 050 and are left out, and the search a run makes for its placement takes no part.
#[test]
fn entries_left_out_in_a_segment_of_a_period_leave_a_step_that_is_found() {
    // One entry a period, a segment of n frames, several holes, one of no whole repeated part, a
    // placement on other entries than in truth from the first frame on, holes at the ends only, a
    // step found over the end of a period, stamps without an error, steps on a bound.
    let mut kinds = [0; 9];
    for seed in 0..5000 {
        let mut random = Random(seed);
        // Entries left out at random mostly break the order of the VLs: drawn again until there is
        // a placement. Entries of a whole repeated part keep it, so this ends.
        let (t, n, sent, walk, placements) = loop {
            let t = random_table(&mut random);
            let n = t.entries.len();
            let repeat = repeat_of(&walked(&t, 2), n);
            let sent = left_out(&mut random, n, repeat);
            let walk = walked(&t, sent.positions.last().unwrap() / n + 4);
            // The first entry of the placement in the second period of the walk, which has the
            // entry before it; the entries repeat, so the other placements have the same times.
            let fits = |opening: &usize| {
                let mut on = walk[*opening..].iter().zip(&sent.positions);
                on.all(|(entry, &position)| entry.1 == walk[position].1)
            };
            let placements: Vec<usize> = (n..n + repeat).filter(fits).collect();
            if !placements.is_empty() {
                break (t, n, sent, walk, placements);
            }
        };
        let repeat = repeat_of(&walk, n);
        let (j_ns, clock) = (j_ns(&t), random_clock(&mut random));
        let due_ns: Vec<i64> = sent.positions.iter().map(|&p| walk[p].0).collect();
        let stamps = stamps_of(&mut random, (&due_ns, &sent.holes), j_ns, clock);
        let frames = frames_of(&t);
        let of_frame = |(&p, stamp_ns): (&usize, &i64)| rec(T0_NS + stamp_ns, &frames[walk[p].1]);
        let recs: Vec<Rec> = sent.positions.iter().zip(&stamps).map(of_frame).collect();
        let file = file_of(&recs, &[], clock);
        for opening in placements {
            let steps = stamps.windows(2).enumerate();
            let above: Vec<i128> = steps
                .map(|(i, w)| {
                    let step = (opening + i, opening + i + 1);
                    above_ns(&walk, step, w[1] - w[0], j_ns, clock)
                })
                .collect();
            let first = above.iter().position(|&ns| ns >= 0);
            let want = first
                .map(|i| u64::try_from(i + 1).unwrap())
                .map(|i| (i, i + 1));
            let step = with_given(&t, &file, (opening - n, &[]), found);
            assert!(
                step.is_some(),
                "{seed} {opening}: {:?} {stamps:?}",
                sent.positions
            );
            assert_eq!(step, want, "{seed} {opening}");
            let first = first.unwrap();
            let ends = [1, stamps.len() - 1];
            let kind = [
                n == 1,
                stamps.len() == n,
                sent.holes.len() > 1,
                sent.holes.iter().any(|h| h.1 % repeat != 0),
                opening % repeat != sent.positions[0] % repeat,
                sent.holes.iter().all(|h| ends.contains(&h.0)),
                (opening + first) / n < (opening + first + 1) / n,
                clock.0 == 0,
                // On a bound: no step is above one by more than the rounding of the stamps.
                above.iter().all(|&ns| ns <= 2),
            ];
            for (count, is_kind) in kinds.iter_mut().zip(kind) {
                *count += usize::from(is_kind);
            }
        }
    }
    assert!(kinds.iter().all(|&kind| kind > 100), "{kinds:?}");
}
