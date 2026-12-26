// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The candidate sizes of a pause (TOR-TXCAP-093): the positions its next frame may lie on, and
//! those of them that carry the VLs of a segment.

use std::ops::Range;

use super::Tolerances;
use super::schedule::Schedule;
use crate::NS_PER_US;

/// The positions the frame after a pause may lie on, the frame before the pause on `before` and
/// stamped `step_ns` earlier; `None` when they are out of range.
///
/// They are one run: the next entry, a pause of size 0, always; then every entry no farther than
/// the step allows with the errors of the stamps, the jitter and both rates.
///
/// Implements: TOR-TXCAP-093
pub(super) fn candidates(
    schedule: &Schedule,
    before: u64,
    step_ns: i64,
    tolerances: &Tolerances,
) -> Option<Range<u64>> {
    let first = before.checked_add(1)?;
    // Rounded down, below 0 too: the entries lie whole us apart.
    let farthest_us = tolerances
        .widened_ns_e9(step_ns)
        .checked_div_euclid(tolerances.shortest_ns_e9(i128::from(NS_PER_US)))?;
    // Every distance below 0 reaches no entry.
    let farthest_us = i64::try_from(farthest_us.max(-1)).ok()?;
    let end = schedule.position_count_until(schedule.e_us(before)?.checked_add(farthest_us)?)?;
    Some(first..end.max(first.checked_add(1)?))
}

/// The numbers k for which `residue` + k times the repeated part of `schedule` is among
/// `positions`; `None` for a schedule without entries.
pub(super) fn parts(
    schedule: &Schedule,
    positions: &Range<u64>,
    residue: usize,
) -> Option<Range<u64>> {
    let residue = u64::try_from(residue).ok()?;
    let len = u64::try_from(schedule.repeat_len()).ok()?;
    if len == 0 {
        return None;
    }
    // The number of k whose position lies before `end`.
    let before = |end: u64| end.saturating_sub(residue).div_ceil(len);
    Some(before(positions.start)..before(positions.end))
}
