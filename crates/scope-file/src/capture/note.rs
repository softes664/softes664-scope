// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The two JSON files beside the recordings of a capture: the agent's [`Note`] and what the user
//! typed ([`User`]).

use std::fmt;

use scope_core::model::Net;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use toml::value::{Datetime, Offset};

/// The `format` of both files.
pub const FORMAT: u32 = 1;

/// What the agent knows of a capture and no recording holds (`NAME.capture.json`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Note {
    /// [`FORMAT`].
    pub format: u32,
    /// Version of the agent.
    pub agent: String,
    /// The End System captured.
    pub end_system: String,
    /// The speed the ports were set to, Mb/s.
    pub speed_mbps: u32,
    /// The ports, in the order of the capture.
    pub ports: Vec<Port>,
    /// The clocks of the ports; absent for one port and when they were not read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clocks: Option<Clocks>,
    /// When every card had the speed, before the first recorder started; UTC as in [`Port::started`].
    pub cards_set: String,
    /// When every card was put back; absent when one was not.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cards_back: Option<String>,
    /// The maximum size in MB at which the agent stopped the capture; absent for any other end.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reached_max_mb: Option<u32>,
    /// SHA-256 of the agent's configuration file, in hex.
    pub agent_toml_sha256: String,
}

/// A port of a [`Note`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Port {
    /// The network it is cabled to.
    #[serde(with = "NetName")]
    pub network: Net,
    /// Its name, as `if_name` in the recording.
    pub port: String,
    /// When its recorder was seen to record: UTC, as `2026-12-26T10:15:00.310Z`.
    pub started: String,
    /// When its recorder was seen to be gone; absent when that was not seen.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ended: Option<String>,
    /// Why it failed; absent when it did not.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failed: Option<String>,
}

/// The clock of each port minus that of the first one, ns, in the order of [`Note::ports`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Clocks {
    /// Read once every port had a frame.
    pub first: Vec<i64>,
    /// Read after the last frame.
    pub last: Vec<i64>,
    /// Error of one reading (either way), ns.
    pub error_ns: u64,
}

/// How [`Net`] stands in a note: `"A"` or `"B"`.
#[derive(Serialize, Deserialize)]
#[serde(remote = "Net")]
enum NetName {
    A,
    B,
}

/// What the user typed for a capture (`NAME.user.json`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct User {
    /// [`FORMAT`].
    pub format: u32,
    /// Free note.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// Expected periods of the run.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub periods: Option<u32>,
}

impl Default for User {
    /// Nothing typed.
    fn default() -> Self {
        Self {
            format: FORMAT,
            note: None,
            periods: None,
        }
    }
}

/// Why a [`Note`] or a [`User`] cannot be read.
#[derive(Debug)]
pub enum NoteError {
    /// Not JSON, or a field is missing or of another type.
    Json(serde_json::Error),
    /// Another `format` than [`FORMAT`].
    Format(u32),
    /// A time that is not one of [`Port::started`]'s form.
    Time(String),
}

impl fmt::Display for NoteError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Json(e) => e.fmt(f),
            Self::Format(n) => write!(f, "format {n}, expected {FORMAT}"),
            Self::Time(t) => write!(f, "{t:?} is no time in UTC"),
        }
    }
}

impl std::error::Error for NoteError {}

impl Note {
    /// Reads the note from the bytes of its file.
    ///
    /// # Errors
    /// [`NoteError`].
    pub fn from_json(json: &[u8]) -> Result<Self, NoteError> {
        let note: Self = parse(json)?;
        let bad = (note.ports.iter())
            .flat_map(|p| [Some(&p.started), p.ended.as_ref()])
            .flatten()
            .find(|t| utc_ns(t).is_none());
        bad.map_or(Ok(()), |t| Err(NoteError::Time(t.clone())))?;
        Ok(note)
    }

    /// When the first port started, UTC ns.
    #[must_use]
    pub fn started_ns(&self) -> Option<i64> {
        self.ports.iter().filter_map(|p| utc_ns(&p.started)).min()
    }

    /// When the last port ended, UTC ns.
    #[must_use]
    pub fn ended_ns(&self) -> Option<i64> {
        let ended = self.ports.iter().filter_map(|p| p.ended.as_deref());
        ended.filter_map(utc_ns).max()
    }
}

impl User {
    /// Reads what the user typed from the bytes of its file.
    ///
    /// # Errors
    /// [`NoteError`].
    pub fn from_json(json: &[u8]) -> Result<Self, NoteError> {
        parse(json)
    }
}

/// Reads a file of format [`FORMAT`]; the format first, since another one may have other fields.
fn parse<T: DeserializeOwned>(json: &[u8]) -> Result<T, NoteError> {
    #[derive(Deserialize)]
    struct Head {
        format: u32,
    }
    let head: Head = serde_json::from_slice(json).map_err(NoteError::Json)?;
    if head.format != FORMAT {
        return Err(NoteError::Format(head.format));
    }
    serde_json::from_slice(json).map_err(NoteError::Json)
}

/// The time `2026-12-26T10:15:00.310Z` as ns since the Unix epoch; `None` for another form.
fn utc_ns(text: &str) -> Option<i64> {
    // the date-time of TOML is that of RFC 3339
    let at: Datetime = text.parse().ok()?;
    let (date, time) = at.date.zip(at.time)?;
    if at.offset != Some(Offset::Z) {
        return None;
    }
    // days since 1970-01-01 (proleptic Gregorian, H. Hinnant), the year beginning in March
    let month = i64::from(date.month);
    let year = i64::from(date.year) - i64::from(month <= 2);
    let day_of_year = (153 * ((month + 9) % 12) + 2) / 5 + i64::from(date.day) - 1;
    let leap_days = year.div_euclid(4) - year.div_euclid(100) + year.div_euclid(400);
    let days = 365 * year + leap_days + day_of_year - 719_468;
    let minutes = 60 * (24 * days + i64::from(time.hour)) + i64::from(time.minute);
    let secs = 60 * minutes + i64::from(time.second.unwrap_or(0));
    secs.checked_mul(1_000_000_000)?
        .checked_add(i64::from(time.nanosecond.unwrap_or(0)))
}
