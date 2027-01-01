// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The command line of the comparison: when it is one, its three options in any order, the options
//! that are none of its own, and what is kept of them for the identification lines.

use super::*;

/// The options of a comparison without a defect, each with its value.
const PAIRS: [[&str; 2]; 3] = [
    ["--table", "t.bin"],
    ["--capture-a", "a.pcapng"],
    ["--capture-b", "b.pcapng"],
];

/// The options of [`PAIRS`] and the roles of their files.
const OPTIONS: [(Opt, Role); 3] = [
    (Opt::Table, Role::Table),
    (Opt::CaptureA, Role::CaptureA),
    (Opt::CaptureB, Role::CaptureB),
];

/// The command line of [`PAIRS`] with `words` before the pair of index `at`, or after the last.
fn beside(at: usize, words: &[&str]) -> Vec<OsString> {
    let (before, after) = PAIRS.split_at(at);
    os(&[&before.concat()[..], words, &after.concat()[..]].concat())
}

/// The files of [`PAIRS`] in the order they are shown.
fn files() -> Vec<(Role, OsString)> {
    let shown = OPTIONS.iter().zip(PAIRS);
    shown.map(|((_, role), [_, p])| (*role, p.into())).collect()
}

#[test]
fn tor_txcap_115_the_three_options_are_taken_in_any_order() {
    for [i, j, k] in [
        [0, 1, 2],
        [0, 2, 1],
        [1, 0, 2],
        [1, 2, 0],
        [2, 0, 1],
        [2, 1, 0],
    ] {
        let args = os(&[PAIRS[i], PAIRS[j], PAIRS[k]].concat());
        assert_eq!(parse(&args).check(), Ok(Run::Comparison), "{args:?}");
        assert_eq!(shown(&args), (Vec::new(), files()), "{args:?}");
    }
}

#[test]
fn tor_txcap_115_each_option_left_out_is_named_missing_and_has_no_line() {
    for (at, (opt, _)) in OPTIONS.iter().enumerate() {
        let mut pairs = PAIRS.to_vec();
        let [word, _] = pairs.remove(at);
        let args = os(&pairs.concat());
        let r = refused(&args);
        assert_eq!((r.cause, &r.missing[..]), (None, &[*opt][..]));
        assert_eq!(r.to_string(), format!("missing option {word}"));
        let mut left = files();
        left.remove(at);
        assert_eq!(shown(&args), (Vec::new(), left));
    }
    // One option of the comparison alone makes it one.
    let r = refused(&os(&PAIRS[2]));
    assert_eq!(r.to_string(), "missing option --table --capture-a");
}

#[test]
fn tor_txcap_115_an_option_given_twice_is_refused_and_each_occurrence_kept() {
    for (i, (opt, role)) in OPTIONS.iter().enumerate() {
        for value in [PAIRS[i][1], "other"] {
            let args = beside(3, &[PAIRS[i][0], value]);
            refused_for(&args, Refusal::Twice(*opt));
            let mut want = files();
            want.insert(i + 1, (*role, value.into()));
            assert_eq!(shown(&args), (Vec::new(), want));
        }
    }
}

/// Verifies TOR-TXCAP-006, 115: an option of the run on one capture is refused wherever it stands,
/// whatever its value, and has its line.
#[test]
fn tor_txcap_115_an_option_of_the_run_on_one_capture_is_refused_and_shown() {
    for value in ["A", "C", "x.pcapng", "a\n", "unreadable x", "--capture-a"] {
        for at in 0..=3 {
            let args = beside(at, &["--net", value]);
            refused_for(&args, Refusal::NotInComparison(Opt::Net));
            assert_eq!(shown(&args), (vec![value.into()], files()), "{args:?}");
            let args = beside(at, &["--capture", value]);
            refused_for(&args, Refusal::NotInComparison(Opt::Capture));
            let mut want = files();
            want.insert(1, (Role::Capture, value.into()));
            assert_eq!(shown(&args), (Vec::new(), want), "{args:?}");
        }
    }
    // Each occurrence, before a missing option is named.
    let r = refused(&os(&["--net", "A", "--net", "B", "--capture-b", "b"]));
    assert_eq!(r.cause, Some(Refusal::NotInComparison(Opt::Net)));
    assert_eq!(r.missing, [Opt::Table, Opt::CaptureA]);
    let text = r.to_string();
    assert!(text.split(' ').any(|w| w == "--net"), "{text}");
}

/// Verifies TOR-TXCAP-011, 115: an option that is none of the comparison is a defect at its place
/// among the others.
#[test]
fn tor_txcap_115_the_first_defect_in_the_order_of_the_arguments_is_the_cause() {
    let of_one: [&[&str]; 2] = [&["--net", "A"], &["--capture", "x"]];
    let own: [(&[&str], Refusal); 3] = [
        (&["--bogus"], Refusal::Unknown { arg: 7 }),
        (&["--table", "u"], Refusal::Twice(Opt::Table)),
        (&["--capture-a", "\n"], Refusal::Twice(Opt::CaptureA)),
    ];
    for (words, opt) in of_one.iter().zip([Opt::Net, Opt::Capture]) {
        for (defect, cause) in &own {
            refused_for(&beside(3, &[*defect, *words].concat()), *cause);
            let foreign_first = beside(3, &[*words, *defect].concat());
            refused_for(&foreign_first, Refusal::NotInComparison(opt));
        }
    }
}

#[test]
fn tor_txcap_115_an_option_as_the_last_word_is_refused_and_has_no_line() {
    for (at, (opt, _)) in OPTIONS.iter().enumerate() {
        let mut pairs = PAIRS.to_vec();
        let [word, _] = pairs.remove(at);
        let args = os(&[&pairs.concat()[..], &[word]].concat());
        // The cause names the option, so it is not named as missing too.
        refused_for(&args, Refusal::NoValue(*opt));
        let mut left = files();
        left.remove(at);
        assert_eq!(shown(&args), (Vec::new(), left));
    }
    for (word, opt) in [("--net", Opt::Net), ("--capture", Opt::Capture)] {
        let args = beside(3, &[word]);
        refused_for(&args, Refusal::NotInComparison(opt));
        assert_eq!(shown(&args), (Vec::new(), files()));
    }
    // Without a value the option still makes a comparison.
    let r = refused(&os(&["--capture-a"]));
    assert_eq!(r.cause, Some(Refusal::NoValue(Opt::CaptureA)));
    assert_eq!(r.missing, [Opt::Table, Opt::CaptureB]);
}

#[test]
fn tor_txcap_115_any_other_word_is_an_unknown_option_and_the_next_one_is_read() {
    for word in ["--foo", "--version", "a.pcapng", ""] {
        for (at, arg) in [(0, 1), (1, 3), (3, 7)] {
            let args = beside(at, &[word]);
            refused_for(&args, Refusal::Unknown { arg });
            assert_eq!(shown(&args), (Vec::new(), files()), "{word:?}");
        }
    }
    // An unknown option has no value: the word after it is an option.
    let r = refused(&os(&["--foo", "--capture-a", "x"]));
    assert_eq!(r.missing, [Opt::Table, Opt::CaptureB]);
}

#[test]
fn tor_txcap_115_an_option_of_the_comparison_as_a_value_makes_no_comparison() {
    for path in ["--capture-a", "--capture-b"] {
        let args = with("--table", path);
        let taken = Ok(Run::One(Options { net: Net::A }));
        assert_eq!(parse(&args).check(), taken);
        assert_eq!(shown(&args).1[0], (Role::Table, path.into()));
    }
    // In a comparison a value may be the name of any option as well.
    let args = ["--capture-a", "--net", "--table", "--capture-b"];
    let args = os(&[&args[..], &["--capture-b", "--capture"]].concat());
    assert_eq!(parse(&args).check(), Ok(Run::Comparison));
}

#[test]
fn tor_txcap_113_a_path_of_either_capture_a_line_cannot_show_is_refused() {
    for (i, (_, role)) in OPTIONS.iter().enumerate() {
        for (path, cause) in [
            ("a\n", Refusal::Path(*role)),
            ("a\\", Refusal::Path(*role)),
            ("unreadable a", Refusal::PathUnreadable(*role)),
        ] {
            let mut args = os(&PAIRS.concat());
            args[2 * i + 1] = path.into();
            refused_for(&args, cause);
            assert_eq!(shown(&args).1[i], (*role, path.into()));
            let text = cause.to_string();
            assert!(text.split(' ').any(|w| w == PAIRS[i][0]), "{text}");
        }
    }
}
