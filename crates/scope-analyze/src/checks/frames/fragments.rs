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
use super::super::{Inputs, Outcome};
use super::{Found, UID_036, UID_037, UID_038, at_frame, each_frame, head, number_at, vl_id};
use crate::result::codes::Code;
use crate::result::reasons::Value;

/// 036: fails at each fragment of a datagram that starts below the end of the datagram's fragment
/// before it, or that has more fragments set and data of no multiple of 8 bytes above 0.
///
/// Implements: TOR-TXCAP-036
pub(in crate::checks) fn check_036(inputs: &Inputs<'_>) -> Outcome {
    let b = &inputs.board;
    each_frame(inputs, UID_036, |i, _, found| {
        let Some(member) = inputs.datagrams.member(i) else {
            return Ok(());
        };
        let part = member.part;
        let head = || head(inputs, member.datagram, i);
        if let Some((before, end)) = inputs.datagrams.end_before(i)
            && part.start < end
        {
            let before = number_at(b, before);
            let text = format!(
                "the fragment starts at byte {} of its datagram, below byte {end}, the end of the \
                 fragment before it, frame {before}",
                part.start,
            );
            let (start, end) = (Value::count(part.start), Value::count(end));
            let [first, frames] = head();
            found.fails(
                Code::Msg001,
                &[first, frames, before.into(), start, end],
                text,
            );
        }
        let len = part.len();
        if part.more && (len == 0 || !len.is_multiple_of(FRAG_UNIT)) {
            let text = format!(
                "more fragments set and {len} bytes after the IPv4 header, not a multiple of \
                 {FRAG_UNIT} above 0"
            );
            let [first, frames] = head();
            found.fails(Code::Msg002, &[first, frames, Value::count(len)], text);
        }
        Ok(())
    })
}

/// 037: fails at each frame with fragment offset 0 that takes the identification of a datagram in
/// progress of its VL and addresses.
///
/// Implements: TOR-TXCAP-037
pub(in crate::checks) fn check_037(inputs: &Inputs<'_>) -> Outcome {
    let b = &inputs.board;
    let mut out = Outcome::of(inputs);
    let list = &inputs.datagrams.list;
    let taken = list.iter().filter_map(|d| {
        let frame = b.frames.get(*d.frames.first()?)?;
        let last = *list.get(d.repeats?)?.frames.last()?;
        Some((d, frame, d.repeats?, last))
    });
    for (d, frame, earlier, last) in taken {
        at_frame(&mut out, UID_037, frame, |found| {
            let text = format!(
                "fragment offset 0 and identification {:#06x} of a datagram of VL {} in \
                 progress: frame {} of it has more fragments set",
                d.id,
                vl_id(&inputs.table, d.vl),
                number_at(b, last)
            );
            let [first, frames] = head(inputs, earlier, last);
            found.fails(Code::Msg003, &[first, frames, d.id.into()], text);
            Ok(())
        });
    }
    out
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
    let mut out = Outcome::of(inputs);
    let of_frames = datagrams.sub_vls.iter().zip(&datagrams.passed);
    for (i, (f, (&sub_vl, passed))) in inputs.board.frames.iter().zip(of_frames).enumerate() {
        at_frame(&mut out, UID_038, f, |found| {
            hole(inputs, i, found);
            if let (Some(vl), None) = (f.vl, passed.lost) {
                let vl = vl_id(&inputs.table, vl);
                found.texts.push(format!("VL {vl}: {LOST_OUT_OF_RANGE}"));
            }
            if let (Some(vl), Some(sub_vl), Some(lost)) = (f.vl, sub_vl, passed.lost) {
                let before = last.insert((vl, sub_vl), Last { frame: i, lost });
                if let Some(before) = before.filter(|b| b.lost == lost) {
                    part_missing(inputs, before.frame, i, (vl, sub_vl), found);
                }
            }
            Ok(())
        });
    }
    out
}

/// The hole between ES frame `frame` and the fragment before it in its datagram.
fn hole(inputs: &Inputs<'_>, frame: usize, found: &mut Found<'_>) {
    let datagrams = &inputs.datagrams;
    let (Some((before, end)), Some(member)) =
        (datagrams.end_before(frame), datagrams.member(frame))
    else {
        return;
    };
    let start = member.part.start;
    if start > end {
        let before = number_at(&inputs.board, before);
        let text = format!(
            "the fragment starts at byte {start} of its datagram, above byte {end}, the end of the \
             fragment before it, frame {before}"
        );
        let [first, frames] = head(inputs, member.datagram, frame);
        let (start, end) = (Value::count(start), Value::count(end));
        found.fails(
            Code::Msg004,
            &[first, frames, before.into(), start, end],
            text,
        );
    }
}

/// The parts missing between ES frame `before` and ES frame `frame`, the next one of its VL record
/// and sub-VL: the last of the datagram of the one, the first of that of the other.
fn part_missing(
    inputs: &Inputs<'_>,
    before: usize,
    frame: usize,
    (vl, sub_vl): (usize, u8),
    found: &mut Found<'_>,
) {
    let datagrams = &inputs.datagrams;
    let member = datagrams.member(frame);
    let number = number_at(&inputs.board, before);
    let sub_vl = || format!("sub-VL {sub_vl} of VL {}", vl_id(&inputs.table, vl));
    let cut = datagrams.member(before).filter(|b| b.part.more);
    if let Some(cut) = cut.filter(|b| member.is_none_or(|m| m.datagram != b.datagram)) {
        let text = format!(
            "frame {number}, the one of {} before it, has more fragments set and is of another \
             datagram",
            sub_vl()
        );
        let [first, frames] = head(inputs, cut.datagram, before);
        found.fails(Code::Msg005, &[first, frames, number.into()], text);
    }
    if let Some(m) = member
        && m.part.start > 0
        && m.before.is_none()
    {
        let text = format!(
            "the first fragment of its datagram starts at byte {}, not 0, after frame {number} of \
             {}",
            m.part.start,
            sub_vl()
        );
        found.fails(
            Code::Msg006,
            &[number.into(), Value::count(m.part.start)],
            text,
        );
    }
}
