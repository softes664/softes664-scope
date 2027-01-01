// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The lines and the reasons of the comparison, by hand: frames of host times that are whole
//! numbers, in captures of 20 ms.

use super::super::comparison::setup_of_pair;
use super::*;
use crate::cli::Net::{A, B};
use crate::compare::tests::kit::{Pair, Recording, frame, numbered};

/// The middle of the captures, ns.
const MIDDLE: i64 = 2_000_000_000;
/// The first moment at which a frame is judged, and the first the captures cover, ns.
const FIRST: i64 = START + 500_025;
const START: i64 = MIDDLE - 10_000_000;

/// Two captures without a frame.
fn around() -> [Recording; 2] {
    [0, 1].map(|_| Recording::exact(START, MIDDLE + 10_000_000))
}

/// Asserts that the run on `a` and `b` ends with `status`, and that its detail lines are `want`.
#[track_caller]
fn assert_detail(a: Recording, b: Recording, status: u8, want: &[&str]) {
    let setup = setup_of_pair(&Pair::of(a, b), 1);
    let (lines, ended) = setup.run();
    assert_eq!(ended, status, "{lines:?}");
    assert_eq!(detail(&setup), want);
    note(want.iter().copied());
}

/// VL 17 has none where no frame has a copy.
const NO_PAIR_17: &str = "reason not-judged DUAL-014 TOR-TXCAP-127 vl 0x0011";
/// VL 18 has no pair in any of these captures.
const NO_PAIR: &str = "reason not-judged DUAL-014 TOR-TXCAP-127 vl 0x0012";

/// By hand: a frame of A before the common time is judged; one pair with a judged frame of A only,
/// one with both; one frame excused by the end of the other capture, one by its start.
#[test]
pub(super) fn tor_txcap_140_each_frame_to_compare_has_one_line() {
    let [mut a, mut b] = around();
    for (at, number) in [
        (START + 1000, 1),
        (FIRST, 2),
        (MIDDLE, 3),
        (MIDDLE + 5_000_000, 4),
    ] {
        a = a.with(at, &numbered(A, 0, number));
    }
    for (at, number) in [
        (START + 100, 6),
        (FIRST - 1, 2),
        (FIRST + 475, 5),
        (MIDDLE + 30_000, 3),
    ] {
        b = b.with(at, &numbered(B, 0, number));
    }
    a.marks.push((0, 1));
    b.losses_behind = 1;
    let want = [
        "pair 2 2 -1 -1",
        "pair 3 4 30000 30000",
        "excused A 4",
        "excused B 3",
        "unjudged A 1",
        "unjudged B 1",
        NO_PAIR,
    ];
    assert_detail(a, b, 2, &want);
}

/// Verifies TOR-TXCAP-121, 142: each way a copy may be missing.
#[test]
pub(super) fn tor_txcap_121_142_a_missing_copy_has_the_reason_why() {
    let [a, b] = around();
    // The Ethernet header alone holds no number.
    let short = a.clone().with(MIDDLE, &frame(A, 0)[..14]);
    let want = [
        "reason failure DUAL-001 TOR-TXCAP-121 frame A 1 length=14",
        NO_PAIR_17,
        NO_PAIR,
    ];
    assert_detail(short, b.clone(), 1, &want);

    let alone = b.clone().with(MIDDLE, &numbered(B, 0, 9));
    let want = [
        "reason failure DUAL-002 TOR-TXCAP-121 frame B 1 number=9",
        NO_PAIR_17,
        NO_PAIR,
    ];
    assert_detail(a.clone(), alone.clone(), 1, &want);

    // The same number twice on A: the one of B is nearer to the first.
    let one = a.clone().with(MIDDLE, &numbered(A, 0, 9));
    let twice = one.clone().with(MIDDLE + 1_000_000, &numbered(A, 0, 9));
    let want = [
        "pair 1 1 0 0",
        "reason failure DUAL-003 TOR-TXCAP-121 frame A 2 number=9 other=1 nearer=1",
        NO_PAIR,
    ];
    assert_detail(twice, alone, 1, &want);

    // Losses behind the frame of A: that of B is another one, whose copy was lost.
    let mut lost = one;
    lost.losses_behind = 1;
    let later = b.with(MIDDLE + 600_000, &numbered(B, 0, 9));
    let want = [
        "excused B 1",
        "reason failure DUAL-004 TOR-TXCAP-121 frame A 1 number=9 other=1 low=600000 high=600000",
        NO_PAIR_17,
        NO_PAIR,
    ];
    assert_detail(lost, later, 1, &want);
}

/// Verifies TOR-TXCAP-123, 142: a copy of another length whose bytes differ too has both reasons,
/// at each frame of the pair; the source address does not count.
#[test]
pub(super) fn tor_txcap_123_142_the_length_and_the_bytes_have_a_reason_each() {
    let [a, b] = around();
    let mut other = frame(B, 0);
    assert_eq!(other.len(), 83);
    other[20] ^= 1;
    other[30] ^= 1;
    let same_length = b.clone().with(MIDDLE, &other);
    let a = a.with(MIDDLE, &frame(A, 0));
    let bytes = |net: &str| {
        format!("reason failure DUAL-006 TOR-TXCAP-123 frame {net} 1 copy=1 offset=20 bytes=2")
    };
    let [of_a, of_b] = ["A", "B"].map(bytes);
    let want = ["pair 1 1 0 0", &of_a, &of_b, NO_PAIR];
    assert_detail(a.clone(), same_length, 1, &want);

    other.push(other[82]);
    let want = [
        "pair 1 1 0 0",
        "reason failure DUAL-005 TOR-TXCAP-123 frame A 1 copy=1 length=83 copy_length=84",
        &of_a,
        "reason failure DUAL-005 TOR-TXCAP-123 frame B 1 copy=1 length=84 copy_length=83",
        &of_b,
        NO_PAIR,
    ];
    assert_detail(a, b.with(MIDDLE, &other), 1, &want);
}

/// Verifies TOR-TXCAP-124, 125, 143: the skew as seen from each frame of a pair, at the limits.
#[test]
pub(super) fn tor_txcap_124_125_143_the_skew_has_its_reason_at_both_frames() {
    // The frame of A is on the wire within 10 ns, that of B at one moment.
    let pair = |later_ns: i64| {
        let [a, b] = around();
        let a = a.within((MIDDLE, MIDDLE + 10), &frame(A, 0));
        (a, b.with(MIDDLE + later_ns, &frame(B, 0)))
    };
    let (a, b) = pair(500_036);
    let want = [
        "pair 1 1 500026 500036",
        "reason failure DUAL-007 TOR-TXCAP-124 frame A 1 copy=1 low=500026 high=500036",
        "reason failure DUAL-008 TOR-TXCAP-124 frame B 1 copy=1 low=-500036 high=-500026",
        NO_PAIR,
    ];
    assert_detail(a, b, 1, &want);
    for (later_ns, low, high) in [(500_035, 500_025, 500_035), (499_976, 499_966, 499_976)] {
        let (a, b) = pair(later_ns);
        let unclear = "reason not-judged DUAL-013 TOR-TXCAP-125 frame";
        let want = [
            format!("pair 1 1 {low} {high}"),
            format!("{unclear} A 1 copy=1 low={low} high={high}"),
            format!("{unclear} B 1 copy=1 low=-{high} high=-{low}"),
            NO_PAIR.to_owned(),
        ];
        assert_detail(a, b, 2, &want.each_ref().map(String::as_str));
    }
    let (a, b) = pair(499_975);
    assert_detail(a, b, 2, &["pair 1 1 499965 499975", NO_PAIR]);
}

/// Verifies TOR-TXCAP-118, 158, 160: every cause for which two captures cannot be compared, and
/// each frame to compare. A period has 14 frames on A, 12 of them on both networks.
#[test]
pub(super) fn tor_txcap_158_160_every_cause_of_captures_that_cannot_be_compared_has_its_reason() {
    let right = Pair::right(1);
    let mut no_clock_a = right.clone();
    no_clock_a.a.readings.clear();
    let mut no_clock = no_clock_a.clone();
    no_clock.b.readings.clear();
    let mut nothing = no_clock.clone();
    nothing.table.vls[0].networks = 1;
    nothing.table.vls[1].networks = 2;
    let mut other_boot = right.clone();
    other_boot.table = nothing.table.clone();
    let [a, b, boots, no_vl] = ["DUAL-009", "DUAL-010", "DUAL-011", "DUAL-012"]
        .map(|code| format!("reason not-judged {code} TOR-TXCAP-118 run"));
    for (pair, boots_of_host, frames, want) in [
        (&no_clock_a, 1, 24, vec![&a]),
        (&no_clock_a, 2, 24, vec![&a]),
        (&no_clock, 1, 24, vec![&a, &b]),
        (&right, 2, 24, vec![&boots]),
        (&nothing, 1, 0, vec![&a, &b, &no_vl]),
        (&other_boot, 2, 0, vec![&boots, &no_vl]),
    ] {
        let setup = setup_of_pair(pair, boots_of_host);
        assert_eq!(setup.run().1, 2);
        let detail = detail(&setup);
        let (unjudged, reasons) = detail.split_at(frames);
        assert!(
            unjudged.iter().all(|l| l.starts_with("unjudged ")),
            "{unjudged:?}"
        );
        assert_eq!(reasons.iter().collect::<Vec<_>>(), want);
        note(want);
    }
    let detail = detail(&setup_of_pair(&no_clock_a, 1));
    let of = |net: &str| {
        detail
            .iter()
            .filter(|l| l.split(' ').nth(1) == Some(net))
            .count()
    };
    assert_eq!((of("A"), of("B")), (12, 12));
}
