// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The request: every order of its options taken, every fault of its form refused and named.

use std::os::unix::ffi::OsStringExt;

use super::*;

/// The arguments of a whole request, one pair of option and value each.
const PAIRS: [[&str; 2]; 4] = [
    ["--interface", "eth0"],
    ["--config", "capture.conf"],
    ["--output", "run/x1.pcapng"],
    ["--mode", "adapter"],
];

fn parse_words(words: &[&str]) -> Result<Request, RequestError> {
    parse(words.iter().map(OsString::from))
}

/// The request with `value` in place of the value of `opt`.
fn parse_with(opt: Opt, value: impl Into<OsString>) -> Result<Request, RequestError> {
    let value = value.into();
    parse(PAIRS.iter().flat_map(|[word, own]| {
        let value = if *word == opt.word() {
            value.clone()
        } else {
            own.into()
        };
        [OsString::from(word), value]
    }))
}

/// Every order of the numbers 0 to 3.
fn orders() -> Vec<[usize; 4]> {
    (0..256_usize)
        .map(|n| [n / 64, n / 16 % 4, n / 4 % 4, n % 4])
        .filter(|order| (0..4).all(|n| order.contains(&n)))
        .collect()
}

/// Verifies: TOR-CAPAG-002 (holds)
#[test]
fn the_options_are_taken_in_any_order() {
    let whole = Request {
        interface: "eth0".to_owned(),
        config: PathBuf::from("capture.conf"),
        output: PathBuf::from("run/x1.pcapng"),
        mode: Some(Mode::Adapter),
    };
    assert_eq!(orders().len(), 24);
    for order in orders() {
        let words: Vec<&str> = order.iter().flat_map(|&n| PAIRS[n]).collect();
        assert_eq!(parse_words(&words), Ok(whole.clone()), "{words:?}");
        // Without the mode, the one option that may be left out.
        let words: Vec<&str> = order
            .iter()
            .filter(|&&n| n != 3)
            .flat_map(|&n| PAIRS[n])
            .collect();
        let without = Request {
            mode: None,
            ..whole.clone()
        };
        assert_eq!(parse_words(&words), Ok(without), "{words:?}");
    }
}

/// Verifies: TOR-CAPAG-002 (holds)
#[test]
fn both_modes_are_taken() {
    for (word, mode) in [("adapter", Mode::Adapter), ("host", Mode::Host)] {
        assert_eq!(parse_with(Opt::Mode, word).unwrap().mode, Some(mode));
        assert_eq!(mode.to_string(), word);
    }
}

/// Verifies: TOR-CAPAG-002 (holds)
#[test]
fn a_value_is_the_next_argument_whatever_it_holds() {
    let request = parse_with(Opt::Output, "--mode").unwrap();
    assert_eq!(request.output, PathBuf::from("--mode"));
    assert_eq!(request.mode, Some(Mode::Adapter));
}

/// Verifies: TOR-CAPAG-002 (holds)
#[test]
fn a_path_that_is_no_utf_8_is_taken_byte_for_byte() {
    let bytes = b"run/\xff\xfe x.pcapng".to_vec();
    for opt in [Opt::Config, Opt::Output] {
        let request = parse_with(opt, OsString::from_vec(bytes.clone())).unwrap();
        let path = if opt == Opt::Config {
            request.config
        } else {
            request.output
        };
        assert_eq!(path.into_os_string().into_vec(), bytes);
    }
}

/// Verifies: TOR-CAPAG-002 (fails)
#[test]
fn a_missing_option_is_named() {
    for (at, opt) in [Opt::Interface, Opt::Config, Opt::Output]
        .into_iter()
        .enumerate()
    {
        let mut pairs = PAIRS.to_vec();
        pairs.remove(at);
        let error = parse_words(&pairs.concat()).unwrap_err();
        assert_eq!(error, RequestError::Missing(opt));
        assert!(error.to_string().contains(opt.word()), "{error}");
    }
    assert_eq!(parse_words(&[]), Err(RequestError::Missing(Opt::Interface)));
}

/// Verifies: TOR-CAPAG-002 (fails)
#[test]
fn an_option_given_twice_is_named() {
    for (pair, opt) in PAIRS.into_iter().zip(Opt::ALL) {
        let error = parse_words(&[PAIRS.concat(), pair.to_vec()].concat()).unwrap_err();
        assert_eq!(error, RequestError::Twice(opt));
        assert!(error.to_string().contains(opt.word()), "{error}");
    }
}

/// Verifies: TOR-CAPAG-002 (fails)
#[test]
fn an_option_without_a_value_is_named() {
    for opt in Opt::ALL {
        let error = parse_words(&[opt.word()]).unwrap_err();
        assert_eq!(error, RequestError::NoValue(opt));
        assert!(error.to_string().contains(opt.word()), "{error}");
    }
}

/// Verifies: TOR-CAPAG-002 (fails)
#[test]
fn an_unknown_argument_is_shown() {
    for word in [
        "--filter",
        "-i",
        "eth0",
        "",
        "--mode=host",
        "--Mode",
        "--version",
        "--help",
    ] {
        let words = [PAIRS.concat(), vec![word, "x"]].concat();
        let error = parse_words(&words).unwrap_err();
        assert_eq!(error, RequestError::Unknown(word.into()));
        assert!(error.to_string().contains(&format!("{word:?}")), "{error}");
    }
    let error = parse([OsString::from_vec(b"--\xff".to_vec())]).unwrap_err();
    assert!(error.to_string().contains(r#""--\xFF""#), "{error}");
}

/// Verifies: TOR-CAPAG-002 (fails)
#[test]
fn another_mode_is_refused() {
    for word in ["", "Adapter", "hardware", "adapter ", "adapter_unsynced"] {
        let error = parse_with(Opt::Mode, word).unwrap_err();
        assert_eq!(error, RequestError::Mode(word.into()));
        let line = error.to_string();
        assert!(line.contains("adapter") && line.contains("host"), "{line}");
    }
}

/// Verifies: TOR-CAPAG-002 (holds)
#[test]
fn an_interface_name_has_1_to_15_bytes() {
    for name in ["a", "enp1s0f0", "...", "a.b", "fifteen-bytes-x"] {
        assert_eq!(parse_with(Opt::Interface, name).unwrap().interface, name);
    }
}

/// Verifies: TOR-CAPAG-002 (fails)
#[test]
fn a_name_no_interface_can_have_is_refused() {
    // Eight characters of two bytes each: the limit counts bytes.
    let wide = "\u{e9}".repeat(8);
    let names = [
        "",
        "sixteen-bytes-xx",
        &wide,
        ".",
        "..",
        "/",
        "../eth0",
        "eth0/",
        "p 1a",
        "eth0\n",
        "\teth0",
        "eth0\u{b}",
    ];
    for name in names {
        let error = parse_with(Opt::Interface, name).unwrap_err();
        assert_eq!(error, RequestError::Interface(name.into()));
        assert!(error.to_string().contains(&format!("{name:?}")), "{error}");
    }
    let name = OsString::from_vec(b"p1\xff".to_vec());
    assert_eq!(
        parse_with(Opt::Interface, name.clone()),
        Err(RequestError::Interface(name))
    );
}
