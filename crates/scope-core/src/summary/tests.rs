// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! Summary lines of `tx_100.console.log` and of hand-written logs: the span from the first `run`
//! line to the first `done` line, the words that are no field, the signed tick values.

use super::*;

const TX100: &[u8] = include_bytes!("../../../../tests/data/tx_100.console.log");

const RUN_LINE: &str = "es_tx_run: run tpm=0x00000bb8 speed=0x00000064 periods=0x00000028";
const NET_LINE: &str = "es_tx_run: net net=0x00000000 late_max=0x0000001d lb=0x00000249";
const DONE_LINE: &str = "es_tx_run: done";

/// The kinds of `lines`.
fn kinds(lines: &[SummaryLine<'_>]) -> Vec<&'static str> {
    lines.iter().map(|l| l.kind).collect()
}

/// Keys and values of the fields of `l`, in line order.
fn pairs<'a>(l: &SummaryLine<'a>) -> Vec<(&'a str, u32)> {
    l.fields.iter().map(|f| (f.key, f.value)).collect()
}

/// Asserts that a summary of `inside` between a `run` and a `done` line gives these two and between
/// them one line for each of `want`: its kind and fields.
fn assert_inside(inside: &[u8], want: &[(&str, &[(&str, u32)])]) {
    let text = [RUN_LINE.as_bytes(), inside, DONE_LINE.as_bytes()].join(&b'\n');
    let lines = decode(&text);
    let what = String::from_utf8_lossy(inside);
    let [first, between @ .., last] = lines.as_slice() else {
        panic!("{what:?}: {lines:?}");
    };
    assert_eq!((first.kind, last.kind), (RUN, DONE), "{what:?}");
    let got: Vec<_> = between.iter().map(|l| (l.kind, pairs(l))).collect();
    let want: Vec<_> = want.iter().map(|(k, f)| (*k, f.to_vec())).collect();
    assert_eq!(got, want, "{what:?}");
}

#[test]
fn tx100_summary_lines() {
    let lines = decode(TX100);
    assert_eq!(
        kinds(&lines),
        [
            "run", "net", "tx", "net", "tx", "vl", "vl", "vl", "sched", "port", "port", "port",
            "main", "done",
        ]
    );
    let run = &lines[0];
    assert_eq!(run.get("tpm"), Some(3000));
    assert_eq!(run.get("refused"), Some(1));
    assert_eq!(run.fields.len(), 6);
    assert_eq!(lines[3].get("net"), Some(1));
    assert_eq!(lines[3].get("lb"), Some(0x72));
    assert!(lines[13].fields.is_empty(), "{:?}", lines[13]);
}

#[test]
fn crlf_lines_lose_their_cr() {
    let text = format!("{RUN_LINE}\r\n{NET_LINE}\r\n{DONE_LINE}\r\n");
    let lines = decode(text.as_bytes());
    assert_eq!(kinds(&lines), ["run", "net", "done"]);
    assert_eq!(lines[1].get("lb"), Some(0x249));
}

#[test]
fn a_line_keeps_its_valid_fields_and_leaves_out_its_other_words() {
    let cases: [(&str, &[(&str, u32)]); 5] = [
        (
            "tpm=0x00000bb8 a=0x b=12 c=0x123456789 d=0xZZ =0x00000001 speed=0x00000064 \
             e=0x0000000g",
            &[("tpm", 3000), ("speed", 100)],
        ),
        ("broken", &[]),
        // Fewer than 8 digits, digits of either case.
        ("tpm=0xbb8 lb=0x24A", &[("tpm", 3000), ("lb", 0x24a)]),
        // A key twice is kept twice.
        ("lb=0x1 lb=bad lb=0x2", &[("lb", 1), ("lb", 2)]),
        // Separators other than one blank.
        (
            "  a=0x1  b=0x2\tc=0x3 \x0cd=0x4 \r",
            &[("a", 1), ("b", 2), ("c", 3), ("d", 4)],
        ),
    ];
    for (line, want) in cases {
        assert_inside(
            format!("es_tx_run: net {line}").as_bytes(),
            &[("net", want)],
        );
    }
}

#[test]
fn get_gives_the_first_field_of_a_key() {
    let lines = decode(b"es_tx_run: run lb=0x00000001 lb=0x00000002");
    assert_eq!(lines[0].get("lb"), Some(1));
    assert_eq!(lines[0].get("late_max"), None);
}

#[test]
fn a_broken_run_line_before_a_valid_one_begins_the_summary() {
    let text = format!("es_tx_run: run broken\n{RUN_LINE}\n{DONE_LINE}\n");
    let lines = decode(text.as_bytes());
    assert_eq!(kinds(&lines), ["run", "run", "done"]);
    assert!(lines[0].fields.is_empty(), "{:?}", lines[0]);
}

#[test]
fn every_kind_of_the_contract_is_a_summary_line() {
    let text: Vec<String> = KINDS.iter().map(|k| format!("{MARK} {k}")).collect();
    assert_eq!(kinds(&decode(text.join("\n").as_bytes())), KINDS);
}

#[test]
fn lines_before_the_run_line_and_after_the_done_line_are_outside() {
    let text = format!(
        "es_tx_run: net net=0x00000001\nes_tx_run: done\n{RUN_LINE}\n{DONE_LINE}\n{RUN_LINE}\n\
         {NET_LINE}\nplain text\n"
    );
    assert_eq!(kinds(&decode(text.as_bytes())), ["run", "done"]);
}

#[test]
fn a_summary_without_a_done_line_runs_to_the_end() {
    let text = format!("{RUN_LINE}\n{NET_LINE}\n");
    assert_eq!(kinds(&decode(text.as_bytes())), ["run", "net"]);
    assert_eq!(decode(b""), []);
}

#[test]
fn a_line_led_by_a_blank_is_no_summary_line() {
    let text = format!(" {RUN_LINE}\n {DONE_LINE}\n");
    assert_eq!(decode(text.as_bytes()), []);
}

#[test]
fn a_line_that_begins_with_the_mark_is_a_summary_line_whatever_follows_its_colon() {
    for gap in [
        "\t", "\x0c", "  ", "", " \t", "\t ", "\x0b", "\u{a0}", " \x0b", "\u{a0} ", "\x01", "\x7f",
        " \x00",
    ] {
        let line = format!("es_tx_run:{gap}gate_vl net=0x00000000 vl=0x00000001");
        assert_inside(line.as_bytes(), &[("gate_vl", &[("net", 0), ("vl", 1)])]);
        // The run line, which begins the summary, too.
        let text = format!("es_tx_run:{gap}run tpm=0x00000bb8\n{DONE_LINE}\n");
        assert_eq!(kinds(&decode(text.as_bytes())), ["run", "done"], "{gap:?}");
    }
}

#[test]
fn bytes_that_are_no_utf8_spoil_their_word_only() {
    assert_inside(
        b"es_tx_run: n\xffet net=0x00000000\n\
          es_tx_run: net net=0x00000001 lb=0x\xff0000001 \xff=0x00000001\n\
          es_tx_run:\xffgate_vl vl=0x00000001\n\
          plain \xff text",
        &[("net", &[("net", 1)]), ("gate_vl", &[("vl", 1)])],
    );
}

#[test]
fn a_line_of_the_mark_without_a_kind_is_ignored() {
    let lines = [
        "es_tx_run:",
        // Words of other kinds, whatever their spacing.
        "es_tx_run: started",
        "es_tx_run:\tstarted",
        "es_tx_run:window",
        "es_tx_run: link ms_ticks=0x00000001",
        "es_tx_run: fault switch link",
        // The kind word runs to white space, so these are no kinds.
        "es_tx_run: vl_1 vl=0x00000001",
        "es_tx_run: vlx vl=0x00000001",
        "es_tx_run: vl=0x00000001",
        "es_tx_run: run-x tpm=0x0000000a",
        "es_tx_run: run.",
        "es_tx_run:\tdone-ish",
        // A printable byte that is no word byte before the kind word.
        "es_tx_run: (run 3 of 5)",
        "es_tx_run:=run",
        "es_tx_run:=gate_vl net=0x00000000 vl=0x00000001",
        "es_tx_run:\t(net net=0x00000000",
        "es_tx_run:\u{a0}-vl vl=0x00000001",
        "es_tx_run:\x0b.tx net=0x00000000",
        "es_tx_run: -done",
    ]
    .join("\n");
    assert_inside(lines.as_bytes(), &[]);
    // Before the summary none of them begins it.
    let text = format!("{lines}\n{RUN_LINE}\n{DONE_LINE}\n");
    let summary = decode(text.as_bytes());
    assert_eq!(kinds(&summary), ["run", "done"]);
    assert_eq!(summary[0].get("tpm"), Some(3000));
}

#[test]
fn signed_tick_values() {
    assert_eq!(s32(0), 0);
    assert_eq!(s32(0xffff_ffe3), -29);
    assert_eq!(s32(0x7fff_ffff), i64::from(i32::MAX));
    assert_eq!(s32(0x8000_0000), i64::from(i32::MIN));
}

#[test]
fn ticks_to_ns_truncates_toward_zero_and_refuses_tpm_0() {
    assert_eq!(ticks_to_ns(0x249, 3000), Some(195_000));
    assert_eq!(ticks_to_ns(29, 3000), Some(9_666));
    assert_eq!(ticks_to_ns(-29, 3000), Some(-9_666));
    assert_eq!(ticks_to_ns(1, 0), None);
    assert_eq!(
        ticks_to_ns(s32(0x8000_0000), 1),
        Some(-2_147_483_648_000_000)
    );
    assert_eq!(ticks_to_ns(s32(0x7fff_ffff), u32::MAX), Some(499_999));
    assert_eq!(ticks_to_ns(i64::MAX, 1), None);
    // The product is formed in 128 bits: only a result beyond an i64 is refused.
    assert_eq!(
        ticks_to_ns(i64::MIN, u32::MAX),
        Some(-2_147_483_648_500_000)
    );
}

#[test]
fn ticks_to_ns_of_a_result_that_fits_does_not_overflow_at_the_largest_tpm() {
    // The ticks of 5112 ms at tpm 0xffffffff: their product with 10^6 is beyond an i64.
    let ticks = 5112 * i64::from(u32::MAX);
    assert_eq!(ticks_to_ns(ticks, u32::MAX), Some(5_112_000_000));
    assert_eq!(ticks_to_ns(-ticks, u32::MAX), Some(-5_112_000_000));
    assert_eq!(ticks_to_ns(i64::MAX, 1000), None);
    assert_eq!(ticks_to_ns(i64::MIN, 1), None);
}
