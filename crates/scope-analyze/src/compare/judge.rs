// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The judgement of the frames: a judged one without a copy fails unless a gap excuses it
//! (TOR-TXCAP-121), one with a copy when the two differ or were sent too far apart (123, 124).
//! What no failure decides is whether every skew can be told (125) and every VL has a pair (127).

use scope_decode::frame::ETH_SRC;
use scope_decode::table::{Table, VlDef};

use super::CompareError;
use super::detail::{no_copy, place, record};
use super::frames::{Frame, MOST_APART_NS, Side, is_compared};
use crate::host::Interval;
use crate::out::{Failure, Place};
use crate::result::codes::Code;
use crate::result::reasons::{Reasons, Value};

/// The most two frames may lie apart in host time to be for certain no more than 0.5 ms apart, ns:
/// 0.5 ms by a host clock slow by 50 000 ppb.
const SURELY_IN_TIME_NS: u128 = 499_975;

/// How much later one frame was on the wire than another, ns, below 0 when it was earlier: a time
/// from the least to the most.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Skew {
    pub least_ns: i128,
    pub most_ns: i128,
}

impl Skew {
    /// That of a frame of the host times `g` behind one of the host times `f`.
    pub(super) fn between(f: Interval, g: Interval) -> Skew {
        // Host times are far from the ends of 128 bits: nothing saturates.
        Skew {
            least_ns: g.low_ns.saturating_sub(f.high_ns),
            most_ns: g.high_ns.saturating_sub(f.low_ns),
        }
    }

    /// Whether the two frames lie for certain farther apart than copies may.
    ///
    /// Implements: TOR-TXCAP-120, TOR-TXCAP-124
    pub(super) fn is_too_large(self) -> bool {
        self.least_ns > MOST_APART_NS || self.most_ns.saturating_neg() > MOST_APART_NS
    }

    /// Whether they lie for certain no farther apart than copies may.
    ///
    /// Implements: TOR-TXCAP-125
    fn is_in_time(self) -> bool {
        let ends = [self.least_ns, self.most_ns];
        ends.iter().all(|ns| ns.unsigned_abs() <= SURELY_IN_TIME_NS)
    }

    /// The least and the most of both.
    fn or(self, other: Skew) -> Skew {
        Skew {
            least_ns: self.least_ns.min(other.least_ns),
            most_ns: self.most_ns.max(other.most_ns),
        }
    }
}

/// The frames of one network and what was found for each of them.
#[derive(Debug, Clone, Copy)]
pub(super) struct Found<'s, 'a> {
    /// The frames.
    pub own: &'s [Frame<'a>],
    /// Those of the other network.
    pub other: &'s [Frame<'a>],
    /// For each the index of its copy in `other`.
    pub copies: &'s [Option<usize>],
    /// For each that of the first gap of the other capture it lies beside.
    pub beside: &'s [Option<usize>],
    /// For each that of the nearest one of `other`, and for each of these that of the nearest one
    /// of the own; empty when no reason is wanted.
    pub nearest: [&'s [Option<usize>]; 2],
}

/// The failure lines of the judged frames of `found`; why each failed, and each whose skew cannot
/// be told, goes into `reasons`.
///
/// Implements: TOR-TXCAP-121, TOR-TXCAP-124, TOR-TXCAP-132
pub(super) fn failures(found: &Found<'_, '_>, reasons: &mut Reasons) -> Vec<Failure> {
    let mut failures = Vec::new();
    let frames = found.own.iter().zip(found.copies).zip(found.beside);
    for (x, ((frame, copy), gap)) in frames.enumerate().filter(|(_, ((f, _), _))| f.judged) {
        let mut fail = |uid, text| {
            failures.push(Failure {
                uid,
                place: frame.place,
                text,
            });
        };
        let Some(copy) = copy.and_then(|at| found.other.get(at)) else {
            if gap.is_none() {
                fail(121, "no copy on the other network".to_owned());
                if reasons.wanted() {
                    no_copy([found.own, found.other], x, found.nearest, reasons);
                }
            }
            continue;
        };
        if let Some(text) = difference(frame, copy, reasons) {
            fail(123, text);
        }
        let skew = Skew::between(frame.interval, copy.interval);
        let Skew { least_ns, most_ns } = skew;
        let code = if skew.is_too_large() {
            fail(
                124,
                format!("its copy came {least_ns} to {most_ns} ns later"),
            );
            if least_ns > MOST_APART_NS {
                Code::Dual007
            } else {
                Code::Dual008
            }
        } else if skew.is_in_time() {
            continue;
        } else {
            Code::Dual013
        };
        let values = [
            record(copy).into(),
            Value::Number(least_ns),
            Value::Number(most_ns),
        ];
        reasons.add(code, place(frame), &values);
    }
    failures
}

/// How `frame` and `copy` differ in more than their source MAC, which names the network; each way
/// goes into `reasons`.
///
/// Implements: TOR-TXCAP-123, TOR-TXCAP-142
fn difference(frame: &Frame<'_>, copy: &Frame<'_>, reasons: &mut Reasons) -> Option<String> {
    let (own, other) = (frame.data, copy.data);
    if own.len() != other.len() {
        let values = [
            record(copy).into(),
            Value::count(own.len()),
            Value::count(other.len()),
        ];
        reasons.add(Code::Dual005, place(frame), &values);
        if reasons.wanted() {
            other_bytes(frame, copy, reasons);
        }
        return Some(format!("{} bytes, its copy {}", own.len(), other.len()));
    }
    // Far quicker than byte by byte, and all there is to do for nearly every frame.
    if own.get(..ETH_SRC.start) == other.get(..ETH_SRC.start)
        && own.get(ETH_SRC.end..) == other.get(ETH_SRC.end..)
    {
        return None;
    }
    let first = other_bytes(frame, copy, reasons)?;
    Some(format!("byte {first} is not that of its copy"))
}

/// The offset of the first byte beside the source MAC that both `frame` and `copy` hold and in
/// which they differ, `None` when there is none; with the number of these bytes it goes into
/// `reasons`.
fn other_bytes(frame: &Frame<'_>, copy: &Frame<'_>, reasons: &mut Reasons) -> Option<usize> {
    let bytes = frame.data.iter().zip(copy.data).enumerate();
    let mut differ = bytes.filter(|(at, (own, other))| !ETH_SRC.contains(at) && own != other);
    let (first, _) = differ.next()?;
    if reasons.wanted() {
        let count = differ.count().saturating_add(1);
        let values = [
            record(copy).into(),
            Value::count(first),
            Value::count(count),
        ];
        reasons.add(Code::Dual006, place(frame), &values);
    }
    Some(first)
}

/// A frame of network A and its copy on B, one of them judged at least.
#[derive(Debug, Clone, Copy)]
pub(super) struct Pair {
    /// The place of the first of the two that is judged, A before B.
    judged: Place,
    /// The index in the table's VL records of their VL.
    vl: usize,
    /// How much later the frame of B was.
    skew: Skew,
}

/// The pairs of `a` and `b` with a judged frame, in the order of `a`: `copies_a` holds for each
/// frame of it the index of its copy in `b`.
pub(super) fn pairs(
    a: &Side<'_, '_>,
    b: &Side<'_, '_>,
    copies_a: &[Option<usize>],
) -> impl Iterator<Item = Pair> {
    let frames = a.frames.iter().zip(copies_a);
    frames.filter_map(|(of_a, copy)| {
        let of_b = b.frames.get((*copy)?)?;
        let judged = [of_a, of_b].into_iter().find(|frame| frame.judged)?;
        Some(Pair {
            judged: judged.place,
            vl: of_a.vl,
            skew: Skew::between(of_a.interval, of_b.interval),
        })
    })
}

/// The pairs of a VL.
#[derive(Debug, Clone, Copy)]
pub(super) struct VlPairs {
    /// The index of its record in the table.
    pub index: u16,
    /// Its id.
    pub vl_id: u16,
    /// Their number.
    pub count: usize,
    /// The least and the most their skews may be; `None` without a pair.
    pub skew: Option<Skew>,
}

/// `pairs` by the VLs of `table` that are compared, in the order of the table.
///
/// Implements: TOR-TXCAP-126
pub(super) fn by_vl(table: &Table, pairs: impl Iterator<Item = Pair>) -> Vec<VlPairs> {
    let none = |(index, vl): (u16, &VlDef)| VlPairs {
        index,
        vl_id: vl.vl_id,
        count: 0,
        skew: None,
    };
    let mut vls: Vec<_> = (0..=u16::MAX).zip(&table.vls).map(none).collect();
    for pair in pairs {
        if let Some(vl) = vls.get_mut(pair.vl) {
            vl.count = vl.count.saturating_add(1);
            vl.skew = Some(vl.skew.map_or(pair.skew, |skew| skew.or(pair.skew)));
        }
    }
    let compared = vls.into_iter().zip(&table.vls);
    let compared = compared.filter(|(_, vl)| is_compared(vl));
    compared.map(|(pairs, _)| pairs).collect()
}

/// Refuses a verdict on a comparison without a failure of these `pairs`, `vls` by their VLs.
///
/// # Errors
/// The first pair whose skew may be right or wrong, else the first VL without a pair.
///
/// Implements: TOR-TXCAP-008, TOR-TXCAP-125, TOR-TXCAP-127
pub(super) fn conclude(
    mut pairs: impl Iterator<Item = Pair>,
    vls: &[VlPairs],
) -> Result<(), CompareError> {
    if let Some(Pair { judged, skew, .. }) = pairs.find(|pair| !pair.skew.is_in_time()) {
        return Err(CompareError::Skew {
            frame: judged,
            least_ns: skew.least_ns,
            most_ns: skew.most_ns,
        });
    }
    match vls.iter().find(|vl| vl.count == 0) {
        Some(vl) => Err(CompareError::NoPair(vl.vl_id)),
        None => Ok(()),
    }
}
