// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
use scope_file::results;

use super::*;

/// The chips of the capture `state` as opened.
fn opened(state: &str) -> Vec<Chip> {
    let dir = tempfile::tempdir().unwrap();
    let run = scope_file::open(&states::write(state, dir.path())).unwrap();
    chips(&results::find(&run), &Stages::default())
}

fn texts(chips: &[Chip]) -> Vec<(&str, Tone)> {
    chips.iter().map(|c| (c.text.as_str(), c.tone)).collect()
}

#[test]
fn verdicts_have_their_chips() {
    let of_pass = [
        ("Network A: PASS", Tone::Pass),
        ("Network B: PASS", Tone::Pass),
        ("A and B compared: PASS", Tone::Pass),
    ];
    let cannot = [
        ("Network A: file cannot be used", Tone::File),
        ("Network B: file cannot be used", Tone::File),
        ("A and B compared: file cannot be used", Tone::File),
    ];
    let newer = [
        ("Network A: FAIL, details not shown", Tone::Fault),
        ("Network B: PASS, details not shown", Tone::Pass),
        ("A and B compared: FAIL, details not shown", Tone::Fault),
    ];
    for (state, want) in [
        ("pass", &of_pass[..]),
        (
            "fail",
            &[
                // the check not made is not counted
                ("Network A: FAIL, 17 faults", Tone::Fault),
                ("Network B: PASS", Tone::Pass),
                ("A and B compared: FAIL, 2 faults", Tone::Fault),
            ],
        ),
        (
            "no-verdict",
            &[
                ("Network A: no verdict", Tone::NoVerdict),
                ("Network B: no verdict", Tone::NoVerdict),
            ],
        ),
        ("file-unusable", &cannot),
        ("newer-form", &newer),
    ] {
        assert_eq!(texts(&opened(state)), want, "{state}");
    }
}

/// Of a result of other files nothing is said, no more than of one that is not there.
#[test]
fn only_a_file_that_cannot_be_used_has_a_chip_beside_a_result() {
    let file = "tx-100-A.result.txt";
    let of_b = ("Network B: PASS", Tone::Pass);
    let hints = [
        None,
        None,
        Some(format!("{file}: is no regular file")),
        Some(format!("{file} holds the result of network B")),
        Some(format!(
            "{file}: form 2 does not tell this viewer which network was judged"
        )),
        Some(format!("{file} is no result file of the analyzer")),
        Some(format!(
            "{file} has no last line: it was not written to its end"
        )),
        Some(format!("{file}: line 6 is not of the form")),
    ];
    for (state, hint) in states::NOT_SHOWN.into_iter().zip(hints) {
        let chips = opened(&format!("{state}{}", states::BESIDE));
        let Some(hint) = hint else {
            assert_eq!(texts(&chips), [of_b], "{state}");
            continue;
        };
        let of_a = ("Network A: no result", Tone::Dim);
        assert_eq!(texts(&chips), [of_a, of_b], "{state}");
        assert_eq!(chips[0].hint, hint);
    }
}

#[test]
fn a_file_of_another_run_is_named_by_that_run() {
    let of_both = not_shown(&Outcome::AnotherRun(Slot::Ab), "f");
    assert_eq!(
        of_both.as_deref(),
        Some("f holds the result of the comparison")
    );
}

#[test]
fn the_hint_names_the_analyzer_the_file_and_the_cause() {
    let chips = opened("pass");
    assert_eq!(chips[0].hint, "scope-analyze 0.4.0, tx-100-A.result.txt");
    let chips = opened("no-verdict");
    let first = chips[0].hint.lines().next();
    let why = "ERROR no stretch of frames without a pause covers two periods";
    assert_eq!(first, Some(why));
    let chips = opened("file-unusable");
    let lines: Vec<_> = chips[2].hint.lines().take(2).collect();
    let what = "capture without its closing statistics block";
    assert_eq!(lines, [what, &format!("ERROR {what}")]);
    let chips = opened("newer-form");
    let want = "written by a newer analyzer (form 2); this viewer knows form 1\n\
                tx-100-A.result.txt";
    assert_eq!(chips[0].hint, want);
}
