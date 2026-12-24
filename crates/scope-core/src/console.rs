// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! Console log of an `es_tx_run` board run: the values the viewer takes from its summary, on the
//! summary decoder of this crate.
//!
//! Values come from the summary, the `es_tx_run:` lines from the first `run` line to the first
//! `done` line (lines before or after it are not read): the `run` line and the first `net` line of
//! each network within it. A line is of a kind as the decoder reads it, whatever separates the
//! kind from the colon. Values of 1 to 8 hex digits are accepted, a malformed value is skipped and
//! the rest of its line kept. Lb and `late_max` are
//! signed 32-bit tick counts, converted with the timer rate of the `run` line. Blanks at the end
//! of a line (Unicode white space) are ignored.

use crate::summary::{self, SummaryLine, s32, ticks_to_ns};

/// Lb and `late_max` of one network, ns; `None` when unknown.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct NetLimits {
    /// Lb, ns.
    pub lb_ns: Option<i64>,
    /// `late_max`, ns.
    pub late_max_ns: Option<i64>,
}

/// Values read from a console log.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Console {
    /// Timer ticks per ms (`run tpm`); `None` when absent or 0.
    pub tpm: Option<u32>,
    /// Link speed, Mb/s (`run speed`).
    pub speed_mbps: Option<u32>,
    /// Expected periods (`run periods`).
    pub periods: Option<u32>,
    /// Network A (`net net=0`).
    pub a: NetLimits,
    /// Network B (`net net=1`).
    pub b: NetLimits,
    /// No `run` line or `tpm` 0: Lb and `late_max` are unknown (the run gets a `ConsoleUnusable`
    /// warning).
    pub unusable: bool,
}

/// Parses a console log.
#[must_use]
pub fn parse(text: &str) -> Console {
    // The viewer has always ignored blanks at a line's end, Unicode ones too; the decoder splits
    // at ASCII blanks only, so they are trimmed before it.
    let trimmed: Vec<&str> = text.lines().map(str::trim_end).collect();
    let trimmed = trimmed.join("\n");
    let lines = summary::decode(trimmed.as_bytes());
    let run = lines.iter().find(|l| l.kind == summary::RUN);
    let mut nets: [Option<&SummaryLine<'_>>; 2] = [None, None];
    for line in lines.iter().filter(|l| l.kind == summary::NET) {
        let slot = match line.get("net") {
            Some(0) => &mut nets[0],
            Some(1) => &mut nets[1],
            _ => continue,
        };
        if slot.is_none() {
            *slot = Some(line);
        }
    }

    let mut c = Console::default();
    let Some(run) = run else {
        c.unusable = true;
        return c;
    };
    c.speed_mbps = run.get("speed");
    c.periods = run.get("periods");
    c.tpm = run.get("tpm").filter(|&t| t != 0);
    let Some(tpm) = c.tpm else {
        c.unusable = true;
        return c;
    };
    let ns = |line: &SummaryLine<'_>, key| line.get(key).and_then(|v| ticks_to_ns(s32(v), tpm));
    for (limits, line) in [&mut c.a, &mut c.b].into_iter().zip(nets) {
        if let Some(line) = line {
            limits.lb_ns = ns(line, "lb");
            limits.late_max_ns = ns(line, "late_max");
        }
    }
    c
}

#[cfg(test)]
mod tests {
    use super::*;

    const TX100: &str = include_str!("../../../tests/data/tx_100.console.log");

    const RUN: &str = "es_tx_run: run tpm=0x00000bb8 speed=0x00000064 periods=0x00000028";
    const NET_A: &str = "es_tx_run: net net=0x00000000 late_max=0x0000001d lb=0x00000249";
    const NET_B: &str = "es_tx_run: net net=0x00000001 late_max=0x00000000 lb=0x00000072";

    #[test]
    fn console_tx100_values() {
        let c = parse(TX100);
        assert_eq!(c.tpm, Some(3000));
        assert_eq!(c.speed_mbps, Some(100));
        assert_eq!(c.periods, Some(40));
        assert_eq!(c.a.lb_ns, Some(195_000));
        assert_eq!(c.a.late_max_ns, Some(9_666));
        assert_eq!(c.b.lb_ns, Some(38_000));
        assert_eq!(c.b.late_max_ns, Some(0));
        assert!(!c.unusable);
    }

    #[test]
    fn console_crlf_lines() {
        let text = format!("{RUN}\r\n{NET_A}\r\n");
        let c = parse(&text);
        assert_eq!(c.tpm, Some(3000));
        assert_eq!(c.a.lb_ns, Some(195_000));
    }

    #[test]
    fn console_without_run_is_unusable() {
        let c = parse(&format!("{NET_A}\n{NET_B}\n"));
        assert!(c.unusable);
        assert_eq!(c.tpm, None);
        assert_eq!(c.a, NetLimits::default());
        assert_eq!(c.b, NetLimits::default());
    }

    #[test]
    fn console_empty_is_unusable() {
        let c = parse("");
        assert!(c.unusable);
        assert_eq!(
            c,
            Console {
                unusable: true,
                ..Console::default()
            }
        );
    }

    #[test]
    fn console_tpm_zero_is_unusable_no_panic() {
        let text =
            format!("es_tx_run: run tpm=0x00000000 speed=0x00000064 periods=0x00000028\n{NET_A}\n");
        let c = parse(&text);
        assert!(c.unusable);
        assert_eq!(c.tpm, None);
        assert_eq!(c.a, NetLimits::default());
        // Values that need no division are still read.
        assert_eq!(c.speed_mbps, Some(100));
        assert_eq!(c.periods, Some(40));
    }

    #[test]
    fn console_negative_late_max() {
        let text = format!("{RUN}\nes_tx_run: net net=0x00000000 late_max=0xffffffe3 lb=0x249\n");
        let c = parse(&text);
        assert_eq!(s32(0xffff_ffe3), -29);
        assert_eq!(c.a.late_max_ns, Some(-9_666));
        assert_eq!(c.a.lb_ns, Some(195_000));
    }

    #[test]
    fn console_short_hex_values_accepted() {
        let c = parse("es_tx_run: run tpm=0xbb8 speed=0x64 periods=0x28\n");
        assert_eq!(
            (c.tpm, c.speed_mbps, c.periods),
            (Some(3000), Some(100), Some(40))
        );
    }

    #[test]
    fn console_malformed_value_skipped() {
        let text = "es_tx_run: run tpm=0x00000bb8 speed=0xzz periods=0x000000028\n\
                    es_tx_run: net net=0x00000000 late_max=29 lb=0x00000249\n";
        let c = parse(text);
        assert_eq!(c.tpm, Some(3000));
        assert_eq!(c.speed_mbps, None, "non-hex value");
        assert_eq!(c.periods, None, "9 hex digits");
        assert_eq!(c.a.late_max_ns, None, "no 0x");
        assert_eq!(c.a.lb_ns, Some(195_000));
        assert!(!c.unusable);
    }

    #[test]
    fn console_other_lines_ignored() {
        let text = format!(
            "board-run: run tpm=0x00000001\nxx es_tx_run: run tpm=0x00000002\n{RUN}\n\
             es_tx_run: net net=0x00000002 lb=0x00000001\n{NET_B}\n"
        );
        let c = parse(&text);
        assert_eq!(c.tpm, Some(3000));
        assert_eq!(c.a, NetLimits::default());
        assert_eq!(c.b.lb_ns, Some(38_000));
    }

    #[test]
    fn console_first_line_of_a_kind_wins() {
        let text = format!(
            "{RUN}\nes_tx_run: run tpm=0x00000001\n{NET_A}\n\
             es_tx_run: net net=0x00000000 late_max=0x0 lb=0x0\n"
        );
        let c = parse(&text);
        assert_eq!(c.tpm, Some(3000));
        assert_eq!(c.a.lb_ns, Some(195_000));
    }

    #[test]
    fn console_net_lines_outside_the_summary_not_read() {
        let text = format!("{NET_A}\n{RUN}\nes_tx_run: done\n{NET_B}\n");
        let c = parse(&text);
        assert_eq!(c.tpm, Some(3000));
        assert!(!c.unusable);
        assert_eq!(c.a, NetLimits::default(), "before the run line");
        assert_eq!(c.b, NetLimits::default(), "after the done line");
    }

    #[test]
    fn console_broken_run_line_first_is_unusable() {
        let c = parse(&format!("es_tx_run: run broken\n{RUN}\n{NET_A}\n"));
        assert!(c.unusable);
        assert_eq!(c.tpm, None);
        assert_eq!(c.a, NetLimits::default());
    }

    #[test]
    fn console_trailing_unicode_whitespace_is_trimmed() {
        for blank in [
            "\u{a0}", "\u{b}", "\u{85}", "\u{2028}", "\u{3000}", " \t", "\r\r",
        ] {
            let text = format!("{RUN}{blank}\n{NET_A}{blank}\nes_tx_run: run{blank}\n");
            let c = parse(&text);
            assert_eq!(c.periods, Some(40), "{blank:?}");
            assert_eq!(c.a.lb_ns, Some(195_000), "{blank:?}");
            let c = parse(&format!("es_tx_run: run{blank}\n{RUN}\n"));
            assert!(c.unusable, "a bare run line first, {blank:?}");
        }
    }

    #[test]
    fn console_non_ascii_whitespace_within_a_line_spoils_its_word() {
        let c = parse("es_tx_run: run tpm=0x00000bb8\u{a0} speed=0x00000064\n");
        assert_eq!((c.tpm, c.speed_mbps), (None, Some(100)));
        assert!(c.unusable);
    }

    #[test]
    fn console_any_separator_after_the_colon_is_read_as_the_decoder_reads_it() {
        // The decoder's rule: the kind is the first word after `es_tx_run:`.
        for gap in ["\t", "", "  ", "\u{a0}", "\u{b}"] {
            let c = parse(&format!("es_tx_run:{gap}run tpm=0x00000bb8\n"));
            assert_eq!(c.tpm, Some(3000), "{gap:?}");
            assert!(!c.unusable, "{gap:?}");
        }
    }

    #[test]
    fn console_a_word_that_begins_with_run_is_no_run_line() {
        // The decoder's rule: the kind word runs to white space, so `run-x` is no kind.
        let c = parse(&format!(
            "es_tx_run: run-x tpm=0x0000000a\n{RUN}\n{NET_A}\n"
        ));
        assert_eq!(c.tpm, Some(3000));
        assert_eq!(c.a.lb_ns, Some(195_000));
    }

    #[test]
    fn console_a_parenthesis_before_run_is_no_run_line() {
        // The decoder's rule: a printable byte that is no word byte before the kind word.
        let c = parse(&format!("es_tx_run: (run 3 of 5)\n{RUN}\n{NET_A}\n"));
        assert_eq!(c.tpm, Some(3000));
        assert_eq!(c.a.lb_ns, Some(195_000));
        assert!(!c.unusable);
    }

    #[test]
    fn console_leading_blank_hides_a_line() {
        let c = parse(&format!(" {RUN}\n\t{NET_A}\n"));
        assert!(c.unusable);
        let c = parse(&format!("{RUN}\n {NET_A}\n"));
        assert_eq!(c.a, NetLimits::default());
    }

    #[test]
    fn console_blanks_between_words_and_empty_lines() {
        let text = "\n\nes_tx_run: \t run \x0c tpm=0x00000bb8\t\tspeed=0x00000064\n\n\
                    es_tx_run:   net  net=0x00000000 lb=0x00000249\r\n\r\n";
        let c = parse(text);
        assert_eq!((c.tpm, c.speed_mbps), (Some(3000), Some(100)));
        assert_eq!(c.a.lb_ns, Some(195_000));
    }

    #[test]
    fn console_hex_digits_of_either_case_and_only_a_lower_case_prefix() {
        let c = parse("es_tx_run: run tpm=0x00000BB8 speed=0X64 periods=0x0000002a\n");
        assert_eq!(
            (c.tpm, c.speed_mbps, c.periods),
            (Some(3000), None, Some(42))
        );
    }

    #[test]
    fn console_last_line_without_line_end() {
        let c = parse(&format!("{RUN}\n{NET_A}\r"));
        assert_eq!(c.a.lb_ns, Some(195_000));
        let c = parse(&format!("{RUN}\n{NET_A}"));
        assert_eq!(c.a.lb_ns, Some(195_000));
    }

    #[test]
    fn console_net_line_without_net_key_ignored() {
        let c = parse(&format!("{RUN}\nes_tx_run: net lb=0x00000249\n"));
        assert_eq!(c.a, NetLimits::default());
        assert_eq!(c.b, NetLimits::default());
    }
}
