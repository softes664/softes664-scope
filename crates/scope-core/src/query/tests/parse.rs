// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The grammar: terms, units, ranges, errors and the normalised text.

use super::*;

/// The normalised text of `s`, which must parse.
fn norm(s: &str) -> String {
    match parse(s) {
        Ok(q) => q.to_string(),
        Err(e) => panic!("`{s}` does not parse: {e}"),
    }
}

/// The error of `s`, which must not parse.
fn err(s: &str) -> QueryError {
    match parse(s) {
        Ok(q) => panic!("`{s}` parses as `{q}`"),
        Err(e) => e,
    }
}

#[test]
fn an_empty_query_has_no_terms() {
    assert_eq!(parse("").unwrap(), Query::default());
    assert_eq!(parse("   ").unwrap(), Query::default());
    assert_eq!(norm(""), "");
}

#[test]
fn vl_takes_a_number_or_a_list() {
    let q = parse("vl 17").unwrap();
    assert_eq!(q.vl, Some(vec![17]));
    let q = parse("vl 19,17,18").unwrap();
    assert_eq!(q.vl, Some(vec![17, 18, 19]));
    assert_eq!(norm("vl 18,17,18"), "vl 17,18");
    assert_eq!(norm("vl 65535"), "vl 65535");
}

#[test]
fn vl_errors_say_what_a_vl_is() {
    for s in [
        "vl", "vl x", "vl 17,", "vl ,17", "vl 65536", "vl -1", "vl 0x11",
    ] {
        let e = err(s);
        assert_eq!(e.term, "vl", "{s}");
        assert_eq!(e.to_string(), "vl: a VL number, e.g. vl 17", "{s}");
    }
}

#[test]
fn net_takes_a_or_b_in_either_case() {
    assert_eq!(parse("net A").unwrap().net, Some(Net::A));
    assert_eq!(parse("net b").unwrap().net, Some(Net::B));
    assert_eq!(norm("NET a"), "net A");
    assert_eq!(err("net C").to_string(), "net: A or B");
    assert_eq!(err("net").term, "net");
}

#[test]
fn sn_takes_a_number_or_an_inclusive_range() {
    assert_eq!(parse("sn 5").unwrap().sn, Some((5, 5)));
    assert_eq!(parse("sn 0..255").unwrap().sn, Some((0, 255)));
    assert_eq!(norm("sn 5"), "sn 5");
    assert_eq!(norm("sn 3..7"), "sn 3..7");
    for s in ["sn 256", "sn x", "sn 7..3", "sn 1..", "sn"] {
        assert_eq!(err(s).term, "sn", "{s}");
    }
}

#[test]
fn t_takes_a_time_or_a_range() {
    assert_eq!(parse("t 10ms").unwrap().t, Some(Time::At(10_000_000)));
    assert_eq!(
        parse("t 10..20ms").unwrap().t,
        Some(Time::Range(10_000_000, 20_000_000))
    );
    assert_eq!(err("t").to_string(), "t: a time like 10ms or 10..20ms");
    assert_eq!(err("t 10xs").term, "t");
    assert_eq!(err("t 20..10ms").term, "t");
}

#[test]
fn len_takes_a_comparison_or_a_range() {
    assert_eq!(parse("len 100").unwrap().len, Some(Len::Eq(100)));
    assert_eq!(parse("len >100").unwrap().len, Some(Len::Gt(100)));
    assert_eq!(parse("len <100").unwrap().len, Some(Len::Lt(100)));
    assert_eq!(parse("len >=100").unwrap().len, Some(Len::Ge(100)));
    assert_eq!(parse("len <=100").unwrap().len, Some(Len::Le(100)));
    assert_eq!(parse("len 60..120").unwrap().len, Some(Len::Range(60, 120)));
    for s in ["len", "len x", "len >", "len 120..60", "len =5", "len >-1"] {
        assert_eq!(err(s).term, "len", "{s}");
    }
}

#[test]
fn a_comparison_may_stand_apart_from_its_number() {
    assert_eq!(parse("len > 100").unwrap(), parse("len >100").unwrap());
    assert_eq!(parse("len <= 64").unwrap(), parse("len <=64").unwrap());
    assert_eq!(norm("len  >   100"), "len >100");
}

#[test]
fn warn_takes_no_key_or_frame_warning_keys() {
    assert_eq!(parse("warn").unwrap().warn, Some(Vec::new()));
    assert_eq!(
        parse("warn late").unwrap().warn,
        Some(vec![WarningKind::Late])
    );
    assert_eq!(
        parse("warn copy_missing,missing").unwrap().warn,
        Some(vec![WarningKind::Missing, WarningKind::CopyMissing])
    );
    let all = "warn late,unmatched,missing,copy_missing,copy_skew,unparsed,\
               incomplete_message,other,host_frame,network_from_interface,networks_mixed";
    assert_eq!(norm(all), all);
    assert_eq!(norm("WARN Late"), "warn late");
}

#[test]
fn bare_warn_leaves_the_next_term_alone() {
    let q = parse("warn vl 17").unwrap();
    assert_eq!(q.warn, Some(Vec::new()));
    assert_eq!(q.vl, Some(vec![17]));
    let q = parse("warn arp").unwrap();
    assert_eq!(q.warn, Some(Vec::new()));
    assert_eq!(q.traffic, vec![Traffic::Arp]);
}

#[test]
fn warn_other_is_the_warning_key() {
    // `other` and `unparsed` are both warning keys and traffic words: after `warn` they are keys
    let q = parse("warn other").unwrap();
    assert_eq!(q.warn, Some(vec![WarningKind::Other]));
    assert_eq!(q.traffic, Vec::new());
    let q = parse("other warn").unwrap();
    assert_eq!(q.warn, Some(Vec::new()));
    assert_eq!(q.traffic, vec![Traffic::Other]);
}

#[test]
fn a_run_wide_warning_key_is_an_error() {
    let e = err("warn no_table");
    assert_eq!(e.term, "warn");
    assert_eq!(
        e.to_string(),
        "warn: no frame carries no_table; frame warnings: late, unmatched, missing, \
         copy_missing, copy_skew, copy_sn_differs, sn_rejected, sn_restart, frame_short, \
         frame_long, source_mac, ip_checksum, ip_length, ip_destination, udp_ports, unparsed, \
         incomplete_message, other, host_frame, network_from_interface, networks_mixed"
    );
    assert!(
        err("warn late,drops")
            .hint
            .contains("no frame carries drops")
    );
    for key in ["drops_unknown", "copy_skew_unchecked"] {
        let want = format!("no frame carries {key};");
        assert!(err(&format!("warn {key}")).hint.contains(&want), "{key}");
    }
    let e = err("warn latex");
    assert_eq!(e.term, "warn");
    assert!(e.hint.contains("frame warnings: late, unmatched"), "{e}");
    assert!(e.hint.contains("sn_rejected, sn_restart"), "{e}");
    let q = parse("warn sn_restart,sn_rejected").unwrap();
    assert_eq!(
        q.warn,
        Some(vec![
            WarningKind::SnRejected { psn: 0 },
            WarningKind::SnRestart
        ])
    );
}

#[test]
fn traffic_words_form_one_or_group() {
    let q = parse("vlframes arp").unwrap();
    assert_eq!(q.traffic, vec![Traffic::Arp, Traffic::VlFrames]);
    let q = parse("arp icmp tcp udp tftp other unparsed vlframes host").unwrap();
    assert_eq!(q.traffic.len(), 9);
    assert_eq!(
        norm("host TFTP arp"),
        "arp tftp host",
        "listed in the grammar's order"
    );
    assert_eq!(err("arp arp").to_string(), "arp: given twice");
}

#[test]
fn a_repeated_keyword_is_an_error() {
    assert_eq!(err("vl 17 vl 18").to_string(), "vl: given twice");
    assert_eq!(err("net A net B").to_string(), "net: given twice");
    assert_eq!(err("t 1ms T 2ms").to_string(), "t: given twice");
    assert_eq!(err("warn warn").to_string(), "warn: given twice");
    assert_eq!(err("len 1 len 2").term, "len");
    assert_eq!(err("sn 1 sn 2").term, "sn");
}

#[test]
fn an_unknown_word_lists_the_words() {
    let e = err("vl 17 foo");
    assert_eq!(e.term, "foo");
    assert_eq!(
        e.to_string(),
        "foo: unknown word; words: vl, net, sn, t, len, warn, arp, icmp, tcp, udp, tftp, other, \
         unparsed, vlframes, host"
    );
    assert_eq!(err("17").term, "17");
}

#[test]
fn display_normalises_case_spaces_and_order() {
    assert_eq!(norm("VL 17"), "vl 17");
    assert_eq!(norm("  vl   17  "), "vl 17");
    assert_eq!(
        norm("host warn late t 1ms len <60 sn 4 net b vl 17"),
        "vl 17 net B sn 4 t 1ms len <60 warn late host"
    );
    for s in ["vl 17 net A", "t 10ms..20ms", "len 60..120 arp", "warn"] {
        assert_eq!(norm(s), s);
        assert_eq!(norm(&norm(s)), norm(s), "the text parses back to itself");
    }
}

#[test]
fn bare_warn_with_a_traffic_word_that_is_a_key_parses_back() {
    for s in ["other warn", "unparsed warn late", "warn tcp unparsed"] {
        let q = parse(s).unwrap();
        assert_eq!(parse(&q.to_string()).unwrap(), q, "`{s}` prints as `{q}`");
    }
    assert_eq!(
        norm("warn other"),
        "warn other",
        "`other` after `warn` stays its key"
    );
    assert_eq!(norm("warn unparsed"), "warn unparsed");
}

#[test]
fn display_writes_times_in_ms() {
    assert_eq!(norm("t 250us"), "t 0.25ms");
    assert_eq!(norm("t 10.25ms"), "t 10.25ms");
    assert_eq!(norm("t 1s"), "t 1000ms");
    assert_eq!(norm("t 1ns"), "t 0.000001ms");
    assert_eq!(norm("t -5..5ms"), "t \u{2212}5ms..5ms");
    assert_eq!(norm(&norm("t -5..5ms")), "t \u{2212}5ms..5ms");
}

#[test]
fn parse_time_reads_the_units() {
    assert_eq!(parse_time("10ns"), Ok(10));
    assert_eq!(parse_time("250us"), Ok(250_000));
    assert_eq!(parse_time("10ms"), Ok(10_000_000));
    assert_eq!(parse_time("2s"), Ok(2_000_000_000));
}

#[test]
fn parse_time_takes_a_bare_number_as_ms() {
    assert_eq!(parse_time("10"), Ok(10_000_000));
    assert_eq!(parse_time("0"), Ok(0));
}

#[test]
fn parse_time_takes_fractions_and_negatives() {
    assert_eq!(parse_time("10.25ms"), Ok(10_250_000));
    assert_eq!(parse_time("1.5us"), Ok(1_500));
    assert_eq!(parse_time("0.000001s"), Ok(1_000));
    assert_eq!(
        parse_time("1.5ns"),
        Ok(2),
        "below a ns rounds half away from zero"
    );
    assert_eq!(parse_time("-1.5ns"), Ok(-2));
    assert_eq!(parse_time("-5ms"), Ok(-5_000_000));
    assert_eq!(parse_time("\u{2212}0.25"), Ok(-250_000));
    assert_eq!(parse_time("1.25s"), Ok(1_250_000_000));
}

#[test]
fn parse_time_errors_name_the_value() {
    for s in [
        "", "ms", "x", "1.ms", ".5ms", "1e3", "+5ms", "5 ms", "5mss", "--5",
    ] {
        let e = parse_time(s).unwrap_err();
        assert!(e.contains(&format!("`{s}`")), "{s}: {e}");
    }
    let e = parse_time("10000000000s").unwrap_err();
    assert!(e.contains("out of range"), "{e}");
}

#[test]
fn ranges_share_a_unit_written_at_the_end() {
    assert_eq!(
        parse("t 10..20ms").unwrap().t,
        Some(Time::Range(10_000_000, 20_000_000))
    );
    assert_eq!(
        parse("t 250..500us").unwrap().t,
        Some(Time::Range(250_000, 500_000))
    );
    assert_eq!(
        parse("t 10..20").unwrap().t,
        Some(Time::Range(10_000_000, 20_000_000))
    );
}

#[test]
fn each_end_of_a_range_may_carry_its_unit() {
    assert_eq!(
        parse("t 10us..2ms").unwrap().t,
        Some(Time::Range(10_000, 2_000_000))
    );
    assert_eq!(
        parse("t 1.5ms..2").unwrap().t,
        Some(Time::Range(1_500_000, 2_000_000)),
        "a bare end is ms"
    );
}

#[test]
fn a_range_may_have_negative_ends() {
    assert_eq!(
        parse("t -5..5ms").unwrap().t,
        Some(Time::Range(-5_000_000, 5_000_000))
    );
    assert_eq!(
        parse("t \u{2212}10..\u{2212}5us").unwrap().t,
        Some(Time::Range(-10_000, -5_000))
    );
}

#[test]
fn add_terms_adds_vl_and_net() {
    let mut q = parse("warn").unwrap();
    q.add_terms(Some(17), Some(Net::B)).unwrap();
    assert_eq!(q.to_string(), "vl 17 net B warn");
    let mut q = Query::default();
    q.add_terms(None, None).unwrap();
    assert_eq!(q, Query::default());
}

#[test]
fn add_terms_conflicts_with_the_same_keyword() {
    let mut q = parse("vl 17").unwrap();
    assert_eq!(
        q.add_terms(Some(18), None).unwrap_err().to_string(),
        "vl: given twice"
    );
    let mut q = parse("net A").unwrap();
    assert_eq!(
        q.add_terms(None, Some(Net::A)).unwrap_err().to_string(),
        "net: given twice"
    );
    let mut q = parse("vl 17").unwrap();
    q.add_terms(None, Some(Net::A)).unwrap();
    assert_eq!(q.to_string(), "vl 17 net A");
}

#[test]
fn warn_keys_are_the_kinds_that_name_a_target() {
    let mut listed: Vec<&str> = FRAME_WARNINGS.iter().map(|k| k.key()).collect();
    let mut named: Vec<&str> = WarningKind::ALL
        .iter()
        .filter(|k| k.names_target())
        .map(|k| k.key())
        .collect();
    listed.sort_unstable();
    named.sort_unstable();
    assert_eq!(listed, named);
}

#[test]
fn vl_frames_is_the_query_vlframes() {
    assert_eq!(Query::vl_frames(), parse("vlframes").unwrap());
}
