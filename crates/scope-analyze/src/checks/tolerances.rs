// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! How far the times of a capture may lie from those of the table: the limits and the clock data of
//! a run, and what they make of a step between two frames (TOR-TXCAP-091, 093, 109).
//!
//! The products with a rate in ppb are kept whole, so no rounding decides a comparison: a name in
//! `_ns_e9` holds ns x 10^9.

use crate::PPB_IN_ONE;
use crate::limits::Limits;
use crate::pcapng::Setup;

/// The rate tolerance of the BAG of an End System, 100 ppm in ppb (ARINC 664 P7 4.2.2).
const RATE_TOLERANCE_PPB: i64 = 100_000;

/// The limits and the clock data of a run, as the placement and the checks of the steps between
/// frames use them.
#[derive(Debug, Clone, Copy)]
pub(super) struct Tolerances {
    /// J, the transmit lateness bound, ns.
    pub j_ns: i64,
    /// Ls, the spread limit, ns.
    pub ls_ns: i64,
    /// The largest error of a stamp, ns.
    pub acc_ns: i64,
    /// The largest rate error of the clock of the stamps, ppb.
    pub t_ppb: i64,
}

impl Tolerances {
    /// Those of a run with `limits` on a capture with `setup`.
    pub(super) fn of(limits: &Limits, setup: &Setup<'_>) -> Tolerances {
        Tolerances {
            j_ns: limits.j_ns,
            ls_ns: limits.ls_ns,
            acc_ns: i64::from(setup.stamp_acc_ns),
            t_ppb: i64::from(setup.timebase_ppb),
        }
    }

    /// The longest time of the table that may lie between two frames stamped `step_ns` apart, in
    /// ns x 10^9: the step with the jitter and the errors of both stamps, times the rate of
    /// an End System as fast as its tolerance allows.
    ///
    /// Implements: TOR-TXCAP-091, TOR-TXCAP-093, TOR-TXCAP-109
    pub(super) fn widened_ns_e9(&self, step_ns: i64) -> i128 {
        // A few numbers of 64 bits and a factor below 2^30: no step saturates.
        let longest_ns = i128::from(step_ns)
            .saturating_add(i128::from(self.j_ns))
            .saturating_add(i128::from(self.acc_ns).saturating_mul(2));
        let rate = i128::from(PPB_IN_ONE).saturating_add(i128::from(RATE_TOLERANCE_PPB));
        longest_ns.saturating_mul(rate)
    }

    /// The time `distance_ns` of the table as the slowest clock of the stamps shows it, in ns x
    /// 10^9. A step is long enough for it when [`widened_ns_e9`](Tolerances::widened_ns_e9) gives
    /// at least as much.
    ///
    /// Implements: TOR-TXCAP-091, TOR-TXCAP-093, TOR-TXCAP-109
    pub(super) fn shortest_ns_e9(&self, distance_ns: i128) -> i128 {
        // The factor is below 2^30: no distance below 2^97 ns saturates.
        let rate = i128::from(PPB_IN_ONE).saturating_sub(i128::from(self.t_ppb));
        distance_ns.saturating_mul(rate)
    }
}
