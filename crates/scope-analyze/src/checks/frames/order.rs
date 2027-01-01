// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The checks of the order of the ES frames of each VL: their sequence numbers (TOR-TXCAP-040) and
//! the round robin of its sub-VLs (TOR-TXCAP-101). They judge the frames with a VL only; a frame
//! without one fails 031 and is no input here.

use std::collections::BTreeMap;

use super::super::pauses::LOST_OUT_OF_RANGE;
use super::super::timing::{LastFrame, advanced};
use super::super::{Inputs, Outcome};
use super::{UID_040, UID_101, at_frame, vl_id};
use crate::result::codes::Code;

/// 040: fails at each ES frame of a VL whose sequence number (its last byte) is not the next after
/// that of the frame of its VL before it. The first frame of the VL may have any number, and so may
/// a frame with a pause between it and that frame. Each step is judged by itself, so numbers
/// shifted from a frame on fail once.
///
/// Implements: TOR-TXCAP-040
pub(in crate::checks) fn check_040(inputs: &Inputs<'_>) -> Outcome {
    // Per VL record its last frame.
    let mut last: BTreeMap<usize, LastFrame> = BTreeMap::new();
    let mut out = Outcome::of(inputs);
    let of_frames = inputs.board.frames.iter().zip(&inputs.datagrams.passed);
    for (f, &passed) in of_frames {
        let (Some(vl), Some(&sn)) = (f.vl, f.record.data.last()) else {
            continue;
        };
        let record = f.record.number;
        let before = last.insert(vl, LastFrame { record, sn, passed });
        let Some(before) = before.filter(|b| b.passed.pauses == passed.pauses) else {
            continue;
        };
        let next = advanced(before.sn, 0);
        if sn != next {
            at_frame(&mut out, UID_040, f, |found| {
                let text = format!(
                    "sequence number {sn} is not {next}, the successor of {} of the frame of VL {} \
                     before it, frame {}",
                    before.sn,
                    vl_id(&inputs.table, vl),
                    before.record
                );
                let (want, before) = (next.into(), before.record.into());
                if sn == 0 {
                    found.fails(Code::Seq002, &[want, before], text);
                } else {
                    found.fails(Code::Seq001, &[sn.into(), want, before], text);
                }
                Ok(())
            });
        }
    }
    out
}

/// What the frames of a VL so far say of its sub-VLs.
#[derive(Debug, Clone, Copy, Default)]
struct Turns {
    /// The frames of the VL.
    frames: u64,
    /// The last of them of known sub-VL.
    known: Option<Turn>,
    /// The segment of the last failure, by the pauses before it.
    failed: Option<usize>,
}

/// A frame of known sub-VL.
#[derive(Debug, Clone, Copy)]
struct Turn {
    /// Its sub-VL.
    sub_vl: u8,
    /// The turns before it: the frames of its VL and the TX entries of its VL lost.
    number: u64,
    /// The number of its record.
    record: u64,
}

/// The sub-VL `turns` places after `sub_vl` in `cycle`; `None` when `cycle` does not hold it.
fn later(cycle: &[u8], sub_vl: u8, turns: u64) -> Option<u8> {
    let from = cycle.iter().position(|&s| s == sub_vl)?;
    let turns = turns.checked_rem(u64::try_from(cycle.len()).ok()?)?;
    let at = usize::try_from(turns).ok()?;
    cycle.iter().cycle().nth(from.checked_add(at)?).copied()
}

/// 101: fails, on a VL whose transmit ports have two sub-VLs or more, at a frame of known sub-VL
/// that is not the one whose turn it is by the frame of known sub-VL before it: the sub-VLs take
/// turns in rising order, one for each frame of the VL and for each of its TX entries lost in a
/// pause. Only the first such frame of a VL in each segment fails, each of them has its reason.
///
/// Implements: TOR-TXCAP-101
pub(in crate::checks) fn check_101(inputs: &Inputs<'_>) -> Outcome {
    let datagrams = &inputs.datagrams;
    let mut turns: BTreeMap<usize, Turns> = BTreeMap::new();
    let mut out = Outcome::of(inputs);
    let of_frames = datagrams.sub_vls.iter().zip(&datagrams.passed);
    for (f, (&sub_vl, passed)) in inputs.board.frames.iter().zip(of_frames) {
        let Some(vl) = f.vl else {
            continue;
        };
        let cycle = inputs.ports.cycle(vl);
        if cycle.len() < 2 {
            continue;
        }
        let of_vl = turns.entry(vl).or_default();
        let frames_before = of_vl.frames;
        // Frames and entries of a capture, both far below 2^64: neither sum saturates.
        of_vl.frames = frames_before.saturating_add(1);
        let Some(lost) = passed.lost else {
            at_frame(&mut out, UID_101, f, |found| {
                let vl = vl_id(&inputs.table, vl);
                found.texts.push(format!("VL {vl}: {LOST_OUT_OF_RANGE}"));
                Ok(())
            });
            continue;
        };
        let number = frames_before.saturating_add(lost);
        let Some(sub_vl) = sub_vl else {
            continue;
        };
        let record = f.record.number;
        let turn = Turn {
            sub_vl,
            number,
            record,
        };
        let Some(before) = of_vl.known.replace(turn) else {
            continue;
        };
        // Neither count falls from frame to frame.
        let k = number.saturating_sub(before.number);
        let Some(due) = later(cycle, before.sub_vl, k).filter(|&due| due != sub_vl) else {
            continue;
        };
        at_frame(&mut out, UID_101, f, |found| {
            let values = [sub_vl.into(), due.into(), before.record.into()];
            found.reason(Code::Seq005, &values);
            if of_vl.failed.replace(passed.pauses) != Some(passed.pauses) {
                found.texts.push(format!(
                    "sub-VL {sub_vl} of VL {}: turn {k} after frame {} of sub-VL {} is that of \
                     sub-VL {due}",
                    vl_id(&inputs.table, vl),
                    before.record,
                    before.sub_vl
                ));
            }
            Ok(())
        });
    }
    out
}
