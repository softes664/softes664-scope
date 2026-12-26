// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The recorder's file, read as the agent reads it while it grows. Of a frame only its [`Print`],
//! its stamp and its mark are kept.

use std::fs::File;
use std::io::Read;
use std::path::Path;

use scope_file::pcapng::{Block, Growing, PcapngError};

use crate::sent::Print;

/// Bytes read at once.
const PIECE: usize = 1 << 18;

/// A frame recorded.
#[derive(Debug, Clone, Copy)]
pub struct Got {
    pub print: Print,
    /// Its stamp in the clock of the recording port, ns.
    pub stamp_ns: i64,
}

/// What the statistics block says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Totals {
    pub ifdrop: Option<u64>,
    pub osdrop: Option<u64>,
    pub losses: Option<u64>,
    pub damaged: Option<u64>,
}

/// What a recorder's file holds, up to an error in it.
#[derive(Debug, Default)]
pub struct Recording {
    pub card: Option<String>,
    pub set_up: Option<String>,
    pub frames: Vec<Got>,
    /// Index in `frames` and losses of each mark.
    pub marks: Vec<(usize, u64)>,
    pub totals: Option<Totals>,
    /// The statistics block ends the file.
    pub whole: bool,
    /// Why the file is read no further.
    pub error: Option<PcapngError>,
}

impl Recording {
    /// Reads the file at `path`; the error is one of opening or reading it.
    pub fn read(path: &Path) -> Result<Self, String> {
        let failed = |e| format!("{}: {e}", path.display());
        let mut file = File::open(path).map_err(failed)?;
        let mut piece = vec![0; PIECE];
        let mut growing = Growing::new();
        let mut recording = Self::default();
        loop {
            let n = file.read(&mut piece).map_err(failed)?;
            if n == 0 {
                break;
            }
            growing.push(&piece[..n]);
            if let Err(e) = recording.take(&mut growing) {
                recording.error = Some(e);
                break;
            }
        }
        recording.whole = growing.is_whole();
        Ok(recording)
    }

    /// Takes the blocks that are whole.
    fn take(&mut self, growing: &mut Growing) -> Result<(), PcapngError> {
        while let Some(block) = growing.next()? {
            match block {
                Block::Interface { card, comment, .. } => {
                    self.card = card;
                    self.set_up = comment;
                }
                Block::Frame {
                    stamp_ns,
                    data,
                    losses,
                } => {
                    if let Some(losses) = losses {
                        self.marks.push((self.frames.len(), losses));
                    }
                    self.frames.push(Got {
                        print: Print::of(&data),
                        stamp_ns,
                    });
                }
                Block::End {
                    ifdrop,
                    osdrop,
                    losses,
                    damaged,
                } => {
                    self.totals = Some(Totals {
                        ifdrop,
                        osdrop,
                        losses,
                        damaged,
                    });
                }
            }
        }
        Ok(())
    }
}
