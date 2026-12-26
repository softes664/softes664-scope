// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The BAG of a VL (091): the first pair of frames too close, in series of stamps and in captures.

use super::super::bag::first_early_pair;
use super::*;
use crate::checks::testkit::{
    IPV6, Random, T0_NS, agent_capture, least_step_ns, recs, run, sample, sample_every_ms,
    set_clock, with_given, with_inputs, with_tx100,
};
use crate::checks::tolerances::Tolerances;

/// Nanoseconds in a millisecond.
const NS_PER_MS: i64 = 1_000_000;

/// The largest `timebase_ppb` of a set-up line.
const MOST_PPB: i64 = 100_000;

/// The least step the kit's set-up (J 76 160 ns, `stamp_acc_ns` 2000, `timebase_ppb` 5000) allows
/// two frames one BAG of 1 ms apart, ns: 999 895.01 rounded up, less 80 160.
const LEAST_STEP_NS: i64 = 919_736;

/// The tolerances of `t_ppb` whose allowance J + 2 x acc is 44 000 ns.
fn tolerances(t_ppb: i64) -> Tolerances {
    Tolerances {
        j_ns: 40_000,
        ls_ns: 44_004,
        acc_ns: 2000,
        t_ppb,
    }
}

/// The pair found in `stamps_ns` with a BAG of 1 ms and a clock of 10 ppb, which lets the time of a
/// BAG shrink to 999 900 ns exactly: (10^9 + 10^5) x 999 900 = 10^6 x (10^9 - 10).
fn pair_at_1_ms(stamps_ns: &[i64]) -> Option<(usize, usize)> {
    first_early_pair(stamps_ns, NS_PER_MS, &tolerances(10))
}

/// Verifies TOR-TXCAP-091: a pair at the bound passes and one 1 ns closer fails, for every BAG and
/// for neighbours and frames farther apart.
#[test]
fn tor_txcap_091_a_pair_at_the_bound_passes() {
    for bag_ms in [1, 2, 4, 8, 16, 32, 64, 128] {
        for apart in [1, 2, 7] {
            let judged = |last_ns: i64| {
                let mut stamps: Vec<i64> = (0..=apart).map(|k| k * bag_ms * 999_900).collect();
                *stamps.last_mut().unwrap() = last_ns;
                first_early_pair(&stamps, bag_ms * NS_PER_MS, &tolerances(10))
            };
            let bound_ns = apart * bag_ms * 999_900 - 44_000;
            assert_eq!(judged(bound_ns), None, "{bag_ms} {apart}");
            let last = usize::try_from(apart).unwrap();
            assert_eq!(judged(bound_ns - 1), Some((0, last)), "{bag_ms} {apart}");
        }
    }
}

/// Verifies TOR-TXCAP-091: the bound of a clock without an error and of the least accurate one.
#[test]
fn tor_txcap_091_the_error_of_the_clock_widens_the_bound() {
    // 10^6 x 10^9 / (10^9 + 10^5) is 999 900.01, 10^6 x (10^9 - 10^5) / (10^9 + 10^5) 999 800.02.
    for (t_ppb, least_ns) in [(0, 999_901), (MOST_PPB, 999_801)] {
        let judged = |last_ns| first_early_pair(&[0, last_ns], NS_PER_MS, &tolerances(t_ppb));
        assert_eq!(judged(least_ns - 44_000), None, "{t_ppb}");
        assert_eq!(judged(least_ns - 44_001), Some((0, 1)), "{t_ppb}");
    }
}

/// Verifies TOR-TXCAP-091: a clock 100 ppm fast passes over any length; one of 200 ppm passes for
/// neighbours and fails at the first pair long enough.
#[test]
fn tor_txcap_091_a_clock_a_little_too_fast_fails_at_the_first_long_pair() {
    let sent_every = |bag_ns: i64| -> Vec<i64> { (0..5000).map(|k| k * bag_ns).collect() };
    assert_eq!(pair_at_1_ms(&sent_every(999_900)), None);
    // 100 ns a BAG too short: 440 of them use up the 44 000 ns.
    let fast = sent_every(999_800);
    assert_eq!(pair_at_1_ms(&fast[..441]), None);
    assert_eq!(pair_at_1_ms(&fast), Some((0, 441)));
}

/// Verifies TOR-TXCAP-091: of several failing pairs the one of the smallest j, then the smallest i.
#[test]
fn tor_txcap_091_the_smallest_j_then_the_smallest_i() {
    // The pairs (1, 2), (0, 3), (1, 3) and (2, 3) fail.
    let stamps = [0, 2_000_000, 2_900_000, 2_910_000];
    assert_eq!(pair_at_1_ms(&stamps), Some((1, 2)));
    // Frame 2 is too close to both before it, closer to frame 1.
    assert_eq!(pair_at_1_ms(&[0, 1_050_000, 1_900_000]), Some((0, 2)));
}

/// Verifies TOR-TXCAP-091: a stamp that steps back is judged as any other.
#[test]
fn tor_txcap_091_a_stamp_may_step_back() {
    assert_eq!(pair_at_1_ms(&[10_000, 6000]), Some((0, 1)));
    // The largest J and error of a stamp together exceed a BAG of 1 ms: 999 900 - 2 500 000 ns.
    let wide = Tolerances {
        j_ns: 500_000,
        acc_ns: 1_000_000,
        ..tolerances(10)
    };
    let judged =
        |step_ns: i64| first_early_pair(&[5_000_000, 5_000_000 + step_ns], NS_PER_MS, &wide);
    assert_eq!(judged(-1_500_100), None);
    assert_eq!(judged(-1_500_101), Some((0, 1)));
}

/// Verifies TOR-TXCAP-091: one frame has no pair.
#[test]
fn tor_txcap_091_a_single_frame_passes() {
    assert_eq!(pair_at_1_ms(&[]), None);
    assert_eq!(pair_at_1_ms(&[7]), None);
}

/// What TOR-TXCAP-091 gives for the frames of a VL of BAG `bag_ms` stamped `s`, over all pairs.
fn by_text(s: &[i64], bag_ms: i64, of: &Tolerances) -> Option<(usize, usize)> {
    let allowance = i128::from(of.j_ns) + 2 * i128::from(of.acc_ns);
    let is_early = |i: usize, j: usize| {
        let step = i128::from(s[j]) - i128::from(s[i]) + allowance;
        let apart = i128::try_from(j - i).unwrap() * i128::from(bag_ms) * 1_000_000;
        step * (1_000_000_000 + 100_000) < apart * (1_000_000_000 - i128::from(of.t_ppb))
    };
    let mut pairs = (0..s.len()).flat_map(|j| (0..j).map(move |i| (i, j)));
    pairs.find(|&(i, j)| is_early(i, j))
}

/// Verifies TOR-TXCAP-091 at the ends of the range of a stamp (TOR-TXCAP-106).
#[test]
fn tor_txcap_091_the_largest_stamps_and_bag_stay_in_range() {
    let most = i64::MAX;
    for (stamps, want) in [
        (&[0, most][..], None),
        (&[0, most, most], Some((1, 2))),
        (&[0, 0, most], Some((0, 1))),
        (&[most, 0], Some((0, 1))),
        (&[0, most - 128_000_000, most], None),
    ] {
        let found = first_early_pair(stamps, 128 * NS_PER_MS, &tolerances(MOST_PPB));
        assert_eq!(found, want, "{stamps:?}");
        assert_eq!(by_text(stamps, 128, &tolerances(MOST_PPB)), want);
    }
}

/// The stamps of up to 12 frames of BAG `bag_ms`: a clock fast or slow, jitter, frames left out,
/// and in half of the series the last frame within 1 ns of the bound to the first.
fn random_stamps(random: &mut Random, bag_ms: i64, of: &Tolerances) -> Vec<i64> {
    let mut below = |n: u32| i64::from(random.below(n));
    let count = 1 + below(12);
    let rate_ppm = [-10_000, -200, 0, 200][usize::try_from(below(4)).unwrap()];
    let jitter = [1, 40_000, 200_000][usize::try_from(below(3)).unwrap()];
    let (mut stamps, mut slot) = (Vec::new(), 0);
    for _ in 0..count {
        let late_ns = below(jitter);
        stamps.push(T0_NS + slot * bag_ms * (1_000_000 + rate_ppm) + late_ns);
        slot += if below(8) == 0 { 1 + below(4) } else { 1 };
    }
    if below(2) == 0 {
        // At the bound to the first frame or 1 ns closer, which fails.
        let apart_ns = (count - 1) * bag_ms * NS_PER_MS;
        let least_ns = least_step_ns(apart_ns, of.j_ns, (of.acc_ns, of.t_ppb));
        *stamps.last_mut().unwrap() = stamps[0] + least_ns - below(2);
    }
    stamps
}

/// Verifies TOR-TXCAP-091 against its text over all pairs on random series.
#[test]
fn tor_txcap_091_random_series_have_the_pair_of_the_text() {
    // No pair, neighbours, a pair farther apart from the first frame, one from a later frame.
    let mut kinds = [0; 4];
    for seed in 0..20_000 {
        let mut random = Random(seed);
        let bag_ms = 1 << random.below(8);
        let of = Tolerances {
            j_ns: 40_000 + i64::from(random.below(460_001)),
            acc_ns: [0, 2000, 1_000_000][usize::try_from(random.below(3)).unwrap()],
            ..tolerances([0, 10, 5000, MOST_PPB][usize::try_from(random.below(4)).unwrap()])
        };
        let stamps = random_stamps(&mut random, bag_ms, &of);
        let want = by_text(&stamps, bag_ms, &of);
        let found = first_early_pair(&stamps, bag_ms * NS_PER_MS, &of);
        assert_eq!(found, want, "{seed}: {bag_ms} {of:?} {stamps:?}");
        let kind = match want {
            None => 0,
            Some((i, j)) if j == i + 1 => 1,
            Some((0, _)) => 2,
            Some(_) => 3,
        };
        kinds[kind] += 1;
    }
    assert!(kinds.iter().all(|&kind| kind > 500), "{kinds:?}");
}

/// The lines of 091 on table `t` and `recs`, losses marked on some of them, without a placement.
fn judged(t: &Table, recs: &[Rec], marks: &[(usize, u32)]) -> Vec<String> {
    lines_of(t, &marked_file(recs, marks))
}

/// The lines of 091 on table `t` and the capture `file` without a placement.
fn lines_of(t: &Table, file: &[u8]) -> Vec<String> {
    with_inputs(t, file, |i| lines(run_with(&[91], REGISTRY, i)))
}

/// The line of 091 at the later one of the records of the indices `pair` of `recs`; `rest` is the
/// name of the VL and the BAGs the two are apart.
fn of_091(recs: &[Rec], pair: (usize, usize), (vl, bags): (&str, &str)) -> String {
    let (earlier, later) = pair;
    let start = head(91, recs, later);
    let step_ns = recs[later].stamp_ns - recs[earlier].stamp_ns;
    let (earlier, later) = (earlier + 1, later + 1);
    format!(
        "{start}VL {vl}: frame {later} comes {step_ns} ns after frame {earlier}, too soon for \
         {bags} ms"
    )
}

/// Frames of VL 17, whose BAG is 1 ms in [`sample_every_ms`], at `at_ns` from [`T0_NS`].
fn of_vl_17(at_ns: &[i64]) -> Vec<Rec> {
    let sent = run(&sample_every_ms(), 1);
    let frames = sent.iter().filter(|s| s.vl == 0);
    let at = |(s, at_ns): (&testkit::Sent, &i64)| testkit::rec(T0_NS + at_ns, &s.data);
    frames.zip(at_ns).map(at).collect()
}

/// Verifies TOR-TXCAP-091: the bound is made of the J of the table and of the errors of the set-up
/// line of the capture.
#[test]
fn tor_txcap_091_the_bound_is_that_of_the_table_and_the_set_up() {
    for (acc_ns, t_ppb, least_ns) in [
        (2000, 5000, LEAST_STEP_NS),
        (2000, 10, 999_900 - 80_160),
        (0, 10, 999_900 - 76_160),
    ] {
        let judged = |recs: &[Rec]| {
            let mut capture = agent_capture(recs, true);
            set_clock(&mut capture, acc_ns, t_ppb);
            lines_of(&sample_every_ms(), &capture.bytes())
        };
        assert_eq!(
            judged(&of_vl_17(&[0, least_ns])),
            ["PASS"],
            "{acc_ns} {t_ppb}"
        );
        let early = of_vl_17(&[0, least_ns - 1]);
        let want = [
            of_091(&early, (0, 1), ("0x0011", "1 BAG of 1")),
            "FAIL".to_owned(),
        ];
        assert_eq!(judged(&early), want, "{acc_ns} {t_ppb}");
    }
}

/// Verifies TOR-TXCAP-091: only the ES frames of the VL are counted, and the line gives the record
/// numbers.
#[test]
fn tor_txcap_091_other_frames_between_two_are_not_counted() {
    let t = sample_every_ms();
    let between = |last_ns: i64| {
        let mut all = of_vl_17(&[0, 1000, 2000, 3000, 4000, last_ns]);
        // A frame of VL 18, of no VL, of the destination of VL 17 but not IPv4, of another station.
        all[1].data[5] = 0x12;
        all[2].data[5] = 0x99;
        all[3].data[12..14].copy_from_slice(&IPV6);
        all[4].data[6] = 0;
        all
    };
    assert_eq!(judged(&t, &between(LEAST_STEP_NS), &[]), ["PASS"]);
    let early = between(LEAST_STEP_NS - 1);
    let want = [
        of_091(&early, (0, 5), ("0x0011", "1 BAG of 1")),
        "FAIL".to_owned(),
    ];
    assert_eq!(judged(&t, &early, &[]), want);
}

/// Verifies TOR-TXCAP-091: the frames are judged across a pause as they were captured, so those
/// lost in it only widen a pair.
#[test]
fn tor_txcap_091_a_pause_only_widens_a_pair() {
    let t = sample_every_ms();
    let after = |pause_ns: i64| {
        let recs = of_vl_17(&[0, LEAST_STEP_NS, LEAST_STEP_NS + pause_ns]);
        (judged(&t, &recs, &[(2, 3)]), recs)
    };
    // Each step alone is at the bound, both together are too short.
    let (found, recs) = after(LEAST_STEP_NS);
    let want = of_091(&recs, (0, 2), ("0x0011", "2 BAG of 1"));
    assert_eq!(found, [want, "FAIL".to_owned()]);
    assert_eq!(judged(&t, &recs, &[]), found);
    // One frame lost, and an hour.
    assert_eq!(after(LEAST_STEP_NS + NS_PER_MS).0, ["PASS"]);
    assert_eq!(after(testkit::HOUR_NS).0, ["PASS"]);
}

/// Verifies TOR-TXCAP-091: each VL that fails has one line, at its first pair.
#[test]
fn tor_txcap_091_two_vls_have_one_line_each() {
    let mut all = recs(&run(&sample(), 5));
    assert_eq!(judged(&sample(), &all, &[]), ["PASS"]);
    // The third and the fourth frame of VL 17, the third of VL 18, 1 ms early each.
    for record in [8, 9, 12] {
        all[record].stamp_ns -= NS_PER_MS;
    }
    let want = [
        of_091(&all, (0, 8), ("0x0011", "2 BAG of 128")),
        of_091(&all, (1, 9), ("0x0012", "2 BAG of 128")),
        "FAIL".to_owned(),
    ];
    assert_eq!(judged(&sample(), &all, &[]), want);
}

/// Verifies TOR-TXCAP-091: the line is the same whether the frames are placed or not.
#[test]
fn tor_txcap_091_the_placement_does_not_count() {
    let mut all = recs(&run(&sample(), 5));
    all[8].stamp_ns -= 200_000;
    let want = [
        of_091(&all, (0, 8), ("0x0011", "2 BAG of 128")),
        "FAIL".to_owned(),
    ];
    assert_eq!(judged(&sample(), &all, &[]), want);
    assert_eq!(run_lines(&[91], &sample(), &all, &[]), want);
    // From another opening every frame lies on an entry of another VL.
    let file = marked_file(&all, &[]);
    let elsewhere = with_given(&sample(), &file, (1, &[]), |i| {
        lines(run_with(&[91], REGISTRY, i))
    });
    assert_eq!(elsewhere, want);
}

/// A frame of a VL record the table does not have, which no capture gives, fails 091.
#[test]
fn a_frame_of_a_vl_record_out_of_the_table_is_not_passed() {
    let file = marked_file(&of_vl_17(&[0]), &[]);
    let found = with_inputs(&sample_every_ms(), &file, |i| {
        let mut inputs = i.clone();
        inputs.board.frames[0].vl = Some(99);
        lines(run_with(&[91], REGISTRY, &inputs))
    });
    let line = "FAIL TOR-TXCAP-091 run VL record 99: its BAG not found";
    assert_eq!(found, [line, "FAIL"]);
}

/// Verifies TOR-TXCAP-091: a capture without an ES frame gives no line.
#[test]
fn tor_txcap_091_no_frame_gives_no_line() {
    assert_eq!(judged(&sample(), &[], &[]), ["PASS"]);
}

#[test]
fn tor_txcap_091_the_bench_frames_pass() {
    let found = with_tx100(|i| lines(run_with(&[91], REGISTRY, i)));
    assert_eq!(found, ["PASS"]);
}
