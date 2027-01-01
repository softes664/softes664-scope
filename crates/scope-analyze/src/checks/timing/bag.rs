// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The BAG of each VL (TOR-TXCAP-091): no two of its ES frames come closer than their number of
//! BAGs, less the jitter, the errors of the stamps and the tolerances of both clocks.
//!
//! The check reads the frames, the table, the limits and the set-up of the capture, never the
//! placement, for which it is asked first (TOR-TXCAP-114).

use scope_decode::table::Table;

use super::super::board::{Board, BoardFrame};
use super::super::placement::vl_name;
use super::super::tolerances::Tolerances;
use super::super::{Inputs, Outcome};
use crate::out::{Failure, Place};

/// The UID of the check of the BAG of each VL.
const UID_091: u16 = 91;

/// 091: fails, for each transmit VL, at the later frame of the first pair of its ES frames that
/// are too close.
///
/// Implements: TOR-TXCAP-091
pub(in crate::checks) fn check_091(inputs: &Inputs<'_>) -> Outcome {
    let tolerances = Tolerances::of(&inputs.limits, &inputs.capture.setup);
    let mut out = Outcome::of(inputs);
    out.failures = early_frames(&inputs.table, &inputs.board, &tolerances);
    out
}

/// The failures of the BAG in the frames of `board` against `table`, at most one per transmit VL.
/// Whether a placement is taken goes by them too, so the lines and that decision cannot differ.
///
/// Implements: TOR-TXCAP-091, TOR-TXCAP-114
pub(in crate::checks) fn early_frames(
    table: &Table,
    board: &Board<'_>,
    tolerances: &Tolerances,
) -> Vec<Failure> {
    let failure = |(vl, frames): (usize, Vec<_>)| early_frame(table, vl, &frames, tolerances);
    board.by_vl().into_iter().filter_map(failure).collect()
}

/// The failure at the later frame of the first pair of `frames`, those of VL record `vl` of `table`
/// in file order, that are too close.
///
/// Implements: TOR-TXCAP-091
fn early_frame(
    table: &Table,
    vl: usize,
    frames: &[&BoardFrame<'_>],
    tolerances: &Tolerances,
) -> Option<Failure> {
    // The VL of a frame is a record of the table and a pair two of its frames: never used. An index
    // that led nowhere would be a failure, not a pass.
    let not_found = |what: &str| Failure {
        uid: UID_091,
        place: Place::Run,
        text: format!("{}: {what} not found", vl_name(table, vl)),
    };
    let Some(record) = table.vls.get(vl) else {
        return Some(not_found("its BAG"));
    };
    let stamps_ns: Vec<i64> = frames.iter().map(|f| f.record.stamp_ns).collect();
    let (i, j) = first_early_pair(&stamps_ns, record.bag_ns(), tolerances)?;
    let (Some(earlier), Some(later)) = (frames.get(i), frames.get(j)) else {
        return Some(not_found("two frames too close"));
    };
    // Two stamps from 0 to below 2^63 ns: never saturates.
    let step_ns = (later.record.stamp_ns).saturating_sub(earlier.record.stamp_ns);
    Some(Failure {
        uid: UID_091,
        place: later.place,
        text: format!(
            "{}: frame {} comes {step_ns} ns after frame {}, too soon for {} BAG of {} ms",
            vl_name(table, vl),
            later.record.number,
            earlier.record.number,
            j.saturating_sub(i),
            record.bag_ms,
        ),
    })
}

/// The failure of a run whose frames are not placed for coming too close, but in which no check
/// failed: such a run never passes.
///
/// Implements: TOR-TXCAP-114
pub(crate) fn unnamed_early_frames() -> Failure {
    Failure {
        uid: UID_091,
        place: Place::Run,
        text: "frames closer than the BAG allows have no failure line".to_owned(),
    }
}

/// The indices (i, j) of the first two frames of a VL of the BAG `bag_ns` that are too close, the
/// smallest j, then the smallest i; `stamps_ns` are the stamps of its frames in file order.
///
/// Frame j is too close to frame i before it when its lead ([`leads_ns_e9`]) is below that of i by
/// more than the allowance, so the largest lead before j tells whether there is such a frame.
///
/// Implements: TOR-TXCAP-091
pub(super) fn first_early_pair(
    stamps_ns: &[i64],
    bag_ns: i64,
    tolerances: &Tolerances,
) -> Option<(usize, usize)> {
    // Both leads hold the jitter and the errors of the stamps, so their difference is without
    // them; they are allowed here, once a pair.
    let allowance_ns_e9 = tolerances.widened_ns_e9(0);
    let mut leads = leads_ns_e9(stamps_ns, bag_ns, tolerances).enumerate();
    let mut most_ns_e9 = i128::MIN;
    let (j, least_ns_e9) = leads.find_map(|(j, lead_ns_e9)| {
        let least_ns_e9 = lead_ns_e9.saturating_add(allowance_ns_e9);
        most_ns_e9 = most_ns_e9.max(lead_ns_e9);
        (least_ns_e9 < most_ns_e9).then_some((j, least_ns_e9))
    })?;
    let i = leads_ns_e9(stamps_ns, bag_ns, tolerances).position(|lead| lead > least_ns_e9)?;
    Some((i, j))
}

/// The lead of each frame of a VL of the BAG `bag_ns` with the stamps `stamps_ns`, in file order,
/// in ns x 10^9: that of frame k is its stamp widened by the tolerances less the shortest time k
/// BAGs take.
///
/// Implements: TOR-TXCAP-091, TOR-TXCAP-152, TOR-TXCAP-153
pub(in crate::checks) fn leads_ns_e9(
    stamps_ns: &[i64],
    bag_ns: i64,
    tolerances: &Tolerances,
) -> impl Iterator<Item = i128> {
    // Below 2^122 for the BAG of a table and any stamps and number of frames: no step saturates.
    (0_i128..).zip(stamps_ns).map(move |(k, &stamp_ns)| {
        let due_ns = k.saturating_mul(i128::from(bag_ns));
        let shortest_ns_e9 = tolerances.shortest_ns_e9(due_ns);
        (tolerances.widened_ns_e9(stamp_ns)).saturating_sub(shortest_ns_e9)
    })
}
