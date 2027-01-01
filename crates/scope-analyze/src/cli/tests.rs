// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The command line: the three options in any order, each defect of an argument, the options named
//! as missing, and what is kept for the identification lines; those of the comparison in
//! `comparison.rs`.

use super::*;

mod comparison;
mod result;

/// The command line of a run without a defect.
const GOOD: [&str; 6] = ["--table", "t.bin", "--capture", "x.pcapng", "--net", "A"];

fn os(words: &[&str]) -> Vec<OsString> {
    words.iter().map(OsString::from).collect()
}

/// [`GOOD`] with the value of `opt` replaced by `value`.
fn with(opt: &str, value: &str) -> Vec<OsString> {
    let mut args = os(&GOOD);
    let at = GOOD.iter().position(|w| *w == opt).unwrap();
    args[at + 1] = value.into();
    args
}

/// [`GOOD`] with `opt` and its value left out.
fn without(opt: &str) -> Vec<&'static str> {
    let at = GOOD.iter().position(|w| *w == opt).unwrap();
    [&GOOD[..at], &GOOD[at + 2..]].concat()
}

/// [`GOOD`] with `words` before it.
fn led_by(words: &[&str]) -> Vec<OsString> {
    os(&[words, &GOOD[..]].concat())
}

/// [`GOOD`] with `words` after it.
fn followed_by(words: &[&str]) -> Vec<OsString> {
    os(&[&GOOD[..], words].concat())
}

/// The refusal of `args`.
fn refused(args: &[OsString]) -> Refused {
    match parse(args).check() {
        Ok(ok) => panic!("taken: {args:?} {ok:?}"),
        Err(r) => r,
    }
}

/// Asserts that `args` are refused for `cause` with no option missing.
fn refused_for(args: &[OsString], cause: Refusal) {
    let want = Refused {
        cause: Some(cause),
        missing: Vec::new(),
    };
    assert_eq!(refused(args), want, "{args:?}");
}

/// The `option` values and the files of `args`, as given.
fn shown(args: &[OsString]) -> (Vec<OsString>, Vec<(Role, OsString)>) {
    let parsed = parse(args);
    let options = parsed.options_given();
    assert!(options.iter().all(|(name, _)| *name == "net"));
    (
        options.iter().map(|(_, v)| (*v).to_owned()).collect(),
        parsed
            .files_given()
            .iter()
            .map(|(r, p)| (*r, (*p).to_owned()))
            .collect(),
    )
}

/// The files of [`GOOD`].
fn good_files() -> Vec<(Role, OsString)> {
    vec![
        (Role::Table, "t.bin".into()),
        (Role::Capture, "x.pcapng".into()),
    ]
}

#[test]
fn tor_txcap_002_013_the_three_options_are_taken_in_any_order() {
    let pairs: Vec<&[&str]> = GOOD.chunks(2).collect();
    for order in [
        [0, 1, 2],
        [0, 2, 1],
        [1, 0, 2],
        [1, 2, 0],
        [2, 0, 1],
        [2, 1, 0],
    ] {
        let args = os(&order.map(|i| pairs[i]).concat());
        assert_eq!(parse(&args).check(), Ok(Run::One(Options { net: Net::A })));
        assert_eq!(shown(&args), (vec!["A".into()], good_files()), "{args:?}");
    }
}

#[test]
fn tor_txcap_013_each_network_is_taken_and_shown() {
    for (word, net) in [("A", Net::A), ("B", Net::B)] {
        let args = with("--net", word);
        assert_eq!(parse(&args).check(), Ok(Run::One(Options { net })));
        assert_eq!(shown(&args), (vec![word.into()], good_files()));
    }
}

#[test]
fn tor_txcap_011_013_each_option_left_out_is_named_missing_and_has_no_line() {
    for (word, opt) in [
        ("--table", Opt::Table),
        ("--capture", Opt::Capture),
        ("--net", Opt::Net),
    ] {
        let args = os(&without(word));
        let r = refused(&args);
        let want = Refused {
            cause: None,
            missing: vec![opt],
        };
        assert_eq!(r, want);
        assert_eq!(r.to_string(), format!("missing option {word}"));
        let (nets, files) = shown(&args);
        assert_eq!(nets.is_empty(), opt == Opt::Net);
        let mut want = good_files();
        want.retain(|(role, _)| role.opt() != opt);
        assert_eq!(files, want);
    }
}

#[test]
fn tor_txcap_011_no_argument_at_all_names_every_option() {
    let r = refused(&[]);
    assert_eq!(r.cause, None);
    assert_eq!(r.to_string(), "missing option --table --capture --net");
    assert_eq!(shown(&[]), (Vec::new(), Vec::new()));
}

#[test]
fn tor_txcap_006_011_013_an_option_given_twice_is_refused_and_each_occurrence_kept() {
    // The same value or another, beside its first occurrence or away from it.
    for value in ["t.bin", "u.bin"] {
        let args = followed_by(&["--table", value]);
        refused_for(&args, Refusal::Twice(Opt::Table));
        let mut files = good_files();
        files.insert(1, (Role::Table, value.into()));
        assert_eq!(shown(&args), (vec!["A".into()], files));
    }
    let args = led_by(&["--capture", "y"]);
    refused_for(&args, Refusal::Twice(Opt::Capture));
    let mut files = good_files();
    files.insert(1, (Role::Capture, "y".into()));
    assert_eq!(shown(&args), (vec!["A".into()], files));
    let args = followed_by(&["--net", "A"]);
    refused_for(&args, Refusal::Twice(Opt::Net));
    assert_eq!(shown(&args), (vec!["A".into(), "A".into()], good_files()));
}

#[test]
fn tor_txcap_006_two_networks_are_shown_in_the_order_of_the_arguments() {
    for (first, second, cause) in [
        ("B", "A", Refusal::Twice(Opt::Net)),
        ("A", "B", Refusal::Twice(Opt::Net)),
        ("C", "B", Refusal::Net),
    ] {
        let mut args = led_by(&["--net", first]);
        args.pop();
        args.push(second.into());
        refused_for(&args, cause);
        assert_eq!(shown(&args).0, [first, second]);
    }
}

#[test]
fn tor_txcap_011_an_option_as_the_last_word_is_refused_and_has_no_line() {
    for (word, opt) in [
        ("--table", Opt::Table),
        ("--capture", Opt::Capture),
        ("--net", Opt::Net),
    ] {
        let mut args = without(word);
        args.push(word);
        let args = os(&args);
        // The cause names the option, so it is not named as missing too.
        refused_for(&args, Refusal::NoValue(opt));
        let (nets, files) = shown(&args);
        assert!(nets.iter().all(|_| opt != Opt::Net));
        assert!(files.iter().all(|(role, _)| role.opt() != opt));
        // Beside another defect it is: it has no line and the cause names something else.
        let r = refused(&[&os(&["x"]), &args[..]].concat());
        assert_eq!(r.cause, Some(Refusal::Unknown { arg: 1 }));
        assert_eq!(r.missing, [opt]);
        // After an occurrence with a value.
        refused_for(&followed_by(&[word]), Refusal::Twice(opt));
    }
}

#[test]
fn tor_txcap_013_a_network_other_than_a_or_b_is_refused_and_shown_as_given() {
    for value in [
        "a",
        "b",
        "",
        "A ",
        " A",
        "AB",
        "C",
        "--table",
        "A\n",
        "A\\",
        "\u{2028}",
        "unreadable A",
    ] {
        let args = with("--net", value);
        refused_for(&args, Refusal::Net);
        assert_eq!(
            shown(&args),
            (vec![value.into()], good_files()),
            "{value:?}"
        );
    }
}

#[test]
fn tor_txcap_002_011_every_other_word_is_an_unknown_option_and_the_next_one_is_read() {
    for word in [
        "--case",
        "--console",
        "--stamps",
        "--lb",
        "--cut-s",
        "--stamp-acc-us",
        "--timebase-ppm",
        "--mode",
        "--version",
        "--net=A",
        "--capture-c",
        "--capture-A",
        "--capture_a",
        "--Net",
        "-net",
        "net",
        "--",
        "x.pcapng",
        "",
        "--a\nb",
        "--a\\b",
        "unreadable --net",
    ] {
        // The options after it are still identified, wherever it stands.
        for (args, arg) in [(led_by(&[word]), 1), (followed_by(&[word]), 7)] {
            refused_for(&args, Refusal::Unknown { arg });
            assert_eq!(shown(&args), (vec!["A".into()], good_files()), "{word:?}");
        }
        // Its own value is a word of its own: the first of the two is the cause.
        refused_for(&led_by(&[word, "1"]), Refusal::Unknown { arg: 1 });
    }
}

#[test]
fn tor_txcap_002_the_word_after_an_option_is_its_value_whatever_it_holds() {
    for path in [
        "--net", "--table", "--bogus", "", " ", "-", "~", "\u{a0}", "\u{2028}", "é",
    ] {
        let args = with("--table", path);
        assert!(parse(&args).check().is_ok(), "{path:?}");
        assert_eq!(shown(&args).1[0], (Role::Table, path.into()));
    }
    // `--net` is the value of `--table` here, so `A` is no option and the network is missing.
    let r = refused(&os(&["--table", "--net", "A", "--capture", "x"]));
    assert_eq!(r.cause, Some(Refusal::Unknown { arg: 3 }));
    assert_eq!(r.missing, [Opt::Net]);
}

#[test]
fn tor_txcap_113_a_path_that_begins_with_unreadable_and_a_blank_is_refused_and_kept_as_given() {
    for path in ["unreadable ", "unreadable x", "unreadable unreadable x"] {
        for (word, role) in [("--table", Role::Table), ("--capture", Role::Capture)] {
            let args = with(word, path);
            refused_for(&args, Refusal::PathUnreadable(role));
            assert!(shown(&args).1.contains(&(role, path.into())), "{path:?}");
        }
    }
    // A path that breaks both rules is refused for its characters.
    let args = with("--table", "unreadable \n");
    refused_for(&args, Refusal::Path(Role::Table));
}

#[test]
fn tor_txcap_113_a_path_with_the_word_unreadable_elsewhere_is_taken() {
    for path in [
        "unreadable",
        "./unreadable x",
        " unreadable x",
        "unreadable/t",
        "unreadable\u{a0}x",
    ] {
        for (word, at) in [("--table", 0), ("--capture", 1)] {
            let args = with(word, path);
            assert!(parse(&args).check().is_ok(), "{path:?}");
            assert_eq!(shown(&args).1[at].1, *path);
        }
    }
}

#[test]
fn tor_txcap_113_a_path_a_line_cannot_show_is_refused_and_kept_as_given() {
    for path in [
        "t\n.bin",
        "t\r",
        "\t",
        "\u{0}",
        "\u{1f}",
        "\u{7f}",
        "a\u{85}b",
        "\u{9f}",
        "\\",
        "t\\x20.bin",
    ] {
        for (word, role) in [("--table", Role::Table), ("--capture", Role::Capture)] {
            let args = with(word, path);
            refused_for(&args, Refusal::Path(role));
            assert!(shown(&args).1.contains(&(role, path.into())), "{path:?}");
        }
    }
}

#[cfg(unix)]
#[test]
fn tor_txcap_113_a_value_that_is_not_utf8_is_refused_and_kept_as_given() {
    use std::os::unix::ffi::OsStringExt;
    let bad = OsString::from_vec(vec![b't', 0xff, b'.']);
    for (at, cause) in [
        (1, Refusal::Path(Role::Table)),
        (3, Refusal::Path(Role::Capture)),
        (5, Refusal::Net),
    ] {
        let mut args = os(&GOOD);
        args[at].clone_from(&bad);
        refused_for(&args, cause);
        let (nets, files) = shown(&args);
        let kept = nets.iter().chain(files.iter().map(|(_, p)| p));
        assert_eq!(kept.filter(|v| **v == bad).count(), 1);
    }
    // Where an option is expected it is an unknown one.
    refused_for(
        &[vec![bad], os(&GOOD)].concat(),
        Refusal::Unknown { arg: 1 },
    );
}

#[test]
fn tor_txcap_011_the_first_defect_in_the_order_of_the_arguments_is_the_cause() {
    let defects: [(&[&str], Refusal); 6] = [
        (&["--bogus"], Refusal::Unknown { arg: 1 }),
        (&["--net", "C"], Refusal::Net),
        (&["--table", "a\n"], Refusal::Path(Role::Table)),
        (&["--capture", "a\n"], Refusal::Path(Role::Capture)),
        (
            &["--capture", "unreadable x"],
            Refusal::PathUnreadable(Role::Capture),
        ),
        (&["--capture"], Refusal::NoValue(Opt::Capture)),
    ];
    for (i, (first, cause)) in defects.iter().enumerate() {
        for (second, _) in &defects[i + 1..] {
            let r = refused(&os(&[*first, *second].concat()));
            assert_eq!(r.cause, Some(*cause), "{first:?} {second:?}");
        }
    }
}

#[test]
fn tor_txcap_006_a_missing_option_is_named_beside_every_other_defect() {
    let table = ["--table", "t.bin"];
    for (words, named) in [
        (&["--bogus"][..], "argument 3 "),
        (&["--table", "u"], "--table"),
        (&["--capture", "a\n"], "--capture"),
        (&["--capture", "unreadable a"], "--capture"),
        (&["--capture"], "--capture"),
    ] {
        let r = refused(&os(&[&table[..], words].concat()));
        let text = r.to_string();
        let (cause, missing) = text.split_once("; ").unwrap();
        assert!(cause.contains(named), "{text}");
        assert!(missing.starts_with("missing option --"), "{text}");
        assert!(text.split(' ').any(|w| w == "--net"), "{text}");
    }
    let r = refused(&os(&["--net", "C"]));
    assert_eq!(
        r.to_string(),
        "option --net value outside its set: A or B; missing option --table --capture"
    );
}

#[test]
fn a_refusal_never_repeats_an_argument() {
    let forged = "x; missing option --net";
    for args in [
        led_by(&[forged]),
        with("--net", forged),
        with("--table", &format!("{forged}\n")),
        with("--table", &format!("unreadable {forged}")),
    ] {
        let text = refused(&args).to_string();
        assert!(!text.contains("missing") && !text.contains(';'), "{text}");
    }
}

#[test]
fn each_network_has_its_bit_and_interface_byte() {
    // Table format: bit 0 is network A, bit 1 network B. ARINC 664 P7, 3.2.5.2: 001 and 010.
    assert_eq!(
        (Net::A.name(), Net::A.bit(), Net::A.interface_byte()),
        ("A", 1, 0x20)
    );
    assert_eq!(
        (Net::B.name(), Net::B.bit(), Net::B.interface_byte()),
        ("B", 2, 0x40)
    );
}
