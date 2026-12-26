// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! How long the placement of large captures takes and a run on an ordinary one (TOR-TXCAP-012).
//! Ignored by default; run in release, one test at a time. Each prints its time and fails on a
//! wrong result only.
//!
//! ```text
//! cargo test --manifest-path crates/scope-analyze/Cargo.toml --target-dir target/analyzer \
//!     --release --locked --lib -- \
//!     --ignored --nocapture --test-threads=1 pauses::tests::long
//! ```

use std::ffi::OsString;
use std::ops::Range;
use std::path::Path;

use scope_decode::table;

use super::super::schedule::tx_entries;
use super::super::search::REMEMBERED_BYTES;
use super::super::{Pauses, PlacedFrame, Placement, Seen, Tolerances, place, seen};
use super::kit::{bench, counted, every_ms, fast_clock, sent, single, stamped};
use super::*;
use crate::checks::board;
use crate::checks::testkit::{self, Rec};
use crate::cli::Net;
use crate::{inputs, run};

/// How late a frame of these captures is at most, ns: J of [`bench`].
const JITTER_NS: u32 = 40_000;

/// What `body` gives; prints how long it took under the name `what`.
fn timed<T>(what: &str, body: impl FnOnce() -> T) -> T {
    testkit::timed(what, body).0
}

/// A schedule of 200 entries a period that does not repeat within it.
fn two_hundred() -> Schedule {
    let mut vls = vec![(1000, 500), (2000, 0)];
    vls.extend((0..8).map(|i| (128_000, 7_123 + 15_000 * i)));
    let schedule = Schedule::new(entries_of(&vls).unwrap());
    assert_eq!((schedule.len(), schedule.repeat_len()), (200, 200));
    schedule
}

/// 1000 VLs of one entry a period, at times that do not repeat.
fn thousand() -> Schedule {
    let mut random = Random(9);
    let vls: Vec<(u32, u32)> = (0..1000)
        .map(|i| (128_000, 128 * i + random.below(128)))
        .collect();
    let schedule = Schedule::new(entries_of(&vls).unwrap());
    assert_eq!((schedule.len(), schedule.repeat_len()), (1000, 1000));
    schedule
}

/// Makes every one of `frames` late by up to [`JITTER_NS`].
fn delay(frames: &mut [Seen]) {
    let mut random = Random(5);
    for frame in frames {
        frame.stamp_ns += i64::from(random.below(JITTER_NS + 1));
    }
}

/// The number of frames of each of the 101 segments of [`hundred_pauses`] but the last, which has
/// 100 more.
const SEGMENT: u64 = 9900;

/// 10^6 frames on the entries of `schedule` from the fourth on, with 100 pauses of up to nearly an
/// hour, and the sizes of these.
fn hundred_pauses(schedule: &Schedule) -> (Vec<Seen>, Vec<u64>) {
    let sizes: Vec<u64> = (1..=100).map(|j| j * j * 523 % 5_000_000).collect();
    let mut runs = vec![(3, 3 + SEGMENT)];
    for size in &sizes {
        let first = runs.last().unwrap().1 + size;
        runs.push((first, first + SEGMENT));
    }
    runs.last_mut().unwrap().1 += 100;
    let mut frames = sent(schedule, &runs);
    assert_eq!(frames.len(), 1_000_000);
    delay(&mut frames);
    (frames, sizes)
}

/// The placement of `frames`, its time printed under the name `what`.
fn placed(what: &str, schedule: Schedule, frames: &[Seen]) -> Pauses {
    match timed(what, || place(schedule, frames, &bench())) {
        Ok(Placement::Placed(pauses)) => pauses,
        other => panic!("{what}: {:?}", other.err()),
    }
}

#[test]
#[ignore = "timing, in release"]
fn a_million_frames_with_a_hundred_pauses_that_fit() {
    let schedule = two_hundred();
    let (frames, want) = hundred_pauses(&schedule);
    let found = placed("10^6 frames, 100 pauses, fitting", schedule, &frames);
    assert_eq!((found.opening.index, sizes(&found)), (3, want));
    assert!(found.delays.network.spread.ceil_ns() <= bench().ls_ns.into());
}

/// A frame lost without a mark, ten before the end of a segment: the segment stays where it began,
/// and the pause after it is one entry longer.
#[test]
#[ignore = "timing, in release"]
fn a_million_frames_with_a_hundred_pauses_and_one_frame_missing() {
    let schedule = two_hundred();
    let (mut frames, mut want) = hundred_pauses(&schedule);
    let missing = usize::try_from(51 * SEGMENT - 10).unwrap();
    assert_eq!(frames.remove(missing).losses_before, 0);
    want[50] += 1;
    let what = "10^6 frames, 100 pauses, one frame missing";
    let found = placed(what, schedule, &frames);
    assert_eq!((found.opening.index, sizes(&found)), (3, want));
    let off = |(seen, placed): (&Seen, &PlacedFrame)| seen.vl != Some(placed.entry.vl);
    let pairs = frames.iter().zip(&found.frames);
    let off: Vec<bool> = pairs.map(off).collect();
    let first = off.iter().position(|&off| off).unwrap();
    assert!((missing..missing + 9).contains(&first), "{first}");
    assert!(off[missing + 9..].iter().all(|&off| !off));
}

#[test]
#[ignore = "timing, in release"]
fn ten_million_frames_of_no_vl_with_a_pause_in_the_middle() {
    let schedule = thousand();
    let half = 5_000_000;
    let runs = [
        (137, 137 + half),
        (137 + half + 40_321, 137 + 2 * half + 40_321),
    ];
    let mut frames = sent(&schedule, &runs);
    delay(&mut frames);
    for frame in &mut frames {
        frame.vl = None;
    }
    let what = "10^7 frames of no VL, 1000 entries, one pause";
    let found = placed(what, schedule, &frames);
    assert_eq!((found.opening.index, sizes(&found)), (137, vec![40_321]));
    assert!(found.delays.network.spread.ceil_ns() <= i64::from(JITTER_NS).into());
}

/// The nearest placement on `schedule` of frames of no VL with the stamps of `segments`, in each
/// pause of which `lost` entries went by; prints its time.
fn of_no_vl(what: &str, schedule: Schedule, lost: i64, segments: &[Vec<i64>]) {
    let mut frames = stamped(segments);
    for frame in &mut frames {
        frame.vl = None;
    }
    let (count, pauses) = (frames.len(), segments.len() - 1);
    let what = format!("{what}: {count} frames of no VL, {pauses} pauses of {lost} entries");
    let found = placed(&what, schedule, &frames);
    assert_eq!(found.pauses.len(), pauses);
}

/// Every segment two periods and one frame long, 128 us from frame to frame with a jitter.
fn with_a_jitter(pauses: i64, lost: i64) {
    let mut random = Random(5);
    let mut segment = |j: i64| -> Vec<i64> {
        let sent = (j * 2001..(j + 1) * 2001).map(|i| i + j * lost);
        let late = |i| i * 128_000 + i64::from(random.below(JITTER_NS + 1));
        sent.map(late).collect()
    };
    let segments: Vec<Vec<i64>> = (0..=pauses).map(&mut segment).collect();
    of_no_vl("jitter", thousand(), lost, &segments);
}

/// Two segments of `half` frames with stamps on a curve, so that nearly every frame lies on the
/// hull.
fn on_a_curve(schedule: Schedule, half: i64, lost: i64) {
    let segment = |j: i64| -> Vec<i64> {
        let sent = j * half..(j + 1) * half;
        sent.map(|i| i * i + j * lost * 128_000).collect()
    };
    of_no_vl("curve", schedule, lost, &[segment(0), segment(1)]);
}

#[test]
#[ignore = "timing, in release"]
fn frames_of_no_vl_with_many_pauses_and_no_entry_lost() {
    with_a_jitter(40, 0);
    with_a_jitter(80, 0);
}

#[test]
#[ignore = "timing, in release"]
fn frames_of_no_vl_with_a_period_lost_in_40_pauses() {
    with_a_jitter(40, 1000);
}

#[test]
#[ignore = "timing, in release"]
fn frames_of_no_vl_with_a_period_lost_in_80_pauses() {
    with_a_jitter(80, 1000);
}

#[test]
#[ignore = "timing, in release"]
fn frames_of_no_vl_on_a_curve_and_no_entry_lost() {
    on_a_curve(thousand(), 10_000, 0);
    on_a_curve(thousand(), 20_000, 0);
}

#[test]
#[ignore = "timing, in release"]
fn frames_of_no_vl_on_a_curve_with_a_period_lost() {
    on_a_curve(thousand(), 10_000, 1000);
}

/// The slowest for its size: stamps on a curve and entries 128 us apart, but for the last one,
/// which is 1 us later, so that the schedule does not repeat.
#[test]
#[ignore = "timing, in release"]
fn frames_of_no_vl_on_a_curve_with_a_period_of_even_entries_lost() {
    let vls: Vec<(u32, u32)> = (0..1000)
        .map(|i| (128_000, 128 * i + u32::from(i == 999)))
        .collect();
    let schedule = Schedule::new(entries_of(&vls).unwrap());
    assert_eq!(schedule.repeat_len(), 1000);
    on_a_curve(schedule, 2001, 1000);
}

/// The `tx_100` configuration table.
const TX100_TABLE: &[u8] = include_bytes!("../../../../../../tests/data/tx_100.table.bin");

/// The number of frames of an [`ordinary`] capture before its pause, about half of them.
const BEFORE: usize = 2344 * 56 + 10;

/// Ten minutes of what the End System sends by the `tx_100` table, each frame up to 10 us late, but
/// for five periods, 280 entries, that went by in a pause.
fn ordinary() -> Vec<Rec> {
    let table = table::decode(TX100_TABLE).unwrap().table;
    let mut recs = testkit::recs(&testkit::run(&table, 4688));
    recs.drain(BEFORE..BEFORE + 280);
    let mut random = Random(5);
    for rec in &mut recs {
        rec.stamp_ns += i64::from(random.below(10_001));
    }
    recs
}

/// The nearest placement of `recs`, which no placement fits, marked at the record `pause`, and the
/// indexes of the frames it puts on an entry of another VL. Prints the time of the placement and
/// that of the whole run, from the bytes of its files to the text of its output.
fn failing_run(what: &str, recs: &[Rec], pause: usize) -> (Pauses, Vec<usize>) {
    let file = testkit::marked_file(recs, &[(pause, 1)]);
    let table = table::decode(TX100_TABLE).unwrap().table;
    let capture = inputs::capture(&file, &table).unwrap();
    let limits = inputs::limits(&table, Net::A, &capture.setup).unwrap();
    let frames = seen(&capture, &board::select(&table, &capture, Net::A));
    let schedule = Schedule::new(tx_entries(&table));
    let what = format!(
        "{what}, {} frames, {} entries",
        frames.len(),
        schedule.len()
    );
    let tolerances = Tolerances::of(&limits, &capture.setup);
    let found = timed(&what, || place(schedule, &frames, &tolerances));
    let Ok(Placement::Placed(found)) = found else {
        panic!("{what}: {:?}", found.err());
    };
    assert!(
        found.delays.network.spread.ceil_ns() > limits.ls_ns.into(),
        "{what}"
    );
    let args = ["--table", "t", "--capture", "c", "--net", "A"].map(OsString::from);
    let read = |path: &Path| match path.to_str() {
        Some("t") => Ok(TX100_TABLE.to_vec()),
        _ => Ok(file.clone()),
    };
    let text = timed(&format!("{what}, the whole run"), || {
        testkit::text(&run::run(&args, read))
    });
    // The run took a placement, too: none where frames come too soon (TOR-TXCAP-114).
    assert!(text.contains("\nvalue opening entry="), "{what}");
    assert!(text.ends_with("\nFAIL\n"), "{what}");
    let off = |&i: &usize| frames[i].vl != Some(found.frames[i].entry.vl);
    let off: Vec<usize> = (0..frames.len()).filter(off).collect();
    let of_050 = |line: &&str| line.starts_with("FAIL TOR-TXCAP-050 ");
    assert_eq!(text.lines().filter(of_050).count(), off.len(), "{what}");
    (found, off)
}

/// Asserts that `off` begins and ends within a repeated part of the ends of `among`.
fn assert_off(off: &[usize], among: Range<usize>) {
    let (first, last) = (off[0], off[off.len() - 1]);
    assert!((among.start..among.start + 7).contains(&first), "{first}");
    assert!((among.end - 7..among.end).contains(&last), "{last}");
}

/// The size of the pause when the frames on one side of it lie one entry off. It would be 281, but
/// that entry is 1 ms or more farther than the stamps allow, so it is one repeated part less.
const ONE_OFF: u64 = 281 - 7;

/// The frames from the missing one to the pause, the fewer of their segment, lie one entry off.
#[test]
#[ignore = "timing, in release"]
fn ten_minutes_of_a_table_with_a_frame_missing_before_the_pause() {
    let missing = BEFORE / 3 * 2;
    let mut recs = ordinary();
    recs.remove(missing);
    let (found, off) = failing_run("a frame missing before the pause", &recs, BEFORE - 1);
    assert_eq!(sizes(&found), [ONE_OFF]);
    assert_off(&off, missing..BEFORE - 1);
}

/// The frames from the pause to the missing one, the fewer of their segment, lie one entry off.
#[test]
#[ignore = "timing, in release"]
fn ten_minutes_of_a_table_with_a_frame_missing_after_the_pause() {
    let missing = BEFORE + 40_000;
    let mut recs = ordinary();
    recs.remove(missing);
    let (found, off) = failing_run("a frame missing after the pause", &recs, BEFORE);
    assert_eq!(sizes(&found), [ONE_OFF]);
    assert_off(&off, BEFORE..missing);
}

/// Searches a capture that no placement fits; prints the time, the regions searched and what of
/// them was remembered.
fn without_a_fit(what: &str, schedule: &Schedule, capture: &(Vec<Seen>, Tolerances)) {
    let (found, remembered) = timed(what, || counted(schedule, capture, REMEMBERED_BYTES));
    assert_eq!(found, None, "{what}");
    let (regions, bytes) = (remembered.counts.searched, remembered.bytes);
    eprintln!("{what}: {regions} regions searched, {bytes} bytes remembered");
}

#[test]
#[ignore = "timing, in release"]
fn a_fast_clock_with_40_pauses_and_a_jitter_of_20_ns() {
    let capture = fast_clock(40, 20);
    without_a_fit("fast clock, 40 pauses, 20 ns", &every_ms(), &capture);
}

#[test]
#[ignore = "timing, in release"]
fn a_fast_clock_with_300_pauses() {
    let capture = fast_clock(300, 0);
    without_a_fit("fast clock, 300 pauses", &every_ms(), &capture);
}

/// One entry a period and one frame a segment, three in the last, every pause 4 to 5 periods
/// shorter than the longest one that is judged and of any phase.
#[test]
#[ignore = "timing, in release"]
fn sixteen_pauses_of_nearly_an_hour() {
    let mut random = Random(3);
    let mut at_ns = 0;
    let mut segments = vec![vec![at_ns]];
    for j in 1..=16 {
        at_ns += 28_120 * PERIOD_NS + i64::from(random.below(128_000_000));
        let frames = if j == 16 { 3 } else { 1 };
        segments.push((0..frames).map(|i| at_ns + i * PERIOD_NS).collect());
    }
    let capture = (stamped(&segments), bench());
    without_a_fit("pauses of nearly an hour, 16 of them", &single(), &capture);
}
