// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The configuration file: the stamp accuracy, the timebase accuracy and the evidence of their
//! measurement per card and mode, and what is known of a card for sending (TOR-CAPAG-006,
//! TOR-CAPAG-010, TOR-CAPAG-037).
//!
//! Input: the file, read once. Output: its lines and the SHA-256 of the same bytes, or the first
//! thing wrong with it as a refusal that gives the line. The form of a line, one space between two
//! fields and a line feed at its end:
//!
//! `card=C mode=M stamp_acc_ns=A timebase_ppb=T evidence=E`
//!
//! or, for sending, which plays no part in a recording:
//!
//! `card=C send=S evidence=E`
//!
//! The forms and ranges of the values are those the analyzer reads in the set-up line of a capture
//! (TOR-TXCAP-105), into which the line chosen is copied.

use std::fs::OpenOptions;
use std::io::{self, Read};
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;

use crate::ends::{OsError, Refusal};
use crate::request::Mode;
use crate::sha256;
use crate::system::PCI_ID_DIGITS;

#[cfg(test)]
pub(crate) mod cases;

/// The largest stamp accuracy (TOR-TXCAP-105).
const STAMP_ACC_MAX_NS: u32 = 1_000_000;
/// The largest timebase accuracy (TOR-TXCAP-105).
const TIMEBASE_MAX_PPB: u32 = 100_000;
/// The longest evidence, its characters all ASCII (TOR-TXCAP-105).
const EVIDENCE_MAX_BYTES: usize = 64;

/// One line of the configuration file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line {
    /// The line as it stands in the file, without its line feed.
    pub text: String,
    /// The PCI vendor and device id it is for, such as `8086:1521`.
    pub card: String,
    /// The mode it is for.
    pub mode: Mode,
    /// The largest rate error of the clock of the card.
    pub timebase_ppb: u32,
}

/// How a card starts the frames it sends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sending {
    /// `launchtime`: by its own clock, each at a time given beforehand.
    LaunchTime,
    /// `none`: it cannot.
    None,
}

impl Sending {
    /// The one that the file calls `name`.
    ///
    /// Implements: TOR-CAPAG-037
    fn named(name: &str) -> Option<Sending> {
        match name {
            "launchtime" => Some(Sending::LaunchTime),
            "none" => Some(Sending::None),
            _ => None,
        }
    }
}

/// One line of the configuration file for sending.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SendingLine {
    /// The PCI vendor and device id it is for, such as `8086:1533`.
    pub card: String,
    /// What the card can do.
    pub send: Sending,
}

/// A configuration file whose form holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    /// Its lines for recording, in their order.
    pub lines: Vec<Line>,
    /// Its lines for sending, in their order.
    pub sending: Vec<SendingLine>,
    /// The SHA-256 of the file as it was read.
    pub sha256: sha256::Digest,
}

impl Config {
    /// Reads the file at `path`, once.
    ///
    /// # Errors
    /// The refusal when it cannot be read, when it is no regular file (a pipe could block the
    /// program and a device never end) and when its form does not hold.
    ///
    /// Implements: TOR-CAPAG-006
    pub fn read(path: &Path) -> Result<Config, Refusal> {
        let bytes = regular_file(path)
            .map_err(|error| Refusal::ConfigUnread(OsError::of_file("read of", path, &error)))?;
        Config::decode(&bytes)
    }

    /// Reads `bytes`, a whole configuration file.
    ///
    /// # Errors
    /// The refusal for the first line that is of neither form, repeats a card and mode, or repeats a
    /// card for sending.
    ///
    /// Implements: TOR-CAPAG-006, TOR-CAPAG-037
    pub fn decode(bytes: &[u8]) -> Result<Config, Refusal> {
        let mut lines: Vec<Line> = Vec::new();
        let mut sending: Vec<SendingLine> = Vec::new();
        for (before, text) in bytes.split_inclusive(|&byte| byte == b'\n').enumerate() {
            let number = before.saturating_add(1);
            let line =
                decode_line(text).map_err(|why| Refusal::ConfigForm { line: number, why })?;
            match line {
                AnyLine::Recording(line) => {
                    if lines.iter().any(|own| own.is_of(&line.card, line.mode)) {
                        return Err(Refusal::ConfigRepeated {
                            line: number,
                            card: line.card,
                            mode: line.mode,
                        });
                    }
                    lines.push(line);
                }
                AnyLine::Sending(line) => {
                    if sending.iter().any(|own| own.card == line.card) {
                        return Err(Refusal::ConfigSendingRepeated {
                            line: number,
                            card: line.card,
                        });
                    }
                    sending.push(line);
                }
            }
        }
        Ok(Config {
            lines,
            sending,
            sha256: sha256::digest(bytes),
        })
    }

    /// The line of the card `card` and the mode `mode`; `None` when the file has none.
    ///
    /// Implements: TOR-CAPAG-010
    #[must_use]
    pub fn line_of(&self, card: &str, mode: Mode) -> Option<&Line> {
        self.lines.iter().find(|line| line.is_of(card, mode))
    }

    /// How the card `card` starts the frames it sends; `None` when the file has no line for it.
    ///
    /// Implements: TOR-CAPAG-037
    #[must_use]
    pub fn sending_of(&self, card: &str) -> Option<Sending> {
        let line = self.sending.iter().find(|line| line.card == card);
        line.map(|line| line.send)
    }
}

impl Line {
    /// Whether the line is of this card and mode.
    ///
    /// Implements: TOR-CAPAG-010
    fn is_of(&self, card: &str, mode: Mode) -> bool {
        self.card == card && self.mode == mode
    }
}

/// The bytes of the regular file at `path`, which is opened once, so that the file looked at is the
/// one read. `O_NONBLOCK`: the open of a pipe would wait for its other end (fifo(7)), while the stop
/// signals are blocked. It changes nothing in the reads of a regular file (open(2)).
///
/// Implements: TOR-CAPAG-006
fn regular_file(path: &Path) -> io::Result<Vec<u8>> {
    let mut file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NONBLOCK)
        .open(path)?;
    if !file.metadata()?.is_file() {
        return Err(io::Error::other("no regular file"));
    }
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes)?;
    Ok(bytes)
}

/// A line of either form.
enum AnyLine {
    Recording(Line),
    Sending(SendingLine),
}

/// The line `bytes`, its line feed included, or what is wrong with it. The second field tells its
/// form.
///
/// Implements: TOR-CAPAG-006, TOR-CAPAG-037
fn decode_line(bytes: &[u8]) -> Result<AnyLine, String> {
    let bytes = bytes
        .strip_suffix(b"\n")
        .ok_or("the line has no line feed at its end")?;
    let text = str::from_utf8(bytes).map_err(|_| "the line holds a byte that is no ASCII")?;
    let mut fields = text.split(' ');
    let card = value(
        fields.next(),
        "card",
        "two groups of 4 lower case hex digits joined by a colon",
        |text| is_card(text).then_some(text),
    )?;
    let kind = fields.next();
    if kind.is_some_and(|field| field.starts_with("send=")) {
        let send = value(kind, "send", "launchtime or none", Sending::named)?;
        evidence_at_the_end(fields)?;
        return Ok(AnyLine::Sending(SendingLine {
            card: card.to_owned(),
            send,
        }));
    }
    let mode = value(kind, "mode", "adapter or host", Mode::named)?;
    value(
        fields.next(),
        "stamp_acc_ns",
        &format!("a decimal number up to {STAMP_ACC_MAX_NS} without a leading zero"),
        |text| decimal(text, STAMP_ACC_MAX_NS),
    )?;
    let timebase_ppb = value(
        fields.next(),
        "timebase_ppb",
        &format!("a decimal number up to {TIMEBASE_MAX_PPB} without a leading zero"),
        |text| decimal(text, TIMEBASE_MAX_PPB),
    )?;
    evidence_at_the_end(fields)?;
    Ok(AnyLine::Recording(Line {
        text: text.to_owned(),
        card: card.to_owned(),
        mode,
        timebase_ppb,
    }))
}

/// Checks that the evidence and nothing else is left of a line's `fields`.
///
/// Implements: TOR-CAPAG-006, TOR-CAPAG-037
fn evidence_at_the_end<'a>(mut fields: impl Iterator<Item = &'a str>) -> Result<(), String> {
    value(
        fields.next(),
        "evidence",
        &format!(
            "1 to {EVIDENCE_MAX_BYTES} characters of A-Z, a-z, 0-9, \".\", \"_\", \":\", \"/\", \"-\""
        ),
        |text| is_evidence(text).then_some(text),
    )?;
    if fields.next().is_some() {
        return Err("the line does not end after evidence".to_owned());
    }
    Ok(())
}

/// The value of `field`, which has to be `key=` and a text that `read` takes; `form` says in the
/// error what `read` takes.
///
/// Implements: TOR-CAPAG-006
fn value<'a, T>(
    field: Option<&'a str>,
    key: &str,
    form: &str,
    read: impl Fn(&'a str) -> Option<T>,
) -> Result<T, String> {
    let text = field
        .and_then(|field| field.strip_prefix(key)?.strip_prefix('='))
        .ok_or_else(|| format!("{key}= is not at its place, after one space"))?;
    read(text).ok_or_else(|| format!("the value of {key} is not {form}"))
}

/// Whether `text` is a card, `vvvv:dddd` (TOR-TXCAP-105).
///
/// Implements: TOR-CAPAG-006
fn is_card(text: &str) -> bool {
    let is_id = |id: &str| {
        id.len() == PCI_ID_DIGITS && id.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
    };
    text.split_once(':')
        .is_some_and(|(vendor, device)| is_id(vendor) && is_id(device))
}

/// The number `text` gives in decimal without a leading zero, when it is at most `max`
/// (TOR-TXCAP-105).
///
/// Implements: TOR-CAPAG-006
fn decimal(text: &str, max: u32) -> Option<u32> {
    let digits = text.bytes().all(|b| b.is_ascii_digit());
    let leading_zero = text.len() > 1 && text.starts_with('0');
    if !digits || leading_zero {
        return None;
    }
    // An empty text and a number above 32 bits give no value here.
    text.parse().ok().filter(|&number| number <= max)
}

/// Whether `text` is an evidence (TOR-TXCAP-105).
///
/// Implements: TOR-CAPAG-006
fn is_evidence(text: &str) -> bool {
    (1..=EVIDENCE_MAX_BYTES).contains(&text.len())
        && text
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._:/-".contains(&b))
}

#[cfg(test)]
mod tests;
