// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! What is wrong with a table, as one line that begins with `table: ` and names the record.

use scope_decode::rules::{RuleDiagnostic, RuleKind};
use scope_decode::table::{
    HEADER_LEN, TableDiagnostic, TableDiagnosticKind, TableError, TablePlace, VERSION,
};

/// Why a file cannot be read as a table.
pub fn unreadable(error: TableError) -> String {
    match error {
        TableError::NotTable => "table: not a configuration table".into(),
        TableError::Version(v) => format!("table: format version {v}, expected {VERSION}"),
        TableError::Short => "table: its records run past the end of the file".into(),
    }
}

/// A departure of a table from its form.
pub fn defect(diagnostic: &TableDiagnostic) -> String {
    let cause = match diagnostic.kind {
        TableDiagnosticKind::HeaderSize(v) => format!("header_size {v}, expected {HEADER_LEN}"),
        TableDiagnosticKind::TotalSize {
            field,
            layout,
            actual,
        } => format!(
            "total_size {field}, but the records take {layout} bytes and the file has {actual}"
        ),
        TableDiagnosticKind::Crc { field, computed } => {
            format!("crc32 0x{field:08x}, computed 0x{computed:08x}")
        }
        TableDiagnosticKind::Layout { vl_off, port_off } => {
            format!(
                "vl_off {vl_off} and port_off {port_off} are not where the records have to begin"
            )
        }
        TableDiagnosticKind::Field { name, value } => format!("{name} {value} is not allowed"),
        TableDiagnosticKind::Reserved { offset } => format!("reserved byte {offset} is not 0"),
        TableDiagnosticKind::PortName => {
            "its name is not 1 to 31 printable characters, then bytes 0".into()
        }
        TableDiagnosticKind::PortVl(v) | TableDiagnosticKind::EntryVl(v) => {
            format!("vl_index {v} names no VL record")
        }
        TableDiagnosticKind::EntryTime(t) => format!("time {t} us is not in the period"),
    };
    at(diagnostic.place, &cause)
}

/// A rule between its records that a table breaks.
pub fn broken_rule(diagnostic: &RuleDiagnostic) -> String {
    let cause = match diagnostic.kind {
        RuleKind::VlIdRepeated { other } => format!("its vl_id is that of VL record {other}"),
        RuleKind::PortDirection(vl) => format!("its direction is not that of its VL record {vl}"),
        RuleKind::SamplingMessage { max_msg, most } => {
            format!("max_msg {max_msg} of a sampling port, one frame of its VL holds {most}")
        }
        RuleKind::PortPartition {
            partition,
            src_partition,
        } => format!("partition {partition}, but src_partition of its VL is {src_partition}"),
        RuleKind::PortSubVl { sub_vl, count } => {
            format!("sub_vl {sub_vl}, but sub_vl_count of its VL is {count}")
        }
        RuleKind::DuplicateTxPort { other } => {
            format!("the VL, source UDP port and destination of port record {other}")
        }
        RuleKind::NoTxPort => "a transmit VL without a transmit port".into(),
        RuleKind::TxSapPort => "a transmit SAP port".into(),
        RuleKind::EntryOrder { time_us, before_us } => {
            format!("time {time_us} us is not above {before_us} us of the entry before it")
        }
        RuleKind::EntryNotTransmit(vl) => {
            format!("sends on VL record {vl}, which is no transmit VL")
        }
        RuleKind::EntryCount { entries, expected } => {
            format!("{entries} TX entries, expected {expected}")
        }
        RuleKind::EntryGap { gap_us, bag_us } => {
            format!(
                "{gap_us} us after the entry before it of its VL, less than the BAG of {bag_us} us"
            )
        }
    };
    at(diagnostic.place, &cause)
}

/// The line of `cause` at `place`; a record is named by its index, from 0.
fn at(place: TablePlace, cause: &str) -> String {
    match place {
        TablePlace::Header { .. } => format!("table: {cause}"),
        TablePlace::Vl(i) => format!("table: VL record {i}: {cause}"),
        TablePlace::Port(i) => format!("table: port record {i}: {cause}"),
        TablePlace::Entry(i) => format!("table: schedule entry {i}: {cause}"),
    }
}
