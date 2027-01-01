// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The check of the VLs against the entries (050) and the values of the placement, on captures of
//! the test kit and on the `tx_100` files.
//!
//! The kit's table has four TX entries of network A in a period: VL 17, 18, 19 and 19 at 1, 2, 3
//! and 67 ms, the entries 0, 1, 2 and 4 of the table. Frame i of a run of it lies on the i-th.

use super::*;
use crate::checks::testkit::{self, IPV6, Rec, marked_file, recs, run, sample};
use crate::checks::{CheckFn, REGISTRY};

/// The outcome of 050 of a run on the kit's table and `recs`, losses marked on some of them.
fn judged(recs: &[Rec], marks: &[(usize, u32)]) -> Outcome {
    testkit::with_placed(&sample(), &marked_file(recs, marks), check_050)
}

/// The value lines `make` gives of a run on the kit's table and `recs`, losses marked on some.
fn lines(recs: &[Rec], marks: &[(usize, u32)], make: fn(&Inputs<'_>) -> Vec<Value>) -> Vec<String> {
    testkit::with_placed(&sample(), &marked_file(recs, marks), |i| {
        make(i).iter().map(ToString::to_string).collect()
    })
}

/// The one line 050 has per record of `at`, of `recs`, with its text.
fn at_records(recs: &[Rec], at: &[(usize, &str)]) -> Outcome {
    let failure = |&(record, text): &(usize, &str)| Failure {
        uid: UID_050,
        place: testkit::place(recs, record),
        text: text.to_owned(),
    };
    Outcome {
        failures: at.iter().map(failure).collect(),
        blocked_by: None,
        ..Outcome::default()
    }
}

/// Verifies TOR-TXCAP-050: frames on the entries of their VLs pass, across pauses too, and a frame
/// missing at the end is none.
#[test]
fn tor_txcap_050_frames_in_schedule_order_pass() {
    let all = recs(&run(&sample(), 8));
    assert_eq!(judged(&all, &[]), Outcome::default());
    assert_eq!(judged(&all[2..31], &[]), Outcome::default());
    let cut = [&all[1..5], &all[7..11], &all[11..20]].concat();
    assert_eq!(judged(&cut, &[(4, 2), (8, 1)]), Outcome::default());
}

/// Verifies TOR-TXCAP-050: every frame on an entry of another VL has a line, also those of no VL:
/// of an unknown `vl_id`, of another constant, of another `EtherType` and cut within it.
#[test]
fn tor_txcap_050_each_frame_on_an_entry_of_another_vl_has_a_line() {
    let mut all = recs(&run(&sample(), 6));
    // The destination: the constant, then the `vl_id` in bytes 4 and 5.
    all[5].data[4..6].copy_from_slice(&[0, 0x13]);
    all[6].data[4..6].copy_from_slice(&[0, 0x99]);
    all[8].data[1] = 1;
    all[13].data[12..14].copy_from_slice(&IPV6);
    all[15].data.truncate(13);
    all[16].data.truncate(12);
    let want = [
        (5, "VL 0x0013 where the schedule has VL 0x0012"),
        (6, "no transmit VL where the schedule has VL 0x0013"),
        (8, "no transmit VL where the schedule has VL 0x0011"),
        (13, "no transmit VL where the schedule has VL 0x0012"),
        (15, "no transmit VL where the schedule has VL 0x0013"),
        (16, "no transmit VL where the schedule has VL 0x0011"),
    ];
    assert_eq!(judged(&all, &[]), at_records(&all, &want));
    // The same across a pause: records 13 to 15 lie on the entries of 14 to 16. The frame of VL 19
    // there comes too soon before the next one, with which no placement is taken (114).
    let (mut cut, dropped) = (all.clone(), 13);
    cut[5].data[4..6].copy_from_slice(&[0, 0x99]);
    cut.remove(dropped);
    let of_no_vl = (5, "no transmit VL where the schedule has VL 0x0012");
    let want = [of_no_vl, want[1], want[2], (14, want[4].1), (15, want[5].1)];
    assert_eq!(judged(&cut, &[(dropped, 1)]), at_records(&cut, &want));
}

/// Verifies TOR-TXCAP-050: a frame with the source address of network B is an ES frame as the
/// others are: it takes its entry, and those after it keep theirs.
#[test]
fn tor_txcap_050_a_frame_from_network_b_keeps_its_place() {
    let mut all = recs(&run(&sample(), 6));
    // The last byte of the source address names the network.
    all[9].data[11] = 0x40;
    assert_eq!(judged(&all, &[]), Outcome::default());
    assert_eq!(judged(&all, &[(14, 1)]), Outcome::default());
    let entries = lines(&all, &[(14, 1)], pauses);
    assert_eq!(entries.len(), 1);
    assert!(entries[0].starts_with("value pause before=14 after=15 "));
    assert!(entries[0].ends_with(" entries=0"), "{entries:?}");
}

/// Verifies TOR-TXCAP-050: a frame missing without a mark, one too many and two exchanged fail
/// where the VLs then differ.
#[test]
fn tor_txcap_050_a_frame_missing_or_out_of_order_fails_where_the_vls_differ() {
    let all = recs(&run(&sample(), 3));
    let mut missing = all.clone();
    missing.remove(9);
    let at = (9, "VL 0x0013 where the schedule has VL 0x0012");
    assert_eq!(judged(&missing, &[]), at_records(&missing, &[at]));
    let mut twice = all.clone();
    twice.insert(10, all[9].clone());
    twice[10].stamp_ns += 1000;
    let want = [
        (10, "VL 0x0012 where the schedule has VL 0x0013"),
        (12, "VL 0x0013 where the schedule has VL 0x0011"),
    ];
    assert_eq!(judged(&twice, &[]), at_records(&twice, &want));
    let mut exchanged = all.clone();
    (exchanged[4].data, exchanged[5].data) = (all[5].data.clone(), all[4].data.clone());
    let want = [
        (4, "VL 0x0012 where the schedule has VL 0x0011"),
        (5, "VL 0x0011 where the schedule has VL 0x0012"),
    ];
    assert_eq!(judged(&exchanged, &[]), at_records(&exchanged, &want));
}

/// Verifies TOR-TXCAP-050: a capture without an ES frame fails at the run, with losses too.
#[test]
fn tor_txcap_050_no_frame_fails_at_the_run() {
    let mut other = recs(&run(&sample(), 1));
    for rec in &mut other {
        rec.data[6] = 0;
    }
    for (recs, marks) in [
        (&[][..], &[][..]),
        (&other[..], &[]),
        (&other[..], &[(0, 2), (3, 1)]),
    ] {
        let out = judged(recs, marks);
        let places: Vec<(u16, Place)> = out.failures.iter().map(|f| (f.uid, f.place)).collect();
        assert_eq!(places, [(50, Place::Run)], "{out:?}");
        assert_eq!(out.blocked_by, None);
    }
}

#[test]
fn the_registry_holds_050_once() {
    let held: Vec<CheckFn> = REGISTRY
        .iter()
        .filter(|c| c.uid == UID_050)
        .map(|c| c.run)
        .collect();
    assert_eq!(held.len(), 1);
    let all = marked_file(&[], &[]);
    let out = testkit::with_placed(&sample(), &all, held[0]);
    assert_eq!(out.failures[0].uid, UID_050);
}

#[test]
fn tor_txcap_050_the_bench_frames_pass() {
    assert_eq!(testkit::with_tx100(check_050), Outcome::default());
}

/// Verifies TOR-TXCAP-010: the opening entry is named by its index among all entries of the table.
#[test]
fn tor_txcap_010_the_opening_entry() {
    let all = recs(&run(&sample(), 6));
    for (first, want) in [
        (0, "value opening entry=0 time_us=1000"),
        (2, "value opening entry=2 time_us=3000"),
        (3, "value opening entry=4 time_us=67000"),
        (4, "value opening entry=0 time_us=1000"),
    ] {
        let lines = lines(&all[first..], &[], |i| vec![opening(i)]);
        assert_eq!(lines, [want]);
    }
}

/// Verifies TOR-TXCAP-010, 093: a pause has a line whatever its size, with the step of the stamps
/// as it is, below 0 too.
#[test]
fn tor_txcap_010_the_pause_lines() {
    let mut all = recs(&run(&sample(), 6));
    // No entry went by from that at 67 ms to the next at 129 ms, whose frame has less delay by 7
    // ns.
    all[4].stamp_ns -= 7;
    let cut = [&all[..13], &all[17..]].concat();
    assert_eq!(
        lines(&cut, &[(4, 1), (13, 900)], pauses),
        [
            "value pause before=4 after=5 losses=1 pause_ns=61999993 entries=0",
            "value pause before=13 after=14 losses=900 pause_ns=129000000 entries=4",
        ]
    );
    // A step back of 3000 ns between two frames of VL 19: no placement is taken (091, 114).
    let mut back = recs(&run(&sample(), 4));
    let ahead = back[11].stamp_ns - (back[10].stamp_ns - 3000);
    for rec in &mut back[11..] {
        rec.stamp_ns -= ahead;
    }
    assert_eq!(
        lines(&back, &[(11, 5)], pauses),
        ["value pause before=11 after=12 losses=5 pause_ns=-3000 entries=none"]
    );
}

/// Verifies TOR-TXCAP-010, 093: a step back between two VLs, of stamps so inexact that no frame
/// comes too soon after that of its VL before it: no size but 0 is that near.
#[test]
fn tor_txcap_010_a_pause_whose_step_goes_back_has_its_size() {
    // Its J is 76 160 ns, so 2 x 500 000 more allow the entries 1 ms apart to change places.
    let mut back = recs(&run(&sample(), 4));
    for rec in &mut back[5..] {
        rec.stamp_ns -= 1_003_000;
    }
    let mut capture = testkit::marked_capture(&back, &[(5, 5)]);
    testkit::set_clock(&mut capture, 500_000, 5000);
    let lines: Vec<String> = testkit::with_placed(&sample(), &capture.bytes(), |i| {
        pauses(i).iter().map(ToString::to_string).collect()
    });
    assert_eq!(
        lines,
        ["value pause before=5 after=6 losses=5 pause_ns=-3000 entries=0"]
    );
}

/// Verifies TOR-TXCAP-010, 114: without a placement its values are none, and the frames and the
/// pauses are counted as ever; 050, which such a run does not judge, would not pass.
#[test]
fn tor_txcap_010_114_without_a_placement_the_values_are_none() {
    let mut all = recs(&run(&sample(), 5));
    all[4].stamp_ns -= 1_000_000;
    let marks = [(9, 3), (13, 1)];
    let of = |i: &Inputs<'_>| {
        let mut all = vec![opening(i)];
        all.extend(pauses(i));
        all.extend(vls(i));
        all.extend([rate(i), spread(i)]);
        all
    };
    assert_eq!(
        lines(&all, &marks, of),
        [
            "value opening none",
            "value pause before=9 after=10 losses=3 pause_ns=1000000 entries=none",
            "value pause before=13 after=14 losses=1 pause_ns=1000000 entries=none",
            "value vl vl_id=0x0011 frames=5 entries=none spread_ns=none",
            "value vl vl_id=0x0012 frames=5 entries=none spread_ns=none",
            "value vl vl_id=0x0013 frames=10 entries=none spread_ns=none",
            "value rate_ppb=none",
            "value spread_ns=none",
        ]
    );
    let out = judged(&all, &marks);
    let places: Vec<(u16, Place)> = out.failures.iter().map(|f| (f.uid, f.place)).collect();
    assert_eq!(places, [(50, Place::Run)], "{out:?}");
}

/// Verifies TOR-TXCAP-010, 107: the frames of a VL by their destination alone, its entries and the
/// spread of the frames on them, whatever VL those frames name, rounded up.
#[test]
fn tor_txcap_010_the_vl_lines() {
    let mut all = recs(&run(&sample(), 4));
    let whole = [
        "value vl vl_id=0x0011 frames=4 entries=4 spread_ns=0",
        "value vl vl_id=0x0012 frames=4 entries=4 spread_ns=0",
        "value vl vl_id=0x0013 frames=8 entries=8 spread_ns=0",
    ];
    assert_eq!(lines(&all, &[], vls), whole);
    // Of VL 18 one frame has another EtherType, one ends before it; one of VL 17 names another
    // constant and one of VL 19 names VL 17.
    all[5].data[12..14].copy_from_slice(&IPV6);
    all[9].data.truncate(12);
    all[4].data[0] = 7;
    all[6].data[4..6].copy_from_slice(&[0, 0x11]);
    // That frame of VL 17's address is late, on an entry of VL 19.
    all[6].stamp_ns += 900;
    assert_eq!(
        lines(&all, &[], vls),
        [
            whole[0],
            whole[1],
            "value vl vl_id=0x0013 frames=7 entries=8 spread_ns=900",
        ]
    );
}

/// Verifies TOR-TXCAP-010, 107: a rate of more than two decimals and a spread below 1 ns.
#[test]
fn tor_txcap_107_the_rate_and_the_network_spread_are_rounded() {
    let mut all = recs(&run(&sample(), 3));
    // 107 ns more from the first frame to the last, 322 ms later: 332.298 ppb. The stamps between
    // are rounded down, so all lie on or less than 1 ns below the line of these two, which is then
    // the map: with a lower rate the last frame has the largest delay, with a higher one the first.
    let first_ns = all[0].stamp_ns;
    assert_eq!(all[11].stamp_ns - first_ns, 322_000_000);
    for rec in &mut all {
        rec.stamp_ns += (rec.stamp_ns - first_ns) / 1_000_000 * 107 / 322;
    }
    let of = |i: &Inputs<'_>| vec![rate(i), spread(i)];
    assert_eq!(
        lines(&all, &[], of),
        ["value rate_ppb=332.30", "value spread_ns=1"]
    );
}

/// Verifies TOR-TXCAP-010: the network spread is that of all frames, not the largest of the VLs:
/// the frames of one VL are all late by as much, so each VL has the spread 0.
#[test]
fn tor_txcap_010_the_network_spread_is_that_of_all_frames() {
    let mut all = recs(&run(&sample(), 4));
    for rec in all.iter_mut().skip(1).step_by(4) {
        rec.stamp_ns += 900;
    }
    let of = |i: &Inputs<'_>| {
        let mut all = vls(i);
        all.push(spread(i));
        all
    };
    assert_eq!(
        lines(&all, &[], of),
        [
            "value vl vl_id=0x0011 frames=4 entries=4 spread_ns=0",
            "value vl vl_id=0x0012 frames=4 entries=4 spread_ns=0",
            "value vl vl_id=0x0013 frames=8 entries=8 spread_ns=0",
            "value spread_ns=900",
        ]
    );
}

/// Verifies TOR-TXCAP-010: without an ES frame the values of the placement are none.
#[test]
fn tor_txcap_010_without_a_frame_the_values_are_none() {
    let of = |i: &Inputs<'_>| {
        let mut all = vec![opening(i)];
        all.extend(pauses(i));
        all.extend(vls(i));
        all.extend([rate(i), spread(i)]);
        all
    };
    assert_eq!(
        lines(&[], &[], of),
        [
            "value opening none",
            "value vl vl_id=0x0011 frames=0 entries=none spread_ns=none",
            "value vl vl_id=0x0012 frames=0 entries=none spread_ns=none",
            "value vl vl_id=0x0013 frames=0 entries=none spread_ns=none",
            "value rate_ppb=none",
            "value spread_ns=none",
        ]
    );
}
