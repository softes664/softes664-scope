// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! Two changes in one file: which may name one frame, and what they give.

use super::*;

/// A change of each kind that names frame 20 of VL 17 on network A, at 162 ms, twice for two changes
/// of one kind.
fn on_one_frame() -> [(&'static str, [String; 2]); 10] {
    let two = |kind, a, b| (kind, [on_a(kind, 20, a), on_a(kind, 20, b)]);
    [
        two("drop", "", "count = 2"),
        two("shift", "ns = 100_000", "ns = 200_000"),
        two("repeat", "ns = 100_000", "ns = 200_000"),
        two("sn", "value = 7", "value = 8"),
        two("bytes", "at = 50; hex = \"aa bb\"", "at = 52; hex = \"cc\""),
        two("length", "len_with_fcs = 200", "len_with_fcs = 64"),
        two("fcs_bad", "", ""),
        ("message", [message(20, 10), message(20, 11)]),
        (
            "silent",
            [
                silent("A", 162_000_000, 162_000_001),
                silent("A", 161_000_000, 163_000_000),
            ],
        ),
        (
            "restart",
            [restart(1_000_000, 0, ""), restart(2_000_000, 0, "")],
        ),
    ]
}

/// The pairs of kinds that may name one frame, in either order.
const ALLOWED: [(&str, &str); 6] = [
    ("shift", "sn"),
    ("shift", "bytes"),
    ("shift", "length"),
    ("shift", "fcs_bad"),
    ("shift", "message"),
    ("bytes", "bytes"),
];

/// The lines of `list` without the place of the change, sorted.
fn without_place(list: &str) -> Vec<&str> {
    let mut lines: Vec<_> = list.lines().map(|l| l.split_once(' ').unwrap().1).collect();
    lines.sort_unstable();
    lines
}

/// Checks that `a` and `b` give the same frames in either order, and each list its order.
fn same_in_either_order(a: &str, b: &str) -> Generated {
    let (one, two) = (taken(&format!("{a}{b}")), taken(&format!("{b}{a}")));
    assert!(one.planned == two.planned, "{a}{b}");
    assert_eq!(without_place(&one.list), without_place(&two.list));
    for list in [&one.list, &two.list] {
        let places: Vec<_> = list.lines().map(|l| &l[..1]).collect();
        assert!(places.is_sorted());
        assert_eq!(places.first(), Some(&"1"));
    }
    one
}

#[test]
fn only_the_allowed_pairs_of_kinds_may_name_one_frame() {
    let mut allowed = 0;
    for (first, [a, _]) in on_one_frame() {
        for (second, [same, other]) in on_one_frame() {
            let b = if first == second { other } else { same };
            if ALLOWED.contains(&(first, second)) || ALLOWED.contains(&(second, first)) {
                same_in_either_order(&a, &b);
                allowed += 1;
                continue;
            }
            let e = made(&format!("{a}{b}")).expect_err(&format!("{first} with {second}"));
            let text = e.to_string();
            // a restart names itself, any other pair the later change, and each the other one
            let restart_first = first == "restart";
            assert_eq!(e.change, Some(if restart_first { 1 } else { 2 }), "{text}");
            let other = if restart_first {
                "change 2"
            } else {
                "change 1"
            };
            assert!(text.contains(other), "{first} with {second}: {text}");
        }
    }
    assert_eq!(allowed, 2 * ALLOWED.len() - 1);
}

#[test]
fn a_pair_that_is_refused_names_both_changes() {
    refused(
        &(on_a("shift", 20, "ns = 1") + &on_a("drop", 18, "count = 3")),
        "change 2: drop does not go together with shift of change 1 on network A, \
         frame 20 of VL 17 at 162000000 ns",
    );
    refused(
        &(on_a("drop", 20, "") + &restart(0, 0, "")),
        "change 2: a restart goes with no other change, and change 1 is one",
    );
    // the frame on the other network is another one
    let on_b = on_a("drop", 20, "").replace("\"A\"", "\"B\"");
    same_in_either_order(&on_a("shift", 20, "ns = 1"), &on_b);
}

#[test]
fn several_bytes_go_together_in_other_places_with_one_word_on_the_checksum() {
    let bytes = |at, hex, keep| {
        let fields = format!("at = {at}; hex = \"{hex}\"; keep_checksum = {keep}");
        on_a("bytes", 20, &fields)
    };
    let shift = on_a("shift", 20, "ns = 5");
    for keep in [false, true] {
        let [a, b] = [bytes(20, "11 22", keep), bytes(22, "33", keep)];
        same_in_either_order(&a, &b);
        same_in_either_order(&(a.clone() + &b), &shift);
        for at in [19, 20, 21] {
            let e = made(&(a.clone() + &bytes(at, "44 55", keep))).unwrap_err();
            assert_eq!(e.change, Some(2), "{at}");
        }
    }
    made(&(bytes(20, "11", false) + &bytes(50, "11", true))).unwrap_err();
}

#[test]
fn the_lines_of_a_frame_with_two_changes_show_it_as_it_is_in_the_end() {
    let got = same_in_either_order(&on_a("sn", 20, "value = 7"), &on_a("shift", 20, "ns = 5"));
    assert_eq!(
        got.list,
        "1 sn net=A vl=17 sn=7 t_ns=162000005\n2 shift net=A vl=17 sn=7 t_ns=162000005\n"
    );
    // offset 106 is the sequence number
    let got = same_in_either_order(
        &on_a("bytes", 20, "at = 50; hex = \"01\""),
        &on_a("bytes", 20, "at = 106; hex = \"09\""),
    );
    assert_eq!(
        got.list,
        "1 bytes net=A vl=17 sn=9 t_ns=162000000\n2 bytes net=A vl=17 sn=9 t_ns=162000000\n"
    );
}

#[test]
fn a_message_names_its_later_fragment_too() {
    let message = change(
        "message",
        "net = \"both\"; vl = 19; nth = 40; count = 1; len = 2400",
    );
    let on_41 = |kind, fields| on_a(kind, 41, fields).replace("17", "19");
    refused(
        &(message.clone() + &on_41("drop", "")),
        "change 2: drop does not go together with message of change 1 on network A, \
         frame 41 of VL 19 at 164000000 ns",
    );
    // moved behind frame 42 of the VL
    let got = same_in_either_order(&message, &on_41("shift", "ns = 5_000_000"));
    assert_eq!(
        got.list,
        "1 message net=A vl=19 sn=40 t_ns=160000000\n\
         1 message net=A vl=19 sn=41 t_ns=169000000\n\
         1 message net=B vl=19 sn=40 t_ns=160000000\n\
         1 message net=B vl=19 sn=41 t_ns=164000000\n\
         2 shift net=A vl=19 sn=41 t_ns=169000000\n"
    );
}

#[test]
fn ranges_side_by_side_are_dropped_in_either_order() {
    let range = |nth| on_a("drop", nth, "count = 2");
    let got = same_in_either_order(&range(20), &range(22));
    let whole = taken(&on_a("drop", 20, "count = 4"));
    assert_eq!(got.planned, whole.planned);
}

#[test]
fn no_frame_is_moved_into_a_silent_time() {
    // it leaves out frame 23 of VL 19, at 92 ms; frame 11 of VL 17 is at 90 ms
    let silent = silent("A", 91_000_000, 93_000_000);
    for kind in ["shift", "repeat"] {
        let moved = |ns: i64| on_a(kind, 11, &format!("ns = {ns}"));
        for ns in [999_999, 3_000_000] {
            same_in_either_order(&moved(ns), &silent);
        }
        for ns in [1_000_000, 2_999_999] {
            let t_ns = 90_000_000 + ns;
            let line = |change, silent| {
                format!(
                    "change {change}: {kind} puts a frame of VL 17 on network A at {t_ns} ns, into \
                     the time of change {silent}, silent"
                )
            };
            refused(&(moved(ns) + &silent), &line(1, 2));
            refused(&(silent.clone() + &moved(ns)), &line(2, 1));
            // it is silent on A alone
            same_in_either_order(&moved(ns).replace("\"A\"", "\"B\""), &silent);
        }
    }
}
