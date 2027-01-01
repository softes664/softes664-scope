// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The TX entries of a table and the positions of a schedule.

use scope_decode::table::{ACT_TX, Entry, NO_VL, Table};

use super::super::tx_entries;
use super::*;
use crate::checks::testkit::{sample, with_tx100};
use crate::cli::Net;

/// An entry at `time_us` of VL record `vl` with the actions `action`.
fn entry(time_us: u32, vl: u16, action: u8) -> Entry {
    Entry {
        time_us,
        vl,
        action,
    }
}

/// The TX entry of table index `index` at `time_us` of VL record `vl`.
fn tx(index: usize, time_us: u32, vl: usize) -> TxEntry {
    TxEntry { index, time_us, vl }
}

/// The sample table with the entries `entries`.
fn with_entries(entries: Vec<Entry>) -> Table {
    let mut t = sample();
    t.entries = entries;
    t
}

#[test]
fn tor_txcap_050_the_tx_entries_of_each_network_in_schedule_order() {
    let t = with_entries(vec![
        entry(500, 1, ACT_TX),
        // Of neither list: no TX bit; a receive VL. VL record 4 is on network B only, 0 on both.
        entry(600, NO_VL, 0),
        entry(700, 4, ACT_TX),
        entry(800, 3, ACT_TX),
        entry(1000, 0, ACT_TX),
        entry(3000, 2, ACT_TX),
    ]);
    assert_eq!(
        tx_entries(&t, Net::A),
        [tx(0, 500, 1), tx(4, 1000, 0), tx(5, 3000, 2)]
    );
    assert_eq!(tx_entries(&t, Net::B), [tx(2, 700, 4), tx(4, 1000, 0)]);
}

/// The schedule of the sample table: VL records 0, 1, 2 and 2 at 1, 2, 3 and 67 ms.
fn sample_schedule() -> Schedule {
    Schedule::new(tx_entries(&sample(), Net::A))
}

/// The schedule of the VLs `vls` ([`entries_of`]).
fn schedule_of(vls: &[(u32, u32)]) -> Schedule {
    Schedule::new(entries_of(vls).unwrap())
}

/// The number of entries and the time, us, of the shortest part `s` repeats.
fn repeat(s: &Schedule) -> (usize, i64) {
    (s.repeat_len(), s.repeat_us())
}

#[test]
fn the_time_and_the_entry_of_a_position_go_on_over_the_period_end() {
    let s = sample_schedule();
    assert_eq!(s.len(), 4);
    let times: Vec<Option<i64>> = (0..9).map(|q| s.e_us(q)).collect();
    let want = [
        1000, 2000, 3000, 67_000, 129_000, 130_000, 131_000, 195_000, 257_000,
    ];
    assert_eq!(times, want.map(Some));
    // The entry of network B between them keeps its index.
    assert_eq!(s.entry(3), Some(tx(4, 67_000, 2)));
    assert_eq!(s.entry(4), Some(tx(0, 1000, 0)));
    assert_eq!(s.entry(4_000_000_002), Some(tx(2, 3000, 2)));
    assert_eq!(s.e_us(4_000_000_002), Some(128_000_000_003_000));
}

#[test]
fn a_position_out_of_range_has_no_time() {
    let s = sample_schedule();
    // The last whole period that begins within 2^63 us, and the one after it.
    let last = u64::try_from(i64::MAX / 128_000).unwrap() - 1;
    assert!(s.e_us(4 * last).is_some());
    assert_eq!(s.e_us(4 * (last + 2)), None);
    assert_eq!(s.e_us(u64::MAX), None);
    assert_eq!(s.entry_count(0, u64::MAX, 1), None);
}

#[test]
fn a_schedule_without_entries_has_no_position() {
    let s = Schedule::new(Vec::new());
    assert_eq!((s.len(), s.repeat_len()), (0, 0));
    assert_eq!(
        (s.entry(0), s.e_us(0), s.entry_count(0, 0, 1)),
        (None, None, None)
    );
}

#[test]
fn the_shortest_part_a_schedule_repeats() {
    // One VL of 128 entries.
    assert_eq!(repeat(&schedule_of(&[(1000, 500)])), (1, 1000));
    // Four entries of VL 0 and one of VL 1 in 4 ms.
    let four_to_one = schedule_of(&[(1000, 0), (4000, 2500)]);
    assert_eq!(four_to_one.len(), 160);
    assert_eq!(repeat(&four_to_one), (5, 4000));
    // One VL has a single entry: nothing repeats within the period.
    assert_eq!(repeat(&sample_schedule()), (4, 128_000));
}

#[test]
fn the_bench_schedule_repeats_seven_entries() {
    with_tx100(|inputs| {
        let s = Schedule::new(tx_entries(&inputs.table, Net::A));
        assert_eq!((s.len(), repeat(&s)), (56, (7, 16_000)));
    });
}

#[test]
fn the_residues_of_a_vl_are_its_positions_in_the_repeated_part() {
    let s = schedule_of(&[(1000, 0), (4000, 2500)]);
    assert_eq!(s.residues(0), [0, 1, 2, 4]);
    assert_eq!(s.residues(1), [3]);
    assert_eq!(s.residues(2), [0_usize; 0]);
    let s = sample_schedule();
    assert_eq!(
        [s.residues(0), s.residues(1), s.residues(2)],
        [&[0][..], &[1], &[2, 3]]
    );
}

#[test]
fn the_entries_of_a_vl_in_a_run_of_positions() {
    let s = schedule_of(&[(1000, 0), (4000, 2500)]);
    let n = u64::try_from(s.len()).unwrap();
    for from in [0, 3, 4, 159, 160, 1_000_003] {
        let of_vl_1 = |count| s.entry_count(1, from, count).unwrap();
        assert_eq!(of_vl_1(0), 0, "{from}");
        assert_eq!(of_vl_1(1), u64::from(from % 5 == 3), "{from}");
        assert_eq!(of_vl_1(n), 32, "{from}");
        assert_eq!(of_vl_1(1_000_000_000_000_000), 200_000_000_000_000);
        assert_eq!(s.entry_count(0, from, n), Some(128), "{from}");
        assert_eq!(s.entry_count(7, from, n), Some(0), "{from}");
    }
    assert_eq!(
        s.entry_count(1, 3, 1_000_000_000_000_001),
        Some(200_000_000_000_001)
    );
}

/// The least number of positions after which the VLs of `s` repeat, by trying each.
fn least_repeat(s: &Schedule) -> usize {
    let vls: Vec<usize> = (0..)
        .map_while(|i| (i < s.len()).then(|| vl_at(s, i)))
        .collect();
    let repeats = |&d: &usize| (0..vls.len()).all(|i| vls[i] == vls[(i + d) % vls.len()]);
    (1..=vls.len()).find(repeats).unwrap()
}

/// The VL record of the entry at position `i` of `s`.
fn vl_at(s: &Schedule, i: usize) -> usize {
    s.entry(u64::try_from(i).unwrap()).unwrap().vl
}

#[test]
fn in_random_schedules_a_shift_by_the_repeated_part_is_a_shift_in_time() {
    let mut repeating = 0;
    for seed in 0..500 {
        let mut random = Random(seed);
        let vls = random_vls(&mut random);
        let s = schedule_of(&vls);
        assert_eq!(s.repeat_len(), least_repeat(&s), "{vls:?}");
        repeating += u32::from(s.repeat_len() < s.len());
        let shift = u64::try_from(s.repeat_len()).unwrap();
        for q in 0..2 * u64::try_from(s.len()).unwrap() {
            let (now, later) = (s.e_us(q).unwrap(), s.e_us(q + shift).unwrap());
            assert_eq!(later - now, s.repeat_us(), "{vls:?} at {q}");
            assert_eq!(s.entry(q).unwrap().vl, s.entry(q + shift).unwrap().vl);
        }
    }
    assert!((100..400).contains(&repeating), "{repeating}");
}

#[test]
fn in_random_schedules_the_entries_of_a_run_are_those_counted_one_by_one() {
    for seed in 0..500 {
        let mut random = Random(seed);
        let vls = random_vls(&mut random);
        let s = schedule_of(&vls);
        let (from, count) = (u64::from(random.below(1000)), u64::from(random.below(1000)));
        for vl in 0..vls.len() {
            let run = from..from + count;
            let counted = run.filter(|&q| s.entry(q).unwrap().vl == vl).count();
            let counted = u64::try_from(counted).unwrap();
            assert_eq!(
                s.entry_count(vl, from, count),
                Some(counted),
                "{vls:?} {from}"
            );
        }
    }
}
