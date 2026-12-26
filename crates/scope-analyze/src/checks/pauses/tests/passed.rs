// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! What lies in the pauses before each frame, on the seven entries of the kit and in random
//! captures.

use super::super::{Passed, Pause, Seen, passed_unplaced};
use super::kit::seven;
use super::*;

/// The placement on `schedule` of segments of `lengths` frames, the first frame on position
/// `opening`, with `sizes` entries in the pauses between them.
fn placed(schedule: &Schedule, opening: usize, lengths: &[usize], sizes: &[u64]) -> Pauses {
    let segment = |&length: &usize| {
        let seen = |i| Seen {
            vl: None,
            stamp_ns: 0,
            losses_before: u64::from(i == 0),
        };
        (0..length).map(seen)
    };
    let frames: Vec<Seen> = lengths.iter().flat_map(segment).collect();
    Pauses::as_given(schedule.clone(), &frames, opening, sizes)
}

/// The VL of the entry of each frame of `placed`.
fn own_vls(placed: &Pauses) -> Vec<Option<usize>> {
    placed.frames.iter().map(|f| Some(f.entry.vl)).collect()
}

/// The pauses before each frame of `placed` and the entries of its VL lost in them, the frames of
/// the VLs `vls`.
fn passed_of(placed: &Pauses, vls: &[Option<usize>]) -> Vec<(usize, u64)> {
    let of = |p: Passed| (p.pauses, p.lost.unwrap());
    placed.passed(vls).into_iter().map(of).collect()
}

/// Verifies TOR-TXCAP-037, 038, 040, 101.
#[test]
fn without_a_pause_nothing_is_lost() {
    let p = placed(&seven(), 3, &[16], &[]);
    assert_eq!(passed_of(&p, &own_vls(&p)), [(0, 0); 16]);
}

/// Verifies TOR-TXCAP-037, 038, 040, 101: a pause of size 0 parts segments and loses no entry.
#[test]
fn a_pause_without_an_entry_counts_and_loses_nothing() {
    let p = placed(&seven(), 5, &[3, 4], &[0]);
    let want = [&[(0, 0); 3][..], &[(1, 0); 4]].concat();
    assert_eq!(passed_of(&p, &own_vls(&p)), want);
}

/// Verifies TOR-TXCAP-037, 038, 040, 101. The VLs of the seven entries are 0, 1, 0, 2, 0, 1, 0.
#[test]
fn the_entries_lost_are_those_of_the_vl_of_the_frame_in_every_pause_before_it() {
    // Frames on 0 to 2; 3 to 5 lost; frames on 6 and 7; 8 to 10 lost; frames on 11 to 16.
    let p = placed(&seven(), 0, &[3, 2, 6], &[3, 3]);
    let vls = [0, 1, 0, 0, 0, 0, 1, 0, 0, 1, 0].map(Some);
    assert_eq!(own_vls(&p), vls);
    let before = [(0, 0); 3];
    let between = [(1, 1); 2];
    // Of 3 to 5 and 8 to 10 VL 0 has the entries 4 and 9, VL 1 the entries 5 and 8.
    let after = [(2, 2); 6];
    let want = [&before[..], &between, &after].concat();
    assert_eq!(passed_of(&p, &vls), want);
    // The frame on 11 as one of VL 2, which has the entries 3 and 10 there.
    let mut other = vls;
    other[5] = Some(2);
    assert_eq!(passed_of(&p, &other), want);
}

/// Verifies TOR-TXCAP-037, 038, 040, 101.
#[test]
fn two_pauses_one_frame_apart_add_up() {
    // Frames on 0, 2 and 4 to 6: the entries 1 (VL 1) and 3 (VL 2) are lost.
    let p = placed(&seven(), 0, &[1, 1, 3], &[1, 1]);
    let want = [(0, 0), (1, 0), (2, 0), (2, 1), (2, 0)];
    assert_eq!(passed_of(&p, &own_vls(&p)), want);
}

/// Verifies TOR-TXCAP-037, 038, 101.
#[test]
fn a_pause_over_several_periods_loses_their_entries() {
    // Frames on 0 to 6 and, three periods and an entry later, on 29 to 34 (1 to 6 of a period).
    let p = placed(&seven(), 0, &[7, 6], &[22]);
    let passed = passed_of(&p, &own_vls(&p));
    assert_eq!(passed[..7], [(0, 0); 7]);
    let (of_0, of_1, of_2) = ((1, 13), (1, 6), (1, 3));
    assert_eq!(passed[7..], [of_1, of_0, of_2, of_0, of_1, of_0]);
}

/// Verifies TOR-TXCAP-037, 038, 101.
#[test]
fn a_frame_on_an_entry_of_another_vl_is_no_loss_of_that_vl() {
    // Frames on 0 to 6, VL 1 on the entries 0 and 2 of VL 0; 7 to 9 lost; frames on 10 to 13.
    let p = placed(&seven(), 0, &[7, 4], &[3]);
    let mut vls = own_vls(&p);
    vls[0] = Some(1);
    vls[2] = Some(1);
    let passed = passed_of(&p, &vls);
    assert_eq!(passed[..7], [(0, 0); 7]);
    // VL 0 has the entries 7 and 9 of the pause, VL 1 the entry 8, VL 2 none.
    assert_eq!(passed[7..], [(1, 0), (1, 2), (1, 1), (1, 2)]);
}

/// Verifies TOR-TXCAP-037, 038, 040, 101.
#[test]
fn a_frame_of_no_vl_has_its_pauses_and_no_loss() {
    let p = placed(&seven(), 0, &[3, 4], &[7]);
    let mut vls = own_vls(&p);
    vls[0] = None;
    vls[3] = None;
    let passed = passed_of(&p, &vls);
    // Frames on 10 to 13: a whole period lost, 4 entries of VL 0 and 2 of VL 1.
    assert_eq!(passed[..3], [(0, 0); 3]);
    assert_eq!(passed[3..], [(1, 0), (1, 4), (1, 2), (1, 4)]);
}

/// Verifies TOR-TXCAP-037, 038, 040, 101, 114: pause by pause, the entries of the VL at its
/// positions.
#[test]
fn in_random_captures_the_entries_lost_are_the_sum_over_the_pauses() {
    let (mut losing, mut elsewhere) = (0, 0);
    for seed in 0..5000 {
        let mut random = Random(seed);
        let table_vls = random_vls(&mut random);
        let s = Schedule::new(entries_of(&table_vls).unwrap());
        let mut draw = |n: usize| random.below(u32::try_from(n).unwrap()) as usize;
        let opening = draw(s.len());
        let lengths: Vec<usize> = (0..=draw(5)).map(|_| 1 + draw(12)).collect();
        let most = 1 + draw(3) * s.len();
        let sizes: Vec<u64> = lengths[1..].iter().map(|_| draw(most) as u64).collect();
        let p = placed(&s, opening, &lengths, &sizes);
        let mut vls = own_vls(&p);
        for vl in &mut vls {
            match draw(8) {
                0 => *vl = None,
                1 => *vl = Some(draw(table_vls.len())),
                _ => {}
            }
        }
        let passed = p.passed(&vls);
        assert_eq!(passed.len(), vls.len());
        let unplaced = passed_unplaced(&p.pauses, vls.len());
        assert_eq!(unplaced.len(), vls.len());
        for (i, (&vl, passed)) in vls.iter().zip(&passed).enumerate() {
            let before: Vec<_> = p.pauses.iter().filter(|pause| pause.after <= i).collect();
            let entries = |vl| -> u64 {
                let from = |pause: &Pause| p.frames[pause.before].position + 1;
                let lost = |pause: &&Pause| {
                    let size = pause.size.unwrap();
                    s.entry_count(vl, from(pause), size).unwrap()
                };
                before.iter().map(lost).sum()
            };
            let want = Passed {
                pauses: before.len(),
                lost: Some(vl.map_or(0, entries)),
            };
            assert_eq!(*passed, want, "seed {seed}, frame {i}");
            // Without a placement (114) the pauses are the same and what is lost is not known.
            assert_eq!(
                unplaced[i],
                Passed { lost: None, ..want },
                "seed {seed}, frame {i}"
            );
            losing += u32::from(want.lost > Some(0));
            elsewhere += u32::from(vl.is_some_and(|vl| vl != p.frames[i].entry.vl));
        }
    }
    assert!(losing > 10_000 && elsewhere > 5000, "{losing} {elsewhere}");
}
