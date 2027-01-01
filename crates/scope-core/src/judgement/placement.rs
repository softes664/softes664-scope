// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! Where the frames of a recording lie in the schedule, and which frames of A and B are copies of each
//! other, as a result file tells it.

/// Whether a placement of the frames in the schedule fits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fits {
    /// One does.
    Yes,
    /// More than one does, and they differ in a pause.
    Several,
    /// None does.
    No,
    /// None was taken.
    NotTaken,
}

impl Fits {
    /// The meaning of `word`.
    pub(super) fn of(word: &str) -> Option<Self> {
        Some(match word {
            "yes" => Self::Yes,
            "several" => Self::Several,
            "no" => Self::No,
            "none" => Self::NotTaken,
            _ => return None,
        })
    }
}

/// The places of the frames of one recording.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Placement {
    /// Whether a placement fits. Places can be told also when none does.
    pub fits: Fits,
    /// How many entries of a period the recording can begin with; `None` when no places are told.
    pub openings: Option<u32>,
    /// The frames with a place, in the order of the file.
    pub frames: Vec<PlacedFrame>,
    /// The records of the frames whose place is not determined, in the order of the file.
    pub unplaced: Vec<u32>,
}

/// A frame and its entry of the schedule.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlacedFrame {
    /// Number of the frame in the recording, from 1.
    pub record: u32,
    /// Period of the entry, from 0.
    pub period: u32,
    /// Index of the entry among all entries of the table, from 0.
    pub entry: u32,
    /// Its stamp less the time of the entry, ns; below 0 for a frame before that time, `None` when it
    /// is not known.
    pub delay_ns: Option<i64>,
}

/// A frame of A and its copy of B. The time from A to B lies between the two limits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Pair {
    /// Number of the frame in the recording of A, from 1.
    pub a: u32,
    /// Number of the frame in the recording of B, from 1.
    pub b: u32,
    /// The least time, ns; below 0 when B is first.
    pub low_ns: i64,
    /// The most time, ns.
    pub high_ns: i64,
}
