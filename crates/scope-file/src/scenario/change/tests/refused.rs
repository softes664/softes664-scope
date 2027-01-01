// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! What the scenario file of the traffic generator and its changes are refused for, with the line.

use scope_core::table::NETWORK_A;

use super::*;
use crate::test_table::{Records, mixed_with_receive_vls};

/// Wire time of a frame of VL 17 at 100 Mb/s, ns.
const VL17_WIRE_NS: i64 = 10_480;

#[test]
fn a_file_of_another_form_is_refused() {
    let drop = on_a("drop", 20, "");
    let refused = |file: String, line: &str| {
        let e = Changes::read(file.as_bytes()).expect_err(&file);
        assert_eq!((e.to_string().as_str(), e.change), (line, None), "{file}");
    };
    refused(drop.clone(), "format is missing");
    refused(
        format!("format = 2\nnew = 1\n{drop}"),
        "format = 2, expected 1",
    );
    refused(
        format!("format = \"1\"\n{drop}"),
        "format = \"1\", expected 1",
    );
    refused(format!("format = 1\nid = 1\n{drop}"), "unknown key \"id\"");
    refused(format!("format = 1\ntitle = 1\n{drop}"), "title is no text");
    let titled = |title| format!("format = 1\ntitle = \"{title}\"\n{drop}");
    for title in ["a\\nb", "a\\rb"] {
        refused(titled(title), "title is not one line");
    }
    Changes::read(titled("a\\tb").as_bytes()).unwrap();
    for none in ["", "change = []"] {
        refused(
            format!("format = 1\n{none}"),
            "the scenario file has no change",
        );
    }
    refused(
        "format = 1\n[change]\nkind = \"drop\"".into(),
        "change is not written as [[change]]",
    );
    let e = Changes::read(b"format = 1\n# \xFF").unwrap_err();
    assert_eq!(e.to_string(), "the scenario file is no UTF-8 text");
    // no TOML: the line stands in front of what its reader says
    for bad in ["kind = ", "ns = 99999999999999999999", "kind = \"sn\""] {
        let e = read(&(drop.clone() + bad)).unwrap_err().to_string();
        assert!(e.starts_with("line 8: "), "{e}");
        assert!(!e.contains(char::is_control), "{e:?}");
    }
}

#[test]
fn a_change_of_another_form_is_refused() {
    refused("change = [1]", "change 1: it is not written as [[change]]");
    let kinds = "drop, shift, repeat, sn, bytes, length, fcs_bad, message, silent, restart";
    refused(
        &(on_a("drop", 1, "") + &on_a("burst", 20, "")),
        &format!("change 2: kind = \"burst\", expected one of {kinds}"),
    );
    refused("[[change]]\nnet = \"A\"", "change 1: kind is missing");
    refused(
        &change("drop", "net = \"AB\"; vl = 17; nth = 1"),
        "change 1: net = \"AB\", expected one of A, B, both",
    );
    refused(
        &change(
            "restart",
            "at_ns = 0; gap_ns = 0; lost_net = \"both\"; lost = 1",
        ),
        "change 1: lost_net = \"both\", expected one of A, B",
    );
    for (file, key) in [
        (on_a("drop", 1, "ns = 1"), "ns"),
        (on_a("length", 1, "len_with_fcs = 100; len = 1"), "len"),
        (silent("A", 0, 1) + "vl = 17", "vl"),
        (silent("A", 0, 1) + "count = 1", "count"),
        (restart(0, 0, "net = \"A\""), "net"),
    ] {
        refused(&file, &format!("change 1: unknown key {key:?}"));
    }
    for (kind, fields, key) in [
        ("drop", "vl = 17; nth = 1", "net"),
        ("drop", "net = \"A\"; nth = 1", "vl"),
        ("drop", "net = \"A\"; vl = 17", "nth"),
        ("shift", "net = \"A\"; vl = 17; nth = 1", "ns"),
        ("bytes", "net = \"A\"; vl = 17; nth = 1; at = 1", "hex"),
        ("silent", "net = \"A\"; from_ns = 1", "to_ns"),
        ("restart", "at_ns = 1", "gap_ns"),
    ] {
        refused(
            &change(kind, fields),
            &format!("change 1: {key} is missing"),
        );
    }
}

#[test]
fn a_value_out_of_its_range_is_refused() {
    for (kind, fields, text) in [
        ("drop", "count = 0", "count = 0, expected 1 to 4294967295"),
        (
            "drop",
            "count = \"all\"",
            "count = \"all\", expected 1 to 4294967295",
        ),
        ("shift", "ns = 0", "ns = 0, expected 1 or more"),
        (
            "shift",
            "ns = 1.5",
            "ns = a value of type float, expected 1 or more",
        ),
        ("repeat", "ns = -1", "ns = -1, expected 1 or more"),
        ("sn", "value = 256", "value = 256, expected 0 to 255"),
        ("sn", "value = -1", "value = -1, expected 0 to 255"),
        (
            "length",
            "len_with_fcs = 63",
            "len_with_fcs = 63, expected 64 to 1518",
        ),
        (
            "length",
            "len_with_fcs = 1519",
            "len_with_fcs = 1519, expected 64 to 1518",
        ),
        ("message", "len = 0", "len = 0, expected 1 to 8192"),
        ("message", "len = 8193", "len = 8193, expected 1 to 8192"),
        (
            "bytes",
            "at = -1; hex = \"00\"",
            "at = -1, expected 0 to 65535",
        ),
        (
            "bytes",
            "at = 50; hex = \"00\"; keep_checksum = 1",
            "keep_checksum is not true or false",
        ),
        (
            "bytes",
            "at = 25; hex = \"00\"",
            "bytes 24 and 25, the IPv4 header checksum, need keep_checksum = true",
        ),
        (
            "bytes",
            "at = 106; hex = \"00 01\"",
            "network A: frame 20 of VL 17 at 162000000 ns has 107 bytes before its FCS, too few for \
             this change",
        ),
    ] {
        refused(&on_a(kind, 20, fields), &format!("change 1: {text}"));
    }
    for hex in ["", "0", "00  01", " 00", "0x00", "0g"] {
        refused(
            &on_a("bytes", 20, &format!("at = 50; hex = \"{hex}\"")),
            "change 1: hex is not bytes of two hexadecimal digits, one space between bytes or none",
        );
    }
    refused(
        &on_a("drop", 20, "").replace("17", "-17"),
        "change 1: vl = -17, expected 0 to 65535",
    );
    for (kind, fields) in [("length", "len_with_fcs"), ("message", "len")] {
        let (least, most) = if kind == "length" {
            (64, 1518)
        } else {
            (1, 81)
        };
        for value in [least, most] {
            let fields = format!("net = \"both\"; vl = 17; nth = 20; {fields} = {value}");
            taken(&change(kind, &fields));
        }
    }
}

#[test]
fn the_times_of_a_silent_and_a_restart_have_their_range() {
    taken(&silent("A", 0, END_NS));
    taken(&silent("A", 508_000_000, END_NS));
    for (file, text) in [
        (
            silent("A", -1, 5),
            "from_ns = -1, expected 0 or more".to_owned(),
        ),
        (silent("A", 5, 5), "to_ns = 5, expected 6 or more".into()),
        (
            silent("A", 0, END_NS + 1),
            "to_ns = 512000001, expected at most 512000000, the end of the last period".into(),
        ),
        (
            silent("A", 1, 2_000_000),
            "no frame starts in its time".into(),
        ),
        (restart(-1, 0, ""), "at_ns = -1, expected 0 or more".into()),
        (restart(END_NS, 0, ""), "at_ns out of range".into()),
        (
            restart(0, -1, ""),
            format!("gap_ns = -1, expected 0 to {LATEST_NS}"),
        ),
        (
            restart(0, 0, "lost = 1"),
            "lost_net and lost go together".into(),
        ),
        (
            restart(0, 0, "lost_net = \"A\""),
            "lost_net and lost go together".into(),
        ),
        (
            restart(0, 0, "lost_net = \"A\"; lost = 0"),
            "lost = 0, expected 1 to 4294967295".into(),
        ),
        // VL 18 has the fewest frames, 8 in a period
        (
            restart(0, 0, "lost_net = \"A\"; lost = 33"),
            "lost out of range".into(),
        ),
    ] {
        refused(&file, &format!("change 1: {text}"));
    }
    taken(&restart(0, 0, "lost_net = \"A\"; lost = 32"));
}

#[test]
fn a_vl_network_or_frame_that_is_not_there_is_refused() {
    refused(
        &on_a("drop", 20, "").replace("17", "16"),
        "change 1: VL 16 is no transmit VL of the table",
    );
    refused(
        &on_a("drop", 64, ""),
        "change 1: network A has no frame 64 of VL 17",
    );
    refused(
        &(on_a("drop", 1, "") + &on_a("sn", 62, "count = 3; value = 1")),
        "change 2: network A has no frame 64 of VL 17",
    );
    refused(
        &on_a("drop", u32::MAX, "count = 4294967295"),
        "change 1: network A has no frame 4294967295 of VL 17",
    );
    // VL 40 is a receive VL, VL 34 is sent on A alone, VL 291 on B alone
    let table = mixed_with_receive_vls().table(100);
    let of = |kind, net, vl, fields| {
        change(
            kind,
            &format!("net = \"{net}\"; vl = {vl}; nth = 0; {fields}"),
        )
    };
    refused_of(
        &table,
        &of("drop", "A", 40, ""),
        "change 1: VL 40 is no transmit VL of the table",
    );
    for (net, vl, not_on) in [("B", 34, "B"), ("both", 34, "B"), ("A", 291, "A")] {
        for (kind, fields) in [("drop", ""), ("message", "len = 1")] {
            let line = format!("change 1: VL {vl} is not sent on network {not_on}");
            refused_of(&table, &of(kind, net, vl, fields), &line);
        }
    }
}

#[test]
fn a_silent_and_a_restart_name_a_network_that_a_vl_is_sent_on() {
    // the receive VLs of the table are on both networks
    let mut records = mixed_with_receive_vls();
    let transmit = records.vls.iter_mut().filter(|v| v.dir == DIR_TX);
    transmit.for_each(|v| v.networks = NETWORK_A);
    let table = records.table(100);
    made_of(&table, &silent("A", 0, END_NS)).unwrap();
    for net in ["B", "both"] {
        let line = "change 1: no VL is sent on network B";
        refused_of(&table, &silent(net, 0, END_NS), line);
    }
    let lost = |net| restart(0, 0, &format!("lost_net = \"{net}\"; lost = 1"));
    made_of(&table, &lost("A")).unwrap();
    refused_of(&table, &lost("B"), "change 1: lost_net out of range");
}

#[test]
fn a_message_names_every_network_of_its_vl_and_keeps_its_frames() {
    let table = mixed_with_receive_vls().table(100);
    let message = |net, vl, nth, len| {
        change(
            "message",
            &format!("net = \"{net}\"; vl = {vl}; nth = {nth}; len = {len}"),
        )
    };
    for net in ["A", "B"] {
        refused_of(
            &table,
            &message(net, 33, 0, 180),
            "change 1: a message is changed on every network of its VL: VL 33 needs net = \"both\"",
        );
    }
    for (net, vl, len) in [("both", 33, 180), ("A", 34, 1), ("B", 291, 8000)] {
        made_of(&table, &message(net, vl, 0, len)).unwrap();
    }
    refused_of(
        &table,
        &message("both", 33, 2, 180),
        "change 1: frame 2 of VL 33 on network A begins no message",
    );
    refused_of(
        &table,
        &message("both", 33, 0, 81),
        "change 1: a message of this length on VL 33 takes 1 frames, the one there has 3",
    );
}

#[test]
fn no_frame_is_later_than_the_latest_time() {
    let late = |field| format!("change 1: {field} puts a frame later than 4611686018427387904 ns");
    for kind in ["shift", "repeat"] {
        let moved = |ns: i64| on_a(kind, 20, &format!("ns = {ns}"));
        let last = taken(&moved(LATEST_NS - 162_000_000));
        assert!(last.planned.iter().any(|p| p.t_ns == LATEST_NS));
        for ns in [LATEST_NS - 161_999_999, LATEST_NS, i64::MAX] {
            refused(&moved(ns), &late("ns"));
        }
    }
    // the last frame of a run is at 508 ms
    let last = taken(&restart(0, LATEST_NS - 508_000_000, ""));
    assert_eq!(last.planned.last().map(|p| p.t_ns), Some(LATEST_NS));
    for gap_ns in [LATEST_NS - 507_999_999, LATEST_NS] {
        refused(&restart(END_NS - 1, gap_ns, ""), &late("gap_ns"));
    }
    refused(
        &restart(0, i64::MAX, ""),
        &format!("change 1: gap_ns = {}, expected 0 to {LATEST_NS}", i64::MAX),
    );
}

#[test]
fn more_periods_than_frames_can_be_numbered_in_are_refused() {
    // 56 frames in a period, twice with a restart
    let table = table::parse(&synth::table_bytes()).unwrap();
    for periods in [38_347_923, u32::MAX] {
        for changes in [None, Some(read(&restart(0, 0, "")).unwrap())] {
            let e = generate(&table, periods, changes.as_ref()).unwrap_err();
            let line = format!("{periods} periods are too many for its schedule, at most 38347922");
            assert_eq!((e.to_string(), e.change), (line, None));
        }
    }
}

#[test]
fn frames_may_touch_and_not_overlap() {
    // frame 10 of VL 18 is at 163 ms, 1 ms after frame 20 of VL 17
    let to_touch = 1_000_000 - VL17_WIRE_NS;
    taken(&on_a("shift", 20, &format!("ns = {to_touch}")));
    let closer = on_a("shift", 20, &format!("ns = {}", to_touch + 1));
    let line = |change| {
        format!(
            "change {change}: network A: frame 20 of VL 17 at 162989521 ns is still on the wire when \
             the next one starts, frame 10 of VL 18 at 163000000 ns"
        )
    };
    refused(&closer, &line(1));
    // a change that moves nothing is not at fault
    refused(&(on_a("sn", 20, "value = 1") + &closer), &line(2));

    taken(&on_a("repeat", 20, &format!("ns = {VL17_WIRE_NS}")));
    refused(
        &on_a("repeat", 20, &format!("ns = {}", VL17_WIRE_NS - 1)),
        "change 1: network A: frame 20 of VL 17 at 162000000 ns is still on the wire when the next one \
         starts, a frame of VL 17 at 162010479 ns",
    );
    // a frame of 107 bytes that touches the next one gets one more
    let touching = on_a("shift", 20, &format!("ns = {to_touch}"));
    taken(&(on_a("length", 20, "len_with_fcs = 111") + &touching));
    let e = made(&(on_a("length", 20, "len_with_fcs = 112") + &touching)).unwrap_err();
    assert_eq!(e.change, Some(1), "{e}");

    let longer = message(20, 65) + &touching;
    assert_eq!(made(&longer).unwrap_err().change, Some(1));

    // frame 20 of VL 17 begins before the restart at 162.000001 ms
    let gap_ns = VL17_WIRE_NS - 1;
    taken(&restart(162_000_001, gap_ns, ""));
    refused(
        &restart(162_000_001, gap_ns - 1, ""),
        "change 1: network A: frame 20 of VL 17 at 162000000 ns is still on the wire when the next one \
         starts, a frame of VL 19 at 162010479 ns",
    );
}

#[test]
fn an_overlap_names_the_change_that_brought_it_in() {
    let shift_40 = |ns| on_a("shift", 40, &format!("ns = {ns}")).replace("17", "19");
    // frame 40 of VL 19 runs into frame 20 of VL 17, whose length does not matter there
    let into = "change 2: network A: frame 40 of VL 19 at 161999999 ns is still on the wire when the \
                next one starts, frame 20 of VL 17 at 162000000 ns";
    for len in [64, 1518] {
        let length = on_a("length", 20, &format!("len_with_fcs = {len}"));
        refused(&(length + &shift_40(1_999_999)), into);
    }
    refused(&(message(20, 81) + &shift_40(1_999_999)), into);
    // it begins while frame 20 of VL 17 is on the wire, which is shorter than before
    let behind = "change 2: network A: frame 20 of VL 17 at 162000000 ns is still on the wire when \
                  the next one starts, frame 40 of VL 19 at 162000001 ns";
    for shorter in [on_a("length", 20, "len_with_fcs = 64"), message(20, 10)] {
        refused(&(shorter + &shift_40(2_000_001)), behind);
    }
}

#[test]
fn an_overlap_of_the_table_is_no_fault_of_a_change() {
    let mut records: Records = mixed();
    records.entries.clear();
    records.send(0, 0);
    records.send(1, 1);
    let table = table::parse(&records.table(100)).unwrap();
    let sn = change("sn", "net = \"A\"; vl = 33; nth = 0; value = 5");
    // without the frames of VL 34 none would overlap
    let drop = change("drop", "net = \"A\"; vl = 34; nth = 0; count = \"rest\"");
    let changes = [sn, drop, restart(0, 0, "")].map(|text| Some(read(&text).unwrap()));
    for changes in [None].into_iter().chain(changes) {
        let e = generate(&table, 1, changes.as_ref()).unwrap_err();
        assert_eq!(e.change, None);
        assert!(
            e.to_string()
                .starts_with("network A: frame 0 of VL 33 at 0 ns"),
            "{e}"
        );
    }
}
