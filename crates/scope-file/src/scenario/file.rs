// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The scenario file (`scenarios.toml`): defaults, then one `[[scenario]]` per scenario with its
//! ID, version, faults and what the analyzer is expected to find.

use std::collections::{BTreeMap, HashSet};
use std::fmt;
use std::fs;
use std::io;
use std::net::Ipv4Addr;
use std::path::{Path, PathBuf};

use scope_core::frame::Net;
use scope_core::judgement::Dictionary;
use scope_core::table::{self, NETWORK_A, NETWORK_B, TableError};
use serde::{Deserialize, Deserializer};

use super::{Fault, Scenario};
use crate::results::Slot;
use crate::synth::{self, Data};
use crate::traffic::SPEEDS_MBPS;

/// Table name of `tx_100`'s table with every VL on networks A and B ([`synth::table_bytes`]).
pub(crate) const SYNTH_TABLE: &str = "synth:tx_100_ab";

/// How many reasons of each code a run of the analyzer gives; a code with none is left out.
pub type Codes = BTreeMap<String, u32>;

/// What the three runs of the analyzer on the recordings of a scenario find; a run without a code
/// passes.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Expected {
    /// The run on the recording of A.
    #[serde(rename = "A")]
    pub a: Codes,
    /// The run on the recording of B.
    #[serde(rename = "B")]
    pub b: Codes,
    /// The comparison of the two.
    #[serde(rename = "AB")]
    pub ab: Codes,
}

impl Expected {
    /// The codes of the run `slot`.
    #[must_use]
    pub fn of(&self, slot: Slot) -> &Codes {
        match slot {
            Slot::A => &self.a,
            Slot::B => &self.b,
            Slot::Ab => &self.ab,
        }
    }

    /// Itself with every code known and the zero counts left out.
    fn checked(mut self) -> Result<Self, FileErrorKind> {
        for codes in [&mut self.a, &mut self.b, &mut self.ab] {
            let mut names = codes.keys();
            if let Some(code) = names.find(|c| Dictionary::embedded().code(c).is_none()) {
                return Err(invalid(format!("result: unknown code {code:?}")));
            }
            codes.retain(|_, n| *n > 0);
        }
        Ok(self)
    }
}

/// One scenario of a scenario file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// Stable ID (`FS-02`): letters, digits, `-` and `_`; never reused for other faults.
    pub id: String,
    /// Version, from 1; a scenario changes only with a new version.
    pub version: u32,
    /// What the scenario does, one line.
    pub title: String,
    /// ARINC 664 P7 clause numbers the scenario exercises (`-` for none).
    pub clause: String,
    /// Label of the receiving End System's health counter the scenario should raise.
    pub es_counter: String,
    /// The table, periods and faults.
    pub scenario: Scenario,
    /// The recording of A holds the frames of B and back.
    pub swap_ports: bool,
    /// What the analyzer finds; `None` for a schedule that is only sent.
    pub result: Option<Expected>,
    /// Why a reason may stand at a place that no fault touched.
    pub elsewhere: Option<String>,
    /// What no run of the analyzer finds of this fault.
    pub gap: Option<String>,
    /// The bench fact the expectation waits for: what a bench run finds is told, but fails nothing.
    pub pending_bench: Option<String>,
    /// Why the bench cannot play the scenario: it is synthetic only, and a bench run skips it.
    /// Never set together with `pending_bench`.
    pub bench: Option<String>,
}

/// Why a scenario file cannot be used, and the scenario it is about.
#[derive(Debug)]
pub struct FileError {
    /// ID of the scenario at fault (`scenario[3]` when it has none); `None` for the file.
    pub scenario: Option<String>,
    /// What is wrong.
    pub kind: FileErrorKind,
}

/// What is wrong with a scenario file or one of its scenarios ([`FileError::kind`]).
#[derive(Debug)]
pub enum FileErrorKind {
    /// The scenario file cannot be read.
    Read {
        /// The file.
        path: PathBuf,
        /// Why.
        error: io::Error,
    },
    /// The file is not TOML, or not the shape of a scenario file.
    Syntax(Box<toml::de::Error>),
    /// A scenario, or its fault `fault`, has an unknown key, misses a field or holds a value of
    /// the wrong kind.
    Shape {
        /// Index of the fault; `None` for the scenario's own fields.
        fault: Option<usize>,
        /// The error.
        error: Box<toml::de::Error>,
    },
    /// The table file a scenario names cannot be read.
    TableRead {
        /// The table file.
        path: PathBuf,
        /// Why.
        error: io::Error,
    },
    /// The table a scenario names is not a configuration table.
    Table {
        /// The name the scenario gives.
        name: String,
        /// Why.
        error: TableError,
    },
    /// Another rule of the file broken, said in words.
    Invalid(String),
}

impl fmt::Display for FileErrorKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Read { path, error } => write!(f, "{}: {error}", path.display()),
            Self::Syntax(e) => write!(f, "{e}"),
            Self::Shape { fault: None, error } => f.write_str(error.message()),
            Self::Shape {
                fault: Some(i),
                error,
            } => write!(f, "faults[{i}]: {}", error.message()),
            Self::TableRead { path, error } => write!(f, "table {}: {error}", path.display()),
            Self::Table { name, error } => write!(f, "table {name}: {error}"),
            Self::Invalid(m) => f.write_str(m),
        }
    }
}

impl fmt::Display for FileError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.scenario {
            Some(id) => write!(f, "{id}: {}", self.kind),
            None => write!(f, "{}", self.kind),
        }
    }
}

impl std::error::Error for FileError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match &self.kind {
            FileErrorKind::Read { error, .. } | FileErrorKind::TableRead { error, .. } => {
                Some(error)
            }
            FileErrorKind::Syntax(error) | FileErrorKind::Shape { error, .. } => Some(&**error),
            FileErrorKind::Table { error, .. } => Some(error),
            FileErrorKind::Invalid(_) => None,
        }
    }
}

/// Reads and parses the scenario file at `path`; table paths count from its folder.
///
/// # Errors
/// A [`FileError`] when the file cannot be read, or as [`parse`].
pub fn load(path: &Path) -> Result<Vec<Entry>, FileError> {
    let text = fs::read_to_string(path).map_err(|error| FileError {
        scenario: None,
        kind: FileErrorKind::Read {
            path: path.to_owned(),
            error,
        },
    })?;
    parse(&text, path.parent().unwrap_or(Path::new(".")))
}

/// Parses a scenario file's `text`, in file order; a table path counts from `dir`.
///
/// # Errors
/// A [`FileError`] naming the scenario for a syntax error, an unknown key or fault kind, a
/// missing field, an empty ID or one with other characters than ASCII letters, digits, `-` and
/// `_`, a duplicate ID, a version 0, periods 0, a speed no table has, a code that is not in the
/// [`Dictionary`], a `result` that leaves out a run, a table that cannot be read, an empty `bench` or
/// `elsewhere`, `bench` together with `pending_bench`, a control character (a line break, a tab) in
/// `title` or `bench`, or no table or periods from the scenario or the defaults.
pub fn parse(text: &str, dir: &Path) -> Result<Vec<Entry>, FileError> {
    let raw: RawFile = toml::from_str(text).map_err(|e| FileError {
        scenario: None,
        kind: FileErrorKind::Syntax(Box::new(e)),
    })?;
    let mut ids = HashSet::new();
    let mut out = Vec::with_capacity(raw.scenario.len());
    for (i, v) in raw.scenario.into_iter().enumerate() {
        let name = v
            .get("id")
            .and_then(toml::Value::as_str)
            .map_or_else(|| format!("scenario[{i}]"), str::to_owned);
        let err = |kind| FileError {
            scenario: Some(name.clone()),
            kind,
        };
        let e = entry(v, &raw.defaults, dir).map_err(err)?;
        if !ids.insert(e.id.clone()) {
            return Err(err(invalid("ID used twice")));
        }
        out.push(e);
    }
    Ok(out)
}

/// An [`FileErrorKind::Invalid`] saying `message`.
fn invalid(message: impl Into<String>) -> FileErrorKind {
    FileErrorKind::Invalid(message.into())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawFile {
    #[serde(default)]
    defaults: Defaults,
    #[serde(default)]
    scenario: Vec<toml::Value>,
}

/// Fields a scenario takes from `[defaults]` unless it sets them.
#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct Defaults {
    table: Option<String>,
    periods: Option<u32>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawScenario {
    id: String,
    version: u32,
    title: String,
    clause: String,
    es_counter: String,
    table: Option<String>,
    periods: Option<u32>,
    /// Link speed put into the table, Mb/s; the table's own when left out.
    speed: Option<u32>,
    #[serde(default)]
    faults: Vec<toml::Value>,
    result: Option<Expected>,
    elsewhere: Option<String>,
    gap: Option<String>,
    pending_bench: Option<String>,
    bench: Option<String>,
    #[serde(default)]
    swap_ports: bool,
}

/// The [`Entry`] of one `[[scenario]]` table `v`.
fn entry(v: toml::Value, d: &Defaults, dir: &Path) -> Result<Entry, FileErrorKind> {
    let r: RawScenario = v.try_into().map_err(|e| FileErrorKind::Shape {
        fault: None,
        error: Box::new(e),
    })?;
    if r.id.is_empty() {
        return Err(invalid("empty id"));
    }
    if !r
        .id
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return Err(invalid(format!(
            "id {:?}: only letters, digits, - and _ (it names files)",
            r.id
        )));
    }
    if r.version == 0 {
        return Err(invalid("version 0 (versions count from 1)"));
    }
    one_line("title", &r.title)?;
    one_line("bench", r.bench.as_deref().unwrap_or_default())?;
    let table_name = r.table.as_ref().or(d.table.as_ref());
    let table_name = table_name.ok_or_else(|| invalid("no table"))?;
    let periods = r
        .periods
        .or(d.periods)
        .ok_or_else(|| invalid("no periods"))?;
    if periods == 0 {
        return Err(invalid("periods 0"));
    }
    let mut faults = Vec::with_capacity(r.faults.len());
    for (i, f) in r.faults.into_iter().enumerate() {
        let f: Fault = f.try_into().map_err(|e| FileErrorKind::Shape {
            fault: Some(i),
            error: Box::new(e),
        })?;
        faults.push(f);
    }
    let result = r.result.map(Expected::checked).transpose()?;
    if r.pending_bench.is_some() && r.bench.is_some() {
        return Err(invalid(
            "pending_bench and bench together (a scenario either waits for the bench or cannot \
             be played on it)",
        ));
    }
    not_empty("bench", r.bench.as_deref())?;
    not_empty("elsewhere", r.elsewhere.as_deref())?;
    Ok(Entry {
        id: r.id,
        version: r.version,
        title: r.title,
        clause: r.clause,
        es_counter: r.es_counter,
        scenario: Scenario {
            table: with_speed(resolve_table(table_name, dir)?, r.speed)?,
            periods,
            data: Data::Offsets,
            faults,
        },
        swap_ports: r.swap_ports,
        result,
        elsewhere: r.elsewhere,
        gap: r.gap,
        pending_bench: r.pending_bench,
        bench: r.bench,
    })
}

/// Checks that `value` of `key` has no control character: lists of the scenarios give one a line,
/// its fields separated by tabs.
fn one_line(key: &str, value: &str) -> Result<(), FileErrorKind> {
    if value.chars().any(char::is_control) {
        return Err(invalid(format!(
            "{key} {value:?}: no line break, tab or other control character"
        )));
    }
    Ok(())
}

/// Checks that `value` of `key`, a reason, says something.
fn not_empty(key: &str, value: Option<&str>) -> Result<(), FileErrorKind> {
    match value {
        Some(v) if v.trim().is_empty() => Err(invalid(format!("{key} is empty (say why)"))),
        _ => Ok(()),
    }
}

/// The bytes of table `name`: [`SYNTH_TABLE`] or a path relative to `dir`, checked to parse.
fn resolve_table(name: &str, dir: &Path) -> Result<Vec<u8>, FileErrorKind> {
    let b = if name == SYNTH_TABLE {
        synth::table_bytes()
    } else if name.starts_with("synth:") {
        return Err(invalid(format!(
            "table {name:?}: unknown (the synthetic one is {SYNTH_TABLE:?})"
        )));
    } else {
        let path = dir.join(name);
        fs::read(&path).map_err(|error| FileErrorKind::TableRead { path, error })?
    };
    table::parse(&b).map_err(|error| FileErrorKind::Table {
        name: name.to_owned(),
        error,
    })?;
    Ok(b)
}

/// The table `b` with the link speed `speed`, or as it is without one.
fn with_speed(mut b: Vec<u8>, speed: Option<u32>) -> Result<Vec<u8>, FileErrorKind> {
    if let Some(mbps) = speed {
        if !SPEEDS_MBPS.contains(&mbps) {
            return Err(invalid(format!(
                "speed {mbps} (a table has 10, 100 or 1000 Mb/s)"
            )));
        }
        synth::set_speed(&mut b, mbps);
    }
    Ok(b)
}

/// `count` that the file leaves out.
pub(super) fn one() -> u32 {
    1
}

/// Bytes of two hexadecimal digits each, one at least, with one space between two bytes or none.
pub(super) fn de_hex<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<u8>, D::Error> {
    let s = String::deserialize(d)?;
    hex_bytes(&s).ok_or_else(|| {
        serde::de::Error::custom(format!(
            "{s:?}, expected bytes of two hexadecimal digits, one space between bytes or none"
        ))
    })
}

/// The bytes written in `text` as [`de_hex`] takes them; `None` for another form.
pub(super) fn hex_bytes(text: &str) -> Option<Vec<u8>> {
    let digit = |b: u8| char::from(b).to_digit(16);
    let mut out = Vec::new();
    for group in text.split(' ') {
        if group.is_empty() {
            return None;
        }
        for pair in group.as_bytes().chunks(2) {
            let &[high, low] = pair else { return None };
            out.push(u8::try_from(digit(high)? * 16 + digit(low)?).ok()?);
        }
    }
    Some(out)
}

/// A network, `"A"` or `"B"`.
pub(super) fn de_net<'de, D: Deserializer<'de>>(d: D) -> Result<Net, D::Error> {
    match String::deserialize(d)?.as_str() {
        "A" => Ok(Net::A),
        "B" => Ok(Net::B),
        s => Err(serde::de::Error::custom(format!(
            "network {s:?}, expected \"A\" or \"B\""
        ))),
    }
}

/// The same for a key that may be left out.
pub(super) fn de_some_net<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Net>, D::Error> {
    de_net(d).map(Some)
}

/// An IPv4 address in dotted form.
pub(super) fn de_ipv4<'de, D: Deserializer<'de>>(d: D) -> Result<[u8; 4], D::Error> {
    let s = String::deserialize(d)?;
    s.parse::<Ipv4Addr>()
        .map(|a| a.octets())
        .map_err(|_| serde::de::Error::custom(format!("{s:?} is no IPv4 address")))
}

/// Table network bits from `"A"`, `"B"` or `"AB"`.
pub(super) fn de_networks<'de, D: Deserializer<'de>>(d: D) -> Result<u8, D::Error> {
    match String::deserialize(d)?.as_str() {
        "A" => Ok(NETWORK_A),
        "B" => Ok(NETWORK_B),
        "AB" => Ok(NETWORK_A | NETWORK_B),
        s => Err(serde::de::Error::custom(format!(
            "networks {s:?}, expected \"A\", \"B\" or \"AB\""
        ))),
    }
}

#[cfg(test)]
mod tests;
