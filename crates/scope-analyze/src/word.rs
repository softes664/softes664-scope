// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The words of the command line on the lines of the output (TOR-TXCAP-113): which of them a line
//! shows as given, and the escaped form of the others.
//!
//! A line shows a word as given when it is UTF-8 text without a backslash and without a control
//! character (U+0000 to U+001F, U+007F to U+009F). [`escaped`] writes each byte of what else a
//! word holds as `\x` and two lower-case hex digits, so `\x` in the output is always an escape. A
//! path has one rule more: one that begins with `unreadable` and a blank would read as the line of
//! a file that cannot be read, so [`escaped_path`] writes that blank as `\x20`.

use std::ffi::OsStr;
use std::fmt::Write;

/// The word before the path of a file that cannot be read, on its `input` line.
///
/// Implements: TOR-TXCAP-006
pub const UNREADABLE: &str = "unreadable";

/// The blank of an `input` line.
const BLANK: char = ' ';

/// Whether a line shows `word` as given.
///
/// Implements: TOR-TXCAP-113
#[must_use]
pub fn shows_as_given(word: &OsStr) -> bool {
    word.to_str()
        .is_some_and(|w| !w.chars().any(needs_an_escape))
}

/// Whether `path` begins with [`UNREADABLE`] and a blank.
///
/// Implements: TOR-TXCAP-113
#[must_use]
pub fn begins_unreadable(path: &OsStr) -> bool {
    after_unreadable(path).is_some()
}

/// `word` as a line shows it.
///
/// Implements: TOR-TXCAP-113
#[must_use]
pub fn escaped(word: &OsStr) -> String {
    escaped_bytes(word.as_encoded_bytes())
}

/// `path` as an `input` line shows it.
///
/// Implements: TOR-TXCAP-113
#[must_use]
pub fn escaped_path(path: &OsStr) -> String {
    match after_unreadable(path) {
        Some(rest) => {
            let mut out = UNREADABLE.to_owned();
            push_escaped(&mut out, BLANK);
            out.push_str(&escaped_bytes(rest));
            out
        }
        None => escaped(path),
    }
}

/// Whether `character` is escaped in every word. The control characters are those of
/// [`char::is_control`]: U+0000 to U+001F and U+007F to U+009F.
fn needs_an_escape(character: char) -> bool {
    character == '\\' || character.is_control()
}

/// The bytes of `path` after a leading [`UNREADABLE`] and a blank.
fn after_unreadable(path: &OsStr) -> Option<&[u8]> {
    path.as_encoded_bytes()
        .strip_prefix(UNREADABLE.as_bytes())?
        .strip_prefix(BLANK.encode_utf8(&mut [0; 4]).as_bytes())
}

/// The bytes of a word as a line shows them.
fn escaped_bytes(word: &[u8]) -> String {
    let mut out = String::with_capacity(word.len());
    for chunk in word.utf8_chunks() {
        for character in chunk.valid().chars() {
            if needs_an_escape(character) {
                push_escaped(&mut out, character);
            } else {
                out.push(character);
            }
        }
        push_bytes(&mut out, chunk.invalid());
    }
    out
}

/// Appends each byte of `character` to `out` in the escaped form.
fn push_escaped(out: &mut String, character: char) {
    push_bytes(out, character.encode_utf8(&mut [0; 4]).as_bytes());
}

/// Appends each of `bytes` to `out` as `\x` and two lower-case hex digits.
fn push_bytes(out: &mut String, bytes: &[u8]) {
    for byte in bytes {
        // Writing to a String never fails.
        let _ = write!(out, "\\x{byte:02x}");
    }
}

#[cfg(test)]
mod tests;
