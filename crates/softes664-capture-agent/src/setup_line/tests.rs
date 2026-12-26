// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The set-up line against the example the analyzer's requirements give byte for byte.

use super::*;
use crate::config::Config;
use crate::ends;
use crate::request::Mode;

/// Verifies: TOR-CAPAG-013 (holds)
#[test]
fn the_example_of_the_analyzer_byte_for_byte() {
    // TOR-TXCAP-105: its configuration file, its agent version and its line.
    let file = "card=8086:150e mode=adapter stamp_acc_ns=2000 timebase_ppb=5000 \
                evidence=VP-TX/CAP-1/example\n";
    let config = Config::decode(file.as_bytes()).unwrap();
    let line = config.line_of("8086:150e", Mode::Adapter).unwrap();
    assert_eq!(
        text(line, "0.3.1", &config.sha256),
        "softes664-capture/1 card=8086:150e mode=adapter stamp_acc_ns=2000 timebase_ppb=5000 \
         evidence=VP-TX/CAP-1/example agent=0.3.1 \
         config_sha256=cc2adcc1c90e4c19dacd06731cff26df7fc32a9bf66d556f6e4ef6125eb7988e"
    );
}

/// Verifies: TOR-CAPAG-013 (holds)
#[test]
fn the_line_chosen_is_copied_and_the_digest_is_of_the_whole_file() {
    let file = crate::config::cases::CFG_1;
    let config = Config::decode(file.as_bytes()).unwrap();
    let line = config.line_of("8086:1521", Mode::Host).unwrap();
    let digest = sha256::hex(&sha256::digest(file.as_bytes()));
    assert_eq!(
        text(line, ends::VERSION, &config.sha256),
        format!(
            "softes664-capture/1 card=8086:1521 mode=host stamp_acc_ns=50000 timebase_ppb=5000 \
             evidence=TVP-CAPAG/test agent={} config_sha256={digest}",
            env!("CARGO_PKG_VERSION")
        )
    );
}

/// Verifies: TOR-CAPAG-012 (holds), TOR-CAPAG-013 (holds)
#[test]
fn the_version_is_one_the_analyzer_reads() {
    // TOR-TXCAP-103: 1 to 32 characters of 0-9, A-Z, a-z, dot, plus, minus.
    let version = ends::VERSION;
    assert!((1..=32).contains(&version.len()), "{version}");
    assert!(
        version
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"+-.".contains(&b)),
        "{version}"
    );
}
