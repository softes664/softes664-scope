// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The run without a placement (TOR-TXCAP-114): its failure lines, its values and its verdict.

use super::*;

/// The kit's table and the frames `segments` of a run of it, a loss marked before each segment but
/// the first, between two records of another station; losses on the first record and after the last
/// one. The second frame of VL 17 comes `early_ns` sooner.
pub(super) fn capture(segments: &[Range<usize>], early_ns: i64) -> Setup {
    let (mut recs, mut marks) = kit_recs(segments, 0);
    recs[4].stamp_ns -= early_ns;
    let foreign = |rec: &Rec| {
        let mut other = rec.clone();
        other.data[6] = 0;
        other
    };
    recs.insert(0, foreign(&recs[0]));
    recs.push(foreign(recs.last().unwrap()));
    for (record, _) in &mut marks {
        *record += 1;
    }
    marks.extend([(0, 2), (recs.len() - 1, 4)]);
    Setup::n().kit_file(&testkit::marked_file(&recs, &marks))
}

/// The lines of the run of `registry` on `setup` after the identification, and its status.
fn lines_of(setup: &Setup, registry: &[Check]) -> (Vec<String>, u8) {
    let (lines, status, _) = setup.run_on(registry);
    assert_eq!(lines[1..=N_IDENT.len()], N_IDENT, "{lines:?}");
    (lines[1 + N_IDENT.len()..].to_vec(), status)
}

/// The lines of a run that judges `uids` without a check for any requirement.
fn not_built(uids: &[u16]) -> Vec<String> {
    let line = |uid| format!("FAIL TOR-TXCAP-{uid:03} run not built");
    uids.iter().map(line).collect()
}

/// Verifies TOR-TXCAP-007, 008, 010, 114: a frame of a VL comes too soon in a capture with a pause.
/// Only the requirements that need no placement are judged, as the lines of a run without a check
/// show, and the values of the placement are none, the others as in every run.
#[test]
fn tor_txcap_114_only_the_checks_that_need_no_placement_are_judged() {
    let early = capture(&[0..9, 12..21], 1_000_000);
    let set_up = SETUP.strip_prefix("softes664-capture/1 ").unwrap();
    let values = [
        "value skipped=2",
        &format!("value setup {set_up}"),
        "value opening none",
        "value losses=7 first=2 last=4 damaged=0",
        "value pause before=10 after=11 losses=1 pause_ns=128000000 entries=none",
        "value vl vl_id=0x0011 frames=6 entries=none spread_ns=none",
        "value vl vl_id=0x0012 frames=4 entries=none spread_ns=none",
        "value vl vl_id=0x0013 frames=8 entries=none spread_ns=none",
        "value rate_ppb=none",
        "value j_ns=76160 limit_ns=80161",
        "value spread_ns=none",
        "FAIL",
    ];
    let mut want = not_built(&[30, 31, 32, 33, 34, 39, 40, 91]);
    want.extend(values.map(str::to_owned));
    assert_eq!(lines_of(&early, &[]), (want, 1));
    // The same frames in time, and too soon without a pause: every requirement is judged.
    for setup in [capture(&[0..9, 12..21], 0), capture(&[0..9; 1], 1_000_000)] {
        let (lines, _) = lines_of(&setup, &[]);
        assert_eq!(lines[..18], not_built(JUDGED), "{lines:?}");
        assert!(lines[18].starts_with("value "), "{lines:?}");
    }
}

/// Verifies TOR-TXCAP-091, 114: with the checks of this version such a run fails 091 alone, not a
/// requirement without a check either.
#[test]
fn tor_txcap_114_the_run_fails_091_alone() {
    // No entry went by in the pause, so the sequence numbers go on.
    let (lines, status) = lines_of(&capture(&[0..9, 9..18], 1_000_000), REGISTRY);
    assert_eq!(status, 1, "{lines:?}");
    let (fails, rest) = lines.split_at(1);
    assert!(
        fails[0].starts_with("FAIL TOR-TXCAP-091 frame 6 "),
        "{lines:?}"
    );
    let (last, values) = rest.split_last().unwrap();
    assert_eq!(last, "FAIL");
    assert!(values.iter().all(|l| l.starts_with("value ")), "{lines:?}");
}

/// Verifies TOR-TXCAP-008, 011, 114: the input errors of the command line, the table, the capture
/// and the limits come first, also where frames come too soon to be placed.
#[test]
fn tor_txcap_114_the_input_errors_before_the_placement_stay_first() {
    let early = || capture(&[0..9, 12..21], 1_000_000);
    assert_eq!(early().run().1, 1);
    // The fault of the table's form is made for the bytes of `tx_100` only.
    for (name, fault, word) in FAULTS.iter().filter(|f| f.0 != "table form") {
        let error = fault(early()).error();
        assert!(names(&error, word), "{name}: {error}");
    }
}

/// The capture of the frames 0 to 17 of a run of the kit's table, a pause without an entry before
/// frame 9, the second frame of VL 17 so many ns sooner, and each requirement that needs no
/// placement broken at a frame of its own.
fn all_broken(early_ns: i64) -> Setup {
    let (mut recs, marks) = kit_recs(&[0..9, 9..18], 0);
    recs[4].stamp_ns -= early_ns;
    // 030: the address on network B. 031: no VL.
    recs[1].data[11] = 0x40;
    recs[5].data[5] = 0x99;
    // 032: a byte more before the sequence number. 033: another checksum.
    let end = recs[6].data.len() - 1;
    recs[6].data.insert(end, 0);
    recs[7].data[24] ^= 1;
    // 034: the addresses of no port, of the same checksum.
    recs[10].data[29] += 1;
    recs[10].data[33] -= 1;
    // 039: the padding of a frame of VL 18. 040: the last number of VL 17.
    recs[13].data[55] = 1;
    *recs[16].data.last_mut().unwrap() ^= 0x80;
    // 032 and 033 for want of the bytes, so 039 and 034 are blocked; its last byte is a 0 (040).
    recs[17].data.truncate(14);
    Setup::n().kit_file(&testkit::marked_file(&recs, &marks))
}

/// Verifies TOR-TXCAP-007, 030 to 034, 039, 040, 091, 114: with the checks of this version and all
/// of these failing a run without a placement has exactly their lines, the two blocked ones among
/// them.
#[test]
fn tor_txcap_114_the_checks_that_need_no_placement_judge_as_in_every_run() {
    let want = [
        (30, "frame 2 "),
        (31, "frame 6 "),
        (32, "frame 7 "),
        (32, "frame 18 "),
        (33, "frame 8 "),
        (33, "frame 18 "),
        (34, "run not judged: TOR-TXCAP-033 failed"),
        (34, "frame 11 "),
        (39, "run not judged: TOR-TXCAP-032 failed"),
        (39, "frame 14 "),
        (40, "frame 17 "),
        (40, "frame 18 "),
        (91, "frame 5 "),
    ];
    let (lines, status) = lines_of(&all_broken(1_000_000), REGISTRY);
    assert_eq!(status, 1);
    let fails: Vec<&String> = lines.iter().filter(|l| l.starts_with("FAIL ")).collect();
    assert_eq!(fails.len(), want.len(), "{fails:?}");
    for (line, (uid, rest)) in fails.iter().zip(want) {
        let start = format!("FAIL TOR-TXCAP-{uid:03} {rest}");
        assert!(line.starts_with(&start), "{line:?} for {start:?}");
    }
    // The same frames in time are placed: the same lines but that of 091, and those of others.
    let (placed, _) = lines_of(&all_broken(0), REGISTRY);
    let (_, others) = fails.split_last().unwrap();
    let of_091 = |line: &String| line.starts_with("FAIL TOR-TXCAP-091 ");
    assert!(!placed.iter().any(of_091), "{placed:?}");
    assert!(
        others.iter().all(|line| placed.contains(line)),
        "{placed:?}"
    );
    for uid in [35, 38, 50] {
        let start = format!("FAIL TOR-TXCAP-{uid:03} ");
        assert!(placed.iter().any(|l| l.starts_with(&start)), "{placed:?}");
    }
}

/// Verifies TOR-TXCAP-007, 114: a run without a placement never ends `PASS` or with an input error,
/// whatever its checks find.
#[test]
fn tor_txcap_114_a_run_without_a_placement_never_passes() {
    let (lines, status) = lines_of(&capture(&[0..9, 12..21], 1_000_000), &every_check(passes));
    assert_eq!(status, 1, "{lines:?}");
    assert_eq!(lines.last().unwrap(), "FAIL");
    let fails: Vec<&String> = lines.iter().filter(|l| l.starts_with("FAIL ")).collect();
    assert_eq!(fails.len(), 1, "{lines:?}");
    assert!(fails[0].starts_with("FAIL TOR-TXCAP-091 run "), "{lines:?}");
}
