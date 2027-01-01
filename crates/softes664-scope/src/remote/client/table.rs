// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The configuration table of a capture: read on this machine and decoded by the client,
//! which takes the speed of the capture from it.

use std::fmt;
use std::fs;
use std::path::Path;

use scope_core::table;

use super::session::Error;
use crate::remote::proto::{SPEEDS, speeds_text};

/// Why no capture can run with a table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BadTable {
    /// It does not decode.
    Format(table::TableError),
    /// It names no link speed.
    NoSpeed,
    /// It is for this speed, in Mb/s, which no capture supports.
    Speed(u32),
}

impl fmt::Display for BadTable {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Format(e) => e.fmt(f),
            Self::NoSpeed => f.write_str("the table has no link speed"),
            Self::Speed(mbps) => write!(
                f,
                "This table is for {mbps} Mb/s. Capture supports {}.",
                speeds_text()
            ),
        }
    }
}

/// A table that a capture can run with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CaptureTable {
    bytes: Vec<u8>,
    decoded: table::Table,
}

impl CaptureTable {
    /// Decodes the table `bytes`.
    ///
    /// # Errors
    /// It does not decode, or its speed is not one of a capture.
    pub fn decode(bytes: Vec<u8>) -> Result<Self, BadTable> {
        let decoded = table::parse(&bytes).map_err(BadTable::Format)?;
        match decoded.speed_mbps {
            mbps if SPEEDS.contains(&mbps) => Ok(Self { bytes, decoded }),
            0 => Err(BadTable::NoSpeed),
            mbps => Err(BadTable::Speed(mbps)),
        }
    }

    /// Reads and decodes the table file `path`.
    ///
    /// # Errors
    /// Reading the file, or [`Error::Table`] for the reasons of [`CaptureTable::decode`].
    pub fn read(path: &Path) -> Result<Self, Error> {
        let name = path.display();
        let bytes = fs::read(path).map_err(|e| Error::Io(format!("{name}: {e}")))?;
        Self::decode(bytes).map_err(|e| {
            Error::Table(match e {
                BadTable::Speed(_) => e.to_string(),
                _ => format!("{name}: {e}"),
            })
        })
    }

    /// Its bytes, as they were read.
    #[must_use]
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    /// The speed it is for, in Mb/s.
    #[must_use]
    pub fn speed_mbps(&self) -> u32 {
        self.decoded.speed_mbps
    }
}
