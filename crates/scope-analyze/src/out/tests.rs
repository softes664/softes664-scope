// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The output lines: each line form, the number forms and the fixed order of the failure lines.

use super::*;
use crate::checks::testkit::text;

/// The text `report` writes after its first line, which must be `tool <version>`.
fn body(report: &Report) -> String {
    let out = text(report);
    let (first, rest) = out.split_once('\n').unwrap();
    assert_eq!(first, format!("tool {VERSION}"));
    rest.to_owned()
}

/// The identification of a run whose capture cannot be read.
fn ident() -> Identification {
    Identification {
        options: vec![("net", "A".into())],
        inputs: vec![
            input(Role::Table, "/data/t.bin", true),
            input(Role::Capture, "x.pcapng", false),
        ],
    }
}

/// The input file of `role` at `path`.
fn input(role: Role, path: impl Into<OsString>, readable: bool) -> Input {
    Input {
        role,
        path: path.into(),
        readable,
    }
}

#[test]
fn tor_txcap_006_identification_lines() {
    let report = Report::error(ident(), "capture unreadable".to_owned());
    assert_eq!(
        body(&report),
        "option net=A\n\
         input table /data/t.bin\n\
         input capture unreadable x.pcapng\n\
         ERROR capture unreadable\n"
    );
    assert_eq!(report.status(), 2);
}

#[test]
fn tor_txcap_006_one_line_per_occurrence_with_the_value_as_given() {
    let id = Identification {
        options: ["", "A ", "unreadable é", "x\u{2028}y"]
            .map(|v| ("net", v.into()))
            .to_vec(),
        inputs: vec![
            input(Role::Table, "", false),
            input(Role::Table, "./unreadable x", true),
            input(Role::Capture, "a/b c\u{a0}\u{2029}", true),
        ],
    };
    assert_eq!(
        body(&Report::error(id, "x".to_owned())),
        "option net=\n\
         option net=A \n\
         option net=unreadable é\n\
         option net=x\u{2028}y\n\
         input table unreadable \n\
         input table ./unreadable x\n\
         input capture a/b c\u{a0}\u{2029}\n\
         ERROR x\n"
    );
}

#[test]
fn tor_txcap_113_what_a_line_cannot_show_of_a_word_is_escaped() {
    let id = Identification {
        options: vec![("net", "A\nPASS\\".into())],
        inputs: vec![
            input(Role::Table, "t\r\u{0}\u{7f}\u{85}", false),
            input(Role::Capture, r"c\x0a", true),
        ],
    };
    assert_eq!(
        body(&Report::error(id, "x".to_owned())),
        r"option net=A\x0aPASS\x5c
input table unreadable t\x0d\x00\x7f\xc2\x85
input capture c\x5cx0a
ERROR x
"
    );
}

#[test]
fn tor_txcap_113_the_blank_after_a_leading_unreadable_is_escaped_in_a_path_only() {
    let id = Identification {
        options: vec![("net", "unreadable x".into())],
        inputs: vec![
            input(Role::Table, "unreadable x", true),
            input(Role::Table, "x", false),
            input(Role::Capture, "unreadable  x", false),
        ],
    };
    assert_eq!(
        body(&Report::error(id, "x".to_owned())),
        r"option net=unreadable x
input table unreadable\x20x
input table unreadable x
input capture unreadable unreadable\x20 x
ERROR x
"
    );
}

#[cfg(unix)]
#[test]
fn tor_txcap_113_a_byte_that_is_not_utf8_is_escaped() {
    use std::os::unix::ffi::OsStringExt;
    let raw = |bytes: &[u8]| OsString::from_vec(bytes.to_vec());
    let id = Identification {
        // A lone byte; a cut sequence before a good character and a line feed.
        options: vec![("net", raw(b"\xffA"))],
        inputs: vec![input(Role::Table, raw(b"t\xe2\x82.\xc3\xa9\n"), true)],
    };
    assert_eq!(
        body(&Report::error(id, "x".to_owned())),
        "option net=\\xffA\n\
         input table t\\xe2\\x82.é\\x0a\n\
         ERROR x\n"
    );
}

#[test]
fn tor_txcap_006_the_tool_line_is_the_crates_version() {
    assert_eq!(VERSION, env!("CARGO_PKG_VERSION"));
    let report = Report::error(Identification::default(), "missing option --net".to_owned());
    assert_eq!(
        text(&report),
        format!("tool {VERSION}\nERROR missing option --net\n")
    );
}

#[test]
fn tor_txcap_008_a_run_without_a_failure_passes_with_status_0() {
    let id = Identification {
        options: vec![("net", "A".into())],
        inputs: Vec::new(),
    };
    let report = Report::checked(id, Results::default());
    assert_eq!(body(&report), "option net=A\nPASS\n");
    assert_eq!(report.status(), 0);
}

#[test]
fn tor_txcap_008_an_error_ends_without_verdict() {
    let report = Report::error(ident(), "table header_size 60".to_owned());
    let out = body(&report);
    let last = out.lines().last().unwrap();
    assert_eq!(last, "ERROR table header_size 60");
    assert_eq!(out.matches("ERROR").count(), 1);
    assert!(!out.lines().any(|l| l == "PASS" || l == "FAIL"));
}

#[test]
fn tor_txcap_007_each_place_of_a_failure_line() {
    let results = Results {
        failures: vec![
            Failure {
                uid: 20,
                place: Place::Run,
                text: "no summary".to_owned(),
            },
            Failure {
                uid: 31,
                place: Place::Frame {
                    record: 12,
                    stamp: Stamp {
                        ns: 1_734_000_000_123_456_000,
                        resolution: Resolution::Micros,
                    },
                },
                text: "sn 5".to_owned(),
            },
            Failure {
                uid: 32,
                place: Place::Frame {
                    record: 1,
                    stamp: Stamp {
                        ns: 5_000_000_007,
                        resolution: Resolution::Nanos,
                    },
                },
                text: "e".to_owned(),
            },
        ],
        values: Vec::new(),
        ..Results::default()
    };
    let out = body(&Report::checked(Identification::default(), results));
    assert_eq!(
        out,
        "FAIL TOR-TXCAP-020 run no summary\n\
         FAIL TOR-TXCAP-031 frame 12 1734000000.123456 sn 5\n\
         FAIL TOR-TXCAP-032 frame 1 5.000000007 e\n\
         FAIL\n"
    );
}

#[test]
fn tor_txcap_007_blocked_and_not_built_lines() {
    let results = Results {
        failures: vec![Failure::blocked(52, 50), Failure::not_built(54)],
        values: Vec::new(),
        ..Results::default()
    };
    let report = Report::checked(Identification::default(), results);
    assert_eq!(
        body(&report),
        "FAIL TOR-TXCAP-052 run not judged: TOR-TXCAP-050 failed\n\
         FAIL TOR-TXCAP-054 run not built\n\
         FAIL\n"
    );
    assert_eq!(report.status(), 1);
}

#[test]
fn vl_ids_in_hex() {
    for (id, hex) in [
        (0, "0x0000"),
        (0x11, "0x0011"),
        (0xabc, "0x0abc"),
        (0xABCD, "0xabcd"),
        (u16::MAX, "0xffff"),
    ] {
        assert_eq!(vl_hex(id), hex);
    }
}

#[test]
fn stamps_at_us_and_ns_resolution() {
    let us = |ns| {
        Stamp {
            ns,
            resolution: Resolution::Micros,
        }
        .to_string()
    };
    let ns = |ns| {
        Stamp {
            ns,
            resolution: Resolution::Nanos,
        }
        .to_string()
    };
    assert_eq!(us(0), "0.000000");
    assert_eq!(us(1_000), "0.000001");
    assert_eq!(us(1_734_000_000_999_999_000), "1734000000.999999");
    assert_eq!(ns(0), "0.000000000");
    assert_eq!(ns(1), "0.000000001");
    assert_eq!(ns(4_294_967_295_999_999_999), "4294967295.999999999");
}

#[test]
fn tor_txcap_007_the_place_of_a_frame_is_its_record_number_and_its_stamp_as_the_file_gives_it() {
    let record = Record {
        number: 7,
        stamp_ns: 1_796_919_295_000_070_000,
        losses: 0,
        data: &[],
    };
    for (resolution, want) in [
        (Resolution::Micros, "frame 7 1796919295.000070"),
        (Resolution::Nanos, "frame 7 1796919295.000070000"),
    ] {
        assert_eq!(Place::frame(resolution, &record).to_string(), want);
    }
}

/// The values of a run with the example set-up of TOR-TXCAP-105, in the order of their lines.
fn four_values() -> Vec<Value> {
    vec![
        Value::Skipped { records: 2 },
        Value::Setup {
            fields: EXAMPLE_FIELDS.to_owned(),
        },
        Value::Losses {
            total: 13,
            first: 1,
            last: 2,
            damaged: 7,
        },
        Value::Limits {
            j_ns: 196_960,
            ls_ns: 200_964,
        },
    ]
}

/// The fields of the example set-up line of TOR-TXCAP-105.
const EXAMPLE_FIELDS: &str = "card=8086:150e mode=adapter stamp_acc_ns=2000 timebase_ppb=5000 \
                              evidence=VP-TX/CAP-1/example agent=0.3.1 config_sha256=\
                              cc2adcc1c90e4c19dacd06731cff26df7fc32a9bf66d556f6e4ef6125eb7988e";

/// The lines of [`four_values`]; the set-up line is the example of TOR-TXCAP-105.
const FOUR_LINES: &str = "value skipped=2\n\
    value setup card=8086:150e mode=adapter stamp_acc_ns=2000 timebase_ppb=5000 \
    evidence=VP-TX/CAP-1/example agent=0.3.1 config_sha256=\
    cc2adcc1c90e4c19dacd06731cff26df7fc32a9bf66d556f6e4ef6125eb7988e\n\
    value losses=13 first=1 last=2 damaged=7\n\
    value j_ns=196960 limit_ns=200964\n";

#[test]
fn tor_txcap_010_the_values_stand_between_the_failures_and_the_verdict() {
    let report = |failures| {
        let results = Results {
            failures,
            values: four_values(),
            ..Results::default()
        };
        Report::checked(Identification::default(), results)
    };
    let passed = report(Vec::new());
    assert_eq!(body(&passed), format!("{FOUR_LINES}PASS\n"));
    assert_eq!(passed.status(), 0);
    let failed = report(vec![Failure::not_built(77)]);
    assert_eq!(
        body(&failed),
        format!("FAIL TOR-TXCAP-077 run not built\n{FOUR_LINES}FAIL\n")
    );
    assert_eq!(failed.status(), 1);
}

/// Verifies TOR-TXCAP-007: the network before the record, the frames of A before those of B.
#[test]
fn tor_txcap_007_the_places_of_a_comparison() {
    let failure = |uid, net, record, ns| {
        let resolution = Resolution::Nanos;
        let stamp = Stamp { ns, resolution };
        Failure {
            uid,
            place: Place::Compared { net, record, stamp },
            text: "x".to_owned(),
        }
    };
    let results = Results {
        failures: vec![
            failure(123, Net::A, 1, 1),
            failure(121, Net::B, 3, 2_000_000_007),
            failure(121, Net::A, 100, 0),
            failure(121, Net::A, 67, 1_100_640_010_000),
        ],
        values: Vec::new(),
        ..Results::default()
    };
    let out = body(&Report::checked(Identification::default(), results));
    assert_eq!(
        out,
        "FAIL TOR-TXCAP-121 frame A 67 1100.640010000 x\n\
         FAIL TOR-TXCAP-121 frame A 100 0.000000000 x\n\
         FAIL TOR-TXCAP-121 frame B 3 2.000000007 x\n\
         FAIL TOR-TXCAP-123 frame A 1 0.000000001 x\n\
         FAIL\n"
    );
}

#[test]
fn tor_txcap_107_the_values_are_whole_numbers_without_a_leading_zero() {
    const MOST: u32 = 4_294_967_295;
    let losses = |total, first, last, damaged| Value::Losses {
        total,
        first,
        last,
        damaged,
    };
    for (value, line) in [
        (Value::Skipped { records: 0 }, "value skipped=0"),
        (Value::Skipped { records: 10_000 }, "value skipped=10000"),
        (
            losses(0, 0, 0, 0),
            "value losses=0 first=0 last=0 damaged=0",
        ),
        (
            losses(MOST, MOST, 0, MOST),
            "value losses=4294967295 first=4294967295 last=0 damaged=4294967295",
        ),
        (
            Value::Limits {
                j_ns: 500_000,
                ls_ns: 2_500_050,
            },
            "value j_ns=500000 limit_ns=2500050",
        ),
    ] {
        assert_eq!(value.to_string(), line);
    }
}

#[test]
fn tor_txcap_010_107_the_values_of_the_placement() {
    let opening = |entry| Value::Opening { entry };
    let pause = |step_ns, entries| Value::Pause {
        before: 7,
        after: 9,
        losses: 4_294_967_295,
        step_ns,
        entries,
    };
    let vl = |vl_id, frames, entries, spread_ns| Value::Vl {
        vl_id,
        frames,
        entries,
        spread_ns,
    };
    let spread = |spread_ns| Value::Spread { spread_ns };
    for (value, line) in [
        (
            opening(Some((4, 67_000))),
            "value opening entry=4 time_us=67000",
        ),
        (opening(None), "value opening none"),
        (
            pause(1_000_000_000, Some(40)),
            "value pause before=7 after=9 losses=4294967295 pause_ns=1000000000 entries=40",
        ),
        (
            pause(-3000, Some(0)),
            "value pause before=7 after=9 losses=4294967295 pause_ns=-3000 entries=0",
        ),
        (
            pause(64, None),
            "value pause before=7 after=9 losses=4294967295 pause_ns=64 entries=none",
        ),
        (
            vl(0xABC, 12, Some(16), Some(500)),
            "value vl vl_id=0x0abc frames=12 entries=16 spread_ns=500",
        ),
        (
            vl(17, 0, None, None),
            "value vl vl_id=0x0011 frames=0 entries=none spread_ns=none",
        ),
        (spread(Some(0)), "value spread_ns=0"),
        (spread(None), "value spread_ns=none"),
    ] {
        assert_eq!(value.to_string(), line);
    }
}

#[test]
fn tor_txcap_126_the_values_of_a_comparison() {
    let gap = |net, before, after| Value::Gap {
        net,
        before,
        after,
        losses: 4_294_967_295,
        length_ns: 9_223_372_036_854_775_808,
        no_copy: 12,
    };
    let rest = "losses=4294967295 length_ns=9223372036854775808 no_copy=12";
    let copies = |vl_id, pairs, skew_ns| Value::Copies {
        vl_id,
        pairs,
        skew_ns,
    };
    for (value, line) in [
        (
            Value::SetupOf {
                net: Net::B,
                fields: EXAMPLE_FIELDS.to_owned(),
            },
            format!("value setup net=B {EXAMPLE_FIELDS}"),
        ),
        (
            Value::File {
                net: Net::A,
                skipped: 1,
                frames: 20,
                judged: 19,
                readings: 3,
                losses: 7,
                damaged: 5,
            },
            "value file net=A skipped=1 frames=20 judged=19 readings=3 losses=7 damaged=5"
                .to_owned(),
        ),
        (
            Value::CommonTime { length_ns: 1 },
            "value common_ns=1".to_owned(),
        ),
        (
            gap(Net::A, Some(7), Some(9)),
            format!("value gap net=A before=7 after=9 {rest}"),
        ),
        (
            gap(Net::B, None, Some(9)),
            format!("value gap net=B before=start after=9 {rest}"),
        ),
        (
            gap(Net::B, Some(7), None),
            format!("value gap net=B before=7 after=end {rest}"),
        ),
        (
            gap(Net::A, None, None),
            format!("value gap net=A before=start after=end {rest}"),
        ),
        (
            copies(0xABC, 4, Some((-1, 0))),
            "value copy vl_id=0x0abc pairs=4 skew_min_ns=-1 skew_max_ns=0".to_owned(),
        ),
        (
            copies(17, 0, None),
            "value copy vl_id=0x0011 pairs=0 skew_min_ns=none skew_max_ns=none".to_owned(),
        ),
    ] {
        assert_eq!(value.to_string(), line);
    }
}

/// Verifies TOR-TXCAP-107: two decimals, a sign unless they are 0.
#[test]
fn tor_txcap_107_the_rate_has_two_decimals() {
    for (hundredths, rate) in [
        (Some(0), "0.00"),
        (Some(1), "0.01"),
        (Some(-1), "-0.01"),
        (Some(-50), "-0.50"),
        (Some(391), "3.91"),
        (Some(-15_842), "-158.42"),
        (Some(-100_000_000_000), "-1000000000.00"),
        (None, "none"),
    ] {
        let line = Value::Rate { hundredths }.to_string();
        assert_eq!(line, format!("value rate_ppb={rate}"));
    }
}

/// A failure of `uid` at `place`, with text `text`.
fn failure(uid: u16, place: Place, text: &str) -> Failure {
    Failure {
        uid,
        place,
        text: text.to_owned(),
    }
}

/// A frame place of `record` at `ms` ms.
fn frame_at(record: u64, ms: i64) -> Place {
    Place::Frame {
        record,
        stamp: Stamp {
            ns: ms.checked_mul(1_000_000).unwrap(),
            resolution: Resolution::Micros,
        },
    }
}

/// A frame place of `record` at `record` ms.
fn frame(record: u64) -> Place {
    Place::Frame {
        record,
        stamp: Stamp {
            ns: i64::try_from(record)
                .unwrap()
                .checked_mul(1_000_000)
                .unwrap(),
            resolution: Resolution::Micros,
        },
    }
}

#[test]
fn tor_txcap_009_failure_lines_in_a_fixed_order_whatever_order_they_were_added_in() {
    let sorted = vec![
        failure(7, Place::Run, "a"),
        failure(20, Place::Run, "not judged: TOR-TXCAP-011 failed"),
        failure(20, frame(2), "a"),
        failure(20, frame(11), "a"),
        // by record, not by stamp: record 12 stamped before record 11
        failure(20, frame_at(12, 1), "a"),
        failure(31, frame(1), "a"),
        // one check and place: by text
        failure(31, frame(1), "b"),
        failure(74, Place::Run, "a"),
    ];
    let want: Vec<String> = sorted.iter().map(ToString::to_string).collect();
    // Reversed, rotated and interleaved: every order gives the same lines.
    let mut orders = vec![sorted.clone(), sorted.iter().rev().cloned().collect()];
    for k in 1..sorted.len() {
        let mut v = sorted.clone();
        v.rotate_left(k);
        orders.push(v);
    }
    let (even, odd): (Vec<_>, Vec<_>) = sorted
        .iter()
        .cloned()
        .enumerate()
        .partition(|(i, _)| i % 2 == 0);
    orders.push(odd.into_iter().chain(even).map(|(_, f)| f).collect());
    for failures in orders {
        let results = Results {
            failures,
            values: Vec::new(),
            ..Results::default()
        };
        let out = body(&Report::checked(Identification::default(), results));
        let lines: Vec<&str> = out.lines().collect();
        let (last, failures) = lines.split_last().unwrap();
        assert_eq!(*last, "FAIL");
        assert_eq!(failures, want.as_slice());
    }
}

#[test]
fn tor_txcap_008_a_failed_write_ends_the_output_with_its_error() {
    let results = Results {
        failures: vec![Failure::not_built(77), Failure::not_built(91)],
        values: vec![Value::Skipped { records: 1 }],
        ..Results::default()
    };
    for report in [
        Report::checked(ident(), results),
        Report::error(ident(), "table unreadable".to_owned()),
    ] {
        let whole = text(&report);
        // A slice takes the bytes it has room for and refuses the next one.
        for len in 0..whole.len() {
            let mut room = vec![0; len];
            assert!(report.write(&mut room.as_mut_slice()).is_err(), "{len}");
            assert_eq!(room, whole.as_bytes()[..len]);
        }
        let mut room = vec![0; whole.len()];
        assert!(report.write(&mut room.as_mut_slice()).is_ok());
    }
}
