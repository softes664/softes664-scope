// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The names an agent gives and takes: End Systems, captures and the files of a capture.

use super::*;

#[test]
fn end_system_names() {
    for ok in ["board", "es-1", "_x", "-x", "a.b", "A9_.-", &"b".repeat(40)] {
        assert!(valid_end_system(ok), "{ok}");
    }
    for bad in ["", ".x", "../x", "a/b", "a b", "é", "a\0", &"b".repeat(41)] {
        assert!(!valid_end_system(bad), "{bad:?}");
    }
}

/// The names of the files of a capture, from its own.
#[test]
fn the_names_of_a_capture() {
    use Network::{A, B};
    let first = "20261211T101500Z-es-1";
    let second = "20261211T101500Z-es-1-2";
    for (name, expected) in [
        (
            recording_name(first, B, true),
            "20261211T101500Z-es-1-B.pcapng",
        ),
        (
            recording_name(second, A, false),
            "20261211T101500Z-es-1-2-A.pcapng.failed",
        ),
    ] {
        assert_eq!(name, expected);
        assert!(valid_recording(&name) && valid_stored_name(&name), "{name}");
    }
    let note = note_name(first);
    assert_eq!(note, "20261211T101500Z-es-1.capture.json");
    assert!(valid_stored_name(&note) && !valid_recording(&note));
    // an End System may be called `x-A`
    assert_eq!(recording_name("x-A", B, true), "x-A-B.pcapng");
}

/// The name of a capture is good when every file of it has a good name.
#[test]
fn the_name_of_a_capture() {
    let longest = 255 - "-A.pcapng.failed".len();
    for ok in ["20261211T101500Z-es-1", "x", "x-A", &"a".repeat(longest)] {
        assert!(valid_capture(ok), "{ok}");
        for name in [
            recording_name(ok, Network::A, true),
            recording_name(ok, Network::B, false),
            note_name(ok),
        ] {
            assert!(valid_stored_name(&name), "{name}");
        }
    }
    for bad in [
        "",
        ".",
        "..",
        ".x",
        "../x",
        "/etc/passwd",
        "a/b",
        "a b",
        "a\\b",
        "a\0",
        &"a".repeat(longest + 1),
    ] {
        assert!(!valid_capture(bad), "{bad:?}");
    }
}

/// Only a recording may be a failed one, and the files of the viewer and the classic pcaps, which an
/// older agent made, are no files of this one.
#[test]
fn other_files_are_refused() {
    for name in [
        "",
        "x.pcapng",
        "x.pcapng.failed",
        "x-A.pcapng.failed.failed",
        "x-A.pcapng.tmp",
        "x.capture.json.new",
        "x.capture.json.failed",
        "x.json",
        "x.scope.pcapng",
        "x-A.scope.pcapng",
        "x.scope.pcapng.failed",
        "x-A.pcap",
        "x-A.pcap.failed",
    ] {
        assert!(!valid_stored_name(name), "{name}");
    }
}

#[test]
fn names_of_files_that_are_refused() {
    let long = |suffix: &str| format!("{}{suffix}", "a".repeat(256 - suffix.len()));
    for suffix in ["-A.pcapng", "-A.pcapng.failed", ".capture.json"] {
        for bad in [
            suffix.to_owned(),
            format!(".x{suffix}"),
            format!("../x{suffix}"),
            format!("a/x{suffix}"),
            format!("a b{suffix}"),
            long(suffix),
        ] {
            assert!(!valid_stored_name(&bad), "{bad:?}");
        }
        assert!(valid_stored_name(&long(suffix)[1..]), "{suffix}");
    }
    for net in ["C", "a", ""] {
        assert!(!valid_stored_name(&format!("x-{net}.pcapng")), "{net}");
    }
}
