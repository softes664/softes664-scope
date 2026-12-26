// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The jitter of a VL (094) and the phase of the network (095).

use scope_decode::table::NETWORK_B;

use super::*;
use crate::checks::testkit::{NETWORK_B_ONLY, Random, recs, run, sample, with_given, with_tx100};
use crate::out::Failure;

/// The requirements judged here.
const UIDS: [u16; 2] = [94, 95];

/// The line of 094 at the record of index `record` of `recs`: the VL of its entry and the spread.
fn of_094(recs: &[Rec], record: usize, vl: &str, spread_ns: i64) -> String {
    let start = head(94, recs, record);
    format!(
        "{start}the latest frame on the entries of VL {vl}: their delays spread over {spread_ns} \
         ns, above Ls {LS_NS} ns"
    )
}

/// The line of 095 at the record of index `record` of `recs` with the network spread.
fn of_095(recs: &[Rec], record: usize, spread_ns: i64) -> String {
    let start = head(95, recs, record);
    format!(
        "{start}the latest of all ES frames: their delays spread over {spread_ns} ns, above Ls \
         {LS_NS} ns"
    )
}

/// The records of `periods` periods of the kit's table, each of `late` that many ns late.
fn sent(periods: u32, late: &[(usize, i64)]) -> Vec<Rec> {
    let mut all = recs(&run(&sample(), periods));
    for &(record, late_ns) in late {
        all[record].stamp_ns += late_ns;
    }
    all
}

/// Verifies TOR-TXCAP-094, 095: a spread of exactly Ls passes and the next fraction above it fails.
#[test]
fn tor_txcap_094_095_a_spread_of_exactly_ls_passes() {
    // The positions 2 to 6: the delays are judged by the line of the first and the last frame, both
    // of VL 19, the second frame half way between them on VL 19 too. With the last frame d ns late
    // the second one, L ns late, has the delay L - d / 2; the others lie above that line.
    let judged = |late_ns: i64, last_ns: i64| {
        let late = [(3, late_ns), (4, last_ns), (5, last_ns), (6, last_ns)];
        let part = sent(2, &late)[2..7].to_vec();
        let file = marked_file(&part, &[]);
        let found = with_given(&sample(), &file, (2, &[]), |i| {
            lines(run_with(&UIDS, REGISTRY, i))
        });
        (part, found)
    };
    for (late_ns, last_ns) in [(LS_NS, 0), (LS_NS, 1), (LS_NS + 1, 2), (LS_NS + 2, 4)] {
        assert_eq!(judged(late_ns, last_ns).1, ["PASS"], "{late_ns} {last_ns}");
    }
    // Ls + 1, Ls + 1 / 2 and Ls + 1 / 2 on another line.
    for (late_ns, last_ns) in [(LS_NS + 1, 0), (LS_NS + 1, 1), (LS_NS + 2, 3)] {
        let (part, found) = judged(late_ns, last_ns);
        let want = [
            of_094(&part, 1, "0x0013", LS_NS + 1),
            of_095(&part, 1, LS_NS + 1),
            "FAIL".to_owned(),
        ];
        assert_eq!(found, want, "{late_ns} {last_ns}");
    }
}

/// Verifies TOR-TXCAP-094, 095: one late frame fails both, at it.
#[test]
fn tor_txcap_094_095_one_late_frame_fails_both_at_it() {
    let all = sent(4, &[(6, 100_000)]);
    let want = [
        of_094(&all, 6, "0x0013", 100_000),
        of_095(&all, 6, 100_000),
        "FAIL".to_owned(),
    ];
    assert_eq!(run_lines(&UIDS, &sample(), &all, &[]), want);
}

/// Verifies TOR-TXCAP-094, 095: one early frame fails both at the latest of the others, the
/// earliest of equal ones.
#[test]
fn tor_txcap_094_095_an_early_frame_fails_at_the_first_of_the_others() {
    let all = sent(4, &[(6, -100_000)]);
    let want = [
        of_094(&all, 2, "0x0013", 100_000),
        of_095(&all, 0, 100_000),
        "FAIL".to_owned(),
    ];
    assert_eq!(run_lines(&UIDS, &sample(), &all, &[]), want);
}

/// Verifies TOR-TXCAP-095: a whole VL late against the others fails the network alone, at its
/// first frame.
#[test]
fn tor_txcap_095_a_whole_vl_shifted_fails_the_network_alone() {
    let shifted = |by_ns: i64| sent(4, &[1, 5, 9, 13].map(|record| (record, by_ns)));
    assert_eq!(run_lines(&UIDS, &sample(), &shifted(LS_NS), &[]), ["PASS"]);
    let all = shifted(LS_NS + 1);
    let want = [of_095(&all, 1, LS_NS + 1), "FAIL".to_owned()];
    assert_eq!(run_lines(&UIDS, &sample(), &all, &[]), want);
}

/// Verifies TOR-TXCAP-094: each VL whose spread is above Ls has its line.
#[test]
fn tor_txcap_094_two_vls_have_a_line_each() {
    let all = sent(4, &[(5, 90_000), (8, 95_000)]);
    let want = [
        of_094(&all, 5, "0x0012", 90_000),
        of_094(&all, 8, "0x0011", 95_000),
        of_095(&all, 8, 95_000),
        "FAIL".to_owned(),
    ];
    assert_eq!(run_lines(&UIDS, &sample(), &all, &[]), want);
}

/// Verifies TOR-TXCAP-094: the frame counts to the VL of its entry when it names another VL or
/// none.
#[test]
fn tor_txcap_094_a_frame_on_an_entry_of_another_vl_counts_there() {
    for named in [0x11, 0x99] {
        let mut all = sent(4, &[(6, 100_000)]);
        // Byte 5 of the destination is the low one of the `vl_id`.
        all[6].data[5] = named;
        let want = [
            of_094(&all, 6, "0x0013", 100_000),
            of_095(&all, 6, 100_000),
            "FAIL".to_owned(),
        ];
        assert_eq!(run_lines(&UIDS, &sample(), &all, &[]), want, "{named:#x}");
    }
}

/// Verifies TOR-TXCAP-094, 095: one map over all frames, across the pauses.
#[test]
fn tor_txcap_094_095_the_frames_after_a_pause_are_judged_with_those_before() {
    // Two entries go by in the pause; the segment after it is late as a whole, the one after the
    // second pause is not.
    let all = sent(9, &[]);
    let mut cut = [&all[..9], &all[11..16], &all[20..]].concat();
    for rec in &mut cut[9..14] {
        rec.stamp_ns += 90_000;
    }
    let want = [
        // The positions 12, 13 and 11: VL 17, VL 18 and VL 19.
        of_094(&cut, 10, "0x0011", 90_000),
        of_094(&cut, 11, "0x0012", 90_000),
        of_094(&cut, 9, "0x0013", 90_000),
        of_095(&cut, 9, 90_000),
        "FAIL".to_owned(),
    ];
    let mut found = run_lines(&UIDS, &sample(), &cut, &[(9, 2), (14, 4)]);
    let mut want = want.to_vec();
    found.sort();
    want.sort();
    assert_eq!(found, want);
}

/// Verifies TOR-TXCAP-094: a VL of network B only has no line, and the VL records after it keep
/// their numbers.
#[test]
fn tor_txcap_094_a_vl_of_network_b_only_is_not_judged() {
    let mut t = sample();
    t.vls[0].networks = NETWORK_B;
    assert_eq!(t.vls[NETWORK_B_ONLY].networks, NETWORK_B);
    // Three entries in a period: VL 18, 19 and 19.
    let mut all = recs(&run(&t, 4));
    assert_eq!(all.len(), 12);
    assert_eq!(run_lines(&UIDS, &t, &all, &[]), ["PASS"]);
    all[4].stamp_ns += 100_000;
    let found = run_lines(&UIDS, &t, &all, &[]);
    assert_eq!(found.len(), 3, "{found:?}");
    assert!(found[0].starts_with(&head(94, &all, 4)), "{found:?}");
    assert!(found[0].contains(" VL 0x0013: "), "{found:?}");
    assert!(found[1].starts_with(&head(95, &all, 4)), "{found:?}");
}

/// Verifies TOR-TXCAP-094, 095: a capture without an ES frame gives no line, with losses too.
#[test]
fn tor_txcap_094_095_no_frame_gives_no_line() {
    let mut other = sent(1, &[]);
    for rec in &mut other {
        rec.data[6] = 0;
    }
    assert_eq!(run_lines(&UIDS, &sample(), &[], &[]), ["PASS"]);
    assert_eq!(run_lines(&UIDS, &sample(), &other, &[(2, 7)]), ["PASS"]);
}

#[test]
fn tor_txcap_094_095_the_bench_frames_pass() {
    assert_eq!(
        with_tx100(|i| lines(run_with(&UIDS, REGISTRY, i))),
        ["PASS"]
    );
}

/// A failure the text of a requirement gives, in the order of the lines: by check, then by frame.
#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Judged {
    /// The number of the requirement.
    uid: u16,
    /// The index of the frame.
    frame: usize,
    /// The spread in whole ns, rounded up.
    spread_ns: i128,
}

/// What TOR-TXCAP-094 and 095 give for `frames`, each the time of its entry and its stamp in ns and
/// the VL of its entry, in fractions: 1 + r = n / d of each pair of frames and of r = 0.
fn by_text(frames: &[(i128, i128, usize)]) -> Vec<Judged> {
    // Delays times d.
    let delays = |(n, d): (i128, i128)| -> Vec<i128> {
        frames.iter().map(|&(e, s, _)| s * d - e * n).collect()
    };
    let spread = |of: &[i128]| of.iter().max().unwrap() - of.iter().min().unwrap();
    let mut rates = vec![(1, 1)];
    for (j, late) in frames.iter().enumerate() {
        let pair = |early: &(i128, i128, usize)| (late.1 - early.1, late.0 - early.0);
        rates.extend(frames[..j].iter().map(pair));
    }
    let tried = rates.into_iter().map(|rate| (spread(&delays(rate)), rate));
    let smaller =
        |a: &(i128, (i128, i128)), b: &(i128, (i128, i128))| (a.0 * b.1.1).cmp(&(b.0 * a.1.1));
    let (_, rate) = tried.min_by(smaller).unwrap();
    let (delays, limit) = (delays(rate), i128::from(LS_NS) * rate.1);
    let judge = |uid: u16, set: Vec<usize>| -> Option<Judged> {
        let of: Vec<i128> = set.iter().map(|&i| delays[i]).collect();
        let largest = of.iter().max()?;
        let frame = set[of.iter().position(|d| d == largest)?];
        let spread_ns = (spread(&of) + rate.1 - 1) / rate.1;
        (spread(&of) > limit).then_some(Judged {
            uid,
            frame,
            spread_ns,
        })
    };
    let on_vl = |vl| (0..frames.len()).filter(|&i| frames[i].2 == vl).collect();
    let mut found: Vec<Judged> = (0..5).filter_map(|vl| judge(94, on_vl(vl))).collect();
    found.extend(judge(95, (0..frames.len()).collect()));
    found
}

/// Verifies TOR-TXCAP-094, 095 against their text on random captures of up to three segments; 094
/// never fails without 095.
#[test]
fn tor_txcap_094_095_random_captures_have_the_failures_of_the_text() {
    let t = sample();
    let all = run(&t, 8);
    // Passed, 095 alone, both.
    let mut kinds = [0; 3];
    for seed in 0..5000 {
        let mut random = Random(seed);
        let mut below = |n: u32| usize::try_from(random.below(n)).unwrap();
        let opening = below(4);
        let (mut position, mut sizes) = (opening, Vec::new());
        let (mut cut, mut marks, mut frames) = (Vec::new(), Vec::new(), Vec::new());
        let jitter = [1, 40_000, 80_200, 160_000][below(4)];
        let shifted = (below(5), [0, 60_000, 80_161, 80_162][below(4)]);
        for segment in 0..=below(3) {
            if segment > 0 {
                let size = below(4);
                position += size;
                sizes.push(u64::try_from(size).unwrap());
                marks.push((cut.len(), 1));
            }
            for _ in 0..=below(6) {
                let sent = &all[position];
                let shift = if sent.vl == shifted.0 { shifted.1 } else { 0 };
                let late = i64::try_from(shift + below(jitter)).unwrap();
                let stamp_ns = sent.stamp_ns + late;
                cut.push(testkit::rec(stamp_ns, &sent.data));
                frames.push((sent.stamp_ns.into(), stamp_ns.into(), sent.vl));
                position += 1;
            }
        }
        let mut want = by_text(&frames);
        want.sort_unstable();
        let file = marked_file(&cut, &marks);
        let found = with_given(&t, &file, (opening, &sizes), |i| {
            run_with(&UIDS, REGISTRY, i).failures
        });
        let is_same = |(found, want): (&Failure, &Judged)| {
            (found.uid, found.place) == (want.uid, testkit::place(&cut, want.frame))
                && (found.text).contains(&format!(" over {} ns", want.spread_ns))
        };
        assert_eq!(found.len(), want.len(), "{seed}: {found:?} {want:?}");
        assert!(
            found.iter().zip(&want).all(is_same),
            "{seed}: {found:?} {want:?}"
        );
        let has = |uid| found.iter().any(|f| f.uid == uid);
        assert!(!has(94) || has(95), "{seed}");
        kinds[usize::from(has(94)) + usize::from(has(95))] += 1;
    }
    assert!(kinds.iter().all(|&kind| kind > 300), "{kinds:?}");
}
