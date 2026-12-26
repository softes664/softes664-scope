// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The names an agent gives and takes: End Systems, capture files and the files beside them.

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

#[test]
fn file_names() {
    for ok in [
        "20261211T101500Z-es-1.scope.pcapng",
        "20261211T101500Z-es-1-2.scope.pcapng",
        "x.scope.pcapng",
    ] {
        assert!(valid_file_name(ok), "{ok}");
    }
    let long = format!("{}{CAPTURE_SUFFIX}", "a".repeat(256 - CAPTURE_SUFFIX.len()));
    for bad in [
        "",
        "..",
        ".",
        ".scope.pcapng",
        "../x.scope.pcapng",
        "/etc/passwd",
        "a/b.scope.pcapng",
        "x.pcapng",
        "x.scope.pcapng.tmp",
        "x.pcap",
        "a b.scope.pcapng",
        "a\\b.scope.pcapng",
        "a\0.scope.pcapng",
        long.as_str(),
    ] {
        assert!(!valid_file_name(bad), "{bad:?}");
    }
}

/// The names of the files beside a capture file, by kind and network.
#[test]
fn names_beside_a_capture_file() {
    use Network::{A, B};
    let first = "20261211T101500Z-es-1.scope.pcapng";
    let second = "20261211T101500Z-es-1-2.scope.pcapng";
    for (kind, file, net, name) in [
        (Beside::Pcap, first, A, "20261211T101500Z-es-1-A.pcap"),
        (Beside::Pcap, second, B, "20261211T101500Z-es-1-2-B.pcap"),
        (
            Beside::Recording,
            first,
            B,
            "20261211T101500Z-es-1-B.pcapng",
        ),
        (
            Beside::Recording,
            second,
            A,
            "20261211T101500Z-es-1-2-A.pcapng",
        ),
    ] {
        assert_eq!(kind.name(file, net), name);
        assert!(kind.is_name(name) && valid_stored_name(name), "{name}");
        assert!(!valid_file_name(name), "{name}");
        let other = match kind {
            Beside::Pcap => Beside::Recording,
            Beside::Recording => Beside::Pcap,
        };
        assert!(!other.is_name(name), "{name}");
    }
}

/// A recording that did not end well can be fetched; a capture file or a pcap that was set aside
/// cannot.
#[test]
fn only_a_failed_recording_keeps_a_valid_name() {
    for name in ["x-A.pcapng.failed", "x-B.pcapng.failed"] {
        assert!(Beside::Recording.is_name(name), "{name}");
        assert!(valid_stored_name(name), "{name}");
        assert!(!valid_file_name(name), "{name}");
    }
    for name in [
        "x.scope.pcapng.failed",
        "x-A.scope.pcapng.failed",
        "x-A.pcap.failed",
        "x-A.pcapng.failed.failed",
        "x.pcapng.failed",
    ] {
        assert!(!valid_stored_name(name), "{name}");
    }
}

/// The longer suffix counts: an End System may be called `x-A`.
#[test]
fn a_capture_file_whose_stem_ends_like_a_network_stays_one() {
    let name = "x-A.scope.pcapng";
    assert!(valid_file_name(name) && valid_stored_name(name));
    assert!(!Beside::Pcap.is_name(name) && !Beside::Recording.is_name(name));
    assert_eq!(Beside::Recording.name(name, Network::B), "x-A-B.pcapng");
}

#[test]
fn names_beside_a_capture_file_that_are_refused() {
    let long = |suffix: &str| format!("{}{suffix}", "a".repeat(256 - suffix.len()));
    for suffix in ["-A.pcap", "-A.pcapng", "-A.pcapng.failed"] {
        for bad in [
            suffix.to_owned(),
            format!(".x{suffix}"),
            format!("../x{suffix}"),
            format!("a/x{suffix}"),
            format!("a b{suffix}"),
            format!("x{}", suffix.replace('A', "C")),
            format!("x{}", suffix.replace('A', "a")),
            format!("x{}", suffix.replace("-A", "")),
            long(suffix),
        ] {
            assert!(!valid_stored_name(&bad), "{bad:?}");
        }
        assert!(valid_stored_name(&long(suffix)[1..]), "{suffix}");
    }
    assert!(!valid_stored_name(""));
}
