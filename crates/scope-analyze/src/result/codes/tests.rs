// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The codes of the program against the dictionary, both ways: every column the program has.

use std::collections::BTreeMap;

use super::{Code, Facts, VERSION};

/// The dictionary the program is of.
const DICTIONARY: &str = include_str!("../../../dictionary/reasons.tsv");

/// The columns the program has, by their names in the dictionary, in the order of [`cells`].
const COLUMNS: [&str; 9] = [
    "code",
    "state",
    "kind",
    "requirement",
    "place",
    "values",
    "when",
    "group",
    "lines",
];

/// The name of a word of the program in the dictionary: `FitsNone` is `fits-none`.
fn word(name: &impl std::fmt::Debug) -> String {
    let mut out = String::new();
    for c in format!("{name:?}").chars() {
        if c.is_ascii_uppercase() && !out.is_empty() {
            out.push('-');
        }
        out.push(c.to_ascii_lowercase());
    }
    out
}

/// `words` joined by commas, or `otherwise` without one.
fn joined(words: impl Iterator<Item = String>, otherwise: &str) -> String {
    let words: Vec<String> = words.collect();
    if words.is_empty() {
        otherwise.to_owned()
    } else {
        words.join(",")
    }
}

/// The cells of `facts` as the dictionary writes them, in the order of [`COLUMNS`].
fn cells(facts: &Facts) -> [String; 9] {
    let values = facts.values.iter();
    [
        facts.text.to_owned(),
        "live".to_owned(),
        word(&facts.kind),
        format!("TOR-TXCAP-{:03}", facts.uid),
        word(&facts.place),
        joined(
            values.map(|(key, form)| format!("{key}:{}", word(form))),
            "none",
        ),
        joined(facts.when.iter().map(word), "always"),
        facts
            .group
            .map_or("none".to_owned(), |g| g.number.to_string()),
        facts.group.map_or("none".to_owned(), |g| word(&g.lines)),
    ]
}

/// Where `dictionary` and the program differ, one line each.
fn differences(dictionary: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut lines = dictionary.lines();
    let head = format!("softes664-reasons/1 version={VERSION}");
    if lines.next() != Some(&head) {
        out.push("version".to_owned());
    }
    let names: Vec<&str> = lines.next().unwrap().split('\t').collect();
    let at = COLUMNS.map(|name| names.iter().position(|n| *n == name).unwrap());
    let (withdrawn, mut theirs): (Vec<_>, Vec<_>) = lines
        .map(|line| line.split('\t').collect())
        .map(|cells: Vec<&str>| at.map(|i| cells[i]).to_vec())
        .partition(|cells| cells[1] == "withdrawn");
    // The dictionary goes by classes, the program by the bytes of the texts.
    theirs.sort_unstable();
    let ours: Vec<[String; 9]> = Code::ALL.iter().map(|c| cells(c.facts())).collect();
    for cells in withdrawn {
        if ours.iter().any(|our| our[0] == cells[0]) {
            out.push(format!("{} is withdrawn", cells[0]));
        }
    }
    if theirs.len() != ours.len() {
        out.push(format!("{} codes, not {}", ours.len(), theirs.len()));
    }
    for (their, our) in theirs.iter().zip(&ours) {
        let code = &our[0];
        for ((name, their), our) in COLUMNS.iter().zip(their).zip(our) {
            if their != our {
                out.push(format!("{code}: {name} {our}, not {their}"));
            }
        }
    }
    out
}

#[test]
fn tor_txcap_141_157_the_codes_are_those_of_the_dictionary() {
    assert_eq!(differences(DICTIONARY), Vec::<String>::new());
}

#[test]
fn a_change_of_any_column_of_any_kind_of_code_is_a_difference() {
    let lines: Vec<&str> = DICTIONARY.lines().collect();
    let names: Vec<&str> = lines[1].split('\t').collect();
    let changed = |row: usize, column: usize| {
        let mut cells: Vec<String> = lines[row].split('\t').map(str::to_owned).collect();
        cells[column].push('x');
        let mut out: Vec<String> = lines.iter().map(|l| (*l).to_owned()).collect();
        out[row] = cells.join("\t");
        out.join("\n")
    };
    for name in COLUMNS {
        let column = names.iter().position(|n| *n == name).unwrap();
        for row in [2, 100, lines.len() - 1] {
            assert_eq!(
                differences(&changed(row, column)).len(),
                1,
                "{name}, line {row}"
            );
        }
    }
    assert_eq!(differences(&changed(0, 0)), ["version"]);
}

#[test]
fn a_code_more_or_less_is_a_difference() {
    let lines: Vec<&str> = DICTIONARY.lines().collect();
    let last = lines.len() - 1;
    let less = differences(&lines[..last].join("\n"));
    let ours = Code::ALL.len();
    assert_eq!(less[0], format!("{ours} codes, not {}", ours - 1));
    let more = [&lines[..], &["ZZZ-001\tlive"]].concat();
    let more = more.join("\n") + &"\t".repeat(9);
    assert_eq!(
        differences(&more),
        [format!("{ours} codes, not {}", ours + 1)]
    );
}

/// The row of a withdrawn code stays in the dictionary, and no run gives it.
#[test]
fn tor_txcap_141_a_withdrawn_code_is_no_code_of_the_program() {
    let is_withdrawn = |line: &&str| line.split('\t').nth(1) == Some("withdrawn");
    let codes = DICTIONARY.lines().filter(is_withdrawn);
    let codes: Vec<&str> = codes.map(|line| line.split('\t').next().unwrap()).collect();
    assert_eq!(codes, ["TIME-002", "TIME-003"]);
    for code in codes {
        assert!(Code::ALL.iter().all(|c| c.facts().text != code), "{code}");
    }
    let last = DICTIONARY.replace("UDP-007\tlive", "UDP-007\twithdrawn");
    let found = differences(&last);
    let ours = Code::ALL.len();
    let count = format!("{ours} codes, not {}", ours - 1);
    assert_eq!(found, ["UDP-007 is withdrawn", &count]);
}

/// The order of the codes is that of their texts, and each has the name of its text.
#[test]
fn tor_txcap_141_the_order_of_the_codes_is_the_byte_order_of_their_texts() {
    let texts: Vec<&str> = Code::ALL.iter().map(|c| c.facts().text).collect();
    assert!(texts.is_sorted_by(|a, b| a.as_bytes() < b.as_bytes()));
    assert!(Code::ALL.is_sorted_by(|a, b| a < b));
    for code in Code::ALL {
        let name = code.facts().text.replace('-', "").to_lowercase();
        assert_eq!(format!("{code:?}").to_lowercase(), name);
    }
}

/// The codes of one group have the same detail lines, and only such codes have one that can end a
/// run without a defect of a file.
#[test]
fn tor_txcap_158_the_codes_of_a_group_have_the_same_lines() {
    let mut lines = BTreeMap::new();
    for group in Code::ALL.iter().filter_map(|c| c.facts().group) {
        assert_eq!(
            *lines.entry(group.number).or_insert(group.lines),
            group.lines
        );
    }
    assert_eq!(
        lines.into_keys().collect::<Vec<_>>(),
        [10, 20, 30, 40, 50, 60]
    );
}
