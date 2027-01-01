// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The counts of values below a bound, against counting them one by one.

use super::super::ranks::Ranks;
use crate::checks::testkit::Random;

/// The count of `values` below `bound` with an index from `from` to before `to`, one by one.
fn one_by_one(values: &[i128], from: usize, to: usize, bound: i128) -> usize {
    values[from..to].iter().filter(|&&v| v < bound).count()
}

#[test]
fn no_value_has_only_the_empty_stretch() {
    let ranks = Ranks::new(&[]).unwrap();
    assert_eq!(ranks.count_below(0..0, 5), Some(0));
    assert_eq!(ranks.count_below(0..1, 5), None);
}

#[test]
fn a_stretch_is_whole_empty_or_not_there() {
    let values = [4, -2, 4, 9, 0];
    let ranks = Ranks::new(&values).unwrap();
    // Below the smallest, at it, between two, at one that is there twice, above the largest.
    for (bound, whole) in [(-3, 0), (-2, 0), (-1, 1), (4, 2), (5, 4), (9, 4), (10, 5)] {
        assert_eq!(ranks.count_below(0..5, bound), Some(whole), "{bound}");
        for at in 0..=5 {
            assert_eq!(ranks.count_below(at..at, bound), Some(0), "{bound} {at}");
        }
    }
    #[expect(clippy::reversed_empty_ranges, reason = "a stretch that is none")]
    let none = [0..6, 6..6, 3..2];
    for stretch in none {
        assert_eq!(ranks.count_below(stretch.clone(), 4), None, "{stretch:?}");
    }
}

/// One value many times has one rank, on both sides of a word of 64.
#[test]
fn equal_values_are_all_below_or_none() {
    for count in [1, 2, 63, 64, 65, 128, 129] {
        let values = vec![7; count];
        let ranks = Ranks::new(&values).unwrap();
        for (bound, all) in [(7, false), (8, true)] {
            let want = if all { count } else { 0 };
            assert_eq!(ranks.count_below(0..count, bound), Some(want), "{count}");
        }
    }
}

#[test]
fn the_ends_of_the_range_are_values_as_others() {
    let values = [i128::MAX, 0, i128::MIN, i128::MAX, i128::MIN];
    let ranks = Ranks::new(&values).unwrap();
    for (bound, whole) in [(i128::MIN, 0), (i128::MIN + 1, 2), (1, 3), (i128::MAX, 3)] {
        assert_eq!(ranks.count_below(0..5, bound), Some(whole), "{bound}");
    }
}

/// Every stretch and every bound of small sets, with few values and with many different ones.
#[test]
fn every_stretch_of_random_values_is_counted_as_one_by_one() {
    let mut equal = 0;
    for seed in 0..300 {
        let mut random = Random(seed);
        let count = usize::try_from(random.below(20)).unwrap();
        let kinds = [1, 2, 5, 1000][usize::try_from(random.below(4)).unwrap()];
        let far = 1_i128 << random.below(100);
        let next = |_| (i128::from(random.below(kinds)) - i128::from(kinds / 2)) * far;
        let values: Vec<i128> = (0..count).map(next).collect();
        let ranks = Ranks::new(&values).unwrap();
        let bounds = values.iter().flat_map(|&v| [v - 1, v, v + 1]);
        for bound in bounds.chain([0]) {
            for to in 0..=count {
                for from in 0..=to {
                    let want = one_by_one(&values, from, to, bound);
                    let context = format!("{seed}: {from}..{to} below {bound} of {values:?}");
                    assert_eq!(ranks.count_below(from..to, bound), Some(want), "{context}");
                }
            }
        }
        let mut sorted = values.clone();
        sorted.sort_unstable();
        equal += u32::from(sorted.windows(2).any(|w| w[0] == w[1]));
    }
    assert!((100..290).contains(&equal), "{equal}");
}

/// Sets of several words of 64, their sizes at the borders of a word and of a power of two.
#[test]
fn random_stretches_of_many_values_are_counted_as_one_by_one() {
    for (seed, count) in (0..).zip([63, 64, 65, 127, 128, 129, 1000, 1023, 1024, 1025, 5000]) {
        for kinds in [3, 100, 1 << 30] {
            let mut random = Random(seed);
            let values: Vec<i128> = (0..count).map(|_| random.below(kinds).into()).collect();
            let ranks = Ranks::new(&values).unwrap();
            for _ in 0..1000 {
                let most = u32::try_from(count).unwrap() + 1;
                let ends = [0; 2].map(|_| usize::try_from(random.below(most)).unwrap());
                let (from, to) = (ends[0].min(ends[1]), ends[0].max(ends[1]));
                let bound = i128::from(random.below(kinds)) + 1;
                let want = one_by_one(&values, from, to, bound);
                let context = format!("{count}, {kinds}: {from}..{to} below {bound}");
                assert_eq!(ranks.count_below(from..to, bound), Some(want), "{context}");
            }
        }
    }
}
