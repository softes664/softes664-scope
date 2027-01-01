// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! What the result file of a comparison says beside the output: its pairs and the frames without
//! one (TOR-TXCAP-140), and why a frame has no copy or there is no verdict (142, 143, 160).

use std::io::{self, Write};

use scope_decode::table::Table;

use super::CompareError;
use super::frames::{Frame, to_compare};
use super::judge::{Skew, VlPairs};
use crate::cli::Net;
use crate::out;
use crate::pcapng::Capture;
use crate::result::codes::Code;
use crate::result::reasons::{Place, Reasons, Value, write_number};

/// The frames to compare of both networks, that of A first, and what the comparison made of them.
/// The lines are written straight from it.
#[derive(Debug)]
pub(crate) enum Compared<'a> {
    /// The captures were compared.
    Judged([OfNet<'a>; 2]),
    /// They cannot be: the record numbers of the frames to compare.
    Unjudged([Vec<u64>; 2]),
}

/// The frames to compare of one network.
#[derive(Debug)]
pub(crate) struct OfNet<'a> {
    /// The frames, in file order.
    pub(super) frames: Vec<Frame<'a>>,
    /// For each the index of its copy on the other network.
    pub(super) copies: Vec<Option<usize>>,
    /// For each the index of the first gap of the other capture it lies beside.
    pub(super) beside: Vec<Option<usize>>,
}

impl<'a> OfNet<'a> {
    /// Each frame with its copy among the frames of `other`.
    fn with_copies<'s>(
        &'s self,
        other: &'s OfNet<'a>,
    ) -> impl Iterator<Item = (&'s Frame<'a>, Option<&'s Frame<'a>>)> {
        let copy = |copy: &Option<usize>| copy.and_then(|at| other.frames.get(at));
        self.frames.iter().zip(self.copies.iter().map(copy))
    }
}

impl<'a> Compared<'a> {
    /// The frames to compare of `a` and `b`, which cannot be compared, on `table`.
    ///
    /// Implements: TOR-TXCAP-160
    pub(super) fn unjudged(table: &Table, a: &Capture<'_>, b: &Capture<'_>) -> Compared<'a> {
        let records = |(net, capture)| {
            let frames = to_compare(table, net, capture);
            frames.map(|(_, record)| record.number).collect()
        };
        Compared::Unjudged([(Net::A, a), (Net::B, b)].map(records))
    }

    /// Writes the lines: the pairs by the frame of A, the frames a gap excuses, then those that
    /// were not judged.
    ///
    /// # Errors
    /// Those of `out`.
    ///
    /// Implements: TOR-TXCAP-140, TOR-TXCAP-156, TOR-TXCAP-160
    pub(crate) fn write(&self, out: &mut impl Write) -> io::Result<()> {
        let [a, b] = match self {
            Compared::Judged(sides) => sides,
            Compared::Unjudged(records) => {
                for (net, records) in Net::ALL.into_iter().zip(records) {
                    for record in records {
                        writeln!(out, "unjudged {} {record}", net.name())?;
                    }
                }
                return Ok(());
            }
        };
        for (of_a, copy) in a.with_copies(b) {
            let Some(of_b) = copy.filter(|of_b| of_a.judged || of_b.judged) else {
                continue;
            };
            let Skew { least_ns, most_ns } = Skew::between(of_a.interval, of_b.interval);
            let records = (record(of_a), record(of_b));
            write!(out, "pair {} {} ", records.0, records.1)?;
            write_number(out, least_ns)?;
            out.write_all(b" ")?;
            write_number(out, most_ns)?;
            out.write_all(b"\n")?;
        }
        let sides = || [(Net::A, a, b), (Net::B, b, a)];
        for (net, own, _) in sides() {
            let frames = own.frames.iter().zip(&own.copies).zip(&own.beside);
            for ((frame, copy), gap) in frames {
                if frame.judged && copy.is_none() && gap.is_some() {
                    writeln!(out, "excused {} {}", net.name(), record(frame))?;
                }
            }
        }
        for (net, own, other) in sides() {
            for (frame, copy) in own.with_copies(other) {
                if !frame.judged && !copy.is_some_and(|copy| copy.judged) {
                    writeln!(out, "unjudged {} {}", net.name(), record(frame))?;
                }
            }
        }
        Ok(())
    }
}

/// The number of the record of `frame`.
pub(super) fn record(frame: &Frame<'_>) -> u64 {
    match frame.place {
        out::Place::Frame { record, .. } | out::Place::Compared { record, .. } => record,
        // No frame has it.
        out::Place::Run => 0,
    }
}

/// The place of `frame` in a reason.
pub(super) fn place(frame: &Frame<'_>) -> Place {
    match frame.place {
        out::Place::Frame { record, .. } => Place::Frame(record),
        out::Place::Compared { net, record, .. } => Place::Compared(net, record),
        out::Place::Run => Place::Run,
    }
}

/// Adds to `reasons` why the frame `x` of `own` has no copy in `other`: `nearest` holds for each
/// frame of either, those of `own` first, the index of the nearest one of the other.
///
/// Implements: TOR-TXCAP-121, TOR-TXCAP-142
pub(super) fn no_copy(
    [own, other]: [&[Frame<'_>]; 2],
    x: usize,
    nearest: [&[Option<usize>]; 2],
    reasons: &mut Reasons,
) {
    let Some(frame) = own.get(x) else { return };
    let place = place(frame);
    let Some(number) = frame.number else {
        reasons.add(Code::Dual001, place, &[Value::count(frame.data.len())]);
        return;
    };
    let [of_own, of_other] = nearest.map(|nearest| move |at: usize| *nearest.get(at)?);
    let Some((y, candidate)) = of_own(x).and_then(|y| Some((y, other.get(y)?))) else {
        reasons.add(Code::Dual002, place, &[number.into()]);
        return;
    };
    let nearer = of_other(y).filter(|nearer| *nearer != x);
    if let Some(nearer) = nearer.and_then(|at| own.get(at)) {
        let values = [
            number.into(),
            record(candidate).into(),
            record(nearer).into(),
        ];
        reasons.add(Code::Dual003, place, &values);
        return;
    }
    let skew = Skew::between(frame.interval, candidate.interval);
    let values = [
        number.into(),
        record(candidate).into(),
        Value::Number(skew.least_ns),
        Value::Number(skew.most_ns),
    ];
    reasons.add(Code::Dual004, place, &values);
}

/// Adds to `reasons` those of `causes`, for which two captures cannot be compared.
///
/// Implements: TOR-TXCAP-118, TOR-TXCAP-158
pub(super) fn not_comparable(causes: &[CompareError], reasons: &mut Reasons) {
    for cause in causes {
        let code = match cause {
            CompareError::NoClock(Net::A) => Code::Dual009,
            CompareError::NoClock(Net::B) => Code::Dual010,
            CompareError::Boots => Code::Dual011,
            CompareError::NoVl => Code::Dual012,
            // Those of a comparison that was made: their reasons are added where they are judged.
            CompareError::Skew { .. } | CompareError::NoPair(_) => continue,
        };
        reasons.add(code, Place::Run, &[]);
    }
}

/// Adds to `reasons` each VL without a pair among `vls`.
///
/// Implements: TOR-TXCAP-127, TOR-TXCAP-143
pub(super) fn without_a_pair(vls: &[VlPairs], reasons: &mut Reasons) {
    for vl in vls.iter().filter(|vl| vl.count == 0) {
        let (index, id) = (vl.index, vl.vl_id);
        reasons.add(Code::Dual014, Place::Vl { index, id }, &[]);
    }
}
