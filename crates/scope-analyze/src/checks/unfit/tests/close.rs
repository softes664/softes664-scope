// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The frames named as out of their time (152) and the pair that is not told apart (153), in series
//! of stamps of one VL.

use std::cmp::Reverse;

use super::super::close::{Close, TooClose, close_frames};
use crate::checks::testkit::{Random, T0_NS, least_step_ns};
use crate::checks::tolerances::Tolerances;

/// Nanoseconds in a millisecond.
const NS_PER_MS: i64 = 1_000_000;

/// The BAG of the series worked by hand, ms.
const BAG_MS: i64 = 4;

/// The shortest time of that BAG with [`TOLERANCES`], ns: (10^9 + 10^5) x 3 999 600 = 4 x 10^6 x
/// (10^9 - 10).
const SHORTEST_NS: i64 = 3_999_600;

/// The allowance J + 2 x acc of [`TOLERANCES`], ns.
const ALLOWANCE_NS: i64 = 44_000;

/// The tolerances of the series worked by hand.
const TOLERANCES: Tolerances = Tolerances {
    j_ns: 40_000,
    ls_ns: 44_004,
    acc_ns: 2000,
    t_ppb: 10,
};

/// What is found in the frames stamped `stamps_ns`.
fn found(stamps_ns: &[i64]) -> Close {
    close_frames(stamps_ns, BAG_MS * NS_PER_MS, &TOLERANCES)
}

/// What is found in frames stamped `at_ms`.
fn found_at_ms(at_ms: &[i64]) -> Close {
    found(&at_ms.iter().map(|ms| ms * NS_PER_MS).collect::<Vec<_>>())
}

/// The stamps of frames sent every [`SHORTEST_NS`], each late by its time in `late_ns`: two of them
/// are too close when the earlier one is later than the other by more than [`ALLOWANCE_NS`].
fn stamps(late_ns: &[i64]) -> Vec<i64> {
    let sent = (0..).zip(late_ns);
    sent.map(|(k, late_ns)| T0_NS + k * SHORTEST_NS + late_ns)
        .collect()
}

/// Frame `frame` too close to `other` in the frames stamped `stamps_ns`.
fn too_close(stamps_ns: &[i64], frame: usize, other: usize) -> TooClose {
    let (i, j) = (frame.min(other), frame.max(other));
    TooClose {
        frame,
        other,
        distance_ns: stamps_ns[j] - stamps_ns[i],
        least_ns: i128::try_from(j - i).unwrap() * i128::from(SHORTEST_NS)
            - i128::from(ALLOWANCE_NS),
    }
}

/// Checks the frames named and the pair left open, each a frame and the other one, in frames late
/// by `late_ns`.
#[track_caller]
fn check(late_ns: &[i64], named: &[(usize, usize)], open: Option<(usize, usize)>) {
    let stamps = stamps(late_ns);
    let of = |(frame, other)| too_close(&stamps, frame, other);
    let want = Close {
        named: named.iter().copied().map(of).collect(),
        open: open.map(of),
    };
    assert_eq!(found(&stamps), want, "{late_ns:?}");
}

/// A time late enough to be too close to a frame in time.
const LATE: i64 = ALLOWANCE_NS + 1;

/// No frame named and no pair.
const NONE: Close = Close {
    named: Vec::new(),
    open: None,
};

/// Verifies TOR-TXCAP-152: a single late frame is named, by itself.
#[test]
fn tor_txcap_152_one_late_frame_is_named_alone() {
    for (third_ms, distance_ns) in [(11, 2 * NS_PER_MS), (12, NS_PER_MS)] {
        let want = Close {
            named: vec![TooClose {
                frame: 2,
                other: 3,
                distance_ns,
                least_ns: 3_955_600,
            }],
            open: None,
        };
        assert_eq!(found_at_ms(&[1, 5, third_ms, 13, 17]), want);
    }
}

/// Verifies TOR-TXCAP-152 and 153: a schedule that goes on later, a number left out and a long
/// silence bring no two frames too close.
#[test]
fn tor_txcap_153_frames_that_keep_the_bag_have_no_pair() {
    for at_ms in [&[1, 5, 11, 15, 19][..], &[1, 5, 13, 17], &[1, 5, 112, 116]] {
        assert_eq!(found_at_ms(at_ms), NONE, "{at_ms:?}");
    }
    assert_eq!(found(&[]), NONE);
    assert_eq!(found(&[T0_NS]), NONE);
}

/// Verifies TOR-TXCAP-152: a frame late by the allowance is not named, one late by 1 ns more is.
#[test]
fn tor_txcap_152_the_least_step_is_allowed() {
    check(&[0, 0, ALLOWANCE_NS, 0, 0], &[], None);
    check(&[0, 0, ALLOWANCE_NS + 1, 0, 0], &[(2, 3)], None);
}

/// Verifies TOR-TXCAP-153: two frames at the least step are no pair, 1 ns closer they are.
#[test]
fn tor_txcap_153_the_least_step_is_allowed() {
    check(&[ALLOWANCE_NS, 0], &[], None);
    check(&[ALLOWANCE_NS + 1, 0], &[], Some((1, 0)));
}

/// Verifies TOR-TXCAP-152 and 153 at the first two frames of a VL.
#[test]
fn tor_txcap_152_the_first_two_frames() {
    // The first late, the second late.
    check(&[LATE, 0, 0, 0, 0], &[(0, 1)], None);
    check(&[0, LATE, 0, 0, 0], &[(1, 2)], None);
    // All but the first early is the same as the first late.
    let want = found_at_ms(&[1, 3, 7, 11]).named;
    assert_eq!(
        want.iter().map(|n| (n.frame, n.other)).collect::<Vec<_>>(),
        [(0, 1)]
    );
    // The second early: one pair.
    check(&[0, -LATE, 0, 0, 0], &[], Some((1, 0)));
}

/// Verifies TOR-TXCAP-152 and 153 at the last two frames of a VL.
#[test]
fn tor_txcap_152_the_last_two_frames() {
    // The last early, the last but one early.
    check(&[0, 0, 0, 0, -LATE], &[(4, 3)], None);
    check(&[0, 0, 0, -LATE, 0], &[(3, 2)], None);
    // The last but one late: one pair. The last late: none.
    check(&[0, 0, 0, LATE, 0], &[], Some((4, 3)));
    check(&[0, 0, 0, 0, LATE], &[], None);
}

/// Verifies TOR-TXCAP-152 and 153: two late frames are each named when two others stand between
/// them; nearer to each other they are not told apart, and the pair has the nearest frame before.
#[test]
fn tor_txcap_153_two_late_frames_near_each_other() {
    let l = LATE;
    check(&[0, 0, l, l, 0, 0, 0], &[], Some((4, 3)));
    check(&[0, 0, l, 0, l, 0, 0, 0], &[], Some((3, 2)));
    check(&[0, 0, l, 0, 0, l, 0, 0, 0], &[(2, 3), (5, 6)], None);
}

/// Verifies TOR-TXCAP-152: a frame in time against the two after it and too close to later ones is
/// named among all others, one with one such pair is not.
#[test]
fn tor_txcap_152_a_frame_too_close_to_later_ones_alone() {
    // 60 000 ns before 30 000 are allowed, before 0 they are not.
    let of = |after: &[i64]| [&[0, 60_000, 30_000, 30_000][..], after].concat();
    check(&of(&[0, 0, 0]), &[(1, 4)], None);
    check(&of(&[0]), &[], Some((4, 1)));
    // After a frame named by those beside it, which is then left out.
    let behind = [&[0, 0, LATE, 0, 0, 0], &of(&[0, 0])[..]].concat();
    check(&behind, &[(2, 3), (7, 10)], None);
}

/// Verifies TOR-TXCAP-153: the pairs keep their numbers when a frame between them is left out.
#[test]
fn tor_txcap_153_a_frame_left_out_keeps_its_number() {
    // Frame 5 is named; 4 and 8 are 50 000 ns closer than four BAGs, which three would allow.
    let late_ns = [0, 0, 0, 0, 30_000, 100_000, 0, 0, -20_000];
    check(&late_ns, &[(5, 6)], Some((8, 4)));
}

/// Verifies TOR-TXCAP-152 and 153: with every frame sent twice the first and the last are named,
/// and of the others the first pair.
#[test]
fn tor_txcap_153_every_frame_twice() {
    let at_ms = [0, 0, 4, 4, 8, 8, 12, 12];
    let ns = at_ms.map(|ms| ms * NS_PER_MS);
    let want = Close {
        named: vec![too_close(&ns, 0, 1), too_close(&ns, 7, 6)],
        open: Some(too_close(&ns, 3, 2)),
    };
    assert_eq!(found_at_ms(&at_ms), want);
}

/// Verifies TOR-TXCAP-152 and 153: a clock a little too fast breaks long pairs only; a frame that
/// is in all of them is named.
#[test]
fn tor_txcap_153_a_clock_just_too_fast() {
    // 400 ns a BAG too short: 110 of them use up the allowance.
    let fast = |frames: i64| -> Vec<i64> { (0..frames).map(|k| -400 * k).collect() };
    check(&fast(111), &[], None);
    check(&fast(112), &[], Some((111, 0)));
    check(&fast(1000), &[], Some((111, 0)));
    // The last frame 400 ns early: too close to the first two.
    let mut early = fast(112);
    early[111] -= 400;
    check(&early, &[(111, 1)], None);
}

/// A frame of a VL as the texts take it.
#[derive(Debug, Clone, Copy)]
struct Sent {
    /// Its place among the frames of the VL.
    frame: usize,
    /// The number the rule of 091 takes for it.
    number: i64,
    /// Its stamp, ns.
    stamp_ns: i64,
}

/// The texts of 152 and 153 for a VL.
struct Text {
    /// The BAG, ns.
    bag_ns: i64,
    /// J, the errors of a stamp and of the clock.
    of: Tolerances,
}

impl Text {
    /// Whether `i` and the later frame `j` break the rule of 091.
    fn breaks(&self, i: Sent, j: Sent) -> bool {
        let allowance = i128::from(self.of.j_ns) + 2 * i128::from(self.of.acc_ns);
        let step = i128::from(j.stamp_ns) - i128::from(i.stamp_ns) + allowance;
        let due = i128::from(j.number - i.number) * i128::from(self.bag_ns);
        step * (1_000_000_000 + 100_000) < due * (1_000_000_000 - i128::from(self.of.t_ppb))
    }

    /// Every pair of `frames` that breaks the rule.
    fn pairs(&self, frames: &[Sent]) -> Vec<(Sent, Sent)> {
        let after = |i: usize| frames[i + 1..].iter().map(move |&j| (frames[i], j));
        let all = (0..frames.len()).flat_map(after);
        all.filter(|&(i, j)| self.breaks(i, j)).collect()
    }

    /// What is said of the frame `one` of the pair of `i` and `j`, which `one` is one of.
    fn said(&self, (i, j): (Sent, Sent), one: usize) -> TooClose {
        let due_ns = (j.number - i.number) * self.bag_ns;
        let least_ns = least_step_ns(due_ns, self.of.j_ns, (self.of.acc_ns, self.of.t_ppb));
        TooClose {
            frame: one,
            other: i.frame + j.frame - one,
            distance_ns: j.stamp_ns - i.stamp_ns,
            least_ns: i128::from(least_ns),
        }
    }

    /// What is said of `one` when it is in every pair of `frames` that breaks the rule, two or
    /// more.
    fn in_all(&self, frames: &[Sent], one: Sent) -> Option<TooClose> {
        let pairs = self.pairs(frames);
        let has = |&(i, j): &(Sent, Sent)| i.frame == one.frame || j.frame == one.frame;
        if pairs.len() < 2 || !pairs.iter().all(has) {
            return None;
        }
        let said = pairs.iter().map(|&pair| self.said(pair, one.frame));
        said.min_by_key(|said| said.other.abs_diff(one.frame))
    }

    /// What 152 and 153 give for frames stamped `stamps_ns`; `anew` numbers those that are left
    /// once more, which the texts do not.
    fn close(&self, stamps_ns: &[i64], anew: bool) -> Close {
        let sent = (0..).zip(0..).zip(stamps_ns);
        let all: Vec<Sent> = sent
            .map(|((frame, number), &stamp_ns)| Sent {
                frame,
                number,
                stamp_ns,
            })
            .collect();
        let beside = |k: usize| &all[k.saturating_sub(2)..all.len().min(k + 3)];
        let of_five = |&one: &Sent| self.in_all(beside(one.frame), one);
        let mut named: Vec<TooClose> = all.iter().filter_map(of_five).collect();
        let left_of = |named: &[TooClose]| -> Vec<Sent> {
            let is_left = |sent: &&Sent| named.iter().all(|n| n.frame != sent.frame);
            let mut left: Vec<Sent> = all.iter().filter(is_left).copied().collect();
            if anew {
                let numbers = left.iter_mut().zip(0..);
                numbers.for_each(|(sent, number)| sent.number = number);
            }
            left
        };
        let left = left_of(&named);
        named.extend(left.iter().find_map(|&one| self.in_all(&left, one)));
        let pairs = self.pairs(&left_of(&named));
        let first = pairs
            .iter()
            .min_by_key(|(i, j)| (j.frame, Reverse(i.frame)));
        Close {
            named,
            open: first.map(|&(i, j)| self.said((i, j), j.frame)),
        }
    }
}

/// What 152 and 153 give by their texts for the frames stamped `stamps_ns` of a VL of the BAG
/// `bag_ns`: nothing exactly when the VL keeps the rule of 091.
pub(super) fn by_text(stamps_ns: &[i64], bag_ns: i64, of: Tolerances) -> Close {
    Text { bag_ns, of }.close(stamps_ns, false)
}

/// The stamps of up to 12 frames of a VL as `text` has it: each at the least time of its number,
/// 1 ns around the allowance or a part of it out of that time, or far out of it, some of the late
/// ones with two behind them that are less late; or every frame twice.
fn random_stamps(random: &mut Random, text: &Text) -> Vec<i64> {
    let allowance = text.of.j_ns + 2 * text.of.acc_ns;
    let (count, out_of_8) = (1 + i64::from(random.below(12)), 1 + random.below(8));
    let twice = random.below(16) == 0;
    let (mut stamps, mut less_late) = (Vec::new(), 0);
    for k in 0..count {
        let number = if twice { k / 2 } else { k };
        let least_ns = least_step_ns(number * text.bag_ns, 0, (0, text.of.t_ppb));
        let out_ns = [
            allowance / 2,
            allowance * 3 / 4,
            allowance,
            allowance + 1,
            allowance * 5 / 4,
            text.bag_ns / 2,
        ][usize::try_from(random.below(6)).unwrap()];
        let sign = [1, 1, -1][usize::try_from(random.below(3)).unwrap()];
        let out_ns = if less_late > 0 {
            less_late -= 1;
            allowance / 2
        } else if random.below(8) < out_of_8 {
            sign * out_ns
        } else {
            0
        };
        if out_ns == allowance * 5 / 4 && random.below(2) == 0 {
            less_late = 2;
        }
        stamps.push(T0_NS + least_ns + out_ns);
    }
    stamps
}

/// Verifies TOR-TXCAP-152 and 153 against their texts over all pairs on random series.
#[test]
fn tor_txcap_153_random_series_have_the_frames_of_the_text() {
    // None, one named by those beside it, one among all others, a pair, one and a pair; and those
    // where numbers given anew to what is left would change the result.
    let (mut kinds, mut renumbered) = ([0; 5], 0);
    for seed in 0..40_000 {
        let mut random = Random(seed);
        let mut one_of = |of: &[i64]| of[usize::try_from(random.next() % 4).unwrap()];
        let text = Text {
            bag_ns: one_of(&[1, 4, 32, 128]) * NS_PER_MS,
            of: Tolerances {
                j_ns: one_of(&[40_000, 76_160, 250_001, 500_000]),
                acc_ns: one_of(&[0, 1, 2000, 2000]),
                t_ppb: one_of(&[0, 10, 5000, 100_000]),
                ..TOLERANCES
            },
        };
        let stamps = random_stamps(&mut random, &text);
        let want = text.close(&stamps, false);
        let found = close_frames(&stamps, text.bag_ns, &text.of);
        assert_eq!(
            found, want,
            "{seed}: {} {:?} {stamps:?}",
            text.bag_ns, text.of
        );
        renumbered += u32::from(text.close(&stamps, true) != want);
        let is_near = |n: &TooClose| n.frame.abs_diff(n.other) <= 2;
        let kind = match (&want.named[..], want.open) {
            ([], None) => 0,
            ([], Some(_)) => 3,
            (_, Some(_)) => 4,
            (named, None) if named.iter().all(is_near) => 1,
            _ => 2,
        };
        kinds[kind] += 1;
    }
    assert!(kinds.iter().all(|&kind| kind > 300), "{kinds:?}");
    assert!(renumbered > 300, "{renumbered}");
}

/// Verifies TOR-TXCAP-152 and 153 at the ends of the range of a stamp (TOR-TXCAP-106).
#[test]
fn tor_txcap_153_the_largest_stamps_stay_in_range() {
    let most = i64::MAX;
    let text = Text {
        bag_ns: 128 * NS_PER_MS,
        of: Tolerances {
            t_ppb: 100_000,
            ..TOLERANCES
        },
    };
    for stamps in [
        &[0, most][..],
        &[most, 0],
        &[0, 0, most],
        &[most, 0, 0, most],
        &[0, most, most, most, 0, 0],
    ] {
        let want = text.close(stamps, false);
        let found = close_frames(stamps, text.bag_ns, &text.of);
        assert_eq!(found, want, "{stamps:?}");
    }
}
