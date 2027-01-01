// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The result file of the analyzer (`scope-analyze --result`): its verdict on a recording, or on the
//! two recordings of a capture, with the reasons. The file is read and shown; nothing is judged by it.

mod dictionary;
mod lines;
mod placement;
mod read;

pub use dictionary::{ClassEntry, CodeEntry, Dictionary, DictionaryError, class_of};
pub use lines::Form;
pub use placement::{Fits, Pair, PlacedFrame, Placement};
pub use read::{ReadError, read};

use std::ops::Range;

use crate::frame::Net;

/// The form of the file this reader knows.
pub const FORM: u32 = 1;

/// What a reason says, in the order in which reasons are shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    /// The transmission is at fault.
    Failure,
    /// A check was not made, or a question stays open.
    NotJudged,
    /// An input file has a defect that leaves it unusable.
    InputError,
}

impl Kind {
    /// The kind of `word`.
    fn of(word: &str) -> Option<Self> {
        match word {
            "failure" => Some(Self::Failure),
            "not-judged" => Some(Self::NotJudged),
            "input-error" => Some(Self::InputError),
            _ => None,
        }
    }
}

/// An input file of the analyzer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Role {
    /// The configuration table.
    Table,
    /// The recording of a run on one capture.
    Capture,
    /// The recording of network A in a comparison.
    CaptureA,
    /// The recording of network B in a comparison.
    CaptureB,
}

impl Role {
    /// The role of `word`.
    fn of(word: &str) -> Option<Self> {
        match word {
            "table" => Some(Self::Table),
            "capture" => Some(Self::Capture),
            "capture-a" => Some(Self::CaptureA),
            "capture-b" => Some(Self::CaptureB),
            _ => None,
        }
    }
}

/// What the analyzer judged.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RunKind {
    /// One recording against the table.
    OneCapture,
    /// The recordings of networks A and B against each other.
    Comparison,
}

/// How the run ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    /// Every check passed.
    Pass,
    /// A check failed.
    Fail,
    /// No verdict, for the cause given.
    Error(String),
}

/// Where a reason holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Place {
    /// A frame.
    Frame {
        /// The recording of a comparison; `None` in a run on one capture.
        net: Option<Net>,
        /// Number of the frame in the recording, from 1.
        record: u32,
    },
    /// An entry of the schedule.
    Entry {
        /// Part of the recording.
        part: u32,
        /// Period of the part, from 0.
        period: u32,
        /// Index of the entry in the table, from 0.
        entry: u32,
    },
    /// A VL.
    Vl(u16),
    /// The whole run.
    Run,
    /// An input file.
    File(Role),
}

/// A whole result file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Judgement {
    /// Number of its form; the reasons are read for [`FORM`] alone.
    pub form: u32,
    /// Version of the dictionary it was written with.
    pub dictionary_version: u32,
    /// What was judged.
    pub run: RunKind,
    /// Network of a run on one capture; `None` for a comparison, and when a file of a higher form does
    /// not tell it.
    pub net: Option<Net>,
    /// Version of the analyzer; `None` for a higher form.
    pub tool: Option<String>,
    /// SHA-256 of each input; `None` for one the analyzer could not read.
    pub sums: Vec<(Role, Option<[u8; 32]>)>,
    /// How the run ended.
    pub verdict: Verdict,
    /// Its reasons; `None` for a higher form, whose lines this reader does not know.
    pub reasons: Option<Reasons>,
    /// Where the frames of a run on one capture lie in the schedule. `None` for a comparison, a higher
    /// form, a file without that line, and one that tells the places of more than one part.
    pub placement: Option<Placement>,
    /// The frames of A with their copies of B, in the order of the file; only a comparison has them.
    pub pairs: Vec<Pair>,
}

/// The reasons of a file, in its order: frames (A before B, by record), entries, VLs, the run, a file.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Reasons {
    /// The lines of the reasons.
    text: String,
    list: Vec<Reason>,
}

/// One reason; its words are in [`Reasons`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reason {
    /// What it says.
    pub kind: Kind,
    /// Where it holds.
    pub place: Place,
    /// Its code in the text.
    code: Range<usize>,
    /// Its requirement in the text.
    requirement: Range<usize>,
    /// Its values in the text, separated by blanks.
    values: Range<usize>,
}

impl Reasons {
    /// All of them.
    #[must_use]
    pub fn list(&self) -> &[Reason] {
        &self.list
    }

    /// The indices of those of the frame `record`; `net` as in [`Place::Frame`].
    #[must_use]
    pub fn of_frame(&self, net: Option<Net>, record: u32) -> Range<usize> {
        self.at(Place::Frame { net, record })
    }

    /// The indices of those at `place`; not for a VL, whose reasons lie in the order of the table.
    #[must_use]
    pub fn at(&self, place: Place) -> Range<usize> {
        let from = self.list.partition_point(|r| r.place < place);
        let rest = self.list.get(from..).unwrap_or(&[]);
        from..from + rest.partition_point(|r| r.place == place)
    }

    /// The code of `reason`, for example `IPV4-005`.
    #[must_use]
    pub fn code(&self, reason: &Reason) -> &str {
        self.words(&reason.code)
    }

    /// The requirement of `reason`.
    #[must_use]
    pub fn requirement(&self, reason: &Reason) -> &str {
        self.words(&reason.requirement)
    }

    /// The values of `reason`: key and text.
    pub fn values(&self, reason: &Reason) -> impl Iterator<Item = (&str, &str)> {
        let words = self.words(&reason.values).split(' ');
        words.filter_map(|w| w.split_once('='))
    }

    /// The value `key` of `reason`.
    #[must_use]
    pub fn value(&self, reason: &Reason, key: &str) -> Option<&str> {
        self.values(reason).find(|(k, _)| *k == key).map(|(_, v)| v)
    }

    fn words(&self, range: &Range<usize>) -> &str {
        self.text.get(range.clone()).unwrap_or("")
    }

    /// Adds the reason of the line `line`, which begins with the word `reason`.
    fn push(&mut self, line: &str, reason: &lines::ReasonLine) {
        let at = self.text.len();
        let within = |r: &Range<usize>| at + r.start..at + r.end;
        self.list.push(Reason {
            kind: reason.kind,
            place: reason.place,
            code: within(&reason.code),
            requirement: within(&reason.requirement),
            values: within(&reason.values),
        });
        self.text.push_str(line);
        self.text.push('\n');
    }
}
