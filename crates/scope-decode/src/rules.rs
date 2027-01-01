// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The rules between the records of a configuration table: those of the VL and port records
//! (HLR-CFG-018, 031 to 034, 040, 044) and those of the schedule (HLR-CFG-008, 019, 020).
//!
//! They are for a table whose form holds ([`decode`](crate::table::decode) without a
//! diagnostic). An entry time at or after the period is a diagnostic of `decode`. The rules left
//! to the End System's own check of the table are not judged: equal port names, the destination of
//! receive ports, the message size of receive ports, the network of a receive port against its VL,
//! `skew_max_ms` against the BAG, and every rule that needs a value of the board.

use std::collections::BTreeMap;

use crate::frame::ONE_FRAME_EXTRA_BYTES;
use crate::table::{DIR_TX, MODE_SAMPLING, PERIOD_US, PortDef, Table, TablePlace, VlDef};

/// What breaks a rule.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RuleKind {
    /// A VL record with the `vl_id` of an earlier one.
    VlIdRepeated {
        /// Index of the earlier VL record.
        other: u16,
    },
    /// A port's direction is not that of the VL record of this index, which it names.
    PortDirection(u16),
    /// A transmit sampling port's largest message does not fit one frame of its VL.
    SamplingMessage {
        /// `max_msg` as written.
        max_msg: u16,
        /// The largest message of one frame, lmax - 47.
        most: u16,
    },
    /// A transmit port's partition is not the source partition of its VL.
    PortPartition {
        /// As written.
        partition: u8,
        /// `src_partition` of its VL.
        src_partition: u8,
    },
    /// A transmit port's sub-VL is at or above the sub-VL count of its VL.
    PortSubVl {
        /// As written.
        sub_vl: u8,
        /// `sub_vl_count` of its VL.
        count: u8,
    },
    /// A transmit port of the VL, the source UDP port and the destination of an earlier one.
    DuplicateTxPort {
        /// Index of the earlier port.
        other: u16,
    },
    /// A transmit VL without a transmit port.
    NoTxPort,
    /// A transmit SAP port.
    TxSapPort,
    /// An entry's time is not above that of the entry before it.
    EntryOrder {
        /// Its time, us.
        time_us: u32,
        /// The time of the entry before it, us.
        before_us: u32,
    },
    /// A TX entry of the VL record of this index, which is no transmit VL.
    EntryNotTransmit(u16),
    /// A transmit VL has not one entry in each of its BAGs of the period.
    EntryCount {
        /// Its TX entries.
        entries: u32,
        /// 128 / `bag_ms`.
        expected: u32,
    },
    /// A TX entry less than the BAG after the previous one of its VL, the first one of a period
    /// after the last one of the period before.
    EntryGap {
        /// The time between them, us.
        gap_us: i64,
        /// The BAG of the VL, us.
        bag_us: i64,
    },
}

/// A broken rule, with its place.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RuleDiagnostic {
    /// Where.
    pub place: TablePlace,
    /// What.
    pub kind: RuleKind,
}

/// Microseconds in a millisecond.
const US_PER_MS: u32 = 1000;

/// The diagnostics of the rules that `table`, a table whose form holds, breaks: those of the VL
/// ids, of the ports, of the transmit VLs without a port, of the entries, then of the entries of
/// each VL. Takes n log n time in the records.
#[must_use]
pub fn rules(table: &Table) -> Vec<RuleDiagnostic> {
    let mut out = Vec::new();
    vl_ids(table, &mut out);
    ports(table, &mut out);
    entries(table, &mut out);
    entries_of_vls(table, &mut out);
    out
}

/// Adds a diagnostic of `kind` at `place`.
fn add(out: &mut Vec<RuleDiagnostic>, place: TablePlace, kind: RuleKind) {
    out.push(RuleDiagnostic { place, kind });
}

/// No two VL records with one `vl_id` (HLR-CFG-032).
fn vl_ids(table: &Table, out: &mut Vec<RuleDiagnostic>) {
    let mut first: BTreeMap<u16, u16> = BTreeMap::new();
    for (i, vl) in (0..=u16::MAX).zip(&table.vls) {
        let other = *first.entry(vl.vl_id).or_insert(i);
        if other != i {
            let kind = RuleKind::VlIdRepeated { other };
            add(out, TablePlace::Vl(i), kind);
        }
    }
}

/// What tells a transmit port from the others: the VL and the addresses of its messages
/// (HLR-CFG-034).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct TxPortKey {
    /// The index of its VL record.
    vl: u16,
    /// Source UDP port.
    src_udp: u16,
    /// Destination UDP port.
    dst_udp: u16,
    /// Kind of destination.
    dst_kind: u8,
    /// End System of a unicast destination.
    dst_user_id: u16,
    /// Partition of a unicast destination.
    dst_partition: u8,
}

impl TxPortKey {
    /// The key of transmit port `port`.
    fn of(port: &PortDef) -> Self {
        Self {
            vl: port.vl,
            src_udp: port.src_udp,
            dst_udp: port.dst_udp,
            dst_kind: port.dst_kind,
            dst_user_id: port.dst_user_id,
            dst_partition: port.dst_partition,
        }
    }
}

/// The rules of the port records against their VLs and each other, and a transmit port for each
/// transmit VL (HLR-CFG-018, 031, 033, 034, 040, 044).
fn ports(table: &Table, out: &mut Vec<RuleDiagnostic>) {
    let mut first: BTreeMap<TxPortKey, u16> = BTreeMap::new();
    let mut has_port = vec![false; table.vls.len()];
    for (i, port) in (0..=u16::MAX).zip(&table.ports) {
        let place = TablePlace::Port(i);
        let Some(vl) = table.vls.get(usize::from(port.vl)) else {
            continue;
        };
        if port.dir != vl.dir {
            add(out, place, RuleKind::PortDirection(port.vl));
            continue;
        }
        if port.dir != DIR_TX {
            continue;
        }
        if let Some(has) = has_port.get_mut(usize::from(port.vl)) {
            *has = true;
        }
        transmit_port(port, vl, place, out);
        let other = *first.entry(TxPortKey::of(port)).or_insert(i);
        if other != i {
            add(out, place, RuleKind::DuplicateTxPort { other });
        }
    }
    for ((i, vl), has) in (0..=u16::MAX).zip(&table.vls).zip(has_port) {
        if vl.dir == DIR_TX && !has {
            add(out, TablePlace::Vl(i), RuleKind::NoTxPort);
        }
    }
}

/// The rules of transmit port `port` at `place` against its transmit VL `vl`.
fn transmit_port(port: &PortDef, vl: &VlDef, place: TablePlace, out: &mut Vec<RuleDiagnostic>) {
    // an Lmax of the form is at least 64
    let most = vl.lmax.saturating_sub(ONE_FRAME_EXTRA_BYTES);
    if port.mode == MODE_SAMPLING && port.max_msg > most {
        let max_msg = port.max_msg;
        let kind = RuleKind::SamplingMessage { max_msg, most };
        add(out, place, kind);
    }
    if port.partition != vl.src_partition {
        let kind = RuleKind::PortPartition {
            partition: port.partition,
            src_partition: vl.src_partition,
        };
        add(out, place, kind);
    }
    if port.sub_vl >= vl.sub_vl_count {
        let kind = RuleKind::PortSubVl {
            sub_vl: port.sub_vl,
            count: vl.sub_vl_count,
        };
        add(out, place, kind);
    }
    if port.is_sap() {
        add(out, place, RuleKind::TxSapPort);
    }
}

/// The rules of each entry: its time above that of the entry before it, and a transmit VL for a
/// TX entry (HLR-CFG-008, 019).
fn entries(table: &Table, out: &mut Vec<RuleDiagnostic>) {
    let mut before: Option<u32> = None;
    for (i, entry) in (0..=u32::MAX).zip(&table.entries) {
        let place = TablePlace::Entry(i);
        if let Some(before_us) = before.filter(|&b| entry.time_us <= b) {
            let time_us = entry.time_us;
            let kind = RuleKind::EntryOrder { time_us, before_us };
            add(out, place, kind);
        }
        before = Some(entry.time_us);
        if entry.is_tx() && table.entry_vl(entry).is_none_or(|v| v.dir != DIR_TX) {
            add(out, place, RuleKind::EntryNotTransmit(entry.vl));
        }
    }
}

/// The rules of the entries of each transmit VL: at least its BAG apart, one in each BAG of the
/// period (HLR-CFG-020).
fn entries_of_vls(table: &Table, out: &mut Vec<RuleDiagnostic>) {
    let mut counts = vec![0_u32; table.vls.len()];
    for gap in entry_gaps(table) {
        let vl = usize::from(gap.vl);
        if let Some(count) = counts.get_mut(vl) {
            // at most one for each entry of the table, whose count is a u32
            *count = count.saturating_add(1);
        }
        let bag_us = i64::from(table.vls.get(vl).map_or(0, bag_us));
        if gap.gap_us < bag_us {
            let gap_us = gap.gap_us;
            let kind = RuleKind::EntryGap { gap_us, bag_us };
            add(out, TablePlace::Entry(gap.entry), kind);
        }
    }
    for ((i, vl), entries) in (0..=u16::MAX).zip(&table.vls).zip(counts) {
        // a BAG of the form is 1 ms or more
        let expected = PERIOD_US.checked_div(bag_us(vl)).unwrap_or(0);
        if vl.dir == DIR_TX && entries != expected {
            let kind = RuleKind::EntryCount { entries, expected };
            add(out, TablePlace::Vl(i), kind);
        }
    }
}

/// The BAG of `vl`, us.
fn bag_us(vl: &VlDef) -> u32 {
    // at most 255 000: never saturates
    u32::from(vl.bag_ms).saturating_mul(US_PER_MS)
}

/// The distance of a TX entry from the previous one of its VL.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EntryGap {
    /// The index of the entry.
    pub entry: u32,
    /// The index of its VL record.
    pub vl: u16,
    /// The time between them, us; below 0 only in a table whose times do not rise.
    pub gap_us: i64,
}

/// The distance of each TX entry of a transmit VL from the previous one of its VL, in table order:
/// that of the first one from the last one taken a period earlier, so the only entry of a VL is
/// a period after itself (HLR-CFG-020).
#[must_use]
pub fn entry_gaps(table: &Table) -> Vec<EntryGap> {
    let sent = || {
        (0..=u32::MAX)
            .zip(&table.entries)
            .filter(|(_, e)| e.is_tx() && table.entry_vl(e).is_some_and(|v| v.dir == DIR_TX))
    };
    // The time of the previous entry of each VL; no difference of two u32 saturates an i64.
    let mut previous_us = vec![0_i64; table.vls.len()];
    for (_, entry) in sent() {
        if let Some(previous) = previous_us.get_mut(usize::from(entry.vl)) {
            *previous = i64::from(entry.time_us).saturating_sub(i64::from(PERIOD_US));
        }
    }
    let mut out = Vec::new();
    for (index, entry) in sent() {
        if let Some(previous) = previous_us.get_mut(usize::from(entry.vl)) {
            let time_us = i64::from(entry.time_us);
            out.push(EntryGap {
                entry: index,
                vl: entry.vl,
                gap_us: time_us.saturating_sub(*previous),
            });
            *previous = time_us;
        }
    }
    out
}

#[cfg(test)]
mod tests;
