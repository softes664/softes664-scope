// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The values of a run for its record, whatever the checks find, in the order of their lines
//! (TOR-TXCAP-010, 107). The records skipped, the set-up, the losses of the link and the limits are
//! made here, those of the placement by [`placement`].

use super::{Inputs, placement};
use crate::out::Value;
use crate::pcapng::Record;

/// The values of the run on `inputs`, in the order of their lines.
///
/// Implements: TOR-TXCAP-010, TOR-TXCAP-107
pub(super) fn values(inputs: &Inputs<'_>) -> Vec<Value> {
    let mut values = vec![
        Value::Skipped {
            records: inputs.board.skipped,
        },
        Value::Setup {
            fields: inputs.capture.setup.fields.to_owned(),
        },
        placement::opening(inputs),
        losses(inputs),
    ];
    values.extend(placement::pauses(inputs));
    values.extend(placement::vls(inputs));
    values.push(placement::rate(inputs));
    values.push(Value::Limits {
        j_ns: inputs.limits.j_ns,
        ls_ns: inputs.limits.ls_ns,
    });
    values.push(placement::spread(inputs));
    values
}

/// The losses of the link, divided at the first and the last ES frame; without an ES frame
/// all of them are before the first.
///
/// Implements: TOR-TXCAP-010
fn losses(inputs: &Inputs<'_>) -> Value {
    let capture = &inputs.capture;
    let frames = &inputs.board.frames;
    let (first, last) = match (frames.first(), frames.last()) {
        (Some(first), Some(last)) => (
            marked_through(&capture.records, &first.record),
            // The decoder refuses marks of more losses than the totals give.
            capture
                .losses
                .saturating_sub(marked_through(&capture.records, &last.record)),
        ),
        _ => (capture.losses, 0),
    };
    Value::Losses {
        total: capture.losses,
        first,
        last,
        damaged: capture.damaged,
    }
}

/// The losses marked on `records` up to and with the record `end`: a mark stands for losses before
/// its own record, so these are all before `end`.
fn marked_through(records: &[Record<'_>], end: &Record<'_>) -> u32 {
    records
        .iter()
        .take_while(|r| r.number <= end.number)
        // The marks of a capture add up to its total at most, a number of 32 bits.
        .fold(0, |sum, r| sum.saturating_add(r.losses))
}

#[cfg(test)]
mod tests;
