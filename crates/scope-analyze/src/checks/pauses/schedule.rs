// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The TX entries of the network in schedule order, counted over consecutive periods
//! (TOR-TXCAP-050): the time and the VL of each position, the shortest part the schedule repeats,
//! and how many entries of a VL lie in a run of positions.
//!
//! It takes a table that keeps the rules of the schedule (TOR-TXCAP-097): the times rise and lie in
//! the period, and the entries of each VL lie exactly its BAG apart, over the period end too.

use std::collections::BTreeMap;

use scope_decode::table::{PERIOD_US, Table};

use crate::cli::Net;

/// A TX entry of the network: an entry with the TX bit whose VL record is transmit and on it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct TxEntry {
    /// Its index in the table's entries.
    pub index: usize,
    /// Its time in the period, us.
    pub time_us: u32,
    /// The index of its VL record.
    pub vl: usize,
}

/// The TX entries of `table` on network `net`; the table keeps the rules of the schedule: its times
/// rise and lie in the period, so the order of the table is the schedule order.
///
/// Implements: TOR-TXCAP-050
pub(in crate::checks) fn tx_entries(table: &Table, net: Net) -> Vec<TxEntry> {
    table
        .tx_entries()
        .map(|(index, entry)| TxEntry {
            index,
            time_us: entry.time_us,
            vl: usize::from(entry.vl),
        })
        .filter(|entry| {
            let vl = table.vls.get(entry.vl);
            vl.is_some_and(|v| v.transmits_on(net.bit()))
        })
        .collect()
}

/// The TX entries of a period and the positions they give over consecutive periods.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Schedule {
    /// The entries of a period, in schedule order.
    entries: Vec<TxEntry>,
    /// The number of entries of the shortest part the schedule repeats.
    repeat_len: usize,
    /// The time of that part, us.
    repeat_us: i64,
    /// Per VL record its entries in the first such part, by position, rising.
    residues: BTreeMap<usize, Vec<usize>>,
}

impl Schedule {
    /// The schedule of `entries`, the TX entries of a period in schedule order.
    ///
    /// It repeats after the largest BAG and no sooner: every BAG is 1 ms times a power of two, so
    /// it divides the largest, and a VL of the largest has one entry in that time. The VLs of the
    /// largest BAG are those of the fewest entries, one in each repeated part.
    pub(in crate::checks) fn new(entries: Vec<TxEntry>) -> Schedule {
        let mut counts: BTreeMap<usize, usize> = BTreeMap::new();
        for entry in &entries {
            let count = counts.entry(entry.vl).or_default();
            // At most the number of entries: never saturates.
            *count = count.saturating_add(1);
        }
        let parts = counts.values().copied().min().unwrap_or(1);
        let repeat_len = entries.len().checked_div(parts).unwrap_or_default();
        let mut residues: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
        for (position, entry) in entries.iter().take(repeat_len).enumerate() {
            residues.entry(entry.vl).or_default().push(position);
        }
        let repeat_us = match (entries.first(), entries.get(repeat_len)) {
            // Both times lie in the period: never saturates.
            (Some(first), Some(next)) => {
                i64::from(next.time_us).saturating_sub(i64::from(first.time_us))
            }
            _ => i64::from(PERIOD_US),
        };
        Schedule {
            entries,
            repeat_len,
            repeat_us,
            residues,
        }
    }

    /// The entries of a period, in schedule order.
    pub(in crate::checks) fn entries(&self) -> &[TxEntry] {
        &self.entries
    }

    /// The number of entries of a period.
    pub(in crate::checks) fn len(&self) -> usize {
        self.entries.len()
    }

    /// How often the schedule repeats its shortest part in a period: the number of the entries a
    /// fitting placement may open with.
    ///
    /// Implements: TOR-TXCAP-139
    pub(in crate::checks) fn repeats(&self) -> usize {
        self.entries
            .len()
            .checked_div(self.repeat_len)
            .unwrap_or_default()
    }

    /// The period that holds `position`, from 0; `None` for a schedule without entries.
    ///
    /// Implements: TOR-TXCAP-139
    pub(in crate::checks) fn period(&self, position: u64) -> Option<u64> {
        Some(divided(position, self.entries.len())?.0)
    }

    /// The number of entries of the shortest part the schedule repeats: the entry this many
    /// positions later is of the same VL, [`repeat_us`](Schedule::repeat_us) later.
    pub(in crate::checks) fn repeat_len(&self) -> usize {
        self.repeat_len
    }

    /// The time of the shortest part the schedule repeats, us.
    pub(in crate::checks) fn repeat_us(&self) -> i64 {
        self.repeat_us
    }

    /// The positions of the entries of VL record `vl` in the first of the repeated parts, rising;
    /// none for a VL without an entry.
    pub(in crate::checks) fn residues(&self, vl: usize) -> &[usize] {
        self.residues.get(&vl).map_or(&[], Vec::as_slice)
    }

    /// The position `part` repeated parts after `residue`.
    pub(in crate::checks) fn position(&self, residue: usize, part: u64) -> Option<u64> {
        let len = u64::try_from(self.repeat_len).ok()?;
        u64::try_from(residue)
            .ok()?
            .checked_add(part.checked_mul(len)?)
    }

    /// The time of `part` repeated parts, us.
    pub(in crate::checks) fn parts_us(&self, part: u64) -> Option<i64> {
        i64::try_from(part).ok()?.checked_mul(self.repeat_us)
    }

    /// The entry at `position`; `None` for a schedule without entries.
    pub(in crate::checks) fn entry(&self, position: u64) -> Option<TxEntry> {
        let (_, index) = divided(position, self.entries.len())?;
        self.entries.get(index).copied()
    }

    /// The time of `position` from the start of the period of position 0, us; `None` when it is
    /// out of range or the schedule has no entries.
    pub(in crate::checks) fn e_us(&self, position: u64) -> Option<i64> {
        let (periods, index) = divided(position, self.entries.len())?;
        let time_us = i64::from(self.entries.get(index)?.time_us);
        let start_us = i64::try_from(periods)
            .ok()?
            .checked_mul(i64::from(PERIOD_US))?;
        start_us.checked_add(time_us)
    }

    /// The number of positions whose time ([`e_us`](Schedule::e_us)) is at most `e_us`; `None` when
    /// it is out of range.
    pub(in crate::checks) fn position_count_until(&self, e_us: i64) -> Option<u64> {
        let Ok(e_us) = u64::try_from(e_us) else {
            return Some(0);
        };
        let period_us = u64::from(PERIOD_US);
        let (periods, rest) = (e_us.checked_div(period_us)?, e_us.checked_rem(period_us)?);
        let in_rest = self
            .entries
            .partition_point(|e| u64::from(e.time_us) <= rest);
        let in_periods = periods.checked_mul(u64::try_from(self.entries.len()).ok()?)?;
        in_periods.checked_add(u64::try_from(in_rest).ok()?)
    }

    /// The number of entries of VL record `vl` among the `count` positions from `from` on; `None`
    /// when they reach out of range or the schedule has no entries.
    pub(in crate::checks) fn entry_count(&self, vl: usize, from: u64, count: u64) -> Option<u64> {
        let residues = self.residues(vl);
        let per_part = u64::try_from(residues.len()).ok()?;
        let before = |position: u64| {
            let (parts, rest) = divided(position, self.repeat_len)?;
            let in_rest = residues.partition_point(|&r| r < rest);
            let in_parts = parts.checked_mul(per_part)?;
            in_parts.checked_add(u64::try_from(in_rest).ok()?)
        };
        before(from.checked_add(count)?)?.checked_sub(before(from)?)
    }
}

/// How often `len` goes into `position`, and the rest; `None` for `len` 0.
fn divided(position: u64, len: usize) -> Option<(u64, usize)> {
    let len = u64::try_from(len).ok()?;
    let rest = usize::try_from(position.checked_rem(len)?).ok()?;
    Some((position.checked_div(len)?, rest))
}
