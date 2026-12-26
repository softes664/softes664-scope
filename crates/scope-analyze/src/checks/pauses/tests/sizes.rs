// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The candidates of a pause and the parts of the schedule they reach.

use super::super::sizes::{candidates, parts};
use super::*;
use crate::checks::testkit::HOUR_NS;
use crate::checks::tolerances::Tolerances;

/// Tolerances of J 40000 ns, an error of 2000 ns and a clock of the rate error `t_ppb`.
fn tolerances(t_ppb: i64) -> Tolerances {
    Tolerances {
        j_ns: 40_000,
        ls_ns: 44_100,
        acc_ns: 2000,
        t_ppb,
    }
}

/// Verifies TOR-TXCAP-093: a step whose bound is exactly the entry distance leaves the entry a
/// candidate, one of 1 ns less does not.
#[test]
fn tor_txcap_093_an_entry_at_the_bound_of_the_step_is_a_candidate() {
    // VL 1 lies 10001 us after VL 0: 10001000 ns times (10^9 - t) / (10^9 + 10^5) is a whole
    // number.
    let s = Schedule::new(entries_of(&[(64_000, 0), (64_000, 10_001), (64_000, 5)]).unwrap());
    for (t_ppb, bound_ns) in [(0, 10_000_000), (20_000, 9_999_800), (100_000, 9_999_000)] {
        let at = |step_ns| candidates(&s, 0, step_ns, &tolerances(t_ppb));
        let step_ns = bound_ns - 44_000;
        assert_eq!(at(step_ns), Some(1..3), "{t_ppb}");
        assert_eq!(at(step_ns - 1), Some(1..2), "{t_ppb}");
    }
}

/// Verifies TOR-TXCAP-093: the next entry is a candidate however short the step is.
#[test]
fn tor_txcap_093_the_next_entry_is_always_a_candidate() {
    let s = Schedule::new(entries_of(&[(128_000, 7)]).unwrap());
    for step_ns in [100_000, 0, -44_000, -4_000_000, i64::MIN] {
        for before in [0, 1, 1_000_000] {
            let found = candidates(&s, before, step_ns, &tolerances(20_000));
            assert_eq!(found, Some(before + 1..before + 2), "{step_ns} {before}");
        }
    }
}

#[test]
fn the_candidates_of_an_hour() {
    let s = Schedule::new(entries_of(&[(1000, 500)]).unwrap());
    // (3600 x 10^9 + 44000) x 1.0001 ns are 3600360 parts of 1 ms and some.
    let found = candidates(&s, 9, HOUR_NS, &tolerances(0));
    assert_eq!(found, Some(10..3_600_370));
}

#[test]
fn a_position_out_of_range_has_no_candidates() {
    let s = Schedule::new(entries_of(&[(1000, 500)]).unwrap());
    assert_eq!(candidates(&s, u64::MAX, 0, &tolerances(0)), None);
}

/// Verifies TOR-TXCAP-093 against its text for every position near the bound.
#[test]
fn tor_txcap_093_random_candidates_are_those_of_the_text() {
    let mut several = 0;
    for seed in 0..2000 {
        let mut random = Random(seed);
        let s = Schedule::new(entries_of(&random_vls(&mut random)).unwrap());
        let before = u64::from(random.below(1000));
        let t_ppb = i64::from(random.below(100_001));
        let step_ns = i64::from(random.below(400_000_000)) - 1_000_000;
        let tolerances = tolerances(t_ppb);
        let found = candidates(&s, before, step_ns, &tolerances).unwrap();
        several += u32::from(found.end - found.start > 1);
        assert_eq!(found.start, before + 1, "{seed}");
        for q in found.start..found.end + 3 {
            let e_ns = 1000 * (s.e_us(q).unwrap() - s.e_us(before).unwrap());
            let left = i128::from(step_ns + 44_000) * 1_000_100_000;
            let near = left >= i128::from(e_ns) * i128::from(1_000_000_000 - t_ppb);
            assert_eq!(found.contains(&q), q == before + 1 || near, "{seed}: {q}");
        }
    }
    assert!(several > 1000, "{several}");
}

#[test]
fn the_parts_that_reach_the_candidates() {
    // A repeated part of 5 entries.
    let s = Schedule::new(entries_of(&[(1000, 0), (4000, 2500)]).unwrap());
    let of = |positions, residue| parts(&s, &positions, residue).unwrap();
    assert_eq!(of(7..18, 2), 1..4);
    assert_eq!(of(8..17, 2), 2..3);
    assert_eq!(of(1..2, 1), 0..1);
    assert!(of(1..2, 3).is_empty());
    assert!(of(8..12, 2).is_empty());
    for seed in 0..500 {
        let mut random = Random(seed);
        let first = u64::from(random.below(40));
        let positions = first..first + u64::from(random.below(30));
        let residue = usize::try_from(random.below(5)).unwrap();
        let found = of(positions.clone(), residue);
        for k in 0..20 {
            let q = u64::try_from(residue).unwrap() + 5 * k;
            assert_eq!(found.contains(&k), positions.contains(&q), "{seed}: {k}");
        }
    }
}

#[test]
fn a_schedule_without_entries_has_no_parts() {
    assert_eq!(parts(&Schedule::new(Vec::new()), &(0..5), 0), None);
}

#[test]
fn the_number_of_positions_until_a_time() {
    let s = Schedule::new(entries_of(&[(64_000, 10), (128_000, 3000)]).unwrap());
    let until = |e_us| s.position_count_until(e_us);
    let times = [-1, 9, 10, 2999, 3000, 64_009, 64_010, 128_009, 128_010];
    let want = [0, 0, 1, 1, 2, 2, 3, 3, 4];
    assert_eq!(times.map(until), want.map(Some));
    assert_eq!(until(128_000 * 1_000_000_000), Some(3_000_000_000));
    assert_eq!(Schedule::new(Vec::new()).position_count_until(5), Some(0));
}
