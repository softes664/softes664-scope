// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The checks of the fragments of a datagram: their places and sizes (036), its identification
//! (037) and the parts of it that are missing (038).
//!
//! They read the datagrams of the run and the sub-VLs of its frames
//! ([`Datagrams`](super::super::Datagrams)). A frame in no datagram fails at its own place by 031,
//! 032 or 033, so nothing blocks them; 038 counts it as a frame of its sub-VL where that is known.

use std::collections::BTreeMap;

use scope_decode::frame::FRAG_UNIT;

use super::super::pauses::LOST_OUT_OF_RANGE;
use super::super::{Board, Inputs, Outcome};
use super::{UID_036, UID_037, UID_038, each_frame, failure, vl_id};
use crate::out::Failure;

/// The record number of frame `i` of `b`; 0 for an index the board lacks.
fn number_at(b: &Board<'_>, i: usize) -> u64 {
    b.frames.get(i).map_or(0, |f| f.record.number)
}

/// 036: fails at each fragment of a datagram that starts below the end of the datagram's fragment
/// before it, or that has more fragments set and data of no multiple of 8 bytes above 0.
///
/// Implements: TOR-TXCAP-036
pub(in crate::checks) fn check_036(inputs: &Inputs<'_>) -> Outcome {
    let b = &inputs.board;
    each_frame(b, UID_036, |i, _| {
        let Some(part) = inputs.datagrams.part(i) else {
            return Ok(Vec::new());
        };
        let mut texts = Vec::new();
        if let Some((before, end)) = inputs.datagrams.end_before(i)
            && part.start < end
        {
            texts.push(format!(
                "the fragment starts at byte {} of its datagram, below byte {end}, the end of the \
                 fragment before it, frame {}",
                part.start,
                number_at(b, before)
            ));
        }
        let len = part.len();
        if part.more && (len == 0 || !len.is_multiple_of(FRAG_UNIT)) {
            texts.push(format!(
                "more fragments set and {len} bytes after the IPv4 header, not a multiple of \
                 {FRAG_UNIT} above 0"
            ));
        }
        Ok(texts)
    })
}

/// 037: fails at each frame with fragment offset 0 that takes the identification of a datagram in
/// progress of its VL and addresses.
///
/// Implements: TOR-TXCAP-037
pub(in crate::checks) fn check_037(inputs: &Inputs<'_>) -> Outcome {
    let b = &inputs.board;
    let taken = inputs.datagrams.list.iter().filter_map(|d| {
        let f = b.frames.get(*d.frames.first()?)?;
        let earlier = inputs.datagrams.list.get(d.repeats?)?;
        let last = *earlier.frames.last()?;
        Some(Failure {
            uid: UID_037,
            place: f.place,
            text: format!(
                "fragment offset 0 and identification {:#06x} of a datagram of VL {} in \
                 progress: frame {} of it has more fragments set",
                d.id,
                vl_id(&inputs.table, d.vl),
                number_at(b, last)
            ),
        })
    });
    Outcome {
        failures: taken.collect(),
        blocked_by: None,
    }
}

/// The last frame of a sub-VL.
#[derive(Debug, Clone, Copy)]
struct Last {
    /// The frame, an index into [`Board::frames`].
    frame: usize,
    /// The TX entries of its VL lost before it.
    lost: u64,
}

/// 038: fails at each fragment that starts above the end of the fragment before it in its
/// datagram; at the frame of a sub-VL next after a fragment of it with more fragments set, unless
/// it is of the same datagram; and at the first fragment of a datagram when its offset is above 0
/// and a frame of its sub-VL lies before it. The last two pass over the frames of unknown sub-VL. A
/// frame before a pause with a TX entry of its VL counts as none.
///
/// Implements: TOR-TXCAP-038
pub(in crate::checks) fn check_038(inputs: &Inputs<'_>) -> Outcome {
    let datagrams = &inputs.datagrams;
    // Per VL record and sub-VL its last frame.
    let mut last: BTreeMap<(usize, u8), Last> = BTreeMap::new();
    let mut out = Outcome::default();
    let of_frames = datagrams.sub_vls.iter().zip(&datagrams.passed);
    for (i, (f, (&sub_vl, passed))) in inputs.board.frames.iter().zip(of_frames).enumerate() {
        let mut texts: Vec<String> = hole(inputs, i).into_iter().collect();
        if let (Some(vl), None) = (f.vl, passed.lost) {
            texts.push(format!(
                "VL {}: {LOST_OUT_OF_RANGE}",
                vl_id(&inputs.table, vl)
            ));
        }
        if let (Some(vl), Some(sub_vl), Some(lost)) = (f.vl, sub_vl, passed.lost) {
            let before = last.insert((vl, sub_vl), Last { frame: i, lost });
            if let Some(before) = before.filter(|b| b.lost == lost) {
                texts.extend(part_missing(inputs, before.frame, i, (vl, sub_vl)));
            }
        }
        out.failures.extend(failure(UID_038, f.place, &texts));
    }
    out
}

/// The hole between ES frame `frame` and the fragment before it in its datagram.
fn hole(inputs: &Inputs<'_>, frame: usize) -> Option<String> {
    let (before, end) = inputs.datagrams.end_before(frame)?;
    let start = inputs.datagrams.part(frame)?.start;
    (start > end).then(|| {
        format!(
            "the fragment starts at byte {start} of its datagram, above byte {end}, the end of the \
             fragment before it, frame {}",
            number_at(&inputs.board, before)
        )
    })
}

/// The parts missing between ES frame `before` and ES frame `frame`, the next one of its VL record
/// and sub-VL: the last of the datagram of the one, the first of that of the other.
fn part_missing(
    inputs: &Inputs<'_>,
    before: usize,
    frame: usize,
    (vl, sub_vl): (usize, u8),
) -> Vec<String> {
    let datagrams = &inputs.datagrams;
    let member = datagrams.member(frame);
    let number = number_at(&inputs.board, before);
    let sub_vl = || format!("sub-VL {sub_vl} of VL {}", vl_id(&inputs.table, vl));
    let mut texts = Vec::new();
    let cut = datagrams.member(before).filter(|b| b.part.more);
    if cut.is_some_and(|b| member.is_none_or(|m| m.datagram != b.datagram)) {
        texts.push(format!(
            "frame {number}, the one of {} before it, has more fragments set and is of another \
             datagram",
            sub_vl()
        ));
    }
    if let Some(m) = member
        && m.part.start > 0
        && m.before.is_none()
    {
        texts.push(format!(
            "the first fragment of its datagram starts at byte {}, not 0, after frame {number} of \
             {}",
            m.part.start,
            sub_vl()
        ));
    }
    texts
}
