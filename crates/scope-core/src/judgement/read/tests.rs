// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
use super::*;
use crate::frame::Net;
use crate::judgement::PlacedFrame;

const SUM: &str = "9d07000000000000000000000000000000000000000000000000000000000041";

/// `lines` as a file whose first lines name a run on network A, `$` standing for a sum.
fn one(lines: &str) -> String {
    let head = "softes664-result/1 reasons=1
sha256 table $
sha256 capture $
tool 0.4.0
option net=A
input table /bench/t.bin
input capture /bench/a.pcapng
value skipped=2
";
    format!("{head}{lines}").replace('$', SUM)
}

/// The same of a comparison.
fn both(lines: &str) -> String {
    let head = "softes664-result/1 reasons=1
sha256 table $
sha256 capture-a $
sha256 capture-b $
tool 0.4.0
input table t.bin
input capture-a a.pcapng
input capture-b b.pcapng
";
    format!("{head}{lines}").replace('$', SUM)
}

fn failed() -> String {
    one("FAIL TOR-TXCAP-033 frame 214 12.000000001 text
placement fits=yes
part frames=3 openings=1
section frames=3 rate_ppb=1204.38 spread_ns=41250
frame 3 0 5 1870
frame 214 0 6 0
frame 380 1 0 -7
unplaced 400
reason failure IPV4-005 TOR-TXCAP-033 frame 214 found=64 expected=1
reason failure IPV4-006 TOR-TXCAP-033 frame 214 found=6
reason failure SEQ-001 TOR-TXCAP-040 frame 380 found=17 expected=16 before=371
FAIL
")
}

fn compared() -> String {
    both(
        "pair 12 9 -1840 6215
excused A 418
unjudged A 5
unjudged B 2
reason failure DUAL-007 TOR-TXCAP-124 frame A 77 copy=74 low=612004 high=620110
reason failure DUAL-002 TOR-TXCAP-121 frame A 90 number=33
reason failure DUAL-002 TOR-TXCAP-121 frame B 12 number=3
FAIL
",
    )
}

fn open() -> String {
    one("placement fits=yes
part frames=1 openings=1
section frames=1 rate_ppb=-0.05 spread_ns=0
frame 3 0 5 0
reason not-judged TIME-011 TOR-TXCAP-109 frame 517 before=516 step=15960210 least=15941688
ERROR a step hides a frame
")
}

fn unusable() -> String {
    one("reason input-error FILE-001 TOR-TXCAP-011 file capture\nERROR cannot read\n")
}

const PASSED: &str = "placement fits=yes
part frames=0 openings=1
section frames=0 rate_ppb=none spread_ns=none
PASS
";

fn judged(text: &str) -> Result<Judgement, ReadError> {
    read(text.as_bytes(), Dictionary::embedded())
}

#[test]
fn a_failed_run_with_its_reasons() {
    let j = judged(&failed()).unwrap();
    assert_eq!((j.form, j.dictionary_version), (1, 1));
    assert_eq!((j.run, j.net), (RunKind::OneCapture, Some(Net::A)));
    assert_eq!(
        (j.tool.as_deref(), &j.verdict),
        (Some("0.4.0"), &Verdict::Fail)
    );
    let mut sum = [0; 32];
    (sum[0], sum[1], sum[31]) = (0x9d, 0x07, 0x41);
    assert_eq!(
        j.sums,
        [(Role::Table, Some(sum)), (Role::Capture, Some(sum))]
    );
    let reasons = j.reasons.unwrap();
    assert_eq!(reasons.of_frame(None, 214), 0..2);
    assert_eq!(reasons.of_frame(None, 380), 2..3);
    assert!(reasons.of_frame(None, 215).is_empty());
    let first = &reasons.list()[0];
    assert_eq!(first.kind, Kind::Failure);
    assert_eq!(reasons.code(first), "IPV4-005");
    assert_eq!(reasons.requirement(first), "TOR-TXCAP-033");
    let values: Vec<_> = reasons.values(first).collect();
    assert_eq!(values, [("found", "64"), ("expected", "1")]);
    assert_eq!(reasons.value(&reasons.list()[2], "before"), Some("371"));
}

#[test]
fn a_comparison_names_the_network_of_a_frame() {
    let j = judged(&compared()).unwrap();
    assert_eq!((j.run, j.net), (RunKind::Comparison, None));
    let roles: Vec<Role> = j.sums.iter().map(|(role, _)| *role).collect();
    assert_eq!(roles, [Role::Table, Role::CaptureA, Role::CaptureB]);
    let reasons = j.reasons.unwrap();
    assert_eq!(reasons.of_frame(Some(Net::A), 90), 1..2);
    assert_eq!(reasons.of_frame(Some(Net::B), 12), 2..3);
    assert!(reasons.of_frame(Some(Net::B), 90).is_empty());
    let passed = judged(&both("pair 1 1 0 0\nPASS\n")).unwrap();
    assert_eq!(passed.reasons.unwrap().list(), []);
}

#[test]
fn runs_without_a_verdict_and_a_passed_one() {
    let j = judged(&open()).unwrap();
    assert_eq!(j.verdict, Verdict::Error("a step hides a frame".to_owned()));
    assert_eq!(j.reasons.unwrap().list()[0].kind, Kind::NotJudged);
    let j = judged(&unusable().replacen(&format!("capture {SUM}"), "capture none", 1)).unwrap();
    assert_eq!(j.sums[1], (Role::Capture, None));
    assert_eq!(j.placement, None);
    let reasons = j.reasons.unwrap();
    let reason = &reasons.list()[0];
    assert_eq!(
        (reason.kind, reason.place),
        (Kind::InputError, Place::File(Role::Capture))
    );
    let j = judged(&one(PASSED)).unwrap();
    assert_eq!(
        (j.verdict, j.reasons.unwrap().list().len()),
        (Verdict::Pass, 0)
    );
}

/// A `frame` line.
fn at(record: u32, period: u32, entry: u32, delay_ns: Option<i64>) -> PlacedFrame {
    PlacedFrame {
        record,
        period,
        entry,
        delay_ns,
    }
}

#[test]
fn the_places_of_a_placement_that_fits_are_kept() {
    let j = judged(&failed()).unwrap();
    let placement = Placement {
        fits: Fits::Yes,
        openings: Some(1),
        frames: vec![
            at(3, 0, 5, Some(1870)),
            at(214, 0, 6, Some(0)),
            at(380, 1, 0, Some(-7)),
        ],
        unplaced: vec![400],
    };
    assert_eq!((j.placement, j.pairs), (Some(placement), vec![]));
    // of several that fit no delay is known
    let several = one("placement fits=several
part frames=1 openings=2
section frames=1 rate_ppb=none spread_ns=none
frame 1 0 4 none
unplaced 2
unplaced 5
reason not-judged TIME-008 TOR-TXCAP-110 run frames=2 least=9
ERROR why
");
    let placement = Placement {
        fits: Fits::Several,
        openings: Some(2),
        frames: vec![at(1, 0, 4, None)],
        unplaced: vec![2, 5],
    };
    assert_eq!(judged(&several).unwrap().placement, Some(placement));
}

#[test]
fn the_places_told_although_none_fits_are_kept() {
    for (word, fits) in [("no", Fits::No), ("none", Fits::NotTaken)] {
        let placement = Placement {
            fits,
            openings: Some(1),
            frames: vec![at(3, 0, 5, Some(1870)), at(5, 0, 6, Some(-3_000_120))],
            unplaced: vec![],
        };
        assert_eq!(judged(&told(word, 3)).unwrap().placement, Some(placement));
        let text = one(&format!(
            "placement fits={word}
unplaced 3
unplaced 4
reason failure TIME-002 TOR-TXCAP-050 run
FAIL
"
        ));
        let placement = Placement {
            fits,
            openings: None,
            frames: vec![],
            unplaced: vec![3, 4],
        };
        assert_eq!(judged(&text).unwrap().placement, Some(placement));
        // a place needs a part
        refused(&text, "unplaced 3", "frame 3 0 5 1870", "frame 3");
    }
}

#[test]
fn the_pairs_of_a_comparison_are_kept() {
    let text = compared().replacen("excused A", "pair 14 10 3 3\nexcused A", 1);
    let j = judged(&text).unwrap();
    let pair = |a, b, low_ns, high_ns| Pair {
        a,
        b,
        low_ns,
        high_ns,
    };
    assert_eq!(j.pairs, [pair(12, 9, -1840, 6215), pair(14, 10, 3, 3)]);
    assert_eq!(j.placement, None);
}

#[test]
fn a_run_reason_has_no_values() {
    let text = one("placement fits=no
unplaced 3
reason failure TIME-002 TOR-TXCAP-050 run
FAIL
");
    let reasons = judged(&text).unwrap().reasons.unwrap();
    let reason = &reasons.list()[0];
    assert_eq!(reason.place, Place::Run);
    assert_eq!(reasons.requirement(reason), "TOR-TXCAP-050");
    assert_eq!(reasons.values(reason).count(), 0);
}

#[test]
fn a_path_stands_as_it_was_given() {
    let text = one(PASSED).replacen("/bench/a.pcapng", "/my  runs/a b.pcapng ", 1);
    assert!(judged(&text).is_ok());
}

#[test]
fn every_line_of_the_form_is_known() {
    let text = one("placement fits=several
part frames=1 openings=2
section frames=1 rate_ppb=none spread_ns=none
frame 1 0 0 none
part frames=3 openings=1
section frames=1 rate_ppb=0.00 spread_ns=3
section frames=1 rate_ppb=-12.50 spread_ns=0
frame 4 0 5 -1
frame 5 7 5 1
stray 6
lost 2 7 6 3 12.000001
lost 2 8 6 3 12.000000001
lost 2 9 6 3 none
unplaced 9
reason failure MSG-007 TOR-TXCAP-043 frame 4 first=4 frames=1 size=-4
reason failure NEW-001 TOR-TXCAP-900 entry 2 7 6 vl=0x0011 due=none
reason failure NEW-001 TOR-TXCAP-900 entry 2 7 7 vl=0x0011 due=none
reason failure NEW-002 TOR-TXCAP-900 vl 0x0020
reason failure NEW-002 TOR-TXCAP-900 vl 0x0011
reason failure NEW-003 TOR-TXCAP-900 vl 0x0011
reason not-judged TIME-008 TOR-TXCAP-110 run frames=2 least=9
FAIL
")
    .replacen("reasons=1", "reasons=2", 1);
    let j = judged(&text).unwrap();
    assert_eq!(j.dictionary_version, 2);
    // the periods of two parts do not go together
    assert_eq!(j.placement, None);
    let reasons = j.reasons.unwrap();
    let new = &reasons.list()[1];
    assert_eq!(reasons.code(new), "NEW-001");
    assert_eq!(reasons.value(new, "due"), Some("none"));
    let place = Place::Entry {
        part: 2,
        period: 7,
        entry: 6,
    };
    assert_eq!(new.place, place);
    // an unknown code of a known class, in a file of this version
    let known = failed().replacen("IPV4-006", "IPV4-999", 1);
    let reasons = judged(&known).unwrap().reasons.unwrap();
    assert_eq!(reasons.code(&reasons.list()[1]), "IPV4-999");
}

#[test]
fn of_a_higher_form_only_the_frame_is_read() {
    let higher = |text: String| {
        let text = text.replacen("result/1", "result/2", 1);
        judged(&text.replacen("placement ", "arrangement ", 1)).unwrap()
    };
    let j = higher(failed());
    assert_eq!((j.form, j.net, j.tool.clone()), (2, Some(Net::A), None));
    assert_eq!((j.verdict, j.reasons), (Verdict::Fail, None));
    assert_eq!(j.placement, None);
    let without = failed().replacen("option net=A", "option network A", 1);
    assert_eq!(higher(without).net, None);
    let twice = failed().replacen("option net=A", "option net=A\noption net=B", 1);
    assert_eq!(higher(twice).net, None);
    let j = higher(compared());
    assert_eq!((j.run, j.net), (RunKind::Comparison, None));
    assert_eq!(j.pairs, []);
    // its first lines keep their form
    let wrong = failed().replacen("result/1", "result/2", 1);
    let wrong = wrong.replacen("sha256 table", "sum table", 1);
    assert_eq!(judged(&wrong), Err(ReadError::Line(2)));
}

/// The number of the line of `text` that begins with `start`.
fn line_of(text: &str, start: &str) -> usize {
    1 + text.lines().position(|l| l.starts_with(start)).unwrap()
}

/// `text` with `from` replaced is refused for the line that begins with `start`.
fn refused(text: &str, from: &str, to: &str, start: &str) {
    assert!(text.contains(from), "{from}");
    let changed = text.replacen(from, to, 1);
    let line = line_of(&changed, start);
    assert_eq!(
        judged(&changed),
        Err(ReadError::Line(line)),
        "{from} -> {to}"
    );
}

#[test]
fn a_text_answer_of_another_form_is_refused() {
    let good = failed();
    refused(&good, "sha256 table ", "sha256 tables ", "sha256 tables");
    refused(&good, "sha256 table ", "sha256 capture ", "sha256 capture");
    refused(&good, "table 9d", "table 9D", "sha256 table");
    refused(&good, "table 9d", "table 9", "sha256 table");
    refused(&good, "tool 0", "tools 0", "tools");
    // the first line that is none of the text answer
    refused(&good, "option net=A\n", "", "placement");
    refused(&good, "option net=A", "option net=C", "option");
    refused(
        &good,
        "input table",
        "option net=B\ninput table",
        "option net=B",
    );
    refused(&good, "value skipped", "values skipped", "values");
    refused(&good, "value skipped=2", "FAIL", "FAIL");
    refused(&good, "value skipped=2", "value\tskipped", "value");
    refused(&good, "value skipped=2", "value skipped=2\r", "value");
    refused(&good, "unplaced 400", "value late=1", "value late");
    refused(
        &compared(),
        "tool 0.4.0\n",
        "tool 0.4.0\noption net=A\n",
        "option",
    );
    let mut bytes = good.into_bytes();
    let at = bytes.windows(7).position(|w| w == b"/bench/").unwrap();
    bytes[at] = 0xff;
    let wrong = read(&bytes, Dictionary::embedded());
    assert_eq!(wrong, Err(ReadError::Line(6)));
}

#[test]
fn a_detail_line_of_another_form_is_refused() {
    let good = failed();
    refused(
        &good,
        "placement fits=yes",
        "placement fits=maybe",
        "placement",
    );
    refused(
        &good,
        "placement fits=yes",
        "placement  fits=yes",
        "placement",
    );
    refused(&good, "frame 3 0 5 1870", "frame 03 0 5 1870", "frame 03");
    refused(&good, "frame 3 0 5 1870", "frame 0 0 5 1870", "frame 0");
    refused(&good, "frame 3 0 5 1870", "frame 3 0 5 +1", "frame 3 ");
    refused(&good, "frame 3 0 5 1870", "frame 3 0 5 -0", "frame 3 ");
    refused(&good, "frame 3 0 5 1870", "frame 3 0 5 1 ", "frame 3 ");
    refused(&good, "frame 3 0 5 1870", "frame 3 0 5", "frame 3 ");
    refused(&good, "ppb=1204.38", "ppb=1204.3", "section");
    refused(&good, "ppb=1204.38", "ppb=-0.00", "section");
    refused(&good, "unplaced 400", "lost 1 2 3 4 12.5", "lost");
    refused(&good, "unplaced 400", "extra 400", "extra");
    refused(&good, "unplaced 400", "pair 1 1 0 0", "pair");
    refused(&compared(), "excused A", "excused C", "excused C");
    refused(&compared(), "excused A 418", "unplaced 418", "unplaced");
}

#[test]
fn detail_lines_have_their_places() {
    let good = failed();
    refused(&good, "placement fits=yes\n", "", "part");
    refused(
        &good,
        "unplaced 400",
        "placement fits=no",
        "placement fits=no",
    );
    refused(&good, "part frames=3 openings=1\n", "", "section");
    refused(&good, "part frames=3 ", "part frames=2 ", "frame 380");
    let section = "section frames=3 rate_ppb=1204.38 spread_ns=41250\n";
    refused(&good, section, "", "frame 3 ");
    // one frame too few shows at the end alone
    let last = good.lines().count();
    let few = good.replacen("part frames=3 ", "part frames=4 ", 1);
    assert_eq!(judged(&few), Err(ReadError::Line(last)));
    let unplaced = "unplaced 400\n";
    let late = good
        .replacen(unplaced, "", 1)
        .replacen("\nFAIL\n", "\nunplaced 400\nFAIL\n", 1);
    assert_eq!(judged(&late), Err(ReadError::Line(last - 1)));
    let bare = one("PASS\n");
    assert_eq!(judged(&bare), Err(ReadError::Line(bare.lines().count())));
    let no_part = one("placement fits=yes\nPASS\n");
    assert_eq!(
        judged(&no_part),
        Err(ReadError::Line(no_part.lines().count()))
    );
}

#[test]
fn a_part_is_whole_before_what_follows_it() {
    // a second part while the first one still lacks a frame
    let parts = one("placement fits=yes
part frames=2 openings=1
section frames=2 rate_ppb=none spread_ns=none
frame 1 0 0 0
part frames=1 openings=1
section frames=1 rate_ppb=none spread_ns=none
frame 2 0 0 0
PASS
");
    let second = 1 + parts
        .lines()
        .position(|l| l == "part frames=1 openings=1")
        .unwrap();
    assert_eq!(judged(&parts), Err(ReadError::Line(second)));
    // a placement that fits is followed by its part
    refused(
        &failed(),
        "placement fits=yes\n",
        "placement fits=yes\nunplaced 399\n",
        "unplaced 399",
    );
}

/// A placement that is told although none fits, `fits` its word; the `frames` of its part and section.
fn told(fits: &str, frames: u32) -> String {
    one(&format!(
        "placement fits={fits}
part frames={frames} openings=1
section frames={frames} rate_ppb=1204.38 spread_ns=41250
frame 3 0 5 1870
stray 4
frame 5 0 6 -3000120
lost 1 0 7 36 12.000000001
reason failure NEW-001 TOR-9 frame 5 delay=-3000120
FAIL
"
    ))
}

#[test]
fn a_stray_frame_counts_for_its_part() {
    for fits in ["no", "none"] {
        let good = told(fits, 3);
        let reasons = judged(&good).unwrap().reasons.unwrap();
        assert_eq!(reasons.of_frame(None, 5), 0..1);
        // one line too few shows at the end alone
        let last = Err(ReadError::Line(good.lines().count()));
        assert_eq!(judged(&told(fits, 4)), last);
        let without = good.replacen("stray 4\n", "", 1);
        let end = Err(ReadError::Line(without.lines().count()));
        assert_eq!(judged(&without), end);
        // one line too many, a `frame` and a `stray`
        refused(&good, "part frames=3", "part frames=2", "frame 5");
        refused(&good, "lost 1", "stray 6\nlost 1", "stray 6");
        // the last line of the part is a `stray`
        let ends = good.replacen("lost 1", "stray 6\nlost 1", 1);
        let ends = ends.replacen("part frames=3", "part frames=4", 1);
        assert!(judged(&ends).is_ok());
        refused(&ends, "part frames=4", "part frames=3", "stray 6");
        let few = ends.replacen("part frames=4", "part frames=5", 1);
        let end = Err(ReadError::Line(few.lines().count()));
        assert_eq!(judged(&few), end);
    }
}

#[test]
fn a_run_tells_its_placement_before_its_reasons() {
    let text = one("reason failure NEW-001 TOR-9 run\nFAIL\n");
    let line = line_of(&text, "reason ");
    assert_eq!(judged(&text), Err(ReadError::Line(line)));
}

#[test]
fn a_reason_of_another_form_is_refused() {
    let good = failed();
    let ttl = "reason failure IPV4-005";
    let wrong = |from: &str, to: &str| refused(&good, from, to, "reason ");
    wrong("reason failure IPV4-005", "reason fault IPV4-005");
    wrong("reason failure IPV4-005", "reason not-judged IPV4-005");
    wrong("IPV4-005 TOR-TXCAP-033", "IPV4-005 TOR-TXCAP-034");
    wrong("033 frame 214 found=64", "033 vl 0x0011 found=64");
    wrong("033 frame 214 found=64", "033 frame A 214 found=64");
    wrong("033 frame 214 found=64", "033 frame 214 found=0x40");
    wrong("found=64 expected=1", "expected=1 found=64");
    wrong("found=64 expected=1", "found=64");
    wrong("found=64 expected=1", "found=64 expected=1 more=1");
    wrong("found=64 expected=1", "found=64 expected=1 ");
    wrong("IPV4-005", "ipv4-005");
    wrong("IPV4-005", "NEW-01");
    wrong(
        "IPV4-005 TOR-TXCAP-033 frame 214 found=64",
        "NEW-001 TOR-TXCAP-033 frame 214 found",
    );
    refused(&compared(), "124 frame A 77", "124 frame 77", "reason");
    refused(&unusable(), "file capture", "file capture-a", "reason");
    assert!(good.contains(ttl));
}

#[test]
fn reasons_stand_in_their_order() {
    let good = failed();
    refused(
        &good,
        "IPV4-006 TOR-TXCAP-033 frame 214",
        "IPV4-006 TOR-TXCAP-033 frame 213",
        "reason failure IPV4-006",
    );
    // the same code twice at one place
    refused(
        &good,
        "IPV4-005 TOR-TXCAP-033 frame 214 found=64 expected=1",
        "IPV4-006 TOR-TXCAP-033 frame 214 found=7",
        "reason failure IPV4-006 TOR-TXCAP-033 frame 214 found=6",
    );
    refused(
        &compared(),
        "frame B 12",
        "frame A 12",
        "reason failure DUAL-002 TOR-TXCAP-121 frame A 12",
    );
    let vls = |third: &str| {
        one(&format!(
            "placement fits=none
reason failure NEW-001 TOR-9 vl 0x0020
reason failure NEW-001 TOR-9 vl 0x0011
reason failure NEW-002 TOR-9 vl {third}
FAIL
"
        ))
    };
    assert!(judged(&vls("0x0011")).is_ok());
    let back = vls("0x0020");
    let line = line_of(&back, "reason failure NEW-002");
    assert_eq!(judged(&back), Err(ReadError::Line(line)));
}

#[test]
fn a_verdict_and_its_reasons_belong_together() {
    let good = failed();
    refused(&good, "\nFAIL\n", "\nPASS\n", "reason ");
    refused(&good, "\nFAIL\n", "\nERROR why\n", "reason ");
    refused(&open(), "ERROR a step hides a frame", "PASS", "reason ");
    let last = |text: &str| Err(ReadError::Line(text.lines().count()));
    let unproven = open().replacen("ERROR a step hides a frame", "FAIL", 1);
    assert_eq!(judged(&unproven), last(&unproven));
    let bare = one(PASSED).replacen("\nPASS", "\nERROR why", 1);
    assert_eq!(judged(&bare), last(&bare));
    // a defect of a file is all there is to tell
    refused(
        &unusable(),
        "reason ",
        "placement fits=none\nreason ",
        "reason ",
    );
    let more = "\nreason not-judged TIME-004 TOR-TXCAP-050 run\nERROR";
    let two = unusable().replacen("\nERROR", more, 1);
    assert!(matches!(judged(&two), Err(ReadError::Line(_))));
    let failed_file = unusable().replacen("ERROR cannot read", "FAIL", 1);
    assert_eq!(
        judged(&failed_file),
        Err(ReadError::Line(line_of(&failed_file, "reason")))
    );
}

#[test]
fn the_cause_of_an_error_is_plain_text() {
    let text = unusable().replacen("ERROR cannot read", "ERROR cannot\tread", 1);
    let last = text.lines().count();
    assert_eq!(judged(&text), Err(ReadError::Line(last)));
}

#[test]
fn a_piece_of_a_file_is_no_result() {
    for text in [failed(), compared(), open(), unusable(), one(PASSED)] {
        let first = text.find('\n').unwrap() + 1;
        for end in 0..text.len() {
            let expected = if end < first {
                ReadError::NotAResult
            } else {
                ReadError::Cut
            };
            assert_eq!(judged(&text[..end]), Err(expected), "{end} bytes");
        }
    }
}

#[test]
fn what_does_not_begin_as_a_result_is_none() {
    let text = failed();
    for first in [
        "softes664-result/0 reasons=1",
        "softes664-result/01 reasons=1",
        "softes664-result/1 reasons=0",
        "softes664-result/1",
        "softes664-result/1 reasons=1 ",
        "a pcap",
    ] {
        let other = text.replacen("softes664-result/1 reasons=1", first, 1);
        assert_eq!(judged(&other), Err(ReadError::NotAResult), "{first}");
    }
}
