// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! `--result` on the command line of either kind of run.

use super::*;

/// The command line of a comparison without a defect.
const PAIR: [&str; 6] = ["--table", "t", "--capture-a", "a", "--capture-b", "b"];

/// `line` with `words` put before the pair of index `at`, or after the last.
fn put(line: &[&str; 6], at: usize, words: &[&str]) -> Vec<OsString> {
    let (before, after) = line.split_at(2 * at);
    os(&[before, words, after].concat())
}

#[test]
fn tor_txcap_115_134_the_option_is_taken_once_anywhere_in_both_kinds_of_run() {
    for (line, run) in [
        (GOOD, Run::One(Options { net: Net::A })),
        (PAIR, Run::Comparison),
    ] {
        assert_eq!(parse(&os(&line)).result_file(), None);
        let without = shown(&os(&line));
        for at in 0..=3 {
            // Its value is the next word, whatever it holds.
            for path in ["r.txt", "--table", "--result", "unreadable r", "", "-"] {
                let args = put(&line, at, &["--result", path]);
                let parsed = parse(&args);
                assert_eq!(parsed.check(), Ok(run), "{args:?}");
                assert_eq!(parsed.result_file(), Some(OsStr::new(path)));
                assert_eq!(shown(&args), without, "{args:?}");
            }
        }
    }
}

#[test]
fn tor_txcap_011_113_134_the_defects_of_the_option_are_its_own() {
    for line in [GOOD, PAIR] {
        for at in 0..=3 {
            let twice = put(&line, at, &["--result", "r", "--result", "s"]);
            refused_for(&twice, Refusal::Twice(Opt::Result));
            for path in ["a\nb", "a\\b", "\u{7f}"] {
                let args = put(&line, at, &["--result", path]);
                refused_for(&args, Refusal::ResultPath);
            }
        }
        refused_for(&put(&line, 3, &["--result"]), Refusal::NoValue(Opt::Result));
    }
    assert_eq!(
        Refusal::ResultPath.to_string(),
        "option --result path not UTF-8 or with a backslash or a control character"
    );
    assert_eq!(
        Refusal::NoValue(Opt::Result).to_string(),
        "option --result without its value"
    );
}

/// A command line of the option alone names the options of a run, and not this one.
#[test]
fn tor_txcap_134_the_option_is_never_missing() {
    let r = refused(&os(&["--result", "r"]));
    assert_eq!(r, refused(&[]));
    assert_eq!(r.to_string(), "missing option --table --capture --net");
}

/// The line that refuses another word is the one of the command line without the option: the place
/// it names does not count the option and its value.
#[test]
fn tor_txcap_134_another_defect_is_named_as_without_the_option() {
    for line in [GOOD, PAIR] {
        for wrong in [&["--bogus"][..], &["x", "y"], &["--table", "u"], &["--net"]] {
            for wrong_at in 0..=3 {
                let words = put(&line, wrong_at, wrong);
                let want = refused(&words).to_string();
                for at in 0..=words.len() {
                    let mut args = words.clone();
                    args.splice(at..at, os(&["--result", "r"]));
                    let parsed = parse(&args);
                    // Between an option and its value the word is that value.
                    if parsed.result_file() != Some(OsStr::new("r")) {
                        continue;
                    }
                    assert_eq!(refused(&args).to_string(), want, "{args:?}");
                }
            }
        }
    }
}
