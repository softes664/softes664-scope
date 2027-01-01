// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The reasons of a run: collected by the checks in any order, written in the one of the result
//! file (TOR-TXCAP-141).
//!
//! A run may give several reasons per frame of a long capture, so a reason takes 16 bytes beside
//! the text of its values, and that text lies in pieces that are never moved.

use std::fmt;
use std::io::{self, Write};

use super::codes::{Code, Form, Kind, When};
use crate::cli::{Net, Role};
use crate::out::Stamp;

/// The bytes of a piece of the texts, and the most the text of one reason takes of the next one.
const PIECE_BYTES: usize = 16 << 20;

/// Where a reason stands. The order of the places is that of the lines.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Place {
    /// The record of this number in the capture of the run, from 1.
    Frame(u64),
    /// The record of this number in the capture of this network of a comparison.
    Compared(Net, u64),
    /// A TX entry of the schedule.
    Entry {
        /// The number of its period, from 0.
        period: u64,
        /// Its index in the entries of the table.
        entry: u16,
    },
    /// A VL of the table.
    Vl {
        /// The index of its record.
        index: u16,
        /// Its identifier.
        id: u16,
    },
    /// The run.
    Run,
    /// The input file of this role.
    File(Role),
}

impl Place {
    /// The place as one number, of the same order: two bits for the kind (a frame, an entry, a VL,
    /// the run or a file), two for the network or none, then the number of the record, the entry in
    /// its period, the VL or the file.
    fn rank(self) -> u64 {
        const NUMBER: u64 = (1 << RANK_NUMBER_BITS) - 1;
        let (kind, network, number) = match self {
            // No file has as many records.
            Place::Frame(record) => (0, 0, record.min(NUMBER)),
            Place::Compared(Net::A, record) => (0, 1, record.min(NUMBER)),
            Place::Compared(Net::B, record) => (0, 2, record.min(NUMBER)),
            // Nor does one have as many periods.
            Place::Entry { period, entry } => {
                let period = period.min(NUMBER >> u16::BITS);
                (1, 0, period << u16::BITS | u64::from(entry))
            }
            Place::Vl { index, id } => (2, 0, u64::from(index) << u16::BITS | u64::from(id)),
            Place::Run => (3, 0, 0),
            Place::File(Role::Table) => (3, 0, 1),
            Place::File(Role::Capture) => (3, 0, 2),
            Place::File(Role::CaptureA) => (3, 0, 3),
            Place::File(Role::CaptureB) => (3, 0, 4),
        };
        kind << 62 | network << RANK_NUMBER_BITS | number
    }

    /// The place of the rank `rank`.
    fn of_rank(rank: u64) -> Place {
        let number = rank & ((1 << RANK_NUMBER_BITS) - 1);
        match (rank >> 62, rank >> RANK_NUMBER_BITS & 3) {
            (0, 0) => Place::Frame(number),
            (0, 1) => Place::Compared(Net::A, number),
            (0, _) => Place::Compared(Net::B, number),
            (1, _) => {
                let [.., high, low] = number.to_be_bytes();
                Place::Entry {
                    period: number >> u16::BITS,
                    entry: u16::from_be_bytes([high, low]),
                }
            }
            (2, _) => {
                let [.., high, low, id_high, id_low] = number.to_be_bytes();
                Place::Vl {
                    index: u16::from_be_bytes([high, low]),
                    id: u16::from_be_bytes([id_high, id_low]),
                }
            }
            (_, _) => match number {
                0 => Place::Run,
                1 => Place::File(Role::Table),
                2 => Place::File(Role::Capture),
                3 => Place::File(Role::CaptureA),
                _ => Place::File(Role::CaptureB),
            },
        }
    }
}

/// The bits of a rank that hold a number.
const RANK_NUMBER_BITS: u32 = 60;

/// Implements: TOR-TXCAP-141
impl fmt::Display for Place {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Place::Frame(record) => write!(f, "frame {record}"),
            Place::Compared(net, record) => write!(f, "frame {} {record}", net.name()),
            // The frames of a run lie in one part.
            Place::Entry { period, entry } => write!(f, "entry 1 {period} {entry}"),
            Place::Vl { id, .. } => write!(f, "vl 0x{id:04x}"),
            Place::Run => f.write_str("run"),
            Place::File(role) => write!(f, "file {}", role.name()),
        }
    }
}

/// A value of a reason; its form is the one of the key it is given for (TOR-TXCAP-157).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Value {
    /// A number of any kind: decimal, or in hex with the digits of the key's form.
    Number(i128),
    /// A MAC address.
    Mac([u8; 6]),
    /// An IPv4 address.
    Ip([u8; 4]),
    /// A time as a stamp of the capture, `None` for one that is not known. One below 0 is not
    /// known either, as no stamp shows it.
    Time(Option<Stamp>),
}

impl<T: Into<i128>> From<T> for Value {
    fn from(number: T) -> Value {
        Value::Number(number.into())
    }
}

impl Value {
    /// The number of some things in memory, or a size of them.
    #[must_use]
    pub fn count(n: usize) -> Value {
        // A size of memory has 64 bits at most.
        Value::Number(i128::try_from(n).unwrap_or(i128::MAX))
    }

    /// Writes the value in the form `form`.
    ///
    /// Implements: TOR-TXCAP-157
    fn write(self, out: &mut impl Write, form: Form) -> io::Result<()> {
        match (self, form) {
            (Value::Number(n), Form::Hex2) => write!(out, "0x{n:02x}"),
            (Value::Number(n), Form::Hex4 | Form::Vl) => write!(out, "0x{n:04x}"),
            (Value::Number(n), Form::Hex8) => write!(out, "0x{n:08x}"),
            (Value::Number(n), _) => write_number(out, n),
            (Value::Mac([a, b, c, d, e, f]), _) => {
                write!(out, "{a:02x}:{b:02x}:{c:02x}:{d:02x}:{e:02x}:{f:02x}")
            }
            (Value::Ip([a, b, c, d]), _) => write!(out, "{a}.{b}.{c}.{d}"),
            (Value::Time(Some(stamp)), _) if stamp.ns >= 0 => write!(out, "{stamp}"),
            (Value::Time(_), _) => out.write_all(b"none"),
        }
    }
}

/// Writes `n` in decimal. A number of 64 bits takes a fraction of the time of one of 128, and a
/// long run may write tens of millions.
pub(crate) fn write_number(out: &mut impl Write, n: i128) -> io::Result<()> {
    match i64::try_from(n) {
        Ok(n) => write!(out, "{n}"),
        Err(_) => write!(out, "{n}"),
    }
}

/// One reason.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Entry {
    /// The [rank](Place::rank) of its place.
    rank: u64,
    /// Where the text of its values begins in its piece.
    at: u32,
    /// The piece.
    piece: u16,
    code: Code,
}

/// The reasons of a run or of a check. One made by `default` takes none and forms no text, for a
/// run without a result file.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Reasons {
    wanted: bool,
    /// The words about the placement that hold in the run, when they are known.
    holds: Option<Vec<When>>,
    entries: Vec<Entry>,
    /// The texts of the values, ` KEY=VALUE` each, a line feed after those of a reason.
    pieces: Vec<Vec<u8>>,
}

impl Reasons {
    /// No reason yet; it takes them when they are `wanted`.
    #[must_use]
    pub fn new(wanted: bool) -> Reasons {
        Reasons {
            wanted,
            ..Reasons::default()
        }
    }

    /// No reason yet; it takes those of a run in which, of the words about the placement
    /// ([`When::is_of_placement`]), only `holds` hold.
    #[must_use]
    pub fn of_run(holds: Vec<When>) -> Reasons {
        Reasons {
            wanted: true,
            holds: Some(holds),
            ..Reasons::default()
        }
    }

    /// Takes from now on the reasons too of the codes that need `word`, one about the placement of
    /// the run.
    pub(crate) fn hold(&mut self, word: When) {
        if let Some(holds) = &mut self.holds {
            holds.push(word);
        }
    }

    /// Whether `code` belongs to the run, as far as its placement tells.
    ///
    /// Implements: TOR-TXCAP-161
    fn has(&self, code: Code) -> bool {
        let Some(holds) = &self.holds else {
            return true;
        };
        let mut when = code.facts().when.iter();
        when.all(|word| !word.is_of_placement() || holds.contains(word))
    }

    /// Whether it takes any, so that a loop for reasons alone can be left out.
    #[must_use]
    pub fn wanted(&self) -> bool {
        self.wanted
    }

    /// Whether it holds none.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Takes the reason `code` at `place` with its `values`, those of the keys of the dictionary
    /// in their order, unless the code is judged only in a run with another placement. So a check
    /// gives each reason it finds and asks nothing of the placement; what a code needs of its frame
    /// or datagram the check knows alone.
    ///
    /// Implements: TOR-TXCAP-141, TOR-TXCAP-161
    pub fn add(&mut self, code: Code, place: Place, values: &[Value]) {
        if !self.wanted || !self.has(code) {
            return;
        }
        let is_full = |p: &Vec<u8>| p.len() >= PIECE_BYTES;
        if self.pieces.last().is_none_or(is_full) {
            self.pieces.push(Vec::new());
        }
        // 2^16 pieces are 1 TiB, and a piece ends soon after its 16 MiB.
        let piece = u16::try_from(self.pieces.len().saturating_sub(1)).unwrap_or(u16::MAX);
        let Some(text) = self.pieces.last_mut() else {
            return;
        };
        let at = u32::try_from(text.len()).unwrap_or(u32::MAX);
        for (value, (key, form)) in values.iter().zip(code.facts().values) {
            // A write to memory does not fail.
            text.push(b' ');
            text.extend_from_slice(key.as_bytes());
            text.push(b'=');
            let _ = value.write(text, *form);
        }
        text.push(b'\n');
        self.entries.push(Entry {
            rank: place.rank(),
            at,
            piece,
            code,
        });
    }

    /// Takes the reasons of `other` too, whatever holds in the run: `other` has asked.
    pub fn append(&mut self, other: Reasons) {
        if other.entries.is_empty() {
            return;
        }
        let before = u16::try_from(self.pieces.len()).unwrap_or(u16::MAX);
        self.pieces.extend(other.pieces);
        let moved = |e: Entry| Entry {
            piece: e.piece.saturating_add(before),
            ..e
        };
        self.entries.extend(other.entries.into_iter().map(moved));
    }

    /// Writes a line per reason, by their places and at one place by their codes.
    ///
    /// # Errors
    /// Those of `out`.
    ///
    /// Implements: TOR-TXCAP-141
    pub fn write(&mut self, out: &mut impl Write) -> io::Result<()> {
        self.entries.sort_unstable_by_key(|e| (e.rank, e.code));
        for entry in &self.entries {
            let facts = entry.code.facts();
            let kind = match facts.kind {
                Kind::Failure => "failure",
                Kind::InputError => "input-error",
                Kind::NotJudged => "not-judged",
            };
            for word in ["reason ", kind, " ", facts.text] {
                out.write_all(word.as_bytes())?;
            }
            let (uid, place) = (facts.uid, Place::of_rank(entry.rank));
            write!(out, " TOR-TXCAP-{uid:03} {place}")?;
            let piece = self.pieces.get(usize::from(entry.piece));
            let from = usize::try_from(entry.at).unwrap_or(usize::MAX);
            let values = piece.and_then(|p| p.get(from..)).unwrap_or_default();
            let values = values.split_inclusive(|b| *b == b'\n').next();
            out.write_all(values.unwrap_or(b"\n"))?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
