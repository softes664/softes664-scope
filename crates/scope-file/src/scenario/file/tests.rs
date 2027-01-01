// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
use scope_core::frame::Net;
use scope_core::table::{NETWORK_A, NETWORK_B};

use super::*;
use crate::scenario::tests::{catalogue, data_dir};
use crate::scenario::{Bytes, Nets};

fn by_id<'a>(es: &'a [Entry], id: &str) -> &'a Entry {
    es.iter().find(|e| e.id == id).unwrap()
}

const HEAD: &str = r#"
[defaults]
table = "synth:tx_100_ab"
periods = 4
"#;

/// `HEAD` plus `body`, parsed against the test data folder.
fn parse_with(body: &str) -> Result<Vec<Entry>, FileError> {
    parse(&format!("{HEAD}{body}"), &data_dir())
}

/// One scenario `id` with the lines `extra` after its required fields.
fn one(id: &str, extra: &str) -> String {
    format!(
        "[[scenario]]\nid = \"{id}\"\nversion = 1\ntitle = \"t\"\nclause = \"-\"\n\
         es_counter = \"none\"\n{extra}\n"
    )
}

/// The counts `of` as a run has them.
fn codes(of: &[(&str, u32)]) -> Codes {
    of.iter().map(|&(code, n)| (code.to_owned(), n)).collect()
}

fn err_of(body: &str) -> FileError {
    parse_with(body).expect_err("refused")
}

#[test]
fn catalogue_parses_every_scenario_in_order() {
    let es = catalogue();
    let ids: Vec<&str> = es.iter().map(|e| e.id.as_str()).collect();
    let want: Vec<String> = (1..=50).map(|n| format!("FS-{n:02}")).collect();
    assert_eq!(ids, want);
    for e in &es {
        assert!(e.version >= 1, "{}", e.id);
        assert!(!e.title.is_empty() && !e.clause.is_empty() && !e.es_counter.is_empty());
        let skipped = e.pending_bench.is_some() || e.bench.is_some();
        assert!(e.result.is_some() || skipped, "{}", e.id);
    }
}

#[test]
fn catalogue_scenarios_build_their_frames() {
    for e in catalogue() {
        if let Err(err) = e.scenario.frames() {
            panic!("{}: {err}", e.id);
        }
    }
}

#[test]
fn catalogue_takes_defaults_and_overrides() {
    let es = catalogue();
    assert_eq!(by_id(&es, "FS-01").scenario.periods, 4);
    assert_eq!(by_id(&es, "FS-20").scenario.periods, 17);
    assert_eq!(by_id(&es, "FS-01").scenario.table, synth::table_bytes());
    assert!(by_id(&es, "FS-14").swap_ports);
    assert!(!by_id(&es, "FS-02").swap_ports);
    let fs02 = by_id(&es, "FS-02");
    assert_eq!(
        fs02.scenario.faults,
        [Fault::Drop {
            net: Nets::B,
            vl: 17,
            nth: 20,
            count: 1
        }]
    );
    let result = fs02.result.as_ref().unwrap();
    assert_eq!(result.of(Slot::Ab), &codes(&[("DUAL-002", 1)]));
    assert_eq!(by_id(&es, "FS-01").result, Some(Expected::default()));
}

#[test]
fn catalogue_reads_every_value_form() {
    let es = catalogue();
    assert_eq!(
        by_id(&es, "FS-15").scenario.faults,
        [
            Fault::VlNetworks {
                vl: 17,
                networks: NETWORK_A
            },
            Fault::WrongNet {
                vl: 17,
                nth: 20,
                to: Net::B
            },
        ]
    );
    assert_eq!(
        by_id(&es, "FS-30").scenario.faults,
        [Fault::IpDst {
            net: Nets::A,
            vl: 17,
            nth: 20,
            value: [224, 224, 0, 99]
        }]
    );
    assert_eq!(
        by_id(&es, "FS-12").scenario.faults,
        [Fault::SrcMac {
            net: Nets::A,
            vl: 17,
            nth: 20,
            byte: 5,
            value: 0x40
        }]
    );
    assert_eq!(
        by_id(&es, "FS-07").scenario.faults,
        [Fault::Shift {
            net: Nets::B,
            vl: 18,
            nth: 10,
            ns: -4_900_000
        }]
    );
}

#[test]
fn catalogue_marks_the_bench_scenarios() {
    let es = catalogue();
    assert!(es.iter().all(|e| e.pending_bench.is_none()));
    let synthetic_only: Vec<&str> = es
        .iter()
        .filter(|e| e.bench.is_some())
        .map(|e| e.id.as_str())
        .collect();
    assert_eq!(synthetic_only, ["FS-25"]);
    // what the recordings would hold is known all the same
    assert!(by_id(&es, "FS-25").result.is_some());
}

#[test]
fn every_fault_kind_parses() {
    let faults = r#"faults = [
    { kind = "drop", net = "A", vl = 17, nth = 20, count = 2 },
    { kind = "shift", net = "B", vl = 17, nth = 21, ns = -100 },
    { kind = "extra", net = "both", vl = 17, after_nth = 22, ns = 500 },
    { kind = "burst", net = "both", vl = 17, after_nth = 23, count = 3 },
    { kind = "dst_vl", net = "A", vl = 17, nth = 24, to = 99 },
    { kind = "src_mac", net = "A", vl = 17, nth = 25, byte = 1, value = 0x55 },
    { kind = "sn", net = "A", vl = 17, nth = 26, value = 7 },
    { kind = "sn_from", net = "A", vl = 17, nth = 27, value = 0 },
    { kind = "sn_swap", net = "A", vl = 17, nth = 28 },
    { kind = "length", net = "A", vl = 17, nth = 29, len = 136 },
    { kind = "ip_checksum", net = "A", vl = 17, nth = 30 },
    { kind = "ip_len", net = "A", vl = 17, nth = 31, delta = -4 },
    { kind = "ip_dst", net = "A", vl = 17, nth = 32, value = "10.0.0.1" },
    { kind = "udp_dst", net = "A", vl = 17, nth = 33, value = 2999 },
    { kind = "ip_proto", net = "A", vl = 17, nth = 34, value = 6 },
    { kind = "fcs_bad", net = "A", vl = 17, nth = 35 },
    { kind = "wrong_net", vl = 17, nth = 36, to = "A" },
    { kind = "vl_networks", vl = 18, networks = "AB" },
    { kind = "vl_networks", vl = 19, networks = "B" },
    { kind = "shift_from", net = "A", vl = 17, nth = 60, ns = 2_200_000 },
    { kind = "restart", at_ns = 254_000_000, gap_ns = 107_300_000 },
    { kind = "restart", at_ns = 1, gap_ns = 2, lost_net = "B", lost = 3 },
    { kind = "silent", net = "B", from_ns = 1, to_ns = 2 },
    { kind = "repeat", net = "A", vl = 17, nth = 37, ns = 300 },
    { kind = "message", net = "both", vl = 17, nth = 38, count = 2, len = 60 },
    { kind = "bytes", net = "A", vl = 17, nth = 39, at = 24, hex = "00 fF", keep_checksum = true },
    { kind = "bytes", net = "A", vl = 17, nth = 40, count = 4, at = 0x2a, hex = "0a0B" },
]"#;
    let es = parse_with(&one("FS-90", faults)).unwrap();
    let f = &es[0].scenario.faults;
    assert_eq!(f.len(), 27);
    assert!(matches!(f[1], Fault::Shift { ns: -100, .. }));
    assert!(matches!(f[11], Fault::IpLen { delta: -4, .. }));
    assert!(matches!(f[16], Fault::WrongNet { to: Net::A, .. }));
    assert!(matches!(
        f[17],
        Fault::VlNetworks { networks, .. } if networks == NETWORK_A | NETWORK_B
    ));
    assert!(matches!(
        f[18],
        Fault::VlNetworks {
            networks: NETWORK_B,
            ..
        }
    ));
    assert!(matches!(f[19], Fault::ShiftFrom { ns: 2_200_000, .. }));
    let restart = |at_ns, gap_ns, lost_net, lost| Fault::Restart {
        at_ns,
        gap_ns,
        lost_net,
        lost,
    };
    assert_eq!(f[20], restart(254_000_000, 107_300_000, None, None));
    assert_eq!(f[21], restart(1, 2, Some(Net::B), Some(3)));
    let (from_ns, to_ns) = (1, 2);
    let net = Nets::B;
    assert_eq!(
        f[22],
        Fault::Silent {
            net,
            from_ns,
            to_ns
        }
    );
    // those of the whole End System or a whole network name no VL
    let no_vl = (0..f.len()).filter(|&i| f[i].vl().is_none());
    assert_eq!(no_vl.collect::<Vec<_>>(), [20, 21, 22]);
    let (net, vl) = (Nets::A, 17);
    let repeat = Fault::Repeat {
        net,
        vl,
        nth: 37,
        count: 1,
        ns: 300,
    };
    let message = Fault::Message {
        net: Nets::Both,
        vl,
        nth: 38,
        count: 2,
        len: 60,
    };
    let bytes = |nth, count, at, hex: &[u8], keep_checksum| {
        Fault::Bytes(Bytes {
            net,
            vl,
            nth,
            count,
            at,
            hex: hex.to_vec(),
            keep_checksum,
        })
    };
    assert_eq!(f[23..25], [repeat, message]);
    assert_eq!(f[25], bytes(39, 1, 24, &[0x00, 0xff], true));
    assert_eq!(f[26], bytes(40, 4, 42, &[0x0a, 0x0b], false));
}

#[test]
fn hex_is_two_digits_a_byte_with_one_space_or_none_between() {
    let read = |hex: &str| {
        let fault =
            format!("kind = \"bytes\", net = \"A\", vl = 17, nth = 0, at = 0, hex = {hex:?}");
        parse_with(&one("FS-90", &format!("faults = [{{ {fault} }}]")))
    };
    for right in ["00", "00 63", "0063 01"] {
        assert!(read(right).is_ok(), "{right}");
    }
    for wrong in [
        "", " ", "0", "006", "0 0", "00  63", " 00", "00 ", "0g", "+1", "00\t63", "\u{e9}",
    ] {
        let e = read(wrong).expect_err(wrong);
        assert!(
            matches!(e.kind, FileErrorKind::Shape { fault: Some(0), .. }),
            "{e}"
        );
        assert!(e.to_string().contains("hexadecimal"), "{e}");
    }
}

#[test]
fn the_codes_of_each_run_are_read_and_zero_counts_left_out() {
    let body =
        r#"result = { A = { "SEQ-001" = 0, "TIME-013" = 2 }, B = {}, AB = { "DUAL-002" = 1 } }"#;
    let es = parse_with(&one("FS-90", body)).unwrap();
    let result = es[0].result.as_ref().unwrap();
    assert_eq!(result.of(Slot::A), &codes(&[("TIME-013", 2)]));
    assert_eq!(result.of(Slot::B), &codes(&[]));
    assert_eq!(result.of(Slot::Ab), &codes(&[("DUAL-002", 1)]));
}

#[test]
fn table_path_counts_from_the_file() {
    let body = one("FS-90", "table = \"tx_100.table.bin\"");
    let es = parse_with(&body).unwrap();
    let want = fs::read(data_dir().join("tx_100.table.bin")).unwrap();
    assert_eq!(es[0].scenario.table, want);
}

#[test]
fn duplicate_id_refused() {
    let e = err_of(&format!("{}{}", one("FS-90", ""), one("FS-90", "")));
    assert_eq!(e.scenario.as_deref(), Some("FS-90"));
    assert!(e.to_string().contains("twice"), "{e}");
}

#[test]
fn unknown_key_refused() {
    let e = err_of(&one("FS-91", "colour = \"red\""));
    assert_eq!(e.scenario.as_deref(), Some("FS-91"));
    assert!(e.to_string().contains("colour"), "{e}");
}

#[test]
fn unknown_fault_kind_refused() {
    let e = err_of(&one(
        "FS-92",
        "faults = [{ kind = \"melt\", net = \"A\", vl = 17, nth = 20 }]",
    ));
    assert_eq!(e.scenario.as_deref(), Some("FS-92"));
    assert!(
        e.to_string().contains("faults[0]") && e.to_string().contains("melt"),
        "{e}"
    );
}

#[test]
fn unknown_fault_field_refused() {
    let e = err_of(&one(
        "FS-93",
        "faults = [{ kind = \"drop\", net = \"A\", vl = 17, nth = 20, ns = 5 }]",
    ));
    assert_eq!(e.scenario.as_deref(), Some("FS-93"));
    assert!(e.to_string().contains("ns"), "{e}");
}

#[test]
fn bad_fault_values_refused() {
    for (fault, word) in [
        (r#"{ kind = "drop", net = "C", vl = 17, nth = 20 }"#, "C"),
        (
            r#"{ kind = "wrong_net", vl = 17, nth = 20, to = "both" }"#,
            "both",
        ),
        (
            r#"{ kind = "vl_networks", vl = 17, networks = "BA" }"#,
            "BA",
        ),
        (
            r#"{ kind = "ip_dst", net = "A", vl = 17, nth = 20, value = "1.2.3" }"#,
            "1.2.3",
        ),
        (
            r#"{ kind = "sn", net = "A", vl = 17, nth = 20, value = 300 }"#,
            "300",
        ),
    ] {
        let e = err_of(&one("FS-94", &format!("faults = [{fault}]")));
        assert_eq!(e.scenario.as_deref(), Some("FS-94"));
        assert!(e.to_string().contains(word), "{fault}: {e}");
    }
}

#[test]
fn a_result_with_an_unknown_code_or_other_runs_is_refused() {
    for (result, word) in [
        (r#"{ A = { "SEQ-999" = 1 }, B = {}, AB = {} }"#, "SEQ-999"),
        ("{ A = {}, B = {}, AB = { late = 0 } }", "late"),
        ("{ A = {}, B = {}, AB = {}, C = {} }", "C"),
        ("{ A = {}, B = {} }", "AB"),
        (r#"{ A = { "SEQ-001" = -1 }, B = {}, AB = {} }"#, "-1"),
    ] {
        let e = err_of(&one("FS-95", &format!("result = {result}")));
        assert_eq!(e.scenario.as_deref(), Some("FS-95"));
        assert!(e.to_string().contains(word), "{result}: {e}");
    }
}

#[test]
fn bad_table_refused() {
    for table in ["synth:other", "no-such.table.bin", "scenarios.toml"] {
        let e = err_of(&one("FS-96", &format!("table = \"{table}\"")));
        assert_eq!(e.scenario.as_deref(), Some("FS-96"), "{table}");
        assert!(e.to_string().contains("table"), "{table}: {e}");
    }
}

#[test]
fn version_zero_refused() {
    let body = one("FS-97", "").replace("version = 1", "version = 0");
    let e = err_of(&body);
    assert_eq!(e.scenario.as_deref(), Some("FS-97"));
}

#[test]
fn a_schedule_that_is_only_sent_needs_no_result() {
    let es = parse_with(&one("FS-98", "")).unwrap();
    assert_eq!((&es[0].result, &es[0].bench), (&None, &None));
    let es = parse_with(&one("FS-98", "bench = \"the card cannot send it\"")).unwrap();
    assert_eq!(es[0].bench.as_deref(), Some("the card cannot send it"));
}

#[test]
fn bench_and_pending_bench_together_refused() {
    let e = err_of(&one("FS-98", "pending_bench = \"a fact\"\nbench = \"why\""));
    assert_eq!(e.scenario.as_deref(), Some("FS-98"));
    let m = e.to_string();
    assert!(m.contains("pending_bench") && m.contains("bench "), "{m}");
}

#[test]
fn an_empty_reason_is_refused() {
    for key in ["bench", "elsewhere"] {
        for value in ["", "  "] {
            let e = err_of(&one("FS-98", &format!("{key} = \"{value}\"")));
            assert_eq!(e.scenario.as_deref(), Some("FS-98"), "{value:?}");
            assert!(e.to_string().contains(key), "{value:?}: {e}");
        }
    }
    let es = parse_with(&one("FS-98", "elsewhere = \"why\"")).unwrap();
    assert_eq!(es[0].elsewhere.as_deref(), Some("why"));
}

#[test]
fn title_and_bench_take_one_line() {
    // `gen_scenario --list` prints one scenario a line, its fields separated by tabs.
    for value in ["a\\nb", "a\\tb", "a\\rb"] {
        let bench = one("FS-98", &format!("bench = \"{value}\""));
        let title = one("FS-98", "").replace("\"t\"", &format!("\"{value}\""));
        for (key, body) in [("bench", bench), ("title", title)] {
            let e = err_of(&body);
            assert_eq!(e.scenario.as_deref(), Some("FS-98"), "{key} {value}");
            assert!(e.to_string().contains(key), "{key} {value}: {e}");
        }
    }
}

#[test]
fn bench_must_be_a_string() {
    let e = err_of(&one("FS-98", "bench = true"));
    assert!(
        matches!(e.kind, FileErrorKind::Shape { fault: None, .. }),
        "{e}"
    );
}

#[test]
fn defaults_needed_when_the_scenario_sets_none() {
    let e = parse(&one("FS-99", ""), &data_dir()).expect_err("no table");
    assert_eq!(e.scenario.as_deref(), Some("FS-99"));
    assert!(e.to_string().contains("table"), "{e}");
}

#[test]
fn missing_id_named_by_place() {
    let body = "[[scenario]]\nversion = 1\ntitle = \"t\"\nclause = \"-\"\nes_counter = \"x\"\n";
    let e = err_of(body);
    assert_eq!(e.scenario.as_deref(), Some("scenario[0]"));
    assert!(e.to_string().contains("id"), "{e}");
}

#[test]
fn syntax_error_names_the_line() {
    let e = err_of("[[scenario]\n");
    assert_eq!(e.scenario, None);
    assert!(e.to_string().contains("line"), "{e}");
}

#[test]
fn errors_keep_their_cause() {
    use std::error::Error as _;
    let cases = [
        err_of("[[scenario]\n"),
        err_of(&one("FS-90", "table = \"no-such.table.bin\"")),
        err_of(&one("FS-90", "table = \"scenarios.toml\"")),
        err_of(&one("FS-90", "faults = [{ kind = \"melt\" }]")),
        load(&data_dir().join("no-such.toml")).unwrap_err(),
    ];
    for e in &cases {
        assert!(e.source().is_some(), "{e}");
    }
    assert!(matches!(cases[0].kind, FileErrorKind::Syntax(_)));
    assert!(matches!(cases[1].kind, FileErrorKind::TableRead { .. }));
    assert!(matches!(cases[2].kind, FileErrorKind::Table { .. }));
    assert!(matches!(
        cases[3].kind,
        FileErrorKind::Shape { fault: Some(0), .. }
    ));
    assert!(matches!(cases[4].kind, FileErrorKind::Read { .. }));
    let e = err_of(&one("FS-90", "periods = 0"));
    assert!(matches!(e.kind, FileErrorKind::Invalid(_)) && e.source().is_none());
}

#[test]
fn bad_periods_and_ids_refused() {
    let e = err_of(&one("FS-90", "periods = 0"));
    assert_eq!(e.scenario.as_deref(), Some("FS-90"));
    assert!(e.to_string().contains("periods"), "{e}");
    for id in ["", "../x", "a/b", "FS 02"] {
        let e = err_of(&one(id, ""));
        assert!(e.to_string().contains("id"), "{id:?}: {e}");
    }
    let es = parse_with(&one("fs_2-b", "")).unwrap();
    assert_eq!(es[0].id, "fs_2-b");
}

#[test]
fn table_and_periods_needed_from_the_scenario_or_the_defaults() {
    for (defaults, word) in [
        ("table = \"synth:tx_100_ab\"", "periods"),
        ("periods = 1", "table"),
    ] {
        let text = format!("[defaults]\n{defaults}\n{}", one("FS-90", ""));
        let e = parse(&text, &data_dir()).unwrap_err();
        assert_eq!(e.scenario.as_deref(), Some("FS-90"));
        assert!(e.to_string().contains(word), "{e}");
    }
    // no [defaults]: each scenario sets its own
    let text = one("FS-90", "table = \"synth:tx_100_ab\"\nperiods = 2");
    assert_eq!(parse(&text, &data_dir()).unwrap()[0].scenario.periods, 2);
}

#[test]
fn unknown_key_of_the_file_or_its_defaults_refused() {
    for text in [
        format!("{HEAD}colour = 1\n"),
        format!("{HEAD}{}", "[extra]\nx = 1\n"),
        "[defaults]\ntable = \"synth:tx_100_ab\"\nspeed = 100\n".to_owned(),
    ] {
        let e = parse(&text, &data_dir()).unwrap_err();
        assert_eq!(e.scenario, None, "{text}");
    }
}

#[test]
fn an_lb_is_refused_as_any_unknown_key() {
    let e = err_of(&one("FS-90", "lb_ns = 195000"));
    assert_eq!(e.scenario.as_deref(), Some("FS-90"));
    assert!(matches!(e.kind, FileErrorKind::Shape { fault: None, .. }));
    assert!(e.to_string().contains("lb_ns"), "{e}");
    let e = parse(&format!("{HEAD}lb_ns = 195000\n"), &data_dir()).unwrap_err();
    assert!(matches!(e.kind, FileErrorKind::Syntax(_)), "{e}");
    assert!(e.to_string().contains("lb_ns"), "{e}");
}

/// The one scenario of a file, with the lines `extra`.
fn only(extra: &str) -> Scenario {
    parse_with(&one("FS-90", extra)).unwrap().remove(0).scenario
}

const BURST: &str =
    "faults = [{ kind = \"burst\", net = \"A\", vl = 17, after_nth = 17, count = 10 }]";

#[test]
fn speed_is_put_into_the_table_before_the_frames_are_made() {
    let f = only(&format!("speed = 10\n{BURST}")).frames().unwrap();
    assert_eq!(f.speed_mbps, 10);
    let t = scope_decode::table::decode(&f.table).unwrap();
    assert_eq!(t.diagnostics, [], "its CRC among them");
    assert_eq!(t.table.speed_mbps, 10);
    // 107 bytes and 24 more of preamble, FCS and gap, at 800 ns a byte
    let added: Vec<i64> = f
        .planned
        .iter()
        .filter(|p| p.nth.is_none())
        .map(|p| p.t_ns)
        .collect();
    assert_eq!(added.len(), 10);
    assert_eq!(added[0], 138_000_000 + 104_800);
    assert!(added.windows(2).all(|w| w[1] - w[0] == 104_800));
    // the base schedule keeps its times
    let base = only("").frames().unwrap();
    let times = |f: &[crate::scenario::Planned]| -> Vec<i64> {
        let base = f.iter().filter(|p| p.nth.is_some());
        base.map(|p| p.t_ns).collect()
    };
    assert_eq!(times(&f.planned), times(&base.planned));
}

#[test]
fn without_a_speed_the_table_is_as_it_was() {
    assert_eq!(only("").table, synth::table_bytes());
    assert_eq!(only("speed = 100").table, synth::table_bytes());
}

#[test]
fn a_schedule_that_does_not_fit_its_speed_is_refused() {
    let long = BURST.replace("count = 10", "count = 100");
    let e = only(&format!("speed = 10\n{long}")).frames().unwrap_err();
    assert!(
        matches!(e, crate::scenario::ScenarioError::Overlap { .. }),
        "{e}"
    );
    assert!(only(&format!("speed = 100\n{long}")).frames().is_ok());
}

#[test]
fn a_speed_no_table_has_is_refused() {
    for speed in ["0", "25", "10000"] {
        let e = err_of(&one("FS-90", &format!("speed = {speed}")));
        assert!(matches!(e.kind, FileErrorKind::Invalid(_)), "{e}");
        assert!(e.to_string().contains("speed"), "{e}");
    }
    for speed in ["-10", "\"fast\""] {
        let e = err_of(&one("FS-90", &format!("speed = {speed}")));
        assert!(matches!(e.kind, FileErrorKind::Shape { .. }), "{e}");
    }
}
