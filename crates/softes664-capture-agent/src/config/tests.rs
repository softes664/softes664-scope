// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The configuration file: files of the form taken as they are, every fault of the form
//! refused with its line, and the line of a card and mode found.

use std::fs;
use std::path::PathBuf;

use super::cases::{CFG_1, REPEATED, SENDING, SENDING_REPEATED, malformed, malformed_sending};
use super::*;
use crate::test_util::{in_time, make_pipe};

const CARD: &str = "8086:1521";
/// 64 characters of the evidence set of TOR-TXCAP-105, each of its 67 characters but 3 letters.
const EVIDENCE_64: &str = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvw0123456789._:/-";

fn decode(text: &str) -> Result<Config, Refusal> {
    Config::decode(text.as_bytes())
}

/// CFG-1 with `new` in place of the first `old`.
fn cfg_1_with(old: &str, new: &str) -> String {
    assert!(CFG_1.contains(old), "{old:?}");
    CFG_1.replacen(old, new, 1)
}

/// Asserts that the file `text` is refused at `line` for a cause that holds `word`.
fn assert_refused_at(text: &str, line: usize, word: &str) {
    match decode(text) {
        Err(Refusal::ConfigForm { line: at, why }) => {
            assert_eq!(at, line, "{why}: {text:?}");
            assert!(why.contains(word), "{word:?} is not in {why:?}: {text:?}");
        }
        other => panic!("{other:?}: {text:?}"),
    }
}

/// Verifies: TOR-CAPAG-006 (holds)
#[test]
fn the_base_file_is_taken() {
    let config = decode(CFG_1).unwrap();
    let lines: Vec<&str> = CFG_1.lines().collect();
    let expected = [
        (CARD, Mode::Adapter, 5000),
        (CARD, Mode::Host, 5000),
        ("8086:150e", Mode::Adapter, 6000),
    ];
    assert_eq!(config.lines.len(), 3);
    for ((line, text), (card, mode, timebase_ppb)) in config.lines.iter().zip(lines).zip(expected) {
        assert_eq!(line.text, text);
        assert_eq!((line.card.as_str(), line.mode), (card, mode));
        assert_eq!(line.timebase_ppb, timebase_ppb);
    }
}

/// Verifies: TOR-CAPAG-006 (holds)
#[test]
fn the_largest_and_the_smallest_values_are_taken() {
    assert_eq!(EVIDENCE_64.len(), 64);
    let first = CFG_1.lines().next().unwrap();
    // The first line of CFG-1 with the largest values of the form, then with the smallest.
    let largest = format!(
        "card={CARD} mode=adapter stamp_acc_ns=1000000 timebase_ppb=100000 evidence={EVIDENCE_64}"
    );
    let zero =
        format!("card={CARD} mode=adapter stamp_acc_ns=0 timebase_ppb=0 evidence=TVP-CAPAG/test");
    for (text, timebase_ppb) in [(&largest, 100_000), (&zero, 0)] {
        let config = decode(&cfg_1_with(first, text)).unwrap();
        assert_eq!(&config.lines[0].text, text);
        assert_eq!(config.lines[0].timebase_ppb, timebase_ppb);
    }
}

/// Verifies: TOR-CAPAG-006 (holds)
#[test]
fn every_character_of_the_evidence_set_is_taken() {
    let set = (b'A'..=b'Z')
        .chain(b'a'..=b'z')
        .chain(b'0'..=b'9')
        .chain(*b"._:/-");
    for byte in set {
        let text = cfg_1_with("TVP-CAPAG/test", &char::from(byte).to_string());
        assert!(decode(&text).is_ok(), "{text:?}");
    }
}

/// Verifies: TOR-CAPAG-006 (holds)
#[test]
fn a_file_of_no_line_is_of_the_form() {
    assert_eq!(decode("").unwrap().lines, []);
}

/// Verifies: TOR-CAPAG-006 (fails)
#[test]
fn every_malformed_variant_is_refused_at_its_line() {
    let variants = malformed();
    let letters: String = variants.iter().map(|variant| variant.letter).collect();
    assert_eq!(letters, "abcdefghijklmnop");
    for variant in variants {
        assert_ne!(variant.text, CFG_1, "({})", variant.letter);
        assert_refused_at(&variant.text, variant.line, variant.word);
    }
}

/// Verifies: TOR-CAPAG-006 (fails)
#[test]
fn further_faults_of_a_field_are_refused() {
    let changes = [
        ("card=8086:1521", "card=8086:152"),
        ("card=8086:1521", "card=8086:15211"),
        ("card=8086:1521", "card=80861521"),
        ("card=8086:1521", "card=8086-1521"),
        ("card=8086:1521", "card=0x8086:0x1521"),
        ("card=8086:1521", "card=8086:152g"),
        ("card=8086:1521", "Card=8086:1521"),
        ("card=8086:1521", "card 8086:1521"),
        ("card=8086:1521", " card=8086:1521"),
        ("mode=adapter", "mode=Adapter"),
        ("mode=adapter", "mode="),
        ("stamp_acc_ns=2000", "stamp_acc_ns="),
        ("stamp_acc_ns=2000", "stamp_acc_ns=+2000"),
        ("stamp_acc_ns=2000", "stamp_acc_ns=-1"),
        ("stamp_acc_ns=2000", "stamp_acc_ns=00"),
        ("stamp_acc_ns=2000", "stamp_acc_ns=2e3"),
        // 2^32 + 2000: no wrap back into the range.
        ("stamp_acc_ns=2000", "stamp_acc_ns=4294969296"),
        ("timebase_ppb=5000", "timebase_ppb=0x10"),
        ("evidence=TVP", "evidence=T\u{e9}P"),
        ("evidence=TVP", "evidence=T\tP"),
        ("evidence=TVP", "evidence=T\0P"),
        ("CAPAG/test", "CAPAG/test "),
    ];
    for (old, new) in changes {
        let key = old.split('=').next().unwrap();
        let word = if old.contains('=') { key } else { "evidence" };
        assert_refused_at(&cfg_1_with(old, new), 1, word);
    }
    // Bytes that are no UTF-8, and a file that is one line feed.
    let mut bytes = CFG_1.as_bytes().to_vec();
    bytes[80] = 0xff;
    assert!(matches!(
        Config::decode(&bytes),
        Err(Refusal::ConfigForm { line: 1, .. })
    ));
    assert_refused_at("\n", 1, "card");
}

/// Verifies: TOR-CAPAG-006 (fails)
#[test]
fn a_second_line_of_one_card_and_mode_is_refused_by_name() {
    assert_eq!(
        decode(&[CFG_1, REPEATED].concat()),
        Err(Refusal::ConfigRepeated {
            line: 4,
            card: CARD.to_owned(),
            mode: Mode::Adapter,
        })
    );
}

/// Verifies: TOR-CAPAG-037 (holds)
#[test]
fn the_lines_for_sending_are_taken() {
    let config = decode(SENDING).unwrap();
    let line = |card: &str, send| SendingLine {
        card: card.to_owned(),
        send,
    };
    let lines = [
        line(CARD, Sending::None),
        line("8086:1533", Sending::LaunchTime),
    ];
    assert_eq!(config.sending, lines);
    assert_eq!(config.lines, []);
    assert_eq!(config.sending_of(CARD), Some(Sending::None));
    assert_eq!(config.sending_of("8086:1533"), Some(Sending::LaunchTime));
    assert_eq!(config.sending_of("8086:150e"), None);
    let longest = format!("card={CARD} send=none evidence={EVIDENCE_64}\n");
    assert_eq!(decode(&longest).unwrap().sending, lines[..1]);
}

/// Wherever they stand, and also for a card and mode without a line for recording.
///
/// Verifies: TOR-CAPAG-006 (holds), TOR-CAPAG-037 (holds)
#[test]
fn lines_for_sending_change_nothing_of_a_recording() {
    let alone = decode(CFG_1).unwrap();
    assert_eq!(alone.sending, []);
    let (first, rest) = CFG_1.split_at(CFG_1.find('\n').unwrap() + 1);
    for text in [
        [CFG_1, SENDING].concat(),
        [SENDING, CFG_1].concat(),
        [first, SENDING, rest].concat(),
    ] {
        let both = decode(&text).unwrap();
        assert_eq!(both.lines, alone.lines, "{text:?}");
        assert_eq!(both.sending.len(), 2, "{text:?}");
        assert_eq!(both.sha256, crate::sha256::digest(text.as_bytes()));
        assert_eq!(both.line_of("8086:1533", Mode::Adapter), None);
    }
}

/// Verifies: TOR-CAPAG-037 (fails), TOR-CAPAG-006 (fails)
#[test]
fn every_malformed_line_for_sending_is_refused_at_its_line() {
    for (text, word) in malformed_sending() {
        assert_refused_at(&text, 4, word);
    }
}

/// Also when the two say the same.
///
/// Verifies: TOR-CAPAG-006 (fails), TOR-CAPAG-037 (fails)
#[test]
fn a_second_line_for_sending_of_one_card_is_refused_by_name() {
    let same = SENDING.split_inclusive('\n').next().unwrap();
    for second in [SENDING_REPEATED, same] {
        assert_eq!(
            decode(&[SENDING, CFG_1, second].concat()),
            Err(Refusal::ConfigSendingRepeated {
                line: 6,
                card: CARD.to_owned(),
            })
        );
    }
}

/// Verifies: TOR-CAPAG-010 (holds)
#[test]
fn the_line_of_the_card_and_the_mode_is_taken() {
    let config = decode(CFG_1).unwrap();
    let lines: Vec<&str> = CFG_1.lines().collect();
    for (card, mode, text) in [
        (CARD, Mode::Adapter, lines[0]),
        (CARD, Mode::Host, lines[1]),
        ("8086:150e", Mode::Adapter, lines[2]),
    ] {
        assert_eq!(config.line_of(card, mode).unwrap().text, text);
    }
}

/// Verifies: TOR-CAPAG-010 (fails)
#[test]
fn a_card_and_mode_without_a_line_have_none() {
    let config = decode(CFG_1).unwrap();
    for (config, card, mode) in [
        (&config, "8086:150e", Mode::Host),
        (&config, "8086:1533", Mode::Adapter),
        (&decode("").unwrap(), CARD, Mode::Adapter),
    ] {
        assert_eq!(config.line_of(card, mode), None, "{card} {mode}");
    }
}

/// Verifies: TOR-CAPAG-006 (holds), TOR-CAPAG-013 (holds)
#[test]
fn the_digest_is_of_the_bytes_read() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("capture.conf");
    fs::write(&path, CFG_1).unwrap();
    let config = Config::read(&path).unwrap();
    assert_eq!(config, decode(CFG_1).unwrap());
    assert_eq!(config.sha256, crate::sha256::digest(CFG_1.as_bytes()));
}

/// Verifies: TOR-CAPAG-006 (fails)
#[test]
fn a_file_that_cannot_be_read_is_refused_by_its_path() {
    let folder = tempfile::tempdir().unwrap();
    // Nothing there, a folder, and a device, which would read as an empty file.
    for path in [
        folder.path().join("none.conf"),
        folder.path().to_owned(),
        "/dev/null".into(),
    ] {
        let refusal = Config::read(&path).unwrap_err();
        assert!(matches!(refusal, Refusal::ConfigUnread(_)), "{refusal:?}");
        let name = path.file_name().unwrap().to_str().unwrap();
        assert!(refusal.to_string().contains(name), "{refusal}");
    }
}

/// Nobody writes to the pipe, so an open that waits would wait for ever; then somebody has it open.
///
/// Verifies: TOR-CAPAG-006 (fails), TOR-CAPAG-003 (holds)
#[test]
fn a_pipe_is_refused_without_waiting_for_its_other_end() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("pipe.conf");
    make_pipe(&path);
    let refused = |path: PathBuf| {
        let refusal = in_time(move || Config::read(&path)).unwrap_err();
        assert!(matches!(refusal, Refusal::ConfigUnread(_)), "{refusal:?}");
        let line = refusal.to_string();
        assert!(line.contains("pipe.conf"), "{line}");
        assert!(line.contains("no regular file"), "{line}");
    };
    refused(path.clone());
    let both_ends = fs::OpenOptions::new().read(true).write(true).open(&path);
    refused(path);
    drop(both_ends.unwrap());
}

/// More than one read of the system gives, so that the whole of a longer file is seen to be taken.
///
/// Verifies: TOR-CAPAG-006 (holds)
#[test]
fn a_long_file_is_read_to_its_end() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("long.conf");
    let bytes = CFG_1.repeat(20_000);
    fs::write(&path, &bytes).unwrap();
    assert_eq!(regular_file(&path).unwrap(), bytes.as_bytes());
}
