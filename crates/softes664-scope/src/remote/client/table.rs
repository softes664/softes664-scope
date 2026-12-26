// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The configuration table of a capture: read here or on the agent's host, decoded by the client,
//! which takes the speed of the capture from it.

use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use base64::Engine as _;
use scope_core::table;

use super::session::{Error, Session};
use crate::remote::proto::{Command, SPEEDS, Start, speeds_text};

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

    /// Decodes the table `bytes`, called `name` in messages.
    ///
    /// # Errors
    /// [`Error::Table`], for the reasons of [`CaptureTable::decode`].
    pub fn new(bytes: Vec<u8>, name: &str) -> Result<Self, Error> {
        Self::decode(bytes).map_err(|e| {
            Error::Table(match e {
                BadTable::Speed(_) => e.to_string(),
                _ => format!("{name}: {e}"),
            })
        })
    }

    /// Reads the table file `path` of this machine.
    ///
    /// # Errors
    /// Reading the file, and as [`CaptureTable::new`].
    pub fn read(path: &Path) -> Result<Self, Error> {
        let name = path.display().to_string();
        let bytes = fs::read(path).map_err(|e| Error::Io(format!("{name}: {e}")))?;
        Self::new(bytes, &name)
    }

    /// The speed it is for, in Mb/s (the capture dialog; absent without `gui`).
    #[cfg(feature = "gui")]
    #[must_use]
    pub fn speed_mbps(&self) -> u32 {
        self.decoded.speed_mbps
    }
}

/// Where the table of a capture comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TableSource {
    /// Read on this machine already.
    Local(Box<CaptureTable>),
    /// A path on the agent's host, under a table root.
    Host(PathBuf),
}

/// What a client asks for with a `start`, the table and the reservation aside.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Request {
    /// Capture ports of one End System.
    pub ports: Vec<String>,
    /// Free text for the file.
    pub note: Option<String>,
    /// Expected periods of the run.
    pub periods: Option<u32>,
    /// Also keep a pcap of each port.
    pub pcap: bool,
    /// Also keep the recorder's own file of each port.
    pub recording: bool,
}

impl Request {
    /// The `start` with `table`, at its speed, in no reservation.
    #[must_use]
    pub fn with(self, table: &CaptureTable) -> Start {
        Start {
            table_b64: Some(base64::engine::general_purpose::STANDARD.encode(&table.bytes)),
            ..self.at_speed(table.decoded.speed_mbps)
        }
    }

    /// The `start` without a table, at `mbps`, in no reservation.
    #[must_use]
    pub fn at_speed(self, mbps: u32) -> Start {
        Start {
            ports: self.ports,
            table_b64: None,
            speed_mbps: mbps,
            note: self.note,
            periods: self.periods,
            reservation: None,
            pcap: self.pcap,
            recording: self.recording,
        }
    }
}

impl Session {
    /// The table of `source`, from the agent when it is there. `abort` ends the transfer.
    ///
    /// # Errors
    /// The agent's refusal, a transfer that fails or is aborted, and as [`CaptureTable::new`].
    pub fn table(
        &mut self,
        source: TableSource,
        abort: &AtomicBool,
    ) -> Result<CaptureTable, Error> {
        let path = match source {
            TableSource::Local(table) => return Ok(*table),
            TableSource::Host(path) => path.display().to_string(),
        };
        CaptureTable::new(self.table_bytes(&path, abort)?, &path)
    }

    /// The bytes of the table at `path` on the agent's host. `abort` ends the transfer.
    ///
    /// # Errors
    /// The agent's refusal, or a transfer that fails or is aborted.
    pub fn table_bytes(&mut self, path: &str, abort: &AtomicBool) -> Result<Vec<u8>, Error> {
        let mut bytes = Vec::new();
        let cmd = Command::Table { path: path.into() };
        self.payload(&cmd, path, &mut bytes, path, abort)?;
        Ok(bytes)
    }
}
