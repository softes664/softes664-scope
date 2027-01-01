// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The form of a configuration table, record by record: the values HLR-CFG-002, 005, 006, 008,
//! 029 to 031, 038 and 041 to 043 allow each field within its own record, the reserved bytes, and
//! the VL indices against the number of VL records.
//!
//! A value that needs another record (a transmit port's partition and sub-VL, the network of a
//! receive port, a sampling message against the Lmax of its VL) is a rule between the records, not
//! judged here. A record whose direction, mode or kind of destination is unknown has that
//! diagnostic; the fields whose values depend on it are then not judged.

use std::ops::RangeInclusive;

use super::{
    ACT_RX, ACT_TX, Counts, DIR_RX, DIR_TX, DST_MULTICAST, DST_UNICAST, ENTRY_LEN, Entry, Found,
    H_ACCIDENT_LIMIT, H_LATE_M, H_LATE_REACTION, H_MAC_CONST, H_SCHED_COUNT, H_SPEED, H_TTL,
    H_VL_COUNT, MODE_QUEUING, MODE_SAMPLING, MODE_SAP, NETWORK_A, NETWORK_B, NO_VL, PERIOD_US,
    PORT_LEN, PortDef, Table, TableDiagnostic, TableDiagnosticKind, TablePlace, VL_LEN, VlDef,
};

/// The reactions to repeated late schedule entries (HLR-CFG-029).
const LATE_REACTIONS: RangeInclusive<u8> = 1..=2;
/// The link speeds, Mb/s (HLR-CFG-030).
const SPEEDS_MBPS: [u32; 3] = [10, 100, 1000];
/// Bits 24 (group) and 25 (locally administered) of `mac_const` (HLR-CFG-030).
const MAC_CONST_BITS: u32 = 0x0300_0000;
/// The most VL records of a table (HLR-CFG-038).
const MOST_VLS: usize = 65_534;
/// The most schedule entries of a table (HLR-CFG-038).
const MOST_ENTRIES: usize = 65_535;
/// The Lmax of a VL, bytes (HLR-CFG-005).
const LMAX_BYTES: RangeInclusive<u16> = 64..=1518;
/// The sub-VLs of a transmit VL and the reassembly slots of a receive VL (HLR-CFG-031).
const SUB_VLS: RangeInclusive<u8> = 1..=4;
/// The values of `integrity` and `redundancy` of a receive VL, on and off (HLR-CFG-031).
const ON_OR_OFF: RangeInclusive<u8> = 1..=2;
/// The `redundancy` of a VL whose redundancy management is on.
const REDUNDANCY_ON: u8 = 1;
/// The highest partition (HLR-CFG-031, 042).
const MOST_PARTITION: u8 = 31;
/// The largest message of a queuing or SAP port, bytes (HLR-CFG-006).
const MOST_MESSAGE_BYTES: u16 = 8192;
/// The bytes of a port name before its zero bytes (HLR-CFG-043).
const NAME_BYTES: RangeInclusive<u8> = 0x21..=0x7E;
/// How many of them a name has.
const NAME_LENGTHS: RangeInclusive<usize> = 1..=31;

/// The offsets of the reserved bytes of the header (HLR-CFG-029).
const HEADER_RESERVED: &[usize] = &[27, 28, 29, 30, 31, 32, 33, 34, 35];
/// The offsets of the reserved bytes of a VL record (HLR-CFG-005, 031).
const VL_RESERVED: &[usize] = &[14, 15];
/// The offsets of the reserved bytes of a port record (HLR-CFG-041, 043).
const PORT_RESERVED: &[usize] = &[19, 20, 21, 22, 23];
/// The offset of the reserved byte of a schedule entry (HLR-CFG-008).
const ENTRY_RESERVED: &[usize] = &[7];

/// Adds the diagnostics of the header fields of `table` with these record counts, in the order
/// of the fields, then the first of the header's reserved bytes in the table's `bytes` that is not
/// 0. The magic, version, sizes, CRC and offsets are not judged here.
pub(super) fn header(bytes: &[u8], table: &Table, counts: Counts, out: &mut Found) {
    let mut field = |offset, name, value: u32, allowed| {
        let place = TablePlace::Header { offset };
        Record { place, out }.field(name, value, allowed);
    };
    let count = |n: usize| u32::try_from(n).unwrap_or(u32::MAX);
    let reaction = table.late_reaction;
    let known = LATE_REACTIONS.contains(&reaction);
    field(H_LATE_REACTION, "late_reaction", reaction.into(), known);
    field(H_LATE_M, "late_m", table.late_m.into(), table.late_m >= 1);
    let limit = table.accident_limit;
    field(H_ACCIDENT_LIMIT, "accident_limit", limit.into(), limit >= 1);
    let speed = table.speed_mbps;
    field(H_SPEED, "speed", speed, SPEEDS_MBPS.contains(&speed));
    let mac_const = u32::from_be_bytes(table.mac_const);
    let bits = mac_const & MAC_CONST_BITS == MAC_CONST_BITS;
    field(H_MAC_CONST, "mac_const", mac_const, bits);
    field(H_TTL, "ip_ttl", table.ttl.into(), table.ttl >= 1);
    let vls = (1..=MOST_VLS).contains(&counts.vls);
    field(H_VL_COUNT, "vl_count", count(counts.vls), vls);
    let entries = (1..=MOST_ENTRIES).contains(&counts.entries);
    field(H_SCHED_COUNT, "sched_count", count(counts.entries), entries);
    if let Some(offset) = first_set(bytes, HEADER_RESERVED) {
        out.push(TableDiagnostic {
            place: TablePlace::Header { offset },
            kind: TableDiagnosticKind::Reserved { offset },
        });
    }
}

/// Adds the diagnostics of the VL records of `table`, read from `bytes`.
pub(super) fn vls(bytes: &[u8], table: &Table, out: &mut Found) {
    for ((i, vl), raw) in (0..=u16::MAX)
        .zip(&table.vls)
        .zip(bytes.as_chunks::<VL_LEN>().0)
    {
        let place = TablePlace::Vl(i);
        let mut record = Record { place, out };
        vl_fields(&mut record, vl);
        record.reserved(raw, VL_RESERVED);
    }
}

/// Adds the diagnostics of the port records of `table`, read from `bytes`.
pub(super) fn ports(bytes: &[u8], table: &Table, out: &mut Found) {
    for ((i, port), raw) in (0..=u16::MAX)
        .zip(&table.ports)
        .zip(bytes.as_chunks::<PORT_LEN>().0)
    {
        let place = TablePlace::Port(i);
        let mut record = Record { place, out };
        if usize::from(port.vl) >= table.vls.len() {
            record.add(TableDiagnosticKind::PortVl(port.vl));
        }
        port_fields(&mut record, port);
        record.reserved(raw, PORT_RESERVED);
    }
}

/// Adds the diagnostics of the schedule entries of `table`, read from `bytes`.
pub(super) fn entries(bytes: &[u8], table: &Table, out: &mut Found) {
    for ((i, entry), raw) in (0..=u32::MAX)
        .zip(&table.entries)
        .zip(bytes.as_chunks::<ENTRY_LEN>().0)
    {
        let place = TablePlace::Entry(i);
        let mut record = Record { place, out };
        entry_fields(&mut record, *entry, table.vls.len());
        record.reserved(raw, ENTRY_RESERVED);
    }
}

/// A record being judged.
struct Record<'a> {
    /// The place of its diagnostics.
    place: TablePlace,
    /// Where they go.
    out: &'a mut Found,
}

impl Record<'_> {
    /// Adds a diagnostic of the record.
    fn add(&mut self, kind: TableDiagnosticKind) {
        self.out.push(TableDiagnostic {
            place: self.place,
            kind,
        });
    }

    /// Adds a diagnostic of field `name` holding `value` unless the value is `allowed`.
    fn field(&mut self, name: &'static str, value: impl Into<u32>, allowed: bool) {
        if !allowed {
            let value = value.into();
            self.add(TableDiagnosticKind::Field { name, value });
        }
    }

    /// Adds a diagnostic of the first byte of `raw` in `reserved` that is not 0.
    fn reserved(&mut self, raw: &[u8], reserved: &[usize]) {
        if let Some(offset) = first_set(raw, reserved) {
            self.add(TableDiagnosticKind::Reserved { offset });
        }
    }
}

/// The first of `offsets` whose byte of `raw` is not 0.
fn first_set(raw: &[u8], offsets: &[usize]) -> Option<usize> {
    offsets
        .iter()
        .copied()
        .find(|&at| raw.get(at).is_some_and(|&byte| byte != 0))
}

/// The fields of VL record `vl` (HLR-CFG-005, 031).
fn vl_fields(record: &mut Record<'_>, vl: &VlDef) {
    record.field("lmax", vl.lmax, LMAX_BYTES.contains(&vl.lmax));
    record.field("dir", vl.dir, matches!(vl.dir, DIR_TX | DIR_RX));
    // The powers of 2 of a byte are the BAGs of HLR-CFG-005: 1 to 128 ms.
    record.field("bag_ms", vl.bag_ms, vl.bag_ms.is_power_of_two());
    let networks = (NETWORK_A..=NETWORK_A | NETWORK_B).contains(&vl.networks);
    record.field("networks", vl.networks, networks);
    let (sub_vls, partition, slots) = (vl.sub_vl_count, vl.src_partition, vl.rx_slots);
    let (integrity, redundancy, skew_max) = (vl.integrity, vl.redundancy, vl.skew_max_ms);
    match vl.dir {
        DIR_TX => {
            record.field("sub_vl_count", sub_vls, SUB_VLS.contains(&sub_vls));
            record.field("src_partition", partition, partition <= MOST_PARTITION);
            record.field("rx_slots", slots, slots == 0);
            record.field("integrity", integrity, integrity == 0);
            record.field("redundancy", redundancy, redundancy == 0);
            record.field("skew_max_ms", skew_max, skew_max == 0);
        }
        DIR_RX => {
            record.field("sub_vl_count", sub_vls, sub_vls == 0);
            record.field("src_partition", partition, partition == 0);
            record.field("rx_slots", slots, SUB_VLS.contains(&slots));
            record.field("integrity", integrity, ON_OR_OFF.contains(&integrity));
            record.field("redundancy", redundancy, ON_OR_OFF.contains(&redundancy));
            let managed = redundancy == REDUNDANCY_ON;
            record.field("skew_max_ms", skew_max, (skew_max != 0) == managed);
        }
        _ => {}
    }
}

/// The fields of port record `port` but its VL index (HLR-CFG-006, 041 to 043).
fn port_fields(record: &mut Record<'_>, port: &PortDef) {
    match port.mode {
        MODE_SAMPLING => {
            record.field("max_msg", port.max_msg, port.max_msg >= 1);
            record.field("queue_depth", port.depth, port.depth == 0);
        }
        MODE_QUEUING | MODE_SAP => {
            let size = (1..=MOST_MESSAGE_BYTES).contains(&port.max_msg);
            record.field("max_msg", port.max_msg, size);
            record.field("queue_depth", port.depth, port.depth >= 1);
        }
        _ => record.field("mode", port.mode, false),
    }
    match port.dir {
        DIR_TX => {
            record.field("src_udp", port.src_udp, port.src_udp >= 1);
            record.field("rx_network", port.rx_network, port.rx_network == 0);
        }
        DIR_RX => {
            record.field("src_udp", port.src_udp, port.src_udp == 0);
            record.field("sub_vl", port.sub_vl, port.sub_vl == 0);
            // Which of them it has to be is a rule against its VL.
            let network = port.rx_network <= NETWORK_B;
            record.field("rx_network", port.rx_network, network);
        }
        _ => record.field("dir", port.dir, false),
    }
    record.field(
        "partition",
        port.partition,
        port.partition <= MOST_PARTITION,
    );
    let known = matches!(port.mode, MODE_SAMPLING | MODE_QUEUING | MODE_SAP)
        && matches!(port.dir, DIR_TX | DIR_RX);
    if known {
        destination(record, port);
    }
    if !name_ok(&port.name) {
        record.add(TableDiagnosticKind::PortName);
    }
}

/// The destination of port record `port`, whose direction and mode are known: none for a transmit
/// SAP port (each message brings its own), else a UDP port and a multicast or unicast address.
fn destination(record: &mut Record<'_>, port: &PortDef) {
    let (user_id, partition) = (port.dst_user_id, port.dst_partition);
    if port.dir == DIR_TX && port.is_sap() {
        record.field("dst_udp", port.dst_udp, port.dst_udp == 0);
        record.field("dst_kind", port.dst_kind, port.dst_kind == 0);
        record.field("dst_user_id", user_id, user_id == 0);
        record.field("dst_partition", partition, partition == 0);
        return;
    }
    record.field("dst_udp", port.dst_udp, port.dst_udp >= 1);
    match port.dst_kind {
        DST_MULTICAST => {
            record.field("dst_user_id", user_id, user_id == 0);
            record.field("dst_partition", partition, partition == 0);
        }
        DST_UNICAST => {
            // The destination of a receive port is this port: its own partition.
            let own = port.dir == DIR_TX || partition == port.partition;
            let allowed = partition <= MOST_PARTITION && own;
            record.field("dst_partition", partition, allowed);
        }
        _ => record.field("dst_kind", port.dst_kind, false),
    }
}

/// `name` is a port name: its printable bytes, then zero bytes to its end.
fn name_ok(name: &[u8]) -> bool {
    let printable = name.iter().take_while(|b| NAME_BYTES.contains(b)).count();
    NAME_LENGTHS.contains(&printable) && name.iter().skip(printable).all(|&b| b == 0)
}

/// The fields of schedule entry `entry` in a table of `vls` VL records (HLR-CFG-008).
fn entry_fields(record: &mut Record<'_>, entry: Entry, vls: usize) {
    let names_a_vl = usize::from(entry.vl) < vls;
    if !names_a_vl && (entry.is_tx() || entry.vl != NO_VL) {
        record.add(TableDiagnosticKind::EntryVl(entry.vl));
    }
    record.field("vl_index", entry.vl, entry.is_tx() || !names_a_vl);
    if entry.time_us >= PERIOD_US {
        record.add(TableDiagnosticKind::EntryTime(entry.time_us));
    }
    let actions = (1..=ACT_TX | ACT_RX).contains(&entry.action);
    record.field("actions", entry.action, actions);
}

#[cfg(test)]
#[expect(
    clippy::arithmetic_side_effects,
    reason = "test arithmetic on constants"
)]
mod tests;
