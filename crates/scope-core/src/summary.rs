// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! Decoder of the console summary of an `es_tx_run` board run: the lines
//! `es_tx_run: <kind> key=0x<hex> ...` from the first `run` line to the first `done` line.
//!
//! A line is a summary line when it begins with [`MARK`] and its kind word, the bytes from the
//! first word byte (ASCII letter, digit or `_`) after the mark up to the next ASCII white space or
//! the line's end, is one of the [`KINDS`] of the image's summary line contract, and only ASCII
//! white space, ASCII control bytes and bytes that are no ASCII lie between the mark and that word
//! (an ASCII printable byte that is no word byte there leaves the line without a kind). It is kept
//! with every valid field, its other words left out. Every other line, and a line before the first
//! `run` line or after the first `done` line, is ignored. Lines end at LF, with one CR before it
//! removed. After the kind word, words are split at the bytes Rust's `u8::is_ascii_whitespace`
//! names (blank, tab, LF, form feed, CR); any other byte, U+000B among them, belongs to a word.

/// Nanoseconds in a millisecond.
const NS_PER_MS: i64 = 1_000_000;

/// The start of every summary line.
pub const MARK: &str = "es_tx_run:";

/// The kind of the line that begins the summary.
pub const RUN: &str = "run";

/// The kind of the line of one network's figures.
pub const NET: &str = "net";

/// The kind of the line that ends the summary.
pub const DONE: &str = "done";

/// The line kinds of the summary, in the order the image prints them. The viewer reads the fields
/// of [`RUN`] and [`NET`] alone.
pub const KINDS: [&str; 12] = [
    RUN,
    NET,
    "tx",
    "vl",
    "gate_vl",
    "first",
    "link_change",
    "loss",
    "sched",
    "port",
    "main",
    DONE,
];

/// The most hex digits of a value.
pub const VALUE_DIGITS: usize = 8;

/// One valid field `key=0x<1 to 8 hex digits>` of a summary line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SummaryField<'a> {
    /// Its key.
    pub key: &'a str,
    /// Its value.
    pub value: u32,
}

/// One summary line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SummaryLine<'a> {
    /// Its kind, one of [`KINDS`].
    pub kind: &'static str,
    /// Its valid fields, in line order (a key twice is kept twice).
    pub fields: Vec<SummaryField<'a>>,
}

impl SummaryLine<'_> {
    /// The value of the first field named `key`.
    #[must_use]
    pub fn get(&self, key: &str) -> Option<u32> {
        self.fields.iter().find(|f| f.key == key).map(|f| f.value)
    }
}

/// The summary lines of a console log, from the first `run` line to the first `done` line.
#[must_use]
pub fn decode(text: &[u8]) -> Vec<SummaryLine<'_>> {
    let mut lines = Vec::new();
    for raw in text.split(|&b| b == b'\n') {
        let line = raw.strip_suffix(b"\r").unwrap_or(raw);
        let Some((kind, words)) = kind_word(line) else {
            continue;
        };
        if lines.is_empty() && kind != RUN {
            continue;
        }
        let words = words.split(u8::is_ascii_whitespace);
        let fields = words.filter_map(field).collect();
        lines.push(SummaryLine { kind, fields });
        if kind == DONE {
            break;
        }
    }
    lines
}

/// The kind of `line` and the bytes after its kind word; `None` when it does not begin with the
/// mark, when a byte that is not [`skipped`] and no word byte follows, or when the word is no kind.
fn kind_word(line: &[u8]) -> Option<(&'static str, &[u8])> {
    let after = line.strip_prefix(MARK.as_bytes())?;
    let start = after.iter().position(|&b| !skipped(b))?;
    let rest = after.get(start..)?;
    if !rest.first().copied().is_some_and(key_byte) {
        return None;
    }
    let end = rest.iter().position(u8::is_ascii_whitespace);
    let (word, words) = rest.split_at_checked(end.unwrap_or(rest.len()))?;
    let kind = KINDS.into_iter().find(|k| k.as_bytes() == word)?;
    Some((kind, words))
}

/// The field `word`, `key=0x<1 to 8 hex digits>` with a `key` of ASCII letters, digits and `_`;
/// `None` for any other word.
fn field(word: &[u8]) -> Option<SummaryField<'_>> {
    let eq = word.iter().position(|&b| b == b'=')?;
    let key = word.get(..eq)?;
    let hex = word.get(eq..)?.strip_prefix(b"=0x")?;
    let key_ok = !key.is_empty() && key.iter().all(|&b| key_byte(b));
    let hex_ok = (1..=VALUE_DIGITS).contains(&hex.len()) && hex.iter().all(u8::is_ascii_hexdigit);
    if !(key_ok && hex_ok) {
        return None;
    }
    let key = std::str::from_utf8(key).ok()?;
    let value = u32::from_str_radix(std::str::from_utf8(hex).ok()?, 16).ok()?;
    Some(SummaryField { key, value })
}

/// Whether `b` may lie between the mark and the kind word: ASCII white space, an ASCII control
/// byte, or a byte that is no ASCII. Any other byte there (an ASCII printable byte that is no word
/// byte) leaves the line without a kind.
fn skipped(b: u8) -> bool {
    b == b' ' || b.is_ascii_control() || !b.is_ascii()
}

/// Whether `b` is a byte of a key or a kind word: an ASCII letter, digit or `_`.
fn key_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

/// A signed 32-bit value of the summary (two's complement) from its bit pattern.
#[must_use]
pub fn s32(v: u32) -> i64 {
    i64::from(v.cast_signed())
}

/// Ticks to ns at `tpm` ticks per ms, truncated toward zero; `None` for `tpm` 0 or when the
/// result does not fit in an `i64`. The product is formed in 128 bits, where it always fits.
#[must_use]
pub fn ticks_to_ns(ticks: i64, tpm: u32) -> Option<i64> {
    let ns = i128::from(ticks)
        .checked_mul(i128::from(NS_PER_MS))?
        .checked_div(i128::from(tpm))?;
    i64::try_from(ns).ok()
}

#[cfg(test)]
mod tests;
