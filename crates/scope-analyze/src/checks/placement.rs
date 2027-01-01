// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! What a run tells of the placement of the ES frames ([`Placement`]): the check of the VLs
//! against the TX entries (TOR-TXCAP-050) and the values for the run record (TOR-TXCAP-010, 107),
//! none where no placement is taken (TOR-TXCAP-114).

use std::collections::BTreeMap;

use scope_decode::table::Table;

use super::board::BoardFrame;
use super::pauses::{Pause, Pauses, PlacedFrame, Placement};
use super::{Inputs, Outcome};
use crate::out::{Failure, Place, Value, vl_hex};
use crate::result::codes::Code;
use crate::result::reasons;

/// The UID of the check of the VLs against the entries.
const UID_050: u16 = 50;

/// 050: fails at each ES frame whose VL is not that of its entry, and at the run without an ES
/// frame or a placement.
///
/// Implements: TOR-TXCAP-050
pub(super) fn check_050(inputs: &Inputs<'_>) -> Outcome {
    let fails = |place: Place, text: String| Failure {
        uid: UID_050,
        place,
        text,
    };
    let mut out = Outcome::of(inputs);
    out.failures = match &inputs.placement {
        Placement::NoFrame => {
            out.reasons.add(Code::Time001, reasons::Place::Run, &[]);
            vec![fails(Place::Run, "no frame of the ES".to_owned())]
        }
        // A run does not judge it then; a verdict without a placement is never a pass.
        Placement::NotTaken(_) => {
            let text = "no placement: frames closer than the BAG allows";
            vec![fails(Place::Run, text.to_owned())]
        }
        Placement::Placed(pauses) => {
            if !pauses.fits {
                out.reasons.add(Code::Time013, reasons::Place::Run, &[]);
            }
            let placed = inputs.board.frames.iter().zip(&pauses.frames);
            let differ = placed.filter(|(frame, placed)| frame.vl != Some(placed.entry.vl));
            let failure = |(frame, placed): (&BoardFrame<'_>, &PlacedFrame)| {
                fails(frame.place, text(&inputs.table, frame.vl, placed.entry.vl))
            };
            differ.map(failure).collect()
        }
    };
    out
}

/// The text of a frame of VL record `vl` on an entry of VL record `want`.
fn text(table: &Table, vl: Option<usize>, want: usize) -> String {
    let found = vl.map_or("no transmit VL".to_owned(), |vl| vl_name(table, vl));
    format!("{found} where the schedule has {}", vl_name(table, want))
}

/// `VL` and the `vl_id` of VL record `vl` of `table` in hex; `VL record <vl>` when the table has no
/// such record.
pub(super) fn vl_name(table: &Table, vl: usize) -> String {
    match table.vls.get(vl) {
        Some(v) => format!("VL {}", vl_hex(v.vl_id)),
        None => format!("VL record {vl}"),
    }
}

/// The placement; `None` without an ES frame and when none is taken.
pub(super) fn placed<'i>(inputs: &'i Inputs<'_>) -> Option<&'i Pauses> {
    match &inputs.placement {
        Placement::NoFrame | Placement::NotTaken(_) => None,
        Placement::Placed(pauses) => Some(pauses),
    }
}

/// The opening entry.
///
/// Implements: TOR-TXCAP-010, TOR-TXCAP-114
pub(super) fn opening(inputs: &Inputs<'_>) -> Value {
    Value::Opening {
        entry: placed(inputs).map(|p| (p.opening.index, p.opening.time_us)),
    }
}

/// The pauses, in file order; without a placement their sizes are none.
///
/// Implements: TOR-TXCAP-010, TOR-TXCAP-114
pub(super) fn pauses(inputs: &Inputs<'_>) -> Vec<Value> {
    // A pause counts the frames of the board, so every index is found and no line is lost.
    let number = |frame: usize| Some(inputs.board.frames.get(frame)?.record.number);
    let pauses = match &inputs.placement {
        Placement::NoFrame => &[][..],
        Placement::NotTaken(pauses) => pauses,
        Placement::Placed(placed) => &placed.pauses,
    };
    let value = |pause: &Pause| {
        Some(Value::Pause {
            before: number(pause.before)?,
            after: number(pause.after)?,
            losses: pause.losses,
            step_ns: pause.step_ns,
            entries: pause.size,
        })
    };
    pauses.iter().filter_map(value).collect()
}

/// The transmit VLs of the network, in the order of their records. The ES frames of a VL are
/// counted by their destination address alone.
///
/// Implements: TOR-TXCAP-010, TOR-TXCAP-114
pub(super) fn vls(inputs: &Inputs<'_>) -> Vec<Value> {
    let mut frames: BTreeMap<usize, usize> = BTreeMap::new();
    for frame in &inputs.board.frames {
        if let Some(vl) = inputs.board.destination_vl(frame.record.data) {
            let count = frames.entry(vl).or_default();
            // At most the number of frames: never saturates.
            *count = count.saturating_add(1);
        }
    }
    let network = inputs.options.net.bit();
    let vls = inputs.table.vls.iter().enumerate();
    vls.filter(|(_, v)| v.transmits_on(network))
        .map(|(index, vl)| Value::Vl {
            vl_id: vl.vl_id,
            frames: frames.get(&index).copied().unwrap_or_default(),
            // Never 0: the frames span a whole period, and each of these VLs has entries in it.
            entries: placed(inputs).and_then(|p| p.entries_placed(index)),
            spread_ns: placed(inputs)
                .and_then(|p| p.delays.vls.get(&index))
                .map(|delays| delays.spread.ceil_ns()),
        })
        .collect()
}

/// The rate of the clock map.
///
/// Implements: TOR-TXCAP-010, TOR-TXCAP-114
pub(super) fn rate(inputs: &Inputs<'_>) -> Value {
    Value::Rate {
        hundredths: placed(inputs).map(|p| p.map.rate_hundredths()),
    }
}

/// The network spread.
///
/// Implements: TOR-TXCAP-010, TOR-TXCAP-114
pub(super) fn spread(inputs: &Inputs<'_>) -> Value {
    Value::Spread {
        spread_ns: placed(inputs).map(|p| p.delays.network.spread.ceil_ns()),
    }
}

#[cfg(test)]
mod tests;
