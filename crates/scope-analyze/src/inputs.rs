// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The input errors of the table, a capture and the limits they give, from the errors and
//! diagnostics of their modules (TOR-TXCAP-003, 004, 011, 096 to 098).
//!
//! [`table()`] and [`capture()`] decode a file and refuse it with an [`InputError`] when it departs
//! from its form. Of several departures one is named: in a table the first of the header, then of
//! the VL, port and entry records, each in the order its decoder looks at the fields, a rule
//! between the records after the form; in a capture the first of [`pcapng::decode`], then the snap
//! length, whose bound comes from the table, then the first record longer than it. [`limits()`]
//! refuses the two together.
//!
//! [`InputError`] shows the cause of the `ERROR` line; that of a command line is
//! [`Refused`](crate::cli::Refused).

use std::fmt;

use scope_decode::table::{
    self, Table, TableDiagnostic, TableDiagnosticKind, TableError, TablePlace,
};

use crate::cli::{Net, Role};
use crate::limits::{self, Limits, LimitsError};
use crate::pcapng::{self, Capture, PcapngError, Record, Setup};
use crate::rules::{self, RuleDiagnostic, RuleKind};

/// The least snap length of a capture above the largest Lmax of the table (TOR-TXCAP-004): a frame
/// a little longer than its Lmax is still captured whole.
const SNAPLEN_ABOVE_LMAX_BYTES: u32 = 18;

/// Why the input files refuse the run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputError {
    /// The file of this role cannot be read.
    Unreadable(Role),
    /// The table cannot be read as a table of format version 6.
    Table(TableError),
    /// The table departs from its format at a place.
    TableAt(TableDiagnostic),
    /// The table breaks a rule between its records at a place.
    TableRule(RuleDiagnostic),
    /// The capture of this role departs from its form at a place.
    Capture(Role, PcapngError),
    /// The snap length of a capture could cut a frame of the table.
    Snaplen {
        /// The role of the capture.
        role: Role,
        /// The snap length.
        snaplen: u32,
        /// The least the table asks for.
        least: u32,
    },
    /// A record of a capture is longer than its snap length, which bounds every record.
    AboveSnaplen {
        /// The role of the capture.
        role: Role,
        /// The number of the record.
        record: u64,
        /// Its captured length.
        captured: usize,
        /// The snap length.
        snaplen: u32,
    },
    /// The table and the clock data of the capture give no limits to judge the network by.
    Limits {
        /// The network.
        net: Net,
        /// Why.
        cause: LimitsError,
    },
}

impl fmt::Display for InputError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            InputError::Unreadable(role) => write!(f, "{} unreadable", role.name()),
            InputError::Table(e) => table_error(f, *e),
            InputError::TableAt(d) => {
                table_place(f, d.place)?;
                table_cause(f, d.kind)
            }
            InputError::TableRule(d) => {
                table_place(f, d.place)?;
                rule_cause(f, d.kind)
            }
            InputError::Capture(role, e) => write!(f, "{} {e}", role.name()),
            InputError::Snaplen {
                role,
                snaplen,
                least,
            } => write!(
                f,
                "{} snaplen {snaplen}, expected 0 or at least {least}, the largest lmax of the \
                 table + {SNAPLEN_ABOVE_LMAX_BYTES}",
                role.name()
            ),
            InputError::AboveSnaplen {
                role,
                record,
                captured,
                snaplen,
            } => write!(
                f,
                "{} record {record} has {captured} captured bytes, expected at most the snaplen \
                 {snaplen}",
                role.name()
            ),
            InputError::Limits { net, cause } => limits_error(f, *net, *cause),
        }
    }
}

impl std::error::Error for InputError {}

/// The cause of a table that cannot be read.
fn table_error(f: &mut fmt::Formatter<'_>, error: TableError) -> fmt::Result {
    f.write_str("table ")?;
    match error {
        TableError::NotTable => {
            f.write_str("not a configuration table: shorter than its header or no magic")
        }
        TableError::Version(v) => write!(f, "format_version {v}, expected {}", table::VERSION),
        TableError::Short => f.write_str(
            "incomplete record: the records its counts and offsets name run past the end of the \
             file",
        ),
    }
}

/// The file and the place in it, before the cause.
fn table_place(f: &mut fmt::Formatter<'_>, place: TablePlace) -> fmt::Result {
    f.write_str("table ")?;
    match place {
        TablePlace::Header { .. } => Ok(()),
        TablePlace::Vl(i) => write!(f, "VL record {i} "),
        TablePlace::Port(i) => write!(f, "port {i} "),
        TablePlace::Entry(i) => write!(f, "entry {i} "),
    }
}

/// The cause of a table diagnostic, after its place.
fn table_cause(f: &mut fmt::Formatter<'_>, kind: TableDiagnosticKind) -> fmt::Result {
    match kind {
        TableDiagnosticKind::HeaderSize(v) => {
            write!(f, "header_size {v}, expected {}", table::HEADER_LEN)
        }
        TableDiagnosticKind::TotalSize {
            field,
            layout,
            actual,
        } => write!(
            f,
            "total_size {field}, layout {layout}, bytes present {actual}"
        ),
        TableDiagnosticKind::Crc { field, computed } => {
            write!(f, "crc32 0x{field:08x}, computed 0x{computed:08x}")
        }
        TableDiagnosticKind::Layout { vl_off, port_off } => {
            write!(f, "vl_off {vl_off} port_off {port_off} off the layout")
        }
        TableDiagnosticKind::Field { name, value } => write!(f, "{name} {value} not allowed"),
        TableDiagnosticKind::Reserved { offset } => write!(f, "reserved byte {offset} is not 0"),
        TableDiagnosticKind::PortName => {
            f.write_str("name is not 1 to 31 printable bytes, then bytes 0")
        }
        TableDiagnosticKind::PortVl(v) | TableDiagnosticKind::EntryVl(v) => {
            write!(f, "vl_index {v} names no VL record")
        }
        TableDiagnosticKind::EntryTime(t) => write!(f, "time {t} us past the period"),
    }
}

/// The cause of a broken rule, after its place.
fn rule_cause(f: &mut fmt::Formatter<'_>, kind: RuleKind) -> fmt::Result {
    match kind {
        RuleKind::VlIdRepeated { other } => {
            write!(f, "vl_id is that of VL record {other}")
        }
        RuleKind::PortDirection(vl) => {
            write!(f, "dir is not that of its VL record {vl}")
        }
        RuleKind::SamplingMessage { max_msg, most } => {
            write!(f, "max_msg {max_msg} above {most}, one frame of its VL")
        }
        RuleKind::PortPartition {
            partition,
            src_partition,
        } => write!(
            f,
            "partition {partition} is not src_partition {src_partition} of its VL"
        ),
        RuleKind::PortSubVl { sub_vl, count } => {
            write!(
                f,
                "sub_vl {sub_vl} not below sub_vl_count {count} of its VL"
            )
        }
        RuleKind::DuplicateTxPort { other } => write!(
            f,
            "has the VL, source UDP port and destination of transmit port {other}"
        ),
        RuleKind::NoTxPort => f.write_str("transmits without a transmit port"),
        RuleKind::TxSapPort => f.write_str("is a transmit SAP port"),
        RuleKind::EntryOrder { time_us, before_us } => write!(
            f,
            "time {time_us} us not above {before_us} us of the entry before it"
        ),
        RuleKind::EntryNotTransmit(vl) => {
            write!(f, "sends on VL record {vl}, which is no transmit VL")
        }
        RuleKind::EntryCount { entries, expected } => {
            write!(f, "has {entries} TX entries, expected {expected}")
        }
        RuleKind::EntryGap { gap_us, bag_us } => write!(
            f,
            "is {gap_us} us after the entry before it of its VL, less than the BAG of {bag_us} us"
        ),
    }
}

/// Why network `net` has no limits to judge by.
fn limits_error(f: &mut fmt::Formatter<'_>, net: Net, cause: LimitsError) -> fmt::Result {
    let net = net.name();
    match cause {
        LimitsError::NoTransmitVl => write!(f, "table has {cause} on network {net}"),
        LimitsError::NoSpeed => write!(f, "table {cause}"),
        LimitsError::NotBelowEntryDistance { .. } => {
            write!(f, "limits of network {net}: {cause}")
        }
    }
}

/// Decodes the configuration table `bytes` and refuses it when it is no whole table of format
/// version 6 in its form, or breaks a rule between its records.
///
/// # Errors
/// [`InputError::Table`] when the decoder cannot read it (magic, format version, a record cut by
/// the end of the file, unless the header size or the record offsets put the records there:
/// that diagnostic then); else [`InputError::TableAt`] with the first diagnostic of
/// [`table::decode_first`] (header, then VL, port and entry records), or if it has none
/// [`InputError::TableRule`] with the first one of [`rules::rules`].
///
/// Implements: TOR-TXCAP-003, TOR-TXCAP-011, TOR-TXCAP-012, TOR-TXCAP-096, TOR-TXCAP-097
pub fn table(bytes: &[u8]) -> Result<Table, InputError> {
    let decoded = match table::decode_first(bytes) {
        Ok(decoded) => decoded,
        Err(TableError::Short) => return Err(short_table(bytes)),
        Err(e) => return Err(InputError::Table(e)),
    };
    if let Some(d) = decoded.diagnostics.first() {
        return Err(InputError::TableAt(*d));
    }
    match rules::rules(&decoded.table).first() {
        Some(d) => Err(InputError::TableRule(*d)),
        None => Ok(decoded.table),
    }
}

/// The input error of the table `bytes` whose records run past its end: a header size or record
/// offsets off the format, which come before the records in the file, else the cut record.
fn short_table(bytes: &[u8]) -> InputError {
    // It cannot fail: `decode_first` read the header before it met the cut records.
    let head = table::header_check(bytes).unwrap_or_default();
    let moves_records = |d: &&TableDiagnostic| {
        matches!(
            d.kind,
            TableDiagnosticKind::HeaderSize(_) | TableDiagnosticKind::Layout { .. }
        )
    };
    match head.iter().find(moves_records) {
        Some(d) => InputError::TableAt(*d),
        None => InputError::Table(TableError::Short),
    }
}

/// Decodes the capture `bytes` of a run on `table`, the file of `role`, and refuses it when it is
/// no capture of the capture agent in its form.
///
/// # Errors
/// [`InputError::Capture`] with the first defect of [`pcapng::decode`], else
/// [`InputError::Snaplen`] when the snap length is neither 0 nor the largest `lmax` of the VL
/// records of `table`, of either direction and any network, + 18 at least; else
/// [`InputError::AboveSnaplen`] with the first record, of any station, longer than a snap length
/// other than 0.
///
/// Implements: TOR-TXCAP-004, TOR-TXCAP-011
pub fn capture<'a>(bytes: &'a [u8], role: Role, table: &Table) -> Result<Capture<'a>, InputError> {
    let decoded = pcapng::decode(bytes).map_err(|e| InputError::Capture(role, e))?;
    let largest_lmax = table.vls.iter().map(|v| v.lmax).max().unwrap_or(0);
    // A `u16` and 18 fit.
    let least = u32::from(largest_lmax).saturating_add(SNAPLEN_ABOVE_LMAX_BYTES);
    let snaplen = decoded.snaplen;
    if snaplen == 0 {
        return Ok(decoded);
    }
    if snaplen < least {
        return Err(InputError::Snaplen {
            role,
            snaplen,
            least,
        });
    }
    let is_above = |r: &&Record<'_>| u32::try_from(r.data.len()).map_or(true, |len| len > snaplen);
    match decoded.records.iter().find(is_above) {
        Some(record) => Err(InputError::AboveSnaplen {
            role,
            record: record.number,
            captured: record.data.len(),
            snaplen,
        }),
        None => Ok(decoded),
    }
}

/// The limits of a run on network `net` with `table` and a capture of the set-up `setup`.
///
/// # Errors
/// [`InputError::Limits`] when they give none ([`limits::limits`]).
///
/// Implements: TOR-TXCAP-011, TOR-TXCAP-098
pub fn limits(table: &Table, net: Net, setup: &Setup<'_>) -> Result<Limits, InputError> {
    limits::limits(table, net.bit(), setup.stamp_acc_ns, setup.timebase_ppb)
        .map_err(|cause| InputError::Limits { net, cause })
}

#[cfg(test)]
#[expect(
    clippy::arithmetic_side_effects,
    reason = "test arithmetic on the sizes of the test files"
)]
mod tests;
