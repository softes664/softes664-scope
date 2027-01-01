// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! Whole runs in which no placement fits, or none was taken, but one is told (TOR-TXCAP-148, 149,
//! 151): all detail lines of their result files, worked by hand.
//!
//! A period of the kit's table has the entries 0, 1, 2 and 4 of network A at 1, 2, 3 and 67 ms, of
//! the VLs 17, 18, 19 and 19; its frames begin at 1 s. J is 76 160 ns, Ls 80 161 ns.

use super::codes::{detail, setup_of, three_periods};
use super::result::ran;
use super::*;
use crate::result::file::tests::Faults;

/// Asserts that the run on `setup` fails, that the option changes nothing of its output, and that
/// the detail lines of its file are `want`.
#[track_caller]
fn assert_detail(setup: &Setup, want: &[&str]) {
    let (lines, status) = setup.run();
    assert_eq!(status, 1, "{lines:?}");
    let output = lines.join("\n") + "\n";
    assert_eq!(ran(setup, Faults::default()).output, output);
    assert_eq!(detail(setup), want);
}

/// The capture of `recs` of the kit's table without a loss.
fn capture(recs: &[Rec]) -> Setup {
    setup_of(&testkit::sample(), recs, &[])
}

/// Three periods whose fourth frame, of VL 19 at 67 ms, is 5 ms late.
pub(super) fn one_late() -> Setup {
    let mut recs = three_periods();
    recs[3].stamp_ns += 5_000_000;
    capture(&recs)
}

/// Three periods without the frame of VL 18 in the second one, at 130 ms.
pub(super) fn one_missing() -> Setup {
    let mut recs = three_periods();
    recs.remove(5);
    capture(&recs)
}

/// Three periods with that frame twice, 40 us apart.
pub(super) fn one_twice() -> Setup {
    let mut recs = three_periods();
    let mut again = recs[5].clone();
    again.stamp_ns += 40_000;
    recs.insert(6, again);
    capture(&recs)
}

/// The frame of VL 19 has 59 ms to the next one of its VL, too few for the BAG of 64 ms: that has
/// no reason of its own, as the frame is told against the schedule.
#[test]
fn tor_txcap_148_151_152_a_late_frame_is_told_with_its_distance() {
    let want = [
        "placement fits=no",
        "part frames=12 openings=1",
        "section frames=12 rate_ppb=0.00 spread_ns=0",
        "frame 1 0 0 0",
        "frame 2 0 1 0",
        "frame 3 0 2 0",
        "frame 4 0 4 5000000",
        "frame 5 1 0 0",
        "frame 6 1 1 0",
        "frame 7 1 2 0",
        "frame 8 1 4 0",
        "frame 9 2 0 0",
        "frame 10 2 1 0",
        "frame 11 2 2 0",
        "frame 12 2 4 0",
        "reason failure TIME-015 TOR-TXCAP-151 frame 4 vl=0x0013 distance=5000000",
        "reason failure TIME-013 TOR-TXCAP-050 run",
    ];
    let setup = one_late();
    let (lines, _) = setup.run();
    let is_091 = |l: &String| l.starts_with("FAIL TOR-TXCAP-091 frame 7 ");
    assert!(lines.iter().any(is_091), "{lines:?}");
    assert_detail(&setup, &want);
}

/// The next frame of the VL has another sequence number than the one after the last.
#[test]
fn tor_txcap_149_an_entry_without_a_frame_is_told_at_its_place() {
    let want = [
        "placement fits=no",
        "part frames=11 openings=1",
        "section frames=11 rate_ppb=0.00 spread_ns=0",
        "frame 1 0 0 0",
        "frame 2 0 1 0",
        "frame 3 0 2 0",
        "frame 4 0 4 0",
        "frame 5 1 0 0",
        "frame 6 1 2 0",
        "frame 7 1 4 0",
        "frame 8 2 0 0",
        "frame 9 2 1 0",
        "frame 10 2 2 0",
        "frame 11 2 4 0",
        "reason failure SEQ-001 TOR-TXCAP-040 frame 9 found=2 expected=1 before=2",
        "reason failure TIME-016 TOR-TXCAP-149 entry 1 1 1 count=1 vl=0x0012 at=1.130000000",
        "reason failure TIME-013 TOR-TXCAP-050 run",
    ];
    assert_detail(&one_missing(), &want);
}

/// The frame of VL 18 in the third of four periods is missing and one of VL 19 late.
#[test]
fn tor_txcap_149_151_a_late_and_a_missing_frame_are_told_apart() {
    let mut recs = testkit::recs(&testkit::run(&testkit::sample(), 4));
    recs[3].stamp_ns += 5_000_000;
    recs.remove(9);
    let want = [
        "placement fits=no",
        "part frames=15 openings=1",
        "section frames=15 rate_ppb=0.00 spread_ns=0",
        "frame 1 0 0 0",
        "frame 2 0 1 0",
        "frame 3 0 2 0",
        "frame 4 0 4 5000000",
        "frame 5 1 0 0",
        "frame 6 1 1 0",
        "frame 7 1 2 0",
        "frame 8 1 4 0",
        "frame 9 2 0 0",
        "frame 10 2 2 0",
        "frame 11 2 4 0",
        "frame 12 3 0 0",
        "frame 13 3 1 0",
        "frame 14 3 2 0",
        "frame 15 3 4 0",
        "reason failure TIME-015 TOR-TXCAP-151 frame 4 vl=0x0013 distance=5000000",
        "reason failure SEQ-001 TOR-TXCAP-040 frame 13 found=3 expected=2 before=6",
        "reason failure TIME-016 TOR-TXCAP-149 entry 1 2 1 count=1 vl=0x0012 at=1.258000000",
        "reason failure TIME-013 TOR-TXCAP-050 run",
    ];
    assert_detail(&capture(&recs), &want);
}

/// Both are in range, so nobody can tell which is the one too many. They are closer than the BAG
/// allows, which has no reason of its own. The rate stays 0: the other frames lie on both sides of
/// the one 40 us above them.
#[test]
fn tor_txcap_149_152_an_entry_of_two_frames_is_told_and_not_the_frames() {
    let want = [
        "placement fits=no",
        "part frames=13 openings=1",
        "section frames=13 rate_ppb=0.00 spread_ns=40000",
        "frame 1 0 0 0",
        "frame 2 0 1 0",
        "frame 3 0 2 0",
        "frame 4 0 4 0",
        "frame 5 1 0 0",
        "frame 6 1 1 0",
        "frame 7 1 1 40000",
        "frame 8 1 2 0",
        "frame 9 1 4 0",
        "frame 10 2 0 0",
        "frame 11 2 1 0",
        "frame 12 2 2 0",
        "frame 13 2 4 0",
        "reason failure SEQ-001 TOR-TXCAP-040 frame 7 found=1 expected=2 before=6",
        "reason failure TIME-017 TOR-TXCAP-149 entry 1 1 1 count=2 vl=0x0012 at=1.130000000",
        "reason failure TIME-013 TOR-TXCAP-050 run",
    ];
    assert_detail(&one_twice(), &want);
}

/// The frame of VL 18 in the second period names VL 0x99, which the table does not have.
#[test]
fn tor_txcap_148_a_frame_of_no_vl_is_a_stray_one() {
    let mut recs = three_periods();
    recs[5].data[5] = 0x99;
    let want = [
        "placement fits=no",
        "part frames=12 openings=1",
        "section frames=12 rate_ppb=0.00 spread_ns=0",
        "frame 1 0 0 0",
        "frame 2 0 1 0",
        "frame 3 0 2 0",
        "frame 4 0 4 0",
        "frame 5 1 0 0",
        "stray 6",
        "frame 7 1 2 0",
        "frame 8 1 4 0",
        "frame 9 2 0 0",
        "frame 10 2 1 0",
        "frame 11 2 2 0",
        "frame 12 2 4 0",
        "reason failure ETH-004 TOR-TXCAP-031 frame 6 found=0x0099",
        "reason failure SEQ-001 TOR-TXCAP-040 frame 10 found=2 expected=1 before=2",
        "reason failure TIME-016 TOR-TXCAP-149 entry 1 1 1 count=1 vl=0x0012 at=1.130000000",
        "reason failure TIME-013 TOR-TXCAP-050 run",
    ];
    assert_detail(&capture(&recs), &want);
}

/// The frames 0 to 8 and 20 to 28 of the kit's run between two records of another sender, a loss
/// marked between: the 11 entries from that of VL 18 in the third period on were lost with the
/// link. The second frame of VL 17 comes 60 ms too early, so in a capture with a pause none is
/// taken.
pub(super) fn one_early_and_a_pause() -> Setup {
    no_placement::capture(&[0..9, 20..29], 60_000_000)
}

/// See [`one_early_and_a_pause`].
#[test]
fn tor_txcap_148_149_where_no_placement_is_taken_one_can_be_told() {
    let want = [
        "placement fits=none",
        "part frames=18 openings=1",
        "section frames=18 rate_ppb=0.00 spread_ns=0",
        "frame 2 0 0 0",
        "frame 3 0 1 0",
        "frame 4 0 2 0",
        "frame 5 0 4 0",
        "frame 6 1 0 -60000000",
        "frame 7 1 1 0",
        "frame 8 1 2 0",
        "frame 9 1 4 0",
        "frame 10 2 0 0",
        "frame 11 5 0 0",
        "frame 12 5 1 0",
        "frame 13 5 2 0",
        "frame 14 5 4 0",
        "frame 15 6 0 0",
        "frame 16 6 1 0",
        "frame 17 6 2 0",
        "frame 18 6 4 0",
        "frame 19 7 0 0",
        "lost 1 2 1 11 1.258000000",
        "reason failure TIME-014 TOR-TXCAP-151 frame 6 vl=0x0011 distance=-60000000",
        "reason not-judged MSG-011 TOR-TXCAP-036 run",
        "reason not-judged MSG-012 TOR-TXCAP-037 run",
        "reason not-judged MSG-013 TOR-TXCAP-038 run",
        "reason not-judged MSG-014 TOR-TXCAP-043 run",
        "reason not-judged SEQ-006 TOR-TXCAP-077 run",
        "reason not-judged SEQ-007 TOR-TXCAP-101 run",
        "reason not-judged TIME-004 TOR-TXCAP-050 run",
        "reason not-judged TIME-005 TOR-TXCAP-094 run",
        "reason not-judged TIME-006 TOR-TXCAP-095 run",
        "reason not-judged UDP-007 TOR-TXCAP-035 run",
    ];
    assert_detail(&one_early_and_a_pause(), &want);
}

/// Three periods sent 183 ns a ms too fast, their ninth frame, of VL 17 at 257 ms, 575 us late. The
/// slowest rate allowed is 105 000 / (10^9 + 10^5) below 0: -104 989.50 ppb. Under it a frame
/// has 183 - 104.9895 = 78.0105 ns less a ms, so the delay is 0 at the last one, at 323 ms: the
/// spread is 322 x 78.0105 = 25 119.4 ns, and the ninth is 575 000 + 66 x 78.0105 = 580 148.7 ns
/// after its entry.
#[test]
fn tor_txcap_148_the_rate_stays_within_the_bounds_of_the_clocks() {
    let mut recs = three_periods();
    for rec in &mut recs {
        rec.stamp_ns -= (rec.stamp_ns - testkit::T0_NS) / 1_000_000 * 183;
    }
    recs[8].stamp_ns += 575_000;
    let lines = detail(&capture(&recs));
    let section = "section frames=12 rate_ppb=-104989.50 spread_ns=25120";
    assert_eq!(lines[2], section);
    assert_eq!(lines[3], "frame 1 0 0 25120");
    assert_eq!(lines[11], "frame 9 2 0 580149");
    assert_eq!(lines[14], "frame 12 2 4 0");
    let reasons = [
        "reason failure TIME-015 TOR-TXCAP-151 frame 9 vl=0x0011 distance=580149",
        "reason failure TIME-013 TOR-TXCAP-050 run",
    ];
    assert_eq!(lines[15..], reasons);
}
