// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The runs without a placement (TOR-TXCAP-114): frames closer than the BAG allows in a capture
//! with a pause or of too few frames, what counts as a pause, and the input errors that come after
//! it.
//!
//! The kit's table has four TX entries of network A in a period: VL 17, 18, 19 and 19 at 1, 2, 3
//! and 67 ms. Frame i of a run of it lies on the i-th, so record 4 is the second one of VL 17.

use std::ffi::OsString;
use std::path::Path;

use scope_decode::table::Table;

use super::super::counts::mismatch_lists;
use super::super::schedule::{Schedule, tx_entries};
use super::super::segments::segments;
use super::super::{Pause, Placement, PlacementError, Seen, Tolerances, seen};
use super::kit::equal_stamps;
use super::oracle::Text;
use super::*;
use crate::checks::testkit::{
    HOUR_NS, Rec, T0_NS, agent_capture, decoded, encode, inputs_of, least_step_ns, marked_capture,
    marked_file, rec, recs, run, sample, sample_every_ms, sample_most_jitter, set_clock, text,
};
use crate::cli::Net;

/// J of the kit's table, ns.
const SAMPLE_J_NS: i64 = 76_160;

/// J of [`one_entry`], ns: 40 000 and the 148 bytes of its VL at 80 ns.
const ONE_ENTRY_J_NS: i64 = 51_840;

/// How the placement of a run ends without an input error; a run without one has so many pauses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Taken {
    NoFrame,
    Not(usize),
    Placed,
}

use Taken::{NoFrame, Not, Placed};

/// How the placement of a run on table `t` and the capture `file` ends.
fn taken_of(t: &Table, file: &[u8]) -> Result<Taken, PlacementError> {
    inputs_of(t, file).map(|inputs| match inputs.placement {
        Placement::NoFrame => NoFrame,
        Placement::NotTaken(pauses) => Not(pauses.len()),
        Placement::Placed(_) => Placed,
    })
}

/// How the placement of a run on table `t` and `recs` ends, a loss marked on those of `marks`.
fn taken(t: &Table, recs: &[Rec], marks: &[usize]) -> Result<Taken, PlacementError> {
    let marks: Vec<(usize, u32)> = marks.iter().map(|&record| (record, 1)).collect();
    taken_of(t, &marked_file(recs, &marks))
}

/// The pauses of a run on table `t` and the capture `file`, which must have no placement.
fn pauses_not_placed(t: &Table, file: &[u8]) -> Vec<Pause> {
    match inputs_of(t, file).map(|inputs| inputs.placement) {
        Ok(Placement::NotTaken(pauses)) => pauses,
        Ok(_) => panic!("a placement"),
        Err(e) => panic!("{e}"),
    }
}

/// The kit's table with VL 17 alone: one TX entry in a period, at 1 ms.
fn one_entry() -> Table {
    only_vl_17(sample())
}

/// Table `t` with its first VL alone.
fn only_vl_17(mut t: Table) -> Table {
    t.vls.truncate(1);
    t.ports.truncate(1);
    t.entries.retain(|e| e.vl == 0);
    decoded(&t).table
}

/// The least step TOR-TXCAP-091 allows two frames whose BAGs add up to `apart_ns`, for a table of
/// `j_ns` and the kit's set-up of 2000 ns and 5000 ppb.
fn least_ns(apart_ns: i64, j_ns: i64) -> i64 {
    least_step_ns(apart_ns, j_ns, (2000, 5000))
}

/// Frames of VL 17 at `at_ns` from [`T0_NS`].
fn of_vl_17(at_ns: &[i64]) -> Vec<Rec> {
    let data = &run(&sample(), 1)[0].data;
    at_ns.iter().map(|at| rec(T0_NS + at, data)).collect()
}

/// The frames of five periods of the kit's table, the second one of VL 17 as soon after the first
/// as 091 allows, and `by_ns` sooner.
fn early(by_ns: i64) -> Vec<Rec> {
    let mut all = recs(&run(&sample(), 5));
    all[4].stamp_ns = all[0].stamp_ns + least_ns(PERIOD_NS, SAMPLE_J_NS) - by_ns;
    all
}

/// A record of another station with the stamp of `rec`.
fn foreign(rec: &Rec) -> Rec {
    let mut other = rec.clone();
    other.data[6] = 0;
    other
}

/// The error of a capture whose longest segment has `longest` frames.
fn none_long(longest: usize, needed: usize) -> Result<Taken, PlacementError> {
    Err(PlacementError::NoLongSegment { longest, needed })
}

/// Verifies TOR-TXCAP-114: without a pause a capture with a frame too soon has no placement below 2
/// x n + 1 frames, n the entries of a period, and one from there on.
#[test]
fn tor_txcap_114_too_few_frames_without_a_pause_are_not_placed() {
    let t = one_entry();
    let least = least_ns(PERIOD_NS, ONE_ENTRY_J_NS);
    for (at_ns, want) in [
        (&[][..], Ok(NoFrame)),
        (&[0], none_long(1, 3)),
        (&[0, least], none_long(2, 3)),
        (&[0, least - 1], Ok(Not(0))),
        (&[0, least, 2 * PERIOD_NS], Ok(Placed)),
        (&[0, least - 1, 2 * PERIOD_NS], Ok(Placed)),
    ] {
        assert_eq!(taken(&t, &of_vl_17(at_ns), &[]), want, "{at_ns:?}");
    }
    assert_eq!(taken(&sample(), &early(0)[..8], &[]), none_long(8, 9));
    assert_eq!(taken(&sample(), &early(1)[..8], &[]), Ok(Not(0)));
    assert_eq!(taken(&sample(), &early(0)[..9], &[]), Ok(Placed));
    assert_eq!(taken(&sample(), &early(1)[..9], &[]), Ok(Placed));
}

/// Verifies TOR-TXCAP-114: with a pause a capture with a frame too soon has no placement, however
/// long its segments are.
#[test]
fn tor_txcap_114_a_capture_with_a_pause_is_not_placed() {
    let t = sample();
    assert_eq!(taken(&t, &early(0), &[9]), Ok(Placed));
    for (frames, marks) in [(20, &[9][..]), (20, &[5, 11]), (18, &[9]), (9, &[8])] {
        let recs = &early(1)[..frames];
        assert_eq!(taken(&t, recs, marks), Ok(Not(marks.len())), "{marks:?}");
    }
}

/// Verifies TOR-TXCAP-114: no placement is taken either where one size of the pause would fit.
#[test]
fn tor_txcap_114_a_pause_of_one_fitting_size_is_not_placed() {
    // A clock 450 ppm fast makes 256 ms 115 200 ns shorter, of which 107 037 are allowed, and 128
    // ms, the step over the pause among them, 57 600 of 93 598. Every frame lies on the clock map.
    let t = sample();
    let mut all = recs(&run(&t, 6));
    for rec in &mut all {
        rec.stamp_ns -= (rec.stamp_ns - T0_NS) / 100_000 * 45;
    }
    let cut = [&all[..9], &all[12..21]].concat();
    let file = marked_file(&cut, &[(9, 1)]);
    assert_eq!(taken_of(&t, &file), Ok(Not(1)));
    let inputs = inputs_of(&t, &file).unwrap();
    let frames = seen(&inputs.capture, &inputs.board);
    let text = Text {
        schedule: &Schedule::new(tx_entries(&t, Net::A)),
        segments: &segments(&frames),
        tolerances: &Tolerances::of(&inputs.limits, &inputs.capture.setup),
        drops: false,
        left_out: &[],
    };
    assert_eq!(text.fitting(), [(0, vec![3])]);
}

/// Verifies TOR-TXCAP-093, 114: a pause lies between two ES frames only, so losses before the first
/// and after the last one, marked or in the totals alone, leave a capture without one.
#[test]
fn tor_txcap_114_losses_outside_the_frames_are_no_pause() {
    let t = sample();
    let frames = &early(1)[..9];
    let (before, after) = (foreign(&frames[0]), foreign(&frames[8]));
    let around = [
        &[before.clone(), before][..],
        frames,
        &[after.clone(), after.clone()],
    ]
    .concat();
    for marks in [&[0][..], &[1], &[0, 1, 2], &[11], &[12], &[0, 2, 11, 12]] {
        assert_eq!(taken(&t, &around, marks), Ok(Placed), "{marks:?}");
        // Below 2 x n + 1 frames there is no placement and no pause either.
        let mut fewer = around.clone();
        fewer.remove(10);
        fewer.push(after.clone());
        assert_eq!(taken(&t, &fewer, marks), Ok(Not(0)), "{marks:?}");
    }
    let mut capture = agent_capture(frames, true);
    capture.set_totals(3, 0);
    assert_eq!(taken_of(&t, &capture.bytes()), Ok(Placed));
}

/// Verifies TOR-TXCAP-093, 114: losses marked on a record of another station between two ES frames
/// are a pause.
#[test]
fn tor_txcap_114_losses_on_a_record_between_two_frames_are_a_pause() {
    let t = sample();
    let mut all = early(1)[..9].to_vec();
    all.insert(6, foreign(&all[5]));
    assert_eq!(taken(&t, &all, &[]), Ok(Placed));
    let file = marked_file(&all, &[(6, 40), (7, 2)]);
    let pause = Pause {
        before: 5,
        after: 6,
        losses: 42,
        step_ns: 1_000_000,
        size: None,
    };
    assert_eq!(pauses_not_placed(&t, &file), [pause]);
}

/// Verifies TOR-TXCAP-114: two frames on both sides of the pause are a pair of 091 as any other.
#[test]
fn tor_txcap_114_the_early_pair_may_lie_across_the_pause() {
    let t = one_entry();
    let last = 2 * PERIOD_NS + least_ns(PERIOD_NS, ONE_ENTRY_J_NS);
    let to = |last_ns| of_vl_17(&[0, PERIOD_NS, 2 * PERIOD_NS, last_ns]);
    assert_eq!(taken(&t, &to(last), &[3]), Ok(Placed));
    assert_eq!(taken(&t, &to(last - 1), &[3]), Ok(Not(1)));
    assert_eq!(taken(&t, &to(last - 1), &[]), Ok(Placed));
}

/// Verifies TOR-TXCAP-110, 114: a frame of no VL is one of the 2 x n + 1, one of another station
/// not.
#[test]
fn tor_txcap_114_the_frames_of_the_end_system_count_whatever_their_vl() {
    let t = one_entry();
    let least = least_ns(PERIOD_NS, ONE_ENTRY_J_NS);
    let all = of_vl_17(&[0, least - 1, least]);
    let mut no_vl = all.clone();
    no_vl[2].data[5] = 0x99;
    assert_eq!(taken(&t, &no_vl, &[]), Ok(Placed));
    let other = [&all[..2], &[foreign(&all[2])]].concat();
    assert_eq!(taken(&t, &other, &[]), Ok(Not(0)));
}

/// Verifies TOR-TXCAP-110, 112, 114: with a frame too soon neither a segment too short nor a pause
/// too long is an input error, and 1 ns later each is.
#[test]
fn tor_txcap_110_112_114_a_frame_too_soon_comes_before_the_input_errors() {
    let t = one_entry();
    let least = least_ns(PERIOD_NS, ONE_ENTRY_J_NS);
    let end = 2 * PERIOD_NS;
    let step_ns = HOUR_NS + 1;
    let long = |second| taken(&t, &of_vl_17(&[0, second, end, end + step_ns]), &[3]);
    let too_long = PlacementError::PauseTooLong { pause: 1, step_ns };
    assert_eq!(long(least), Err(too_long));
    assert_eq!(long(least - 1), Ok(Not(1)));

    let short = |by_ns| taken(&sample(), &early(by_ns)[..12], &[9]);
    let too_short = PlacementError::SegmentTooShort {
        segment: 2,
        frames: 3,
        needed: 4,
    };
    assert_eq!(short(0), Err(too_short));
    assert_eq!(short(1), Ok(Not(1)));

    let none = |by_ns| taken(&sample(), &early(by_ns)[..16], &[8]);
    assert_eq!(none(0), none_long(8, 9));
    assert_eq!(none(1), Ok(Not(1)));
}

/// Verifies TOR-TXCAP-099, 114: with a frame too soon two fitting sizes of a pause are no input
/// error, and 1 ns later they are.
#[test]
fn tor_txcap_099_114_a_frame_too_soon_comes_before_two_fitting_sizes() {
    // VL 17 every ms with the largest J. The End System is fast throughout, so that the last of the
    // first 257 frames comes as soon after the first as 091 allows.
    let t = only_vl_17(sample_most_jitter());
    let span_ns = least_ns(256 * 1_000_000, 500_000);
    let at = |entry: i64| entry * span_ns / 256;
    let two = |by_ns: i64| {
        // The entries 0 to 256 and, after a pause of 253, 510 to 637.
        let mut at_ns: Vec<i64> = (0..257).chain(510..638).map(at).collect();
        at_ns[256] -= by_ns;
        taken(&t, &of_vl_17(&at_ns), &[257])
    };
    assert_eq!(two(0), Err(PlacementError::NotUnique));
    assert_eq!(two(1), Ok(Not(1)));
}

/// Verifies TOR-TXCAP-012, 114: a run without a placement gives a pause before every marked frame
/// and makes no list of mismatches, which has a number per TX entry for every segment: with a mark
/// on each frame of a long capture, which no gate refuses here, these lists would need far more
/// than the memory of the host. A run with a placement makes one per segment.
#[test]
fn tor_txcap_012_114_a_run_without_a_placement_keeps_nothing_per_segment_and_entry() {
    let t = sample_every_ms();
    assert_eq!(Schedule::new(tx_entries(&t, Net::A)).repeat_len(), 131);
    let all = recs(&run(&t, 4));
    let lists_before = mismatch_lists();
    assert_eq!(taken(&t, &all, &[263]), Ok(Placed));
    assert_eq!(mismatch_lists() - lists_before, 2);

    // Every frame with the stamp of the first.
    let frames = 300;
    let all: Vec<Rec> = all[..frames].iter().map(|r| rec(T0_NS, &r.data)).collect();
    let marks: Vec<(usize, u32)> = (0..frames).map(|record| (record, 2)).collect();
    let pause = |after| Pause {
        before: after - 1,
        after,
        losses: 2,
        step_ns: 0,
        size: None,
    };
    let want: Vec<Pause> = (1..frames).map(pause).collect();
    let lists_before = mismatch_lists();
    assert_eq!(pauses_not_placed(&t, &marked_file(&all, &marks)), want);
    assert_eq!(mismatch_lists() - lists_before, 0);
}

/// The table of a VL sent every ms from 0.5 ms on, J 500 000 ns, and the capture of `frames` of it,
/// their numbers one after the other, by a clock of the error `acc_ns` and no rate error: the files
/// of a run.
fn files_of(frames: &[Seen], acc_ns: i64) -> (Vec<u8>, Vec<u8>) {
    let mut t = only_vl_17(sample_most_jitter());
    t.entries.iter_mut().for_each(|e| e.time_us += 500);
    let t = decoded(&t).table;
    assert_eq!(tx_entries(&t, Net::A), entries_of(&[(1000, 500)]).unwrap());
    let periods = u32::try_from(frames.len().div_ceil(t.entries.len())).unwrap();
    let sent = run(&t, periods);
    let stamped = frames.iter().zip(&sent);
    let recs: Vec<Rec> = stamped
        .map(|(seen, sent)| rec(T0_NS + seen.stamp_ns, &sent.data))
        .collect();
    let losses = frames
        .iter()
        .map(|f| u32::try_from(f.losses_before).unwrap());
    let marks: Vec<(usize, u32)> = losses.enumerate().skip(1).filter(|m| m.1 > 0).collect();
    let mut capture = marked_capture(&recs, &marks);
    set_clock(&mut capture, acc_ns, 0);
    (encode(&t), capture.bytes())
}

/// Verifies TOR-TXCAP-012, 091, 114: a capture that would take a search of its placement of many
/// regions fails 091, so a run on its files does not search: it ends with the line of 091 alone,
/// the values of the placement none, and no list of mismatches is made.
#[test]
fn tor_txcap_012_114_a_capture_of_a_long_search_fails_at_once() {
    for pauses in [8, 40] {
        let (frames, tolerances) = equal_stamps(pauses);
        let (table, capture) = files_of(&frames, tolerances.acc_ns);
        let args = ["--table", "t", "--capture", "c", "--net", "A"].map(OsString::from);
        let lists_before = mismatch_lists();
        let report = crate::run::run(&args, |path: &Path| {
            let is_table = path == Path::new("t");
            Ok(if is_table { &table } else { &capture }.clone())
        });
        assert_eq!(mismatch_lists() - lists_before, 0);
        assert_eq!(report.status(), 1);
        let text = text(&report);
        let of = |start: &str| -> Vec<&str> {
            let lines = text.lines().filter(|l| l.starts_with(start));
            lines.collect()
        };
        // Two steps of 7781 ns, J and two errors of a stamp: 1 015 542 ns for 2 ms.
        let fails = of("FAIL ");
        assert_eq!(fails.len(), 1, "{fails:?}");
        assert!(
            fails[0].starts_with("FAIL TOR-TXCAP-091 frame 3 "),
            "{fails:?}"
        );
        assert_eq!(of("ERROR"), [""; 0]);
        let (j_ns, ls_ns) = (tolerances.j_ns, tolerances.ls_ns);
        let limits = format!("value j_ns={j_ns} limit_ns={ls_ns}");
        assert_eq!(of("value j_ns="), [limits]);
        assert_eq!(of("value opening "), ["value opening none"]);
        assert_eq!(of("value rate_ppb="), ["value rate_ppb=none"]);
        assert_eq!(of("value spread_ns="), ["value spread_ns=none"]);
        let vl = format!(
            "value vl vl_id=0x0011 frames={} entries=none spread_ns=none",
            frames.len()
        );
        assert_eq!(of("value vl "), [vl]);
        let pause_lines = of("value pause ");
        assert_eq!(pause_lines.len(), usize::try_from(pauses).unwrap());
        assert!(pause_lines.iter().all(|l| l.ends_with(" entries=none")));
    }
}
