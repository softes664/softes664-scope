// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The lines of the placement in the result file of a run on one capture (TOR-TXCAP-138, 139).

use scope_decode::table::Entry;

use super::codes::{detail, setup_of, three_periods};
use super::*;

/// The lines before the reasons.
fn places(setup: &Setup) -> Vec<String> {
    let mut lines = detail(setup);
    lines.retain(|l| !l.starts_with("reason "));
    lines
}

/// Asserts that the lines of `setup` are `head` and then a line `frame` for each of `frames`: its
/// record, period, entry and delay.
#[track_caller]
fn assert_placed(setup: &Setup, head: [&str; 2], frames: &[[u32; 4]]) {
    let mut want = vec!["placement fits=yes".to_owned()];
    want.extend(head.map(str::to_owned));
    let line = |[record, period, entry, delay]: &[u32; 4]| {
        format!("frame {record} {period} {entry} {delay}")
    };
    want.extend(frames.iter().map(line));
    assert_eq!(places(setup), want);
}

/// The lines of the part and of the section of 12 frames without a delay.
const TWELVE: [&str; 2] = [
    "part frames=12 openings=1",
    "section frames=12 rate_ppb=0.00 spread_ns=0",
];

/// The entry of index 3 is of a VL of network B.
#[test]
fn tor_txcap_138_139_each_frame_has_its_period_and_entry() {
    let frames = [
        [1, 0, 0, 0],
        [2, 0, 1, 0],
        [3, 0, 2, 0],
        [4, 0, 4, 0],
        [5, 1, 0, 0],
        [6, 1, 1, 0],
        [7, 1, 2, 0],
        [8, 1, 4, 0],
        [9, 2, 0, 0],
        [10, 2, 1, 0],
        [11, 2, 2, 0],
        [12, 2, 4, 0],
    ];
    assert_placed(
        &setup_of(&testkit::sample(), &three_periods(), &[]),
        TWELVE,
        &frames,
    );
    // A frame of another network is one of the End System.
    let mut of_b = three_periods();
    of_b[4].data[11] = 0x40;
    assert_placed(&setup_of(&testkit::sample(), &of_b, &[]), TWELVE, &frames);
    // One of another sender is none and has no line.
    let mut foreign = of_b[4].clone();
    foreign.data[10] = 9;
    of_b.insert(4, foreign);
    let later = |&[record, rest @ ..]: &[u32; 4]| {
        let [period, entry, delay] = rest;
        [record + u32::from(record > 4), period, entry, delay]
    };
    let frames: Vec<[u32; 4]> = frames.iter().map(later).collect();
    assert_placed(&setup_of(&testkit::sample(), &of_b, &[]), TWELVE, &frames);
}

/// The periods count from the one of the opening entry, wherever in it that lies.
#[test]
fn tor_txcap_139_the_periods_begin_with_the_schedule_not_with_the_opening() {
    let head = [
        "part frames=10 openings=1",
        "section frames=10 rate_ppb=0.00 spread_ns=0",
    ];
    let frames = [
        [1, 0, 2, 0],
        [2, 0, 4, 0],
        [3, 1, 0, 0],
        [4, 1, 1, 0],
        [5, 1, 2, 0],
        [6, 1, 4, 0],
        [7, 2, 0, 0],
        [8, 2, 1, 0],
        [9, 2, 2, 0],
        [10, 2, 4, 0],
    ];
    assert_placed(
        &setup_of(&testkit::sample(), &three_periods()[2..], &[]),
        head,
        &frames,
    );
}

#[test]
fn tor_txcap_139_the_entries_of_a_pause_count() {
    let lines = places(&Setup::n().kit(&[0..9, 41..47], 0));
    assert_eq!(lines[1], "part frames=15 openings=1");
    let around = ["frame 9 2 0 0", "frame 10 10 1 0", "frame 11 10 2 0"];
    assert_eq!(lines[11..14], around);
}

/// By hand: with the last frame 1 ns late the line of the frames 1 and 12, 322 ms apart, rises
/// above the entries. The frames between lie below it, the more the later, so frame 11 has the
/// delay 0 and every other one a part of 1 ns.
#[test]
fn tor_txcap_139_a_delay_is_rounded_up_to_whole_ns() {
    let late = |record: usize, ns: i64| {
        let mut recs = three_periods();
        recs[record - 1].stamp_ns += ns;
        setup_of(&testkit::sample(), &recs, &[])
    };
    let lines = places(&late(12, 1));
    assert_eq!(lines[2], "section frames=12 rate_ppb=3.11 spread_ns=1");
    let delays: Vec<&str> = lines[3..]
        .iter()
        .map(|l| l.rsplit(' ').next().unwrap())
        .collect();
    assert_eq!(delays.concat(), "111111111101");
    // Whole ns: the others lie on a line of the rate 0.
    let lines = places(&late(6, 10));
    assert_eq!(lines[2], "section frames=12 rate_ppb=0.00 spread_ns=10");
    assert_eq!(
        lines[7..10],
        ["frame 5 1 0 0", "frame 6 1 1 10", "frame 7 1 2 0"]
    );
}

/// Of a schedule that repeats after 32 ms any of four entries may open: the first one counts, also
/// for a capture that begins with the second part.
#[test]
fn tor_txcap_139_the_openings_of_a_schedule_that_repeats_within_the_period() {
    let mut t = testkit::sample();
    for vl in &mut t.vls {
        vl.bag_ms = 32;
    }
    t.entries.truncate(4);
    let part = t.entries.clone();
    for ms in [32, 64, 96] {
        t.entries.extend(part.iter().map(|e| Entry {
            time_us: e.time_us + 1000 * ms,
            ..*e
        }));
    }
    let recs = testkit::recs(&testkit::run(&t, 3));
    let lines = places(&setup_of(&t, &recs[3..], &[]));
    assert_eq!(lines[1], "part frames=33 openings=4");
    assert_eq!(lines[3], "frame 1 0 0 0");
    // Entry 4, the first of the next part, and the first of the next period.
    assert_eq!(
        (&lines[6][..], &lines[15][..]),
        ("frame 4 0 4 0", "frame 13 1 0 0")
    );
}

#[test]
fn tor_txcap_138_where_none_fits_and_none_is_told_every_frame_is_unplaced() {
    let unplaced = |fits: &str, records: Range<u32>| -> Vec<String> {
        let head = format!("placement fits={fits}");
        let lines = records.map(|record| format!("unplaced {record}"));
        std::iter::once(head).chain(lines).collect()
    };
    let mut recs = three_periods();
    // The last two frames late: which schedule is that of the End System is not told.
    recs[10].stamp_ns += 5_000_000;
    recs[11].stamp_ns += 5_000_000;
    let none_fits = setup_of(&testkit::sample(), &recs, &[]);
    assert_eq!(places(&none_fits), unplaced("no", 1..13));
    let empty = setup_of(&testkit::sample(), &[], &[]);
    assert_eq!(places(&empty), ["placement fits=none"]);
}

/// Frames too close and a pause, and too few frames to tell a placement: the first and the last
/// record are of another sender.
#[test]
fn tor_txcap_138_a_run_without_a_placement_places_no_frame() {
    let lines = places(&super::no_placement::capture(&[0..5, 20..23], 60_000_000));
    let mut want = vec!["placement fits=none".to_owned()];
    want.extend((2..=9).map(|record| format!("unplaced {record}")));
    assert_eq!(lines, want);
}

/// By hand: 600 s after the first segment, a period more or less fits the second one. The places
/// before the pause are the same in each placement.
#[test]
fn tor_txcap_159_the_places_before_the_first_pause_in_doubt_are_known() {
    let lines = places(&Setup::n().kit(&[0..9, 18_761..18_765], 0));
    let want = [
        "placement fits=several",
        "part frames=9 openings=1",
        "section frames=9 rate_ppb=none spread_ns=none",
        "frame 1 0 0 none",
        "frame 2 0 1 none",
        "frame 3 0 2 none",
        "frame 4 0 4 none",
        "frame 5 1 0 none",
        "frame 6 1 1 none",
        "frame 7 1 2 none",
        "frame 8 1 4 none",
        "frame 9 2 0 none",
        "unplaced 10",
        "unplaced 11",
        "unplaced 12",
        "unplaced 13",
    ];
    assert_eq!(lines, want);
}

/// The pause of 3 periods before the one in doubt has one size alone, so the frames after it have
/// their places. The other lasts 40 minutes: a clock on which a period more or less fits there
/// moves the frames before it by a small part of the spread limit only.
#[test]
fn tor_txcap_159_a_pause_of_one_size_ends_no_places() {
    let setup = Setup::n().kit(&[0..9, 21..25, 75_021..75_025], 0);
    let lines = places(&setup);
    assert_eq!(lines[1], "part frames=13 openings=1");
    assert_eq!(
        lines[12..16],
        [
            "frame 10 5 1 none",
            "frame 11 5 2 none",
            "frame 12 5 4 none",
            "frame 13 6 0 none",
        ]
    );
    assert_eq!(lines[16], "unplaced 14");
}
