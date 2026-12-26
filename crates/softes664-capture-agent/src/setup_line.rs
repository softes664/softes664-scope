// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The set-up line of a capture (TOR-CAPAG-013), the comment of its Interface Description Block:
//! from it the analyzer takes the card, the mode and the accuracy of the stamps (TOR-TXCAP-105).
//!
//! Input: the line chosen from the configuration file, the version of the program and the SHA-256
//! of the file. Output: the text, without a line end.

use crate::config::Line;
use crate::sha256;

/// The first word of the line, with the version of its form (TOR-CAPAG-013).
const MARKER: &str = "softes664-capture/1";

/// The set-up line of a capture made with `line` by the program of version `agent`; `config_sha256`
/// is the digest of the whole configuration file.
///
/// Implements: TOR-CAPAG-013
#[must_use]
pub fn text(line: &Line, agent: &str, config_sha256: &sha256::Digest) -> String {
    let digest = sha256::hex(config_sha256);
    format!(
        "{MARKER} {} agent={agent} config_sha256={digest}",
        line.text
    )
}

#[cfg(test)]
mod tests;
