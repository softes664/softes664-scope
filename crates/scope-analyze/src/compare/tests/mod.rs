// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The comparison of two captures: what cannot be compared, a frame without a copy and a VL
//! without a pair.

use scope_decode::table::{NETWORK_A, NETWORK_B};

use super::frames::Frame;
use super::*;
use crate::host::Interval;
use crate::out::{Failure, Place};
use kit::{A_ONLY, B_ONLY, BOTH, Pair, Recording, frame, numbered};

mod copies;
mod frames;
mod gaps;
mod judge;
pub(crate) mod kit;
pub(crate) mod long;
mod oracle;
mod values;

/// A host time in the middle of a recording, ns.
const MIDDLE_NS: i64 = 2_000_000_000;

/// What the captures of [`around`] cover before and after [`MIDDLE_NS`], ns.
const HALF_NS: i64 = 10_000_000;

/// The most two copies sent in time may lie apart in host time, ns.
const APART_NS: i64 = 500_025;

/// Two recordings without a frame, both around [`MIDDLE_NS`].
fn around() -> [Recording; 2] {
    [0, 1].map(|_| Recording::exact(MIDDLE_NS - HALF_NS, MIDDLE_NS + HALF_NS))
}

/// A judged frame of VL record `vl` with the sequence number `number`, on the wire between the host
/// times `interval`, ns.
fn to_compare(vl: usize, number: u8, interval: (i64, i64)) -> Frame<'static> {
    Frame {
        place: Place::Run,
        vl,
        number: Some(number),
        data: &[],
        interval: Interval {
            low_ns: interval.0.into(),
            high_ns: interval.1.into(),
        },
        judged: true,
    }
}

/// The failure lines of the comparison of `pair` in their order, none when it passes; or why it
/// gives no verdict.
fn failures(pair: &Pair) -> Result<Vec<String>, CompareError> {
    let mut failures = pair.with(compare)?.failures;
    failures.sort_unstable();
    Ok(failures.iter().map(Failure::to_string).collect())
}

/// Asserts that there is one line for each start of `want`, in its order, each a place in a file.
/// Without one the comparison may also end as one that has no pair for each VL.
fn fail_at(pair: &Pair, want: &[&str]) {
    let lines = match failures(pair) {
        Err(CompareError::NoPair(_)) if want.is_empty() => return,
        lines => lines.unwrap(),
    };
    let starts = lines.iter().zip(want).all(|(l, w)| l.starts_with(w));
    assert!(starts && lines.len() == want.len(), "{lines:?}, {want:?}");
}

#[test]
fn tor_txcap_118_a_capture_without_a_clock_block_cannot_be_compared() {
    let right = Pair::right(1);
    for (nets, named, option) in [
        (&[Net::A][..], Net::A, "capture-a"),
        (&[Net::B], Net::B, "capture-b"),
        (&Net::ALL, Net::A, "capture-a"),
    ] {
        let mut pair = right.clone();
        for net in nets {
            let side = if *net == Net::A {
                &mut pair.a
            } else {
                &mut pair.b
            };
            side.readings.clear();
        }
        let error = failures(&pair).unwrap_err();
        assert_eq!(error, CompareError::NoClock(named));
        let text = error.to_string();
        assert!(text.split(' ').any(|w| w == option), "{text}");
    }
}

#[test]
fn tor_txcap_118_captures_of_two_boots_cannot_be_compared() {
    let error = Pair::right(1).with(|table, a, b| {
        let mut b = b.clone();
        b.boot = Some("1b5c1f3e-9a27-4d10-8e6b-2f4a7c9d0e13");
        compare(table, a, &b).unwrap_err()
    });
    assert_eq!(error, CompareError::Boots);
}

/// Verifies TOR-TXCAP-118: the receive VL of the table, whose networks are both, is none to
/// compare.
#[test]
fn tor_txcap_118_a_table_without_a_transmit_vl_on_both_networks_has_nothing_to_compare() {
    let mut pair = Pair::right(1);
    let [first, second] = BOTH;
    pair.table.vls[first].networks = NETWORK_A;
    assert_ne!(failures(&pair), Err(CompareError::NoVl));
    pair.table.vls[second].networks = NETWORK_B;
    assert_eq!(failures(&pair), Err(CompareError::NoVl));
}

#[test]
fn tor_txcap_121_a_judged_frame_without_a_copy_fails_at_its_place() {
    let [a, b] = around();
    // The first frame is too near to the start to be judged.
    let a = a
        .with(MIDDLE_NS - HALF_NS + 1000, &frame(Net::A, 0))
        .with(MIDDLE_NS, &frame(Net::A, 0));
    let on_a = "FAIL TOR-TXCAP-121 frame A 2 9.000000000 ";
    fail_at(&Pair::of(a.clone(), b.clone()), &[on_a]);
    let b = b.with(MIDDLE_NS + 5, &frame(Net::B, 1));
    let on_b = "FAIL TOR-TXCAP-121 frame B 1 9.000000005 ";
    fail_at(&Pair::of(a, b), &[on_a, on_b]);
}

#[test]
fn tor_txcap_121_a_frame_outside_the_common_time_or_of_one_network_has_no_line() {
    let [a, b] = around();
    let a = a
        .with(MIDDLE_NS - HALF_NS + 1000, &frame(Net::A, 0))
        .with(MIDDLE_NS, &frame(Net::A, A_ONLY));
    fail_at(&Pair::of(a, b), &[]);
}

/// Takes the frames of `other` numbered `cut` out of `other` and gives the starts of the lines of
/// their copies in `own`, the recording of `net`.
fn cut(
    own: &Recording,
    net: Net,
    other: &mut Recording,
    cut: std::ops::Range<usize>,
) -> Vec<String> {
    let without_source = |data: &[u8]| [&data[..6], &data[12..]].concat();
    let taken = other.frames.drain(cut);
    let copy = |(_, data): (i64, Vec<u8>)| {
        let same = |(_, own): &(i64, Vec<u8>)| without_source(own) == without_source(&data);
        own.frames.iter().position(same)
    };
    // One of a VL of the other network only has no copy.
    let copies: Vec<usize> = taken.filter_map(copy).collect();
    let start = |at: usize| format!("FAIL TOR-TXCAP-121 frame {} {} ", net.name(), at + 1);
    copies.into_iter().map(start).collect()
}

/// Verifies TOR-TXCAP-121, 122, 132: frames missing on one network fail on the other, also a long
/// row of them, as long as no loss is there; with one they are excused.
#[test]
fn tor_txcap_121_frames_missing_on_one_network_fail_unless_its_link_was_lost() {
    let right = Pair::right(2);
    fail_at(&right, &[]);
    for net in Net::ALL {
        for (range, missing) in [(5..6, 1), (6..18, 11)] {
            let mut pair = right.clone();
            let (own, other) = match net {
                Net::A => (&pair.a, &mut pair.b),
                Net::B => (&pair.b, &mut pair.a),
            };
            let want = cut(own, net, other, range.clone());
            // One frame at least of a longer row is of a VL of one network only.
            assert!((1..=missing).contains(&want.len()), "{want:?}");
            fail_at(&pair, &want.iter().map(String::as_str).collect::<Vec<_>>());
            let other = if net == Net::A {
                &mut pair.b
            } else {
                &mut pair.a
            };
            other.marks = vec![(range.start, 1)];
            fail_at(&pair, &[]);
            // A loss elsewhere excuses nothing here.
            let other = if net == Net::A {
                &mut pair.b
            } else {
                &mut pair.a
            };
            other.marks = vec![(range.start + 3, 1)];
            fail_at(&pair, &want.iter().map(String::as_str).collect::<Vec<_>>());
        }
    }
}

/// Verifies TOR-TXCAP-121, 130: a frame that ends with its Ethernet header has no number, so it
/// has no copy. One byte more is a number: the two make the one pair of their VL.
#[test]
fn tor_txcap_121_130_a_frame_without_a_number_has_no_copy() {
    for (length, has_copy) in [(12, false), (14, false), (15, true)] {
        let cut = |net| frame(net, 0)[..length].to_vec();
        let [a, b] = around_a_pair(1);
        let pair = Pair::of(
            a.with(MIDDLE_NS, &cut(Net::A)),
            b.with(MIDDLE_NS + 7, &cut(Net::B)),
        );
        let lines = [
            "FAIL TOR-TXCAP-121 frame A 2 ",
            "FAIL TOR-TXCAP-121 frame B 2 ",
        ];
        if has_copy {
            assert_eq!(failures(&pair), Ok(Vec::new()));
        } else {
            fail_at(&pair, &lines);
        }
    }
}

/// Verifies TOR-TXCAP-120, 121: a late copy beside a gap is no copy, so the gap excuses the frame
/// on time and the late one fails.
#[test]
fn tor_txcap_120_121_a_late_copy_beside_a_gap_fails() {
    let late_ns = 3_000_000;
    let [a, b] = around();
    let a = a.with(MIDDLE_NS, &frame(Net::A, 0));
    let mut b = b
        .with(MIDDLE_NS + 1_000_000, &frame(Net::B, B_ONLY))
        .with(MIDDLE_NS + late_ns, &frame(Net::B, 0));
    let too_late = [
        "FAIL TOR-TXCAP-124 frame A 1 ",
        "FAIL TOR-TXCAP-124 frame B 2 ",
    ];
    fail_at(&Pair::of(a.clone(), b.clone()), &too_late);
    b.marks = vec![(0, 1)];
    fail_at(&Pair::of(a, b), &["FAIL TOR-TXCAP-121 frame B 2 "]);
}

/// [`around`] with a pair of VL record `vl` 5 ms before the middle.
fn around_a_pair(vl: usize) -> [Recording; 2] {
    let [a, b] = around();
    let at = MIDDLE_NS - 5_000_000;
    [
        a.with(at, &frame(Net::A, vl)),
        b.with(at, &frame(Net::B, vl)),
    ]
}

#[test]
fn tor_txcap_127_without_a_judged_frame_there_is_no_verdict() {
    let [a, b] = around();
    let none = CompareError::NoPair(17);
    assert_eq!(failures(&Pair::of(a.clone(), b.clone())), Err(none));
    // A frame outside the common time, and one of a VL on network A only.
    let a = a
        .with(MIDDLE_NS - HALF_NS + 1000, &frame(Net::A, 0))
        .with(MIDDLE_NS, &frame(Net::A, A_ONLY));
    assert_eq!(failures(&Pair::of(a, b)), Err(none));
    assert!(none.to_string().contains("0x0011"), "{none}");
}

#[test]
fn tor_txcap_127_each_vl_of_both_networks_needs_a_pair_with_a_judged_frame() {
    let ids = [17, 18];
    for (vl, other) in [(0, 1), (1, 0)] {
        let none = Err(CompareError::NoPair(ids[vl]));
        // No frame of the VL.
        let [a, b] = around_a_pair(other);
        let without = Pair::of(a.clone(), b.clone());
        assert_eq!(failures(&without), none);
        let with_pair_at = |on_a: i64, on_b: i64| {
            Pair::of(
                a.clone().with(on_a, &frame(Net::A, vl)),
                b.clone().with(on_b, &frame(Net::B, vl)),
            )
        };
        // Its frames outside the common time only, then one of the two in it, then both.
        let last = MIDDLE_NS + HALF_NS - APART_NS;
        assert_eq!(failures(&with_pair_at(last + 1, last + 2)), none);
        assert_eq!(failures(&with_pair_at(last, last + 1)), Ok(vec![]));
        assert_eq!(failures(&with_pair_at(last + 1, last)), Ok(vec![]));
        assert_eq!(failures(&with_pair_at(last, last)), Ok(vec![]));
        // Excused ones only.
        let mut excused = without;
        excused.a = excused.a.with(MIDDLE_NS, &frame(Net::A, vl));
        excused.b.losses_behind = 1;
        assert_eq!(failures(&excused), none);
        // A failure of the other VL comes first.
        excused.a = excused
            .a
            .with(MIDDLE_NS - 6_000_000, &numbered(Net::A, other, 99));
        fail_at(&excused, &["FAIL TOR-TXCAP-121 frame A 1 "]);
    }
}

/// Verifies TOR-TXCAP-122, 127, 132: a network whose link was away for the whole capture.
#[test]
fn tor_txcap_127_a_capture_without_a_frame_excused_by_its_link_gives_no_verdict() {
    let right = Pair::right(1);
    for net in Net::ALL {
        for is_down in [false, true] {
            let mut pair = right.clone();
            let empty = match net {
                Net::A => &mut pair.a,
                Net::B => &mut pair.b,
            };
            empty.frames.clear();
            if is_down {
                empty.down = vec![0];
            } else {
                empty.losses_behind = 3;
            }
            assert_eq!(failures(&pair), Err(CompareError::NoPair(17)));
        }
    }
}
