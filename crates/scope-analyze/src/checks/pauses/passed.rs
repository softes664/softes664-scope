// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! What lies in the pauses before each ES frame: their number and the TX entries of its VL lost in
//! them (TOR-TXCAP-037, 038, 040, 077, 101); without a placement their number alone
//! (TOR-TXCAP-114).

use std::collections::BTreeMap;

use super::{Pause, Pauses};

/// The text of a failure at an ES frame of a VL whose [`Passed::lost`] is no number to judge by,
/// which no placement gives: the frame fails, as it would pass unseen else.
pub(in crate::checks) const LOST_OUT_OF_RANGE: &str =
    "TX entries of the VL in the pauses before it out of range";

/// What lies in the pauses before an ES frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Passed {
    /// The pauses before the frame: the index of its segment.
    pub pauses: usize,
    /// The TX entries of the frame's own VL in them, 0 for a frame of no VL; `None` when they are
    /// not known, as in a run without a placement.
    pub lost: Option<u64>,
}

impl Pauses {
    /// What lies in the pauses before each ES frame; `vls` are the VLs the frames carry, in file
    /// order.
    ///
    /// Every position from the first frame on holds a frame or lies in a pause. So the entries of a
    /// VL lost before a frame are its entries up to the frame less the frames on them, whatever VL
    /// those carry, and no pause is looked at once per VL.
    pub(in crate::checks) fn passed(&self, vls: &[Option<usize>]) -> Vec<Passed> {
        let mut passed = Vec::with_capacity(self.frames.len());
        // Per VL record the frames on its entries so far.
        let mut held: BTreeMap<usize, u64> = BTreeMap::new();
        let frames = self.frames.iter().zip(vls);
        for ((frame, &vl), pauses) in frames.zip(pauses_before(&self.pauses)) {
            let on_entry = held.entry(frame.entry.vl).or_default();
            // At most the number of frames: never saturates.
            *on_entry = on_entry.saturating_add(1);
            let lost = vl.map_or(Some(0), |vl| {
                // In range: the time of every position was computed when it was placed.
                let entries = self.entries_until(vl, frame.position)?;
                // The frames counted lie on the entries counted: never saturates.
                Some(entries.saturating_sub(held.get(&vl).copied().unwrap_or_default()))
            });
            passed.push(Passed { pauses, lost });
        }
        passed
    }
}

/// The number of pauses before each ES frame of a capture, from the first frame on; `pauses` are
/// those of the capture, in file order.
fn pauses_before(pauses: &[Pause]) -> impl Iterator<Item = usize> {
    let mut ahead = pauses.iter().peekable();
    let mut before = 0_usize;
    (0_usize..).map(move |frame| {
        if ahead.next_if(|pause| pause.after == frame).is_some() {
            // At most the number of frames: never saturates.
            before = before.saturating_add(1);
        }
        before
    })
}

/// What lies in the pauses before each of the `frames` ES frames of a run without a placement,
/// `pauses` those of its capture in file order. How many entries went by in a pause is not known
/// then.
///
/// Implements: TOR-TXCAP-114
pub(in crate::checks) fn passed_unplaced(pauses: &[Pause], frames: usize) -> Vec<Passed> {
    let before = pauses_before(pauses).take(frames);
    before.map(|pauses| Passed { pauses, lost: None }).collect()
}
