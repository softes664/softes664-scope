// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The time limits of a run from the configuration table and the clock data of the capture
//! (TOR-TXCAP-098): the transmit lateness bound J of a network (HLR-CFG-027), the spread limit Ls
//! of a VL's frames against the schedule, and the entry distance Ls has to stay below.
//!
//! A network is its bit in a VL's `networks` ([`NETWORK_A`](scope_decode::table::NETWORK_A) or
//! [`NETWORK_B`](scope_decode::table::NETWORK_B)). All times are whole ns.

use std::fmt;

use scope_decode::jitter::jitter_ns;
use scope_decode::table::{PERIOD_US, Table};

use crate::rules::entry_gaps;
use crate::{NS_PER_US, PPB_IN_ONE};

/// The limits of a run on one network.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// J, the transmit lateness bound, ns.
    pub j_ns: i64,
    /// Ls, the spread limit: J, the error of the clock of the stamps over J, and the error of two
    /// stamps, ns.
    pub ls_ns: i64,
}

/// Why a table and the clock data of a capture give no limits to judge by.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LimitsError {
    /// The table has no transmit VL on the network.
    NoTransmitVl,
    /// The table gives the speed 0, which its form excludes.
    NoSpeed,
    /// Ls is not below the smallest distance of two consecutive TX entries of one transmit VL of
    /// the network: a missing frame could not be seen.
    NotBelowEntryDistance {
        /// Ls, ns.
        ls_ns: i64,
        /// The entry distance, ns.
        d_ns: i64,
    },
}

impl fmt::Display for LimitsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LimitsError::NoTransmitVl => f.write_str("no transmit VL"),
            LimitsError::NoSpeed => f.write_str("speed 0"),
            LimitsError::NotBelowEntryDistance { ls_ns, d_ns } => write!(
                f,
                "Ls {ls_ns} ns not below D_VL {d_ns} ns, the least distance of two TX entries of \
                 one VL"
            ),
        }
    }
}

impl std::error::Error for LimitsError {}

/// The limits of a run on `network` with `table`, whose form and rules hold, and stamps of the
/// error `stamp_acc_ns`, ns, by a clock whose rate is off by at most `timebase_ppb`, ppb.
///
/// # Errors
/// [`LimitsError::NoTransmitVl`] for a table that sends nothing on the network,
/// [`LimitsError::NoSpeed`] for one of the speed 0, [`LimitsError::NotBelowEntryDistance`] when Ls
/// reaches the smallest distance of two consecutive TX entries of one VL.
///
/// Implements: TOR-TXCAP-098
pub fn limits(
    table: &Table,
    network: u8,
    stamp_acc_ns: u32,
    timebase_ppb: u32,
) -> Result<Limits, LimitsError> {
    if !table.vls.iter().any(|v| v.transmits_on(network)) {
        return Err(LimitsError::NoTransmitVl);
    }
    let j_ns = jitter_ns(table, network).ok_or(LimitsError::NoSpeed)?;
    let ls_ns = spread_limit_ns(j_ns, stamp_acc_ns, timebase_ppb);
    let d_ns = entry_distance_ns(table, network);
    if ls_ns < d_ns {
        Ok(Limits { j_ns, ls_ns })
    } else {
        Err(LimitsError::NotBelowEntryDistance { ls_ns, d_ns })
    }
}

/// Ls = J + ceil(J x `timebase_ppb` / 10^9) + 2 x `stamp_acc_ns`, ns.
fn spread_limit_ns(j_ns: i64, stamp_acc_ns: u32, timebase_ppb: u32) -> i64 {
    // J is at most 500 000: every step stays below 2^52, far inside i64.
    let clock_ns = j_ns
        .saturating_mul(i64::from(timebase_ppb))
        .saturating_add(PPB_IN_ONE.saturating_sub(1))
        .wrapping_div(PPB_IN_ONE);
    j_ns.saturating_add(clock_ns)
        .saturating_add(i64::from(stamp_acc_ns).saturating_mul(2))
}

/// The smallest distance of two consecutive TX entries of one transmit VL of `network`, over the
/// end of the period too, ns; the period for VLs of one entry each.
fn entry_distance_ns(table: &Table, network: u8) -> i64 {
    let on_network = |vl: u16| {
        let vl = table.vls.get(usize::from(vl));
        vl.is_some_and(|v| v.transmits_on(network))
    };
    entry_gaps(table)
        .iter()
        .filter(|gap| on_network(gap.vl))
        .map(|gap| gap.gap_us)
        .fold(i64::from(PERIOD_US), i64::min)
        .saturating_mul(NS_PER_US)
}

#[cfg(test)]
mod tests;
