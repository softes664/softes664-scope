// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! What the files of a run say of themselves: what they lack and what was lost while they were
//! recorded.

use std::fmt;

use super::{Net, Run};
use crate::table::TableError;

/// A fact of a run; `Display` gives `A: 3 frames not recorded`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Fact {
    /// What it says.
    pub kind: FactKind,
    /// The network it is of; `None` for one of the whole run and of a port without a network.
    pub net: Option<Net>,
}

/// What a fact says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FactKind {
    /// Frames the capture dropped.
    Drops {
        /// How many.
        n: u64,
    },
    /// The link of the port was lost.
    LinkLost {
        /// How often.
        n: u64,
    },
    /// The file ends inside a record or block, or a recording has a damaged block.
    FileTruncated {
        /// Frames read before that place.
        frames: u64,
    },
    /// The table cannot be read ([`Run::table_file`] names its file).
    TableUnusable(TableError),
    /// No frame on any channel.
    NoFrames,
    /// Frames stamped outside [`super::MIN_STAMP_NS`]..=[`super::MAX_STAMP_NS`] (a corrupt file), left
    /// out of the run.
    StampsDropped {
        /// How many.
        n: u64,
    },
    /// Frames were received on A and B, and the file has no offset between the port clocks.
    ClocksApart,
    /// No table.
    NoTable,
    /// No console log: the board's Lb and `late_max` are unknown.
    NoConsole,
    /// Console log without a `run` line or with `tpm` 0.
    ConsoleUnusable,
    /// The file does not say how many frames the capture dropped. About the whole file, or one per port
    /// without a count.
    DropsUnknown {
        /// Other ports of the file have a count.
        partly: bool,
    },
}

impl Fact {
    /// A fact of the whole run.
    #[must_use]
    pub fn of_run(kind: FactKind) -> Self {
        Self { kind, net: None }
    }

    /// A fact of network `net`, or of a port without one.
    #[must_use]
    pub fn of_net(kind: FactKind, net: Option<Net>) -> Self {
        Self { kind, net }
    }

    /// Its name in `info --json` (`docs/info-json.md`).
    #[must_use]
    pub fn key(&self) -> &'static str {
        match self.kind {
            FactKind::Drops { .. } => "drops",
            FactKind::LinkLost { .. } => "link_lost",
            FactKind::FileTruncated { .. } => "file_truncated",
            FactKind::TableUnusable(_) => "table_unusable",
            FactKind::NoFrames => "no_frames",
            FactKind::StampsDropped { .. } => "stamps_dropped",
            FactKind::ClocksApart => "clocks_apart",
            FactKind::NoTable => "no_table",
            FactKind::NoConsole => "no_console",
            FactKind::ConsoleUnusable => "console_unusable",
            FactKind::DropsUnknown { .. } => "drops_unknown",
        }
    }

    /// The words, without the network.
    #[must_use]
    pub fn text(&self) -> String {
        match self.kind {
            FactKind::Drops { n } => format!("{} not recorded", frames_text(n)),
            FactKind::LinkLost { n: 1 } => "link lost once".into(),
            FactKind::LinkLost { n } => format!("link lost {n} times"),
            FactKind::FileTruncated { frames } => {
                format!("file cut or damaged after {}", frames_text(frames))
            }
            FactKind::TableUnusable(e) => format!("table unusable: {e}"),
            FactKind::NoFrames => "no frames recorded".into(),
            FactKind::StampsDropped { n } => {
                format!("{} left out: impossible time stamp", frames_text(n))
            }
            FactKind::ClocksApart => "clocks of A and B not aligned".into(),
            FactKind::NoTable => "no table".into(),
            FactKind::NoConsole => "no console log".into(),
            FactKind::ConsoleUnusable => "console log unusable".into(),
            FactKind::DropsUnknown { partly: false } => {
                "lost frames unknown: the file has no counts".into()
            }
            FactKind::DropsUnknown { partly: true } => {
                "lost frames unknown: no count for this port".into()
            }
        }
    }

    /// Its place among the facts shown; `None` for one that only `pack` tells.
    fn place(&self) -> Option<u8> {
        match self.kind {
            FactKind::Drops { .. } => Some(0),
            FactKind::LinkLost { .. } => Some(1),
            FactKind::FileTruncated { .. }
            | FactKind::TableUnusable(_)
            | FactKind::NoFrames
            | FactKind::StampsDropped { .. } => Some(2),
            FactKind::ClocksApart => Some(3),
            FactKind::NoTable
            | FactKind::NoConsole
            | FactKind::ConsoleUnusable
            | FactKind::DropsUnknown { .. } => None,
        }
    }
}

impl fmt::Display for Fact {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(net) = self.net {
            write!(f, "{}: ", net.name())?;
        }
        f.write_str(&self.text())
    }
}

fn frames_text(n: u64) -> String {
    let s = if n == 1 { "" } else { "s" };
    format!("{n} frame{s}")
}

impl Run {
    /// The facts that the window and `info` show: frames not recorded, the link lost, what is wrong with
    /// the files, the clocks. What a file came without is not among them.
    #[must_use]
    pub fn shown_facts(&self) -> Vec<Fact> {
        let shown = self.facts.iter().filter(|f| f.place().is_some());
        let mut shown: Vec<Fact> = shown.copied().collect();
        shown.sort_by_key(Fact::place);
        shown
    }
}
