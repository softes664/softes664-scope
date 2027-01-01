// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The content of the copies (123) and the time between them (124, 125).

use super::*;

/// The most a copy may lie from its frame in host time to be in time for certain, ns.
const SURE_NS: i64 = 499_975;

/// A pair of VL record 1, then the frame `on_a` of network A and `on_b` of B, each with its host
/// times.
fn pair_of(on_a: ((i64, i64), &[u8]), on_b: ((i64, i64), &[u8])) -> Pair {
    let [a, b] = around_a_pair(1);
    Pair::of(a.within(on_a.0, on_a.1), b.within(on_b.0, on_b.1))
}

/// [`pair_of`] with the first frames of VL record 0.
fn pair_at(on_a: (i64, i64), on_b: (i64, i64)) -> Pair {
    pair_of((on_a, &frame(Net::A, 0)), (on_b, &frame(Net::B, 0)))
}

/// The starts of the lines of check `uid` at the second frames of both files.
fn at_both(uid: u16) -> [String; 2] {
    ["A", "B"].map(|net| format!("FAIL TOR-TXCAP-{uid} frame {net} 2 "))
}

/// Host times of one point.
const POINT: (i64, i64) = (MIDDLE_NS, MIDDLE_NS);

/// Asserts that `pair` fails by the check `uid` at the second frames of both files, and only so.
fn fails_at_both(pair: &Pair, uid: u16) {
    fail_at(pair, &at_both(uid).each_ref().map(String::as_str));
}

/// Whether `pair` has no failure, but a skew that no verdict can be given on.
fn is_unclear(pair: &Pair) -> bool {
    matches!(failures(pair), Err(CompareError::Skew { .. }))
}

/// Verifies TOR-TXCAP-123, 130: the bytes before these name the VL and the network, the last one is
/// the number.
#[test]
fn tor_txcap_123_every_byte_behind_the_source_is_compared() {
    let [a, b] = Net::ALL.map(|net| frame(net, 0));
    assert_eq!(failures(&pair_of((POINT, &a), (POINT, &b))), Ok(vec![]));
    for at in 12..a.len() - 1 {
        for net in Net::ALL {
            let [mut a, mut b] = [a.clone(), b.clone()];
            let data = if net == Net::A { &mut a } else { &mut b };
            data[at] ^= 1;
            fails_at_both(&pair_of((POINT, &a), (POINT, &b)), 123);
        }
    }
}

/// Verifies TOR-TXCAP-123: a copy of which the frame is the beginning.
#[test]
fn tor_txcap_123_the_length_is_compared() {
    let [a, b] = Net::ALL.map(|net| frame(net, 0));
    let longer = |data: &[u8]| [data, &data[data.len() - 1..]].concat();
    for (a, b) in [(longer(&a), b.clone()), (a.clone(), longer(&b))] {
        fails_at_both(&pair_of((POINT, &a), (POINT, &b)), 123);
    }
    let pair = pair_of((POINT, &longer(&a)), (POINT, &longer(&b)));
    assert_eq!(failures(&pair), Ok(vec![]));
}

/// Verifies TOR-TXCAP-119, 123, 124: a pair has a line at each of its judged frames.
#[test]
fn tor_txcap_123_124_only_the_judged_frame_of_a_pair_fails() {
    let first = MIDDLE_NS - HALF_NS + APART_NS;
    for net in Net::ALL {
        for (uid, apart_ns) in [(123, 1), (124, APART_NS + 1)] {
            let mut data = Net::ALL.map(|net| frame(net, 0));
            if uid == 123 {
                data[0][20] ^= 1;
            }
            // The frame of `net` is judged, its copy is too near to the start.
            let at = |of| if of == net { first } else { first - apart_ns };
            let [a, b] = around();
            let a = a.with(at(Net::A), &data[0]);
            let b = b.with(at(Net::B), &data[1]);
            let line = format!("FAIL TOR-TXCAP-{uid} frame {} 1 ", net.name());
            fail_at(&Pair::of(a, b), &[&line]);
        }
    }
}

/// Both signs of a skew that lies from `least_ns` to `least_ns` + 100 or from minus the one to
/// minus the other: the width comes from the frame of B, of A and of both.
fn skewed(least_ns: i64) -> Vec<Pair> {
    let mut pairs = Vec::new();
    for (on_a, on_b) in [(0, 100), (100, 0), (40, 60)] {
        let later = |first, second| {
            let earlier = (MIDDLE_NS, MIDDLE_NS + first);
            let from = earlier.1 + least_ns;
            (earlier, (from, from + second))
        };
        let (a, b) = later(on_a, on_b);
        pairs.push(pair_at(a, b));
        let (b, a) = later(on_b, on_a);
        pairs.push(pair_at(a, b));
    }
    pairs
}

#[test]
fn tor_txcap_125_a_skew_passes_when_its_whole_range_is_in_time_for_certain() {
    for pair in skewed(SURE_NS - 100) {
        assert_eq!(failures(&pair), Ok(vec![]));
    }
    // The outer end 1 ns too far, then beyond what copies may lie apart, the inner end in time;
    // then the inner end too far as well, at last at the limit of 124.
    for least_ns in [SURE_NS - 99, APART_NS + 1 - 100, SURE_NS + 1, APART_NS] {
        for pair in skewed(least_ns) {
            assert!(is_unclear(&pair), "{least_ns} {:?}", failures(&pair));
        }
    }
}

#[test]
fn tor_txcap_124_copies_too_far_apart_for_certain_fail() {
    for pair in skewed(APART_NS + 1) {
        fails_at_both(&pair, 124);
    }
}

/// Verifies TOR-TXCAP-125: the cause names the first judged frame of such a pair and the skew.
#[test]
fn tor_txcap_125_the_cause_names_the_first_unclear_pair() {
    let on_b = (MIDDLE_NS - 500_000, MIDDLE_NS - 499_960);
    let mut pair = pair_at((MIDDLE_NS, MIDDLE_NS + 7), on_b);
    pair.a = pair.a.with(MIDDLE_NS + 1_000_000, &numbered(Net::A, 0, 77));
    pair.b = pair.b.with(MIDDLE_NS + 1_500_000, &numbered(Net::B, 0, 77));
    let error = failures(&pair).unwrap_err();
    let CompareError::Skew {
        frame: place,
        least_ns,
        most_ns,
    } = error
    else {
        panic!("{error:?}")
    };
    assert_eq!(place.to_string(), "frame A 2 9.000000000");
    assert_eq!((least_ns, most_ns), (-500_007, -499_960));
    let text = error.to_string();
    for word in ["frame A 2 9.000000000", "-500007", "-499960"] {
        assert!(text.contains(word), "{text}");
    }
    // Of the frame of A too near to the start only the copy is judged.
    let first = MIDDLE_NS - HALF_NS + APART_NS;
    let [a, b] = around();
    let pair = Pair::of(
        a.with(first - 1, &frame(Net::A, 0)),
        b.with(first + SURE_NS, &frame(Net::B, 0)),
    );
    let text = failures(&pair).unwrap_err().to_string();
    assert!(text.contains("frame B 1 "), "{text}");
}

/// Verifies TOR-TXCAP-008, 125: a failure proved elsewhere stands.
#[test]
fn tor_txcap_008_125_an_unclear_skew_is_hidden_by_any_failure() {
    let at = (MIDDLE_NS + SURE_NS + 1, MIDDLE_NS + SURE_NS + 1);
    let unclear = pair_at(POINT, at);
    assert!(is_unclear(&unclear));
    let later = MIDDLE_NS + 3_000_000;
    let [a, b] = Net::ALL.map(|net| numbered(net, 1, 99));
    let mut changed = b.clone();
    changed[20] ^= 1;
    for (uid, on_b) in [
        (121, None),
        (123, Some((later, changed))),
        (124, Some((later + APART_NS + 1, b))),
    ] {
        let mut pair = unclear.clone();
        pair.a = pair.a.with(later, &a);
        let mut want = vec![format!("FAIL TOR-TXCAP-{uid} frame A 3 ")];
        if let Some((ns, data)) = on_b {
            pair.b = pair.b.with(ns, &data);
            want.push(format!("FAIL TOR-TXCAP-{uid} frame B 3 "));
        }
        fail_at(&pair, &want.iter().map(String::as_str).collect::<Vec<_>>());
    }
}

/// Verifies TOR-TXCAP-008, 125, 127: whichever VL is the first of the table.
#[test]
fn tor_txcap_008_125_127_an_unclear_skew_comes_before_a_vl_without_a_pair() {
    for vl in BOTH {
        let [a, b] = around();
        let pair = Pair::of(
            a.with(MIDDLE_NS, &frame(Net::A, vl)),
            b.with(MIDDLE_NS + SURE_NS + 1, &frame(Net::B, vl)),
        );
        assert!(is_unclear(&pair));
    }
}

/// Verifies TOR-TXCAP-119, 123, 124, 125: two frames too near to the start, unlike and too far
/// apart or perhaps too far.
#[test]
fn tor_txcap_119_a_pair_without_a_judged_frame_decides_nothing() {
    let start = MIDDLE_NS - HALF_NS;
    let mut other = numbered(Net::B, 0, 99);
    other[20] ^= 1;
    let line = |uid| format!("FAIL TOR-TXCAP-{uid} frame B 1 ");
    let lines = [line(123), line(124)];
    let lines = lines.each_ref().map(String::as_str);
    for (apart_ns, want) in [(SURE_NS + 1, &lines[..1]), (APART_NS + 1, &lines)] {
        let mut pair = pair_at(POINT, POINT);
        let too_early = (start + APART_NS - 1 - apart_ns, start + APART_NS - 1);
        pair.a = pair.a.with(too_early.0, &numbered(Net::A, 0, 99));
        pair.b = pair.b.with(too_early.1, &other);
        assert_eq!(failures(&pair), Ok(vec![]));
        // One ns later the frame of B is judged.
        pair.b.frames.remove(0);
        pair.b = pair.b.with(too_early.1 + 1, &other);
        fail_at(&pair, want);
    }
}

/// Verifies TOR-TXCAP-105, 125, 129: the skew of a frame of A at a reading and one of B 5 ms from
/// the readings beside it goes by the rate of the clock of B alone.
#[test]
fn tor_txcap_105_125_129_the_skew_goes_by_the_rate_of_each_capture() {
    // 5 000 000 x 70 000 / 999 980 000 and 5 000 000 x 150 000 / 999 900 000, rounded up.
    for (of_a, of_b, error_ns) in [(100_000, 20_000, 351), (20_000, 100_000, 751)] {
        for (beyond_ns, passes) in [(0, true), (1, false)] {
            let [a, mut b] = around_a_pair(1);
            let later_ns = SURE_NS - error_ns + beyond_ns;
            let mut a = a.with(MIDDLE_NS - later_ns, &frame(Net::A, 0));
            b.frames.push((MIDDLE_NS, frame(Net::B, 0)));
            b.readings
                .push((MIDDLE_NS + 5_000_000, MIDDLE_NS + 5_000_000));
            b.readings.sort_unstable();
            (a.timebase_ppb, b.timebase_ppb) = (of_a, of_b);
            let pair = Pair::of(a, b);
            if passes {
                assert_eq!(failures(&pair), Ok(vec![]), "{of_a} {of_b}");
            } else {
                assert!(is_unclear(&pair), "{of_a} {of_b}");
            }
        }
    }
}

/// Verifies TOR-TXCAP-105, 119, 129: whether a frame is judged goes by the accuracy of the stamps
/// of its own capture, so changed over they turn the verdict on two unlike frames.
#[test]
fn tor_txcap_105_123_129_the_judged_frame_goes_by_the_stamps_of_its_capture() {
    let first = MIDDLE_NS - HALF_NS + APART_NS;
    let mut other = numbered(Net::B, 0, 99);
    other[20] ^= 1;
    for (of_a, of_b, want) in [
        (100_000, 0, &[][..]),
        (0, 100_000, &["FAIL TOR-TXCAP-123 frame A 1 "]),
    ] {
        let mut pair = pair_at(POINT, POINT);
        pair.a = pair.a.with(first + 50_000, &numbered(Net::A, 0, 99));
        pair.b = pair.b.with(first - 10, &other);
        (pair.a.acc_ns, pair.b.acc_ns) = (of_a, of_b);
        assert_eq!(failures(&pair).map(|l| l.len()), Ok(want.len()));
        fail_at(&pair, want);
    }
}
