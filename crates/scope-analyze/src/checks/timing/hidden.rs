// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! A step that could hide a missing frame (TOR-TXCAP-109): two frames so far apart that, with the
//! jitter, an entry of the VL of one of them may have gone by between them without its frame.

use std::fmt;

use scope_decode::table::Table;

use super::super::Inputs;
use super::super::pauses::PlacedFrame;
use super::super::placement::placed;
use super::super::tolerances::Tolerances;
use crate::NS_PER_US;
use crate::result::codes::Code;
use crate::result::reasons::{Place, Reasons, Value};

/// The step that could hide a missing frame, by the record numbers of its two ES frames; shown as
/// the cause of the input error.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct HidingStep {
    /// The record number of the frame before the step.
    pub before_record: u64,
    /// The record number of the frame after it.
    pub after_record: u64,
}

impl fmt::Display for HidingStep {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let HidingStep {
            before_record,
            after_record,
        } = self;
        write!(
            f,
            "the step from frame {before_record} to frame {after_record} is so long that the \
             jitter could hide a missing frame"
        )
    }
}

/// The first step between two consecutive ES frames without a pause between them that could hide a
/// missing frame; in `reasons`, when they are wanted, one for each such step and each of the two
/// frames whose VL the hidden one may be of. It is for a fitting placement, in which each frame
/// lies on an entry of its VL; with another one there is no such step.
///
/// Implements: TOR-TXCAP-109
pub(crate) fn hiding_step(inputs: &Inputs<'_>, reasons: &mut Reasons) -> Option<HidingStep> {
    let placed = placed(inputs).filter(|p| p.fits)?;
    let mut first = None;
    let tolerances = Tolerances::of(&inputs.limits, &inputs.capture.setup);
    let frames = || inputs.board.frames.iter().zip(&placed.frames);
    let mut pauses = placed.pauses.iter().peekable();
    for (index, ((frame, on), (next, next_on))) in frames().zip(frames().skip(1)).enumerate() {
        if pauses.next_if(|pause| pause.before == index).is_some() {
            continue;
        }
        // The VL of an entry is a record of the table and the stamps lie from 0 to below 2^63 ns:
        // always an answer. A step without one could hide a frame.
        let hides = hidden(&inputs.table, &tolerances, on, next_on);
        if hides.is_some_and(|hides| hides == [None, None]) {
            continue;
        }
        let (before_record, after_record) = (frame.record.number, next.record.number);
        first.get_or_insert(HidingStep {
            before_record,
            after_record,
        });
        if !reasons.wanted() {
            break;
        }
        let step_ns = next_on.s_ns.saturating_sub(on.s_ns);
        let codes = [Code::Time011, Code::Time012];
        for (code, least_ns) in codes.into_iter().zip(hides.into_iter().flatten()) {
            if let Some(least_ns) = least_ns {
                let values = [
                    before_record.into(),
                    step_ns.into(),
                    Value::Number(least_ns),
                ];
                reasons.add(code, Place::Frame(after_record), &values);
            }
        }
    }
    first
}

/// The least step, ns, at which one frame may be left out between the frame `before` and the frame
/// `after`: first one right before `after`, which would then be on a later entry of its VL, then
/// one right after `before`, which would be on an earlier one; `None` where the step is shorter.
fn hidden(
    table: &Table,
    tolerances: &Tolerances,
    before: &PlacedFrame,
    after: &PlacedFrame,
) -> Option<[Option<i128>; 2]> {
    let widened_ns_e9 = tolerances.widened_ns_e9(after.s_ns.checked_sub(before.s_ns)?);
    // Times below 2^74 ns: never saturates.
    let to_next_ns = next_ns(table, after)?.saturating_sub(entry_ns(before));
    let from_previous_ns = entry_ns(after).saturating_sub(previous_ns(table, before)?);
    let least_ns = |distance_ns| {
        let reaches = widened_ns_e9 >= tolerances.shortest_ns_e9(distance_ns);
        reaches.then(|| tolerances.least_step_ns(distance_ns))
    };
    Some([to_next_ns, from_previous_ns].map(least_ns))
}

/// The time of the TX entry next after that of `frame` of the same VL, ns from the opening entry:
/// the entries of a VL lie one BAG apart (TOR-TXCAP-097).
pub(super) fn next_ns(table: &Table, frame: &PlacedFrame) -> Option<i128> {
    let bag_ns = table.vls.get(frame.entry.vl)?.bag_ns();
    Some(entry_ns(frame).saturating_add(i128::from(bag_ns)))
}

/// The time of the TX entry next before that of `frame` of the same VL, as [`next_ns`] gives it;
/// below 0 before the opening entry.
pub(super) fn previous_ns(table: &Table, frame: &PlacedFrame) -> Option<i128> {
    let bag_ns = table.vls.get(frame.entry.vl)?.bag_ns();
    Some(entry_ns(frame).saturating_sub(i128::from(bag_ns)))
}

/// The time of the entry of `frame`, ns from the opening entry.
fn entry_ns(frame: &PlacedFrame) -> i128 {
    // A number of 64 bits times 1000: never saturates.
    i128::from(frame.e_us).saturating_mul(i128::from(NS_PER_US))
}
