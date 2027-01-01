// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The check of a result file's form refuses what is out of it.

use form::{detail_lines, reasons};

#[expect(
    dead_code,
    reason = "the reader of the reasons of a run is for the others"
)]
#[path = "common/result_form.rs"]
mod form;

const OUTPUT: &str = "tool 1\ninput table t\nFAIL x\nFAIL\n";
const FILE: &str = "softes664-result/1 reasons=3\nsha256 table none\ntool 1\ninput table t\n\
                    FAIL x\nplacement fits=none\nFAIL\n";

#[test]
fn the_head_of_a_file_is_checked() {
    assert_eq!(detail_lines(FILE, OUTPUT), Ok(vec!["placement fits=none"]));
    for (from, to) in [
        ("result/1", "result/2"),
        ("reasons=3", "reasons=2"),
        ("sha256 table none\n", ""),
        ("sha256 table none", "sha256 capture none"),
        ("sha256 table none", "sha256 table 00"),
        ("sha256 table none", "sha256 table none "),
        ("tool 1", "tool 2"),
        ("input table t\n", ""),
        ("FAIL x\n", ""),
        ("none\nFAIL\n", "none\nPASS\n"),
        ("none\nFAIL\n", "none\nFAIL"),
        ("none\nFAIL\n", "none\r\nFAIL\n"),
    ] {
        assert!(FILE.contains(from), "{from:?}");
        let changed = FILE.replacen(from, to, 1);
        assert!(detail_lines(&changed, OUTPUT).is_err(), "{from:?} {to:?}");
    }
}

/// The detail lines of runs of each end, right as they stand.
const RIGHT: [(&str, &str); 8] = [
    (
        "PASS",
        "placement fits=yes|part frames=2 openings=1|section frames=2 rate_ppb=-0.16 spread_ns=9|\
         frame 1 0 0 0|frame 3 0 1 9",
    ),
    (
        "FAIL",
        "placement fits=no|unplaced 1|unplaced 3|\
         reason failure ETH-001 TOR-TXCAP-030 frame 3 found=02:00:00:00:00:20 \
         expected=02:00:00:00:00:40|\
         reason failure ETH-003 TOR-TXCAP-031 frame 3 found=0x03000001 expected=0x03000000|\
         reason failure IPV4-011 TOR-TXCAP-034 frame 10 found=10.0.0.1 expected=10.0.1.1|\
         reason failure TIME-013 TOR-TXCAP-050 run",
    ),
    (
        "ERROR x",
        "placement fits=several|part frames=1 openings=2|\
         section frames=1 rate_ppb=none spread_ns=none|frame 1 0 0 none|unplaced 2|\
         reason not-judged TIME-010 TOR-TXCAP-099 frame 2 before=1",
    ),
    (
        "ERROR x",
        "reason input-error FILE-001 TOR-TXCAP-011 file capture-a",
    ),
    (
        "FAIL",
        "pair 1 2 -5 5|pair 2 1 0 0|excused A 3|excused B 3|unjudged A 4|unjudged B 9|\
         reason failure DUAL-002 TOR-TXCAP-121 frame A 5 number=4|\
         reason failure DUAL-002 TOR-TXCAP-121 frame B 5 number=4|\
         reason not-judged DUAL-014 TOR-TXCAP-127 vl 0x0012|\
         reason not-judged DUAL-014 TOR-TXCAP-127 vl 0x0011",
    ),
    (
        "ERROR x",
        "unjudged A 1|reason not-judged DUAL-009 TOR-TXCAP-118 run",
    ),
    // A placement told: two frames in range at one entry, one out of range that names the entry of
    // another, one of no VL.
    (
        "FAIL",
        "placement fits=no|part frames=7 openings=2|section frames=7 rate_ppb=1.25 spread_ns=9|\
         frame 2 0 4 0|frame 3 0 4 9|stray 5|frame 7 0 5 -5|frame 8 0 5 1|frame 9 3 0 10|\
         frame 11 10 0 4|\
         lost 1 0 6 2 1.200000|lost 1 3 1 1 none|lost 1 10 1 1 1.900000|\
         reason failure TIME-014 TOR-TXCAP-151 frame 7 vl=0x0011 distance=-5|\
         reason failure TIME-015 TOR-TXCAP-151 frame 9 vl=0x0011 distance=10|\
         reason failure TIME-017 TOR-TXCAP-149 entry 1 0 4 count=2 vl=0x0011 at=1.000001|\
         reason failure TIME-016 TOR-TXCAP-149 entry 1 2 0 count=3 vl=0x0012 at=1.250000000|\
         reason failure TIME-016 TOR-TXCAP-149 entry 1 9 0 count=1 vl=0x0012 at=none|\
         reason failure TIME-013 TOR-TXCAP-050 run",
    ),
    // None told.
    (
        "FAIL",
        "placement fits=none|unplaced 1|unplaced 3|\
         reason not-judged TIME-018 TOR-TXCAP-150 frame 3|\
         reason failure TIME-020 TOR-TXCAP-152 frame 4 other=5 distance=1 least=2",
    ),
];

fn read(detail: &str, last: &str) -> Result<usize, String> {
    let lines: Vec<&str> = detail.split('|').filter(|l| !l.is_empty()).collect();
    reasons(&lines, last).map(|r| r.len())
}

#[test]
fn right_detail_lines_are_taken() {
    for (last, detail) in RIGHT {
        let count = detail.matches("reason ").count();
        assert_eq!(read(detail, last), Ok(count), "{detail}");
    }
}

/// Changes of some text of [`RIGHT`] into another, by the index of the run; each makes it wrong.
const CHANGES: [(usize, &[(&str, &str)]); 9] = [
    (
        0,
        &[
            ("fits=yes", "fits=maybe"),
            ("part frames=2", "part frames=3"),
            ("openings=1", "openings=0"),
            ("section frames=2", "section frames=1"),
            ("-0.16", "-0.1"),
            ("-0.16", "none"),
            ("frame 1 0 0 0", "frame 1 0 0 none"),
            ("frame 1 0 0 0", "frame 1 0 0"),
            ("frame 1 0 0 0", "frame 4 0 0 0"),
            ("frame 3 0 1 9", "frame 03 0 1 9"),
            ("frame 3 0 1 9", "frame 3 0 1 -9"),
            ("|frame 3 0 1 9", "|frame 3 0 1 9|unplaced 4"),
            ("|frame 3 0 1 9", "|frame 3 0 1 9|stray 4"),
            (
                "|frame 3 0 1 9",
                "|frame 3 0 1 9|reason failure TIME-001 TOR-TXCAP-050 run",
            ),
        ],
    ),
    (
        1,
        &[
            ("unplaced 1|", "unplaced 4|"),
            ("found=02:00:00:00:00:20", "found=02:00:00:00:00:2"),
            ("found=02:00:00:00:00:20 ", ""),
            ("ETH-003 TOR-TXCAP-031", "ETH-003 TOR-TXCAP-032"),
            ("failure ETH-003", "not-judged ETH-003"),
            ("ETH-003", "ETH-099"),
            ("0x03000001", "0x3000001"),
            ("0x03000001", "0x0300000A"),
            ("found=0x03000001", "find=0x03000001"),
            ("10.0.0.1", "10.0.0.256"),
            ("frame 10", "frame 2"),
            ("050 run", "050 frame 11"),
            (
                "ETH-001 TOR-TXCAP-030 frame 3",
                "ETH-001 TOR-TXCAP-030 frame A 4",
            ),
            (
                "|reason failure TIME-013 TOR-TXCAP-050 run",
                "|reason failure TIME-013 TOR-TXCAP-050 run\
                 |reason failure TIME-013 TOR-TXCAP-050 run",
            ),
            (
                "|reason failure TIME-013 TOR-TXCAP-050 run",
                "|reason failure TIME-013 TOR-TXCAP-050 run\
                 |reason failure TIME-001 TOR-TXCAP-050 run",
            ),
        ],
    ),
    (
        2,
        &[
            ("rate_ppb=none", "rate_ppb=0.00"),
            ("frame 1 0 0 none", "frame 1 0 0 5"),
            ("unplaced 2", "unplaced 1"),
            (
                "|reason not-judged TIME-010 TOR-TXCAP-099 frame 2 before=1",
                "",
            ),
            ("before=1", "before=0"),
            (
                "before=1",
                "before=1|reason not-judged TIME-008 TOR-TXCAP-110 run frames=1 least=9",
            ),
        ],
    ),
    (
        3,
        &[
            ("reason", "unplaced 1|reason"),
            ("capture-a", "capture-c"),
            (
                "capture-a",
                "capture-a|reason input-error CAP-001 TOR-TXCAP-004 file capture-a",
            ),
        ],
    ),
    (
        4,
        &[
            ("pair 2 1", "pair 1 1"),
            ("-5 5", "-5 +5"),
            ("excused A 3|excused B 3", "excused B 3|excused A 3"),
            ("unjudged B 9", "unjudged C 9"),
            ("frame A 5", "frame A 5 "),
            ("number=4", "number=04"),
            ("vl 0x0012", "vl 18"),
        ],
    ),
    (
        5,
        &[
            ("unjudged A 1", "placement fits=none"),
            ("run", "file table"),
        ],
    ),
    (
        6,
        &[
            // The places and the values of the reasons.
            ("entry 1 0 4 count=2", "entry 2 0 4 count=2"),
            ("entry 1 0 4 count=2", "entry 0 4 count=2"),
            ("entry 1 0 4 count=2", "entry 1 0 04 count=2"),
            ("entry 1 0 4 count=2", "entry 1 -1 4 count=2"),
            ("entry 1 0 4 count=2", "frame 9 count=2"),
            ("151 frame 7 vl", "151 entry 1 0 3 vl"),
            // Out of the order by period, by entry, by code, and after the run.
            ("entry 1 9 0", "entry 1 1 9"),
            ("entry 1 9 0", "entry 1 2 0"),
            (
                "|reason failure TIME-014",
                "|reason failure TIME-013 TOR-TXCAP-050 run|reason failure TIME-014",
            ),
            ("vl=0x0011 at", "vl=17 at"),
            ("vl=0x0011 at", "vl=0x011 at"),
            ("vl=0x0011 at", "vl=none at"),
            ("at=1.000001", "at=1"),
            ("at=1.000001", "at=1.00000"),
            ("at=1.000001", "at=01.000000"),
            ("at=1.250000000", "at=1.2500000000"),
            ("at=1.250000000", "at=-1.250000000"),
            ("at=1.250000000", "at=1250000000"),
            ("at=none", "at="),
            ("at=none", "at=0x1"),
            ("count=3", "count=none"),
            ("distance=-5", "distance=none"),
            // Withdrawn.
            ("TIME-013", "TIME-002"),
        ],
    ),
    (
        6,
        &[
            ("fits=no", "fits=yes"),
            ("part frames=7", "part frames=6"),
            ("part frames=7", "part frames=8"),
            ("section frames=7", "section frames=6"),
            ("openings=2", "openings=0"),
            ("part frames=7 openings=2|", ""),
            ("section frames=7 rate_ppb=1.25 spread_ns=9|", ""),
            ("rate_ppb=1.25 spread_ns=9", "rate_ppb=none spread_ns=none"),
            ("frame 3 0 4 9", "frame 2 0 4 9"),
            ("frame 3 0 4 9", "frame 3 0 4 none"),
            ("frame 3 0 4 9", "frame 3 0 4 -0"),
            ("frame 3 0 4 9", "frame 3 0 -4 9"),
            ("stray 5", "stray 3"),
            ("stray 5", "stray 5 0"),
            ("stray 5", "unplaced 5"),
            ("|stray 5", ""),
            ("|frame 11 10 0 4|", "|frame 11 10 0 4|unplaced 12|"),
            // No frame in period 0.
            (
                "frame 2 0 4 0|frame 3 0 4 9|stray 5|frame 7 0 5 -5|frame 8 0 5 1",
                "frame 2 1 4 0|frame 3 1 4 9|stray 5|frame 7 1 5 -5|frame 8 1 5 1",
            ),
            // The lost lines: their form, their order, and where they stand.
            ("lost 1 0 6 2", "lost 2 0 6 2"),
            ("lost 1 0 6 2", "lost 1 0 6 0"),
            ("lost 1 0 6 2", "lost 1 0 6"),
            ("lost 1 0 6 2", "lost 1 3 6 2"),
            ("lost 1 0 6 2", "lost 1 3 1 2"),
            ("1.200000", "1.2"),
            ("1.200000", "-1.200000"),
            ("lost 1 0 6 2", "lost 1 0 5 2"),
            ("lost 1 3 1 1", "lost 1 2 0 1"),
            (
                "|frame 11 10 0 4|lost 1 0 6 2 1.200000",
                "|lost 1 0 6 2 1.200000|frame 11 10 0 4",
            ),
            // The frames out of range and their reasons.
            ("frame 7 0 5 -5", "frame 7 0 5 -6"),
            ("frame 7 0 5 -5", "frame 7 0 5 5"),
            ("frame 8 0 5 1", "frame 8 0 5 -1"),
            ("frame 9 3 0 10", "frame 9 3 0 9"),
            ("frame 9 3 0 10", "frame 9 3 0 11"),
            ("frame 11 10 0 4", "frame 11 10 0 14"),
            (
                "reason failure TIME-015 TOR-TXCAP-151 frame 9 vl=0x0011 distance=10|",
                "",
            ),
            // The entries and their reasons.
            ("entry 1 2 0 count=3", "entry 1 3 0 count=3"),
            ("entry 1 2 0 count=3", "entry 1 3 1 count=3"),
            ("count=3", "count=0"),
            ("entry 1 0 4 count=2", "entry 1 0 4 count=3"),
            ("frame 8 0 5 1", "frame 8 0 4 1"),
            ("frame 3 0 4 9", "frame 3 0 3 9"),
            (
                "reason failure TIME-017 TOR-TXCAP-149 entry 1 0 4 count=2 vl=0x0011 at=1.000001|",
                "",
            ),
            // Told and not told.
            (
                "|reason failure TIME-013",
                "|reason not-judged TIME-019 TOR-TXCAP-150 run|reason failure TIME-013",
            ),
        ],
    ),
    (
        7,
        &[
            (
                "|reason failure",
                "|reason failure TIME-016 TOR-TXCAP-149 entry 1 0 0 count=1 vl=0x0011 at=none\
                 |reason failure",
            ),
            (
                "|reason not-judged",
                "|reason failure TIME-014 TOR-TXCAP-151 frame 1 vl=0x0011 distance=-1\
                 |reason not-judged",
            ),
            ("unplaced 1", "stray 1"),
            ("unplaced 1", "frame 1 0 0 0"),
            ("|reason", "|lost 1 0 0 1 none|reason"),
        ],
    ),
];

#[test]
fn a_change_of_right_detail_lines_is_refused() {
    for (of, changes) in CHANGES {
        let (last, detail) = RIGHT[of];
        for (from, to) in changes {
            assert!(detail.contains(from), "{from:?}");
            let changed = detail.replacen(from, to, 1);
            // A comparison without a clock has no placement line, but its form cannot tell.
            let taken = read(&changed, last);
            if *from == "unjudged A 1" {
                assert!(taken.is_ok(), "{taken:?}");
            } else {
                assert!(taken.is_err(), "{changed}");
            }
        }
    }
}
