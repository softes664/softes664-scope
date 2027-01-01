// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! What does not fit in a run that fails, for its result file: the frames of a VL closer than its
//! BAG allows (TOR-TXCAP-152, 153, in `close`); and, when no placement fits or none was taken,
//! whether one is told all the same (146, 147, 154, in `told`), by the VLs that count (145, in
//! `counting`) and the counts of `ranks`, and what is said of it (148, 149, 151, in `entries`), or
//! else how far the capture fits (150).

mod close;
mod counting;
#[cfg(test)]
mod counts;
mod entries;
mod ranks;
mod told;

use std::collections::BTreeSet;

use close::{TooClose, close_frames};
#[cfg(test)]
pub(crate) use counts::cuts_counted;
pub(crate) use entries::Entries;
use entries::Stretch;
use told::told;

use super::pauses::{LeftOut, Reach, Schedule, Seen, reach, seen, tx_entries};
use super::tolerances::Tolerances;
use super::{Inputs, Placement};
use crate::out::Results;
use crate::result::codes::{Code, When};
use crate::result::reasons::{Place, Reasons, Value};

/// Adds to `reasons` what does not fit in the run on `inputs` whose checks gave `results`: nothing
/// unless reasons are wanted, the run fails and its capture holds an ES frame. When no placement
/// fits or none was taken, but one is told, its entries.
///
/// Implements: TOR-TXCAP-142, TOR-TXCAP-144
pub(crate) fn unfit(
    inputs: &Inputs<'_>,
    results: &Results,
    reasons: &mut Reasons,
) -> Option<Entries> {
    if !reasons.wanted() || results.passed() || inputs.board.frames.is_empty() {
        return None;
    }
    if let Placement::Placed(placed) = &inputs.placement
        && placed.fits
    {
        too_close(inputs, &BTreeSet::new(), reasons);
        return None;
    }
    let frames = seen(&inputs.capture, &inputs.board);
    let told = entries_told(inputs, &frames);
    let mut vls_told = BTreeSet::new();
    if let Some(entries) = &told {
        reasons.hold(When::Told);
        out_of_place(inputs, entries, reasons);
        vls_told = entries.vls_told(&frames);
    } else {
        reasons.hold(When::Untold);
    }
    let left_out = too_close(inputs, &vls_told, reasons);
    if told.is_none() {
        not_determined(inputs, &frames, &left_out, reasons);
    }
    told
}

/// The entries of the placement that is told of the run on `inputs`, whose ES frames are `frames`;
/// `None` when none is.
fn entries_told(inputs: &Inputs<'_>, frames: &[Seen]) -> Option<Entries> {
    let (table, net) = (&inputs.table, inputs.options.net);
    let schedule = Schedule::new(tx_entries(table, net));
    let tolerances = Tolerances::of(&inputs.limits, &inputs.capture.setup);
    let told = told(table, net, &schedule, frames, &tolerances)?;
    let resolution = inputs.capture.resolution;
    Entries::of(table, &schedule, frames, &told, resolution)
}

/// Adds to `reasons` how far a placement fits `frames`, the ES frames of the run on `inputs`, of
/// which none is told: the first one with which none fits, the stamps of `left_out` aside, or that
/// only those before the first pause were looked at; nothing when all fit so.
///
/// Implements: TOR-TXCAP-150
fn not_determined(inputs: &Inputs<'_>, frames: &[Seen], left_out: &LeftOut, reasons: &mut Reasons) {
    let schedule = Schedule::new(tx_entries(&inputs.table, inputs.options.net));
    let tolerances = Tolerances::of(&inputs.limits, &inputs.capture.setup);
    let is_taken = matches!(inputs.placement, Placement::Placed(_));
    match reach(&schedule, frames, &tolerances, is_taken, left_out) {
        Some(Reach::Below(frame)) => {
            // One of the ES frames: always there.
            if let Some(frame) = inputs.board.frames.get(frame) {
                reasons.add(Code::Time018, Place::Frame(frame.record.number), &[]);
            }
        }
        Some(Reach::ToPause) => reasons.add(Code::Time019, Place::Run, &[]),
        Some(Reach::All) | None => {}
    }
}

/// Adds to `reasons` what a placement that is told finds, of which `entries` are: the frames out of
/// range, the entries without a frame where no loss is marked, and those of several frames.
///
/// Implements: TOR-TXCAP-149, TOR-TXCAP-151
fn out_of_place(inputs: &Inputs<'_>, entries: &Entries, reasons: &mut Reasons) {
    // The VL of a frame or an entry is a record of the table: always there.
    let vl_id = |vl: usize| inputs.table.vls.get(vl).map(|record| record.vl_id);
    for (frame, named) in inputs.board.frames.iter().zip(&entries.frames) {
        let out = named.filter(|named| !named.is_in_range);
        let Some((named, vl)) = out.zip(frame.vl.and_then(vl_id)) else {
            continue;
        };
        let code = if named.delay_ns < 0 {
            Code::Time014
        } else {
            Code::Time015
        };
        let values = [vl.into(), named.delay_ns.into()];
        reasons.add(code, Place::Frame(frame.record.number), &values);
    }
    let mut add = |code: Code, found: &Stretch| {
        let Some(vl) = vl_id(found.vl) else {
            return;
        };
        let Stretch { period, entry, .. } = *found;
        let values = [found.count.into(), vl.into(), Value::Time(found.at)];
        reasons.add(code, Place::Entry { period, entry }, &values);
    };
    for found in &entries.missing {
        add(Code::Time016, found);
    }
    for found in &entries.shared {
        add(Code::Time017, found);
    }
}

/// Adds to `reasons` the frames of each VL that its BAG does not allow: those out of their time,
/// and the two of which that cannot be told; nothing for a VL of `vls_told`, whose frames a
/// placement that is told has named. Gives those frames, and the two when they are the only ones of
/// the run.
///
/// Implements: TOR-TXCAP-150, TOR-TXCAP-152, TOR-TXCAP-153
fn too_close(inputs: &Inputs<'_>, vls_told: &BTreeSet<usize>, reasons: &mut Reasons) -> LeftOut {
    let mut named = Vec::new();
    let mut open = Vec::new();
    let tolerances = Tolerances::of(&inputs.limits, &inputs.capture.setup);
    let by_vl = inputs.board.by_vl().into_iter();
    for (vl, frames) in by_vl.filter(|(vl, _)| !vls_told.contains(vl)) {
        // The VL of a frame is a record of the table: always there.
        let Some(record) = inputs.table.vls.get(vl) else {
            continue;
        };
        let stamps_ns: Vec<i64> = frames.iter().map(|f| f.record.stamp_ns).collect();
        // A VL that keeps its BAG has no such frame.
        let close = close_frames(&stamps_ns, record.bag_ns(), &tolerances);
        let number = |frame: usize| frames.get(frame).map(|f| f.record.number);
        // Its index among all ES frames, whose record numbers rise.
        let index = |frame: usize| {
            let all = &inputs.board.frames;
            all.binary_search_by_key(&number(frame)?, |f| f.record.number)
                .ok()
        };
        let mut add = |code: Code, found: &TooClose| {
            if let Some((frame, other)) = number(found.frame).zip(number(found.other)) {
                let values = [
                    other.into(),
                    found.distance_ns.into(),
                    Value::Number(found.least_ns),
                ];
                reasons.add(code, Place::Frame(frame), &values);
            }
        };
        for found in &close.named {
            add(Code::Time020, found);
            named.extend(index(found.frame));
        }
        if let Some(found) = &close.open {
            add(Code::Time021, found);
            open.push([index(found.frame), index(found.other)]);
        }
    }
    let either = match open[..] {
        [[Some(frame), Some(other)]] => Some([frame, other]),
        _ => None,
    };
    LeftOut { named, either }
}

#[cfg(test)]
#[expect(
    clippy::arithmetic_side_effects,
    reason = "test arithmetic on frame numbers and stamps"
)]
pub(super) mod tests;
