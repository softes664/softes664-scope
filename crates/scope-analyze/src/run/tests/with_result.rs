// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! Captures changed at random, each run with a result file and without one (TOR-TXCAP-134, 143).

use std::collections::BTreeSet;

use super::changed::changed;
use super::codes::{detail, setup_of};
use super::result::ran;
use crate::result::file::tests::Faults;

/// The words at the place `word` of `lines`, those of the requirements.
fn uids<'a>(lines: impl Iterator<Item = &'a String>, word: usize) -> BTreeSet<&'a str> {
    lines.filter_map(|l| l.split(' ').nth(word)).collect()
}

/// The code and the place of the reason `line`, without its values.
fn place(line: &str) -> Vec<&str> {
    let words = line.split(' ').enumerate();
    let of_place = words.filter(|(i, word)| *i == 2 || (*i > 3 && !word.contains('=')));
    of_place.map(|(_, word)| word).collect()
}

/// The requirements that rest on the entries of a pause. Of 035 and 077 some conditions do not.
const ON_THE_PAUSES: [&str; 7] = [
    "TOR-TXCAP-035",
    "TOR-TXCAP-036",
    "TOR-TXCAP-037",
    "TOR-TXCAP-038",
    "TOR-TXCAP-043",
    "TOR-TXCAP-077",
    "TOR-TXCAP-101",
];

/// The output and the status are those without the file, whose form [`detail`] checks. In a run
/// that fails the requirements with a failure line and those with a reason of a failure are the
/// same, but the blocked ones, and
/// - 094 and 095: they fail only when no placement fits, whose reason is one of 050;
/// - 091, whose reasons are of 152 or 153, or of 151 or of two frames at an entry (149) where a
///   placement is told;
/// - where a placement is told, 149 and 151 themselves;
/// - when no placement fits and the capture has a pause, those that rest on the entries of it.
///
/// Where none is told the place of the schedule has one reason (150), or none. No code comes twice
/// at a place.
#[test]
fn tor_txcap_134_143_156_changed_captures_end_as_without_a_file_and_have_their_reasons() {
    let (mut failed, mut refused, mut without_a_reason) = (0, 0, 0);
    let (mut told, mut untold, mut told_for_091) = (0, 0, 0);
    for seed in 1..=200 {
        let (t, recs, marks) = changed(seed);
        let setup = setup_of(&t, &recs, &marks);
        let (lines, status) = setup.run();
        let ran = ran(&setup, Faults::default());
        let output = lines.join("\n") + "\n";
        assert_eq!((ran.output, ran.status), (output, status), "seed {seed}");
        let detail = detail(&setup);
        let reasons = || detail.iter().filter(|l| l.starts_with("reason "));
        let places: BTreeSet<Vec<&str>> = reasons().map(|l| place(l)).collect();
        assert_eq!(places.len(), reasons().count(), "seed {seed}");
        match status {
            0 => assert_eq!(reasons().count(), 0, "seed {seed}"),
            1 => {
                let own = |l: &&String| l.starts_with("FAIL ") && !l.contains(" not judged: ");
                let has_pause = lines.iter().any(|l| l.starts_with("value pause "));
                let mut lines = uids(lines.iter().filter(own), 1);
                for of_the_spread in ["TOR-TXCAP-094", "TOR-TXCAP-095"] {
                    if lines.remove(of_the_spread) {
                        lines.insert("TOR-TXCAP-050");
                    }
                }
                let failures = reasons().filter(|l| l.starts_with("reason failure "));
                let mut failures = uids(failures, 3);
                let too_close = failures.remove("TOR-TXCAP-152") | failures.remove("TOR-TXCAP-153");
                let is_told = detail[0] != "placement fits=yes" && detail[1].starts_with("part ");
                let out = failures.remove("TOR-TXCAP-149") | failures.remove("TOR-TXCAP-151");
                assert!(is_told || !out, "seed {seed}");
                told += u32::from(is_told);
                let is_untold = detail[1].starts_with("unplaced ");
                untold += u32::from(is_untold);
                let of_150 = reasons().filter(|l| l.contains(" TOR-TXCAP-150 ")).count();
                // Without one the frames too close are all that does not fit.
                assert!(
                    of_150 == usize::from(is_untold) || (is_untold && too_close && of_150 == 0),
                    "seed {seed}: {of_150}"
                );
                let names = |code: &str| detail.iter().any(|l| l.contains(code));
                let named = [" TIME-014 ", " TIME-015 ", " TIME-017 "].map(names);
                if lines.remove("TOR-TXCAP-091") {
                    assert!(too_close || named.contains(&true), "seed {seed}");
                    told_for_091 += u32::from(!too_close);
                } else {
                    assert!(!too_close, "seed {seed}");
                }
                if has_pause && detail[0] == "placement fits=no" {
                    let before = lines.len();
                    let rests = |uid: &str| ON_THE_PAUSES.contains(&uid);
                    lines.retain(|uid| !rests(uid) || failures.contains(uid));
                    without_a_reason += u32::from(lines.len() < before);
                    let not_sure = ["TOR-TXCAP-035", "TOR-TXCAP-077"];
                    let rest = failures.iter().filter(|uid| rests(uid));
                    assert!(
                        rest.clone().all(|uid| not_sure.contains(uid)),
                        "seed {seed}"
                    );
                }
                assert_eq!(failures, lines, "seed {seed}");
                failed += 1;
            }
            _ => {
                assert!(reasons().count() > 0, "seed {seed}: {lines:?}");
                refused += 1;
            }
        }
    }
    assert!(failed > 100 && refused > 15, "{failed} {refused}");
    assert!(without_a_reason > 20, "{without_a_reason}");
    assert!(told > 20 && untold > 20, "{told} {untold}");
    assert!(told_for_091 > 5, "{told_for_091}");
}
