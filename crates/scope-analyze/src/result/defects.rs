// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The code of a defect of an input file (TOR-TXCAP-158): that of the defect the `ERROR` line
//! names. A defect of a capture brings its code with it; that of a table is found here.

use std::ops::RangeInclusive;

use scope_decode::bytes::be16;
use scope_decode::table::{
    ACT_TX, DIR_TX, DST_MULTICAST, E_ACTION, ENTRY_LEN, H_PORT_COUNT, H_TOTAL_SIZE, H_VL_COUNT,
    HEADER_LEN, MODE_SAMPLING, MODE_SAP, NAME_LEN, P_DIR, P_DST_KIND, P_MODE, P_NAME, PORT_LEN,
    TableDiagnostic, TableDiagnosticKind, TableError, TablePlace, V_DIR, VL_LEN,
};

use super::codes::Code;
use crate::cli::Role;
use crate::inputs::InputError;
use crate::rules::RuleKind;

/// The bits of `actions` of the format: TX and RX.
const ACTIONS: u32 = 0x03;
/// The group bit of `mac_const`.
const GROUP_BIT: u32 = 1 << 24;
/// The bytes a port name is written with.
const NAME_BYTES: RangeInclusive<u8> = 0x21..=0x7E;

/// The file at fault and the code of `error`, found in the table `table`; `None` for the limits,
/// which are no defect of a file.
///
/// Implements: TOR-TXCAP-158
pub(crate) fn code(error: &InputError, table: &[u8]) -> Option<(Role, Code)> {
    match error {
        InputError::Unreadable(role) => Some((*role, Code::File001)),
        InputError::Table(e) => Some((Role::Table, unreadable(*e, table))),
        InputError::TableAt(d) => Some((Role::Table, diagnostic(*d, table))),
        InputError::TableRule(d) => Some((Role::Table, rule(d.kind))),
        InputError::Capture(role, e) => Some((*role, e.code)),
        InputError::Snaplen { role, .. } => Some((*role, Code::Cap010)),
        InputError::AboveSnaplen { role, .. } => Some((*role, Code::Cap015)),
        InputError::Limits { .. } => None,
    }
}

/// The code of the table `bytes` that cannot be read.
fn unreadable(error: TableError, bytes: &[u8]) -> Code {
    match error {
        TableError::NotTable if bytes.len() < HEADER_LEN => Code::Table003,
        TableError::NotTable => Code::Table004,
        TableError::Version(_) => Code::Table005,
        TableError::Short => {
            let total = scope_decode::bytes::be32(bytes, H_TOTAL_SIZE);
            size(total.unwrap_or_default(), bytes.len())
        }
    }
}

/// The code of a total size `field` of a table of `actual` bytes that is not that of its records
/// or not that of the file.
fn size(field: u32, actual: usize) -> Code {
    if usize::try_from(field) == Ok(actual) {
        Code::Table009
    } else {
        Code::Table007
    }
}

/// The code of the diagnostic `d` of the table `bytes`.
fn diagnostic(d: TableDiagnostic, bytes: &[u8]) -> Code {
    match d.kind {
        TableDiagnosticKind::HeaderSize(_) => Code::Table006,
        TableDiagnosticKind::TotalSize { field, actual, .. } => size(field, actual),
        TableDiagnosticKind::Crc { .. } => Code::Table008,
        TableDiagnosticKind::Layout { vl_off, .. } => {
            if usize::try_from(vl_off) == Ok(HEADER_LEN) {
                Code::Table011
            } else {
                Code::Table010
            }
        }
        TableDiagnosticKind::Field { name, value } => field(d.place, name, value, bytes),
        TableDiagnosticKind::Reserved { .. } => match d.place {
            TablePlace::Header { .. } => Code::Table015,
            TablePlace::Vl(_) => Code::Table023,
            TablePlace::Port(_) => Code::Table045,
            TablePlace::Entry(_) => Code::Table060,
        },
        TableDiagnosticKind::PortName => name(record(d.place, bytes)),
        TableDiagnosticKind::PortVl(_) => Code::Table061,
        // Without the TX action an entry names no VL, not even one the table does not hold.
        TableDiagnosticKind::EntryVl(_) if transmits(record(d.place, bytes)) => Code::Table062,
        TableDiagnosticKind::EntryVl(_) => Code::Table063,
        TableDiagnosticKind::EntryTime(_) => Code::Table072,
    }
}

/// The record at `place` of the table `bytes`, whose layout is that of its counts; no bytes for
/// the header and when it is not there.
fn record(place: TablePlace, bytes: &[u8]) -> &[u8] {
    let count = |at| usize::from(be16(bytes, at).unwrap_or_default());
    let vls = count(H_VL_COUNT).saturating_mul(VL_LEN);
    let ports = count(H_PORT_COUNT).saturating_mul(PORT_LEN);
    let (before, index, len) = match place {
        TablePlace::Header { .. } => return &[],
        TablePlace::Vl(i) => (0, usize::from(i), VL_LEN),
        TablePlace::Port(i) => (vls, usize::from(i), PORT_LEN),
        TablePlace::Entry(i) => (
            vls.saturating_add(ports),
            usize::try_from(i).unwrap_or(usize::MAX),
            ENTRY_LEN,
        ),
    };
    let from = HEADER_LEN.saturating_add(before);
    let from = from.saturating_add(index.saturating_mul(len));
    let rest = bytes.get(from..).unwrap_or_default();
    rest.get(..len).unwrap_or_default()
}

/// The byte at `at` of `record`, 0 when it is not there.
fn byte(record: &[u8], at: usize) -> u8 {
    record.get(at).copied().unwrap_or_default()
}

/// Whether the schedule entry `record` has the TX action.
fn transmits(record: &[u8]) -> bool {
    byte(record, E_ACTION) & ACT_TX != 0
}

/// The code of the name of the port record `record`.
fn name(record: &[u8]) -> Code {
    let field = record.get(P_NAME..).unwrap_or_default();
    let field = field.get(..NAME_LEN).unwrap_or(field);
    let end = field.iter().position(|b| *b == 0);
    let name = field.get(..end.unwrap_or(0)).unwrap_or_default();
    match end {
        None => Code::Table054,
        Some(0) => Code::Table055,
        Some(_) if name.iter().any(|b| !NAME_BYTES.contains(b)) => Code::Table056,
        Some(_) => Code::Table057,
    }
}

/// The code of the field `name` of the record at `place` of the table `bytes`, which holds
/// `value`. The library names a field by its text, so a name it does not know gives the code of a
/// table that is wrong as a whole.
fn field(place: TablePlace, name: &str, value: u32, bytes: &[u8]) -> Code {
    let record = record(place, bytes);
    match place {
        TablePlace::Header { .. } => header_field(name, value),
        TablePlace::Vl(_) => vl_field(name, value, byte(record, V_DIR) == DIR_TX),
        TablePlace::Port(_) => port_field(name, record),
        TablePlace::Entry(_) => match name {
            "vl_index" => Code::Table063,
            "actions" if value & !ACTIONS != 0 => Code::Table059,
            "actions" => Code::Table058,
            _ => Code::Table009,
        },
    }
}

/// The code of the header field `name`, which holds `value`.
fn header_field(name: &str, value: u32) -> Code {
    match name {
        "late_reaction" => Code::Table012,
        "late_m" => Code::Table013,
        "accident_limit" => Code::Table014,
        "speed" => Code::Table016,
        "mac_const" if value & GROUP_BIT == 0 => Code::Table017,
        "mac_const" => Code::Table018,
        "ip_ttl" => Code::Table019,
        "vl_count" => Code::Table020,
        "sched_count" => Code::Table021,
        _ => Code::Table009,
    }
}

/// The code of the field `name` of a VL record, which holds `value`, one of a transmit VL or not.
/// A field whose values depend on the direction is judged with a known one alone.
fn vl_field(name: &str, value: u32, transmits: bool) -> Code {
    match (name, transmits) {
        ("lmax", _) => Code::Table022,
        ("dir", _) => Code::Table024,
        ("bag_ms", _) => Code::Table025,
        ("networks", _) => Code::Table026,
        ("sub_vl_count", true) => Code::Table027,
        ("sub_vl_count", false) => Code::Table028,
        ("src_partition", true) => Code::Table029,
        ("src_partition", false) => Code::Table030,
        ("rx_slots", false) => Code::Table031,
        ("rx_slots", true) => Code::Table032,
        ("integrity", false) => Code::Table077,
        ("integrity", true) => Code::Table078,
        ("redundancy", false) => Code::Table079,
        ("redundancy", true) => Code::Table080,
        // 0 is wrong for a receive VL with redundancy management alone, another value elsewhere.
        ("skew_max_ms", _) if value == 0 => Code::Table081,
        ("skew_max_ms", _) => Code::Table082,
        _ => Code::Table009,
    }
}

/// The code of the field `name` of the port record `record`. A field whose values depend on the
/// direction, the mode or the kind of the destination is judged with a known one alone.
fn port_field(name: &str, record: &[u8]) -> Code {
    let mode = byte(record, P_MODE);
    let transmits = byte(record, P_DIR) == DIR_TX;
    let own_destination = transmits && mode == MODE_SAP;
    let multicast = byte(record, P_DST_KIND) == DST_MULTICAST;
    match name {
        "max_msg" if mode == MODE_SAMPLING => Code::Table033,
        "max_msg" => Code::Table034,
        "queue_depth" if mode == MODE_SAMPLING => Code::Table035,
        "queue_depth" => Code::Table036,
        "src_udp" if transmits => Code::Table037,
        "src_udp" => Code::Table038,
        "dst_udp" if own_destination => Code::Table039,
        "dst_udp" => Code::Table040,
        "dst_user_id" if own_destination => Code::Table042,
        "dst_user_id" => Code::Table041,
        "mode" => Code::Table043,
        "dir" => Code::Table044,
        "partition" => Code::Table046,
        "sub_vl" => Code::Table047,
        "rx_network" if transmits => Code::Table083,
        "rx_network" => Code::Table084,
        "dst_kind" if own_destination => Code::Table048,
        "dst_kind" => Code::Table049,
        "dst_partition" if own_destination => Code::Table053,
        "dst_partition" if multicast => Code::Table052,
        "dst_partition" if transmits => Code::Table050,
        "dst_partition" => Code::Table051,
        _ => Code::Table009,
    }
}

/// The code of a broken rule between the records.
fn rule(kind: RuleKind) -> Code {
    match kind {
        RuleKind::VlIdRepeated { .. } => Code::Table064,
        RuleKind::PortDirection(_) => Code::Table065,
        RuleKind::SamplingMessage { .. } => Code::Table066,
        RuleKind::PortPartition { .. } => Code::Table067,
        RuleKind::PortSubVl { .. } => Code::Table068,
        RuleKind::DuplicateTxPort { .. } => Code::Table069,
        RuleKind::NoTxPort => Code::Table070,
        RuleKind::TxSapPort => Code::Table071,
        RuleKind::EntryOrder { .. } => Code::Table073,
        RuleKind::EntryNotTransmit(_) => Code::Table074,
        RuleKind::EntryCount { .. } => Code::Table075,
        RuleKind::EntryGap { .. } => Code::Table076,
    }
}
