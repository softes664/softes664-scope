// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! 040 on runs of the test kit, each with one change.
//!
//! In the sample run the records are, per period: VL 17 (one frame), VL 18 (one frame), the two
//! fragments of VL 19. The SN of a VL runs 0, 1, ..., 255, 1, ...

use super::*;
use crate::checks::Placement;

/// Records per period of the sample run.
const PER_PERIOD: usize = 4;

/// Asserts that 040 has one judging line at each record of `at` on table `t` and `recs` and no
/// other line; gives the lines.
fn only_at(t: &Table, recs: &[Rec], at: &[usize]) -> Vec<String> {
    judged_only_at(&[40], t, recs, &[(40, at)])
}

/// `recs` with the SN (last byte) of record `i` set to `sn`.
fn with_sn(mut recs: Vec<Rec>, i: usize, sn: u8) -> Vec<Rec> {
    *recs[i].data.last_mut().unwrap() = sn;
    recs
}

#[test]
fn a_valid_run_gives_no_line_of_040() {
    for t in [testkit::sample(), big()] {
        only_at(&t, &valid(&t, 3), &[]);
    }
}

#[test]
fn the_numbers_wrap_from_255_to_1() {
    let t = testkit::sample();
    let recs = valid(&t, 130);
    // The 257th frame of VL 19 is the first fragment of period 128.
    let at = 128 * PER_PERIOD + VL19;
    assert_eq!(
        (recs[at - 3].data.last(), recs[at].data.last()),
        (Some(&255), Some(&1))
    );
    only_at(&t, &recs, &[]);
}

#[test]
fn numbers_one_higher_from_a_frame_on_fail_040_once() {
    let t = testkit::sample();
    let mut recs = valid(&t, 5);
    let from = 2 * PER_PERIOD + VL18;
    for r in recs.iter_mut().skip(from).step_by(PER_PERIOD) {
        *r.data.last_mut().unwrap() += 1;
    }
    let lines = only_at(&t, &recs, &[from]);
    assert!(lines[0].contains("sequence number 3"), "{lines:?}");
    assert!(lines[0].contains("VL 18"), "{lines:?}");
}

/// `recs` with the numbers of every `step`-th record from `from` on running on from `first`.
fn numbered(mut recs: Vec<Rec>, (from, step): (usize, usize), first: u8) -> Vec<Rec> {
    let mut sn = first;
    for r in recs.iter_mut().skip(from).step_by(step) {
        *r.data.last_mut().unwrap() = sn;
        sn = sn.checked_add(1).unwrap_or(1);
    }
    recs
}

/// Verifies TOR-TXCAP-040.
#[test]
fn a_vl_may_begin_with_any_number() {
    let t = testkit::sample();
    for first in 0..=255 {
        let recs = numbered(valid(&t, 3), (VL17, PER_PERIOD), first);
        only_at(&t, &recs, &[]);
    }
}

/// Verifies TOR-TXCAP-040.
#[test]
fn the_number_of_a_first_frame_binds_the_next() {
    let t = testkit::sample();
    let recs = with_sn(valid(&t, 3), VL17, 1);
    let lines = only_at(&t, &recs, &[PER_PERIOD + VL17]);
    assert!(lines[0].contains("sequence number 1 is not 2"), "{lines:?}");
}

#[test]
fn a_wrong_number_fails_040_at_it_and_at_the_next() {
    let t = testkit::sample();
    let at = 2 * PER_PERIOD + VL18;
    for wrong in [0, 1, 3, 255] {
        let recs = with_sn(valid(&t, 5), at, wrong);
        only_at(&t, &recs, &[at, at + PER_PERIOD]);
    }
}

/// Verifies TOR-TXCAP-040.
#[test]
fn the_numbers_of_two_vls_are_judged_apart() {
    let t = testkit::sample();
    let recs = numbered(valid(&t, 4), (VL17, PER_PERIOD), 200);
    let recs = numbered(recs, (VL18, PER_PERIOD), 100);
    only_at(&t, &recs, &[]);
    let at = PER_PERIOD + VL18;
    only_at(&t, &with_sn(recs, at, 7), &[at, at + PER_PERIOD]);
}

#[test]
fn a_0_after_255_fails_040_at_it_and_at_the_next() {
    let t = testkit::sample();
    let at = 128 * PER_PERIOD + VL19;
    let recs = with_sn(valid(&t, 130), at, 0);
    let lines = only_at(&t, &recs, &[at, at + 1]);
    assert!(lines[0].contains("successor of 255"), "{lines:?}");
}

#[test]
fn a_removed_frame_fails_040_at_the_next_frame_of_its_vl() {
    let t = testkit::sample();
    let recs = without(valid(&t, 3), PER_PERIOD + VL17);
    // VL 17's frame of the third period now sits one record earlier.
    let next = 2 * PER_PERIOD + VL17 - 1;
    only_at(&t, &recs, &[next]);
}

#[test]
fn a_frame_sent_twice_fails_040_at_the_copy() {
    let t = testkit::sample();
    let recs = valid(&t, 3);
    let id = id_of(&recs[PER_PERIOD + VL17].data);
    let recs = with_copy(recs, PER_PERIOD + VL17, 300_000, id);
    let copy = PER_PERIOD + VL17 + 1;
    only_at(&t, &recs, &[copy]);
}

#[test]
fn the_number_of_a_frame_too_short_for_its_ip_data_is_its_last_byte() {
    let t = testkit::sample();
    let mut recs = valid(&t, 3);
    let i = PER_PERIOD + VL19;
    recs[i].data.truncate(100);
    let sn = recs[i].data[99];
    let lines = of(40, &lines_of(&t, &recs));
    assert_eq!(lines.len(), 2, "{lines:?}");
    assert!(lines[0].starts_with(&format!("FAIL TOR-TXCAP-040 {} ", place_of(&recs, i))));
    assert!(
        lines[0].contains(&format!("sequence number {sn} ")),
        "{lines:?}"
    );
    // The next frame of VL 19 is judged against that number.
    assert!(
        lines[1].contains(&format!("the successor of {sn} ")),
        "{lines:?}"
    );
}

#[test]
fn a_step_across_a_pause_gives_no_line_of_040() {
    let t = testkit::sample();
    let all = valid(&t, 6);
    // Whole periods from the second on are lost: one, then three.
    for lost in [1, 3] {
        let after = PER_PERIOD;
        let mut recs = all.clone();
        recs.drain(after..after + lost * PER_PERIOD);
        let size = u64::try_from(lost * PER_PERIOD).unwrap();
        assert_eq!(failing_over(check_040, &t, &recs, &[(after, size)]), []);
        // The same records without a mark fail at the first frame of each VL after the gap.
        only_at(&t, &recs, &[after + VL17, after + VL18, after + VL19]);
    }
}

#[test]
fn a_step_across_a_pause_without_an_entry_gives_no_line_of_040() {
    let t = testkit::sample();
    let after = 2 * PER_PERIOD;
    // From the pause on VL 17 runs from another number.
    let recs = numbered(valid(&t, 5), (after + VL17, PER_PERIOD), 90);
    assert_eq!(failing_over(check_040, &t, &recs, &[]), [after + VL17]);
    assert_eq!(failing_over(check_040, &t, &recs, &[(after, 0)]), []);
    // Two pauses between the same two frames of the VL.
    let two = [(after - 1, 0), (after, 0)];
    assert_eq!(failing_over(check_040, &t, &recs, &two), []);
}

/// Verifies TOR-TXCAP-040.
#[test]
fn the_first_two_frames_after_a_pause_are_judged_again() {
    let t = testkit::sample();
    let after = 2 * PER_PERIOD;
    let next = after + PER_PERIOD + VL17;
    let recs = with_sn(valid(&t, 5), next, 90);
    let failing = failing_over(check_040, &t, &recs, &[(after, 0)]);
    assert_eq!(failing, [next, next + PER_PERIOD]);
    // The pause lies after the frame of VL 17: it hides the step to the next, not the one after.
    let failing = failing_over(check_040, &t, &recs, &[(after + VL18, 0)]);
    assert_eq!(failing, [next + PER_PERIOD]);
}

/// The indices of the records of `recs` at which 040 fails in a run on the sample table, a loss
/// marked on each of `marks`; the run must take no placement.
fn failing_unplaced(recs: &[Rec], marks: &[usize]) -> Vec<usize> {
    let marks: Vec<(usize, u32)> = marks.iter().map(|&record| (record, 1)).collect();
    let file = testkit::marked_file(recs, &marks);
    let inputs = testkit::inputs_of(&testkit::sample(), &file).unwrap();
    assert!(matches!(inputs.placement, Placement::NotTaken(_)));
    let index = |f: &Failure| (0..recs.len()).find(|&i| testkit::place(recs, i) == f.place);
    let failures = check_040(&inputs).failures;
    failures.iter().map(|f| index(f).unwrap()).collect()
}

/// Verifies TOR-TXCAP-040, 114: in a run without a placement a wrong step fails, but not one across
/// a pause.
#[test]
fn tor_txcap_040_114_without_a_placement_the_steps_within_a_segment_are_judged() {
    let after = 2 * PER_PERIOD;
    let mut recs = valid(&testkit::sample(), 5);
    // The second frame of VL 17 comes 1 ms too soon for its BAG.
    recs[PER_PERIOD + VL17].stamp_ns -= 1_000_000;
    let recs = numbered(recs, (after + VL17, PER_PERIOD), 90);
    // The next frame of VL 18 lies after the pause, that of VL 19 in the same segment.
    let recs = with_sn(recs, PER_PERIOD + VL18, 7);
    let late = after + PER_PERIOD + VL19;
    let recs = with_sn(recs, late, 200);
    let within = [PER_PERIOD + VL18, late, late + 1];
    assert_eq!(failing_unplaced(&recs, &[after]), within);
    // Two pauses between the same frames of a VL, and one more after the wrong number of VL 19.
    assert_eq!(failing_unplaced(&recs, &[after - 1, after]), within);
    assert_eq!(failing_unplaced(&recs, &[after, late + 1]), within[..2]);
    // Too few frames and no pause.
    assert_eq!(failing_unplaced(&recs[..after], &[]), within[..1]);
}
