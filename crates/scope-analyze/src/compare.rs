// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The comparison of the captures of networks A and B of one recording (TOR-TXCAP-118 to 127,
//! 129, 130, 132, 133): whether the ES sent each frame of a VL of both networks on both, the same
//! bytes at nearly the same time.
//!
//! [`compare()`] refuses captures that cannot be compared, takes the frames to compare of each
//! (`compare/frames.rs`) and judges those that lie far enough inside the time both captures cover
//! (`compare/judge.rs`): each has a copy (`compare/copies.rs`), which is like it, or lies beside a
//! gap in which the link of the other network was lost (`compare/gaps.rs`). The values for the run
//! record are made in `compare/values.rs`, what the result file says in `compare/detail.rs`. No
//! check of a run on one capture is made here.

use std::fmt;

use scope_decode::table::Table;

use crate::cli::{Net, Role};
use crate::host::HostClock;
use crate::out::{Place, Results, vl_hex};
use crate::pcapng::Capture;
use crate::result::Detail;
use crate::result::reasons::Reasons;
use copies::{Copies, copies};
use detail::OfNet;
use frames::{CommonTime, Side, is_compared};
use gaps::first_beside;
use judge::Found;

mod copies;
mod detail;
mod frames;
mod gaps;
mod judge;
mod values;

pub(crate) use detail::Compared;

/// Why a comparison gives no verdict.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CompareError {
    /// The capture of this network has no clock block, so its stamps have no host time.
    NoClock(Net),
    /// The clock blocks of the two captures are of two boots of the host.
    Boots,
    /// The table has no transmit VL on both networks.
    NoVl,
    /// No check failed, but the two frames of a pair may lie farther apart than copies may.
    Skew {
        /// The judged frame of the first such pair, that of network A when both are judged.
        frame: Place,
        /// Its copy on B came at least this much later than the frame of A, ns; below 0 earlier.
        least_ns: i128,
        /// At most this much, ns.
        most_ns: i128,
    },
    /// No check failed, but no judged frame of the VL of this id has a copy.
    NoPair(u16),
}

impl fmt::Display for CompareError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let [a, b] = Net::ALL.map(|net| Role::compared(net).name());
        match self {
            CompareError::NoClock(net) => write!(
                f,
                "{} has no clock block, so it cannot be compared",
                Role::compared(*net).name()
            ),
            CompareError::Boots => write!(f, "{a} and {b} are of two boots of the host"),
            CompareError::NoVl => f.write_str("table has no transmit VL on both networks"),
            CompareError::Skew {
                frame,
                least_ns,
                most_ns,
            } => write!(
                f,
                "{frame} and its copy may lie more than 0.5 ms apart: B is {least_ns} to {most_ns} \
                 ns behind A"
            ),
            CompareError::NoPair(vl_id) => write!(
                f,
                "VL {} has no frame with a copy in the time both captures cover",
                vl_hex(*vl_id)
            ),
        }
    }
}

impl std::error::Error for CompareError {}

/// The results of the comparison of `a`, the capture of network A, and `b`, that of network B, on
/// `table`.
///
/// # Errors
/// That the captures cannot be compared, or, when no check failed, that the comparison tells too
/// little for a verdict.
///
/// Implements: TOR-TXCAP-007, TOR-TXCAP-008, TOR-TXCAP-011, TOR-TXCAP-129
pub fn compare(table: &Table, a: &Capture<'_>, b: &Capture<'_>) -> Result<Results, CompareError> {
    compare_into(table, a, b, &mut Detail::default())
}

/// [`compare()`], whose pairs and reasons go into `detail` when they are wanted.
///
/// # Errors
/// Those of [`compare()`].
///
/// Implements: TOR-TXCAP-140, TOR-TXCAP-143, TOR-TXCAP-158, TOR-TXCAP-160
pub(crate) fn compare_into<'a>(
    table: &Table,
    a: &Capture<'a>,
    b: &Capture<'a>,
    detail: &mut Detail<'a>,
) -> Result<Results, CompareError> {
    let (common, [a, b]) = match sides(table, a, b) {
        Ok(sides) => sides,
        Err(error) => {
            if detail.wanted {
                detail::not_comparable(&refusals(table, a, b), &mut detail.reasons);
                detail.compared = Some(Compared::unjudged(table, a, b));
            }
            return Err(error);
        }
    };
    let beside_a = first_beside(&a.frames, &b.gaps);
    let beside_b = first_beside(&b.frames, &a.gaps);
    let frames = [a.frames.as_slice(), &b.frames];
    let beside = [beside_a.as_slice(), &beside_b];
    let Copies {
        of: [copies_a, copies_b],
        nearest: [nearest_a, nearest_b],
    } = copies(table, frames, beside, detail.wanted);
    let on_a = Found {
        own: &a.frames,
        other: &b.frames,
        copies: &copies_a,
        beside: &beside_a,
        nearest: [&nearest_a, &nearest_b],
    };
    let on_b = Found {
        own: &b.frames,
        other: &a.frames,
        copies: &copies_b,
        beside: &beside_b,
        nearest: [&nearest_b, &nearest_a],
    };
    let mut failures = judge::failures(&on_a, &mut detail.reasons);
    failures.extend(judge::failures(&on_b, &mut detail.reasons));
    let vls = judge::by_vl(table, judge::pairs(&a, &b, &copies_a));
    detail::without_a_pair(&vls, &mut detail.reasons);
    let verdict = if failures.is_empty() {
        judge::conclude(judge::pairs(&a, &b, &copies_a), &vls)
    } else {
        Ok(())
    };
    let by_gaps_of_a = values::excused(&b, &copies_b, &beside_b, a.gaps.len());
    let by_gaps_of_b = values::excused(&a, &copies_a, &beside_a, b.gaps.len());
    let excused = [by_gaps_of_a.as_slice(), &by_gaps_of_b];
    let values = values::values(&common, [&a, &b], excused, &vls);
    if detail.wanted {
        let of_net = |frames, copies, beside| OfNet {
            frames,
            copies,
            beside,
        };
        detail.compared = Some(Compared::Judged([
            of_net(a.frames, copies_a, beside_a),
            of_net(b.frames, copies_b, beside_b),
        ]));
    }
    verdict.map(|()| Results {
        failures,
        values,
        reasons: Reasons::default(),
    })
}

/// Every reason why `a` and `b` cannot be compared on `table`, the first one first.
///
/// Implements: TOR-TXCAP-118
fn refusals(table: &Table, a: &Capture<'_>, b: &Capture<'_>) -> Vec<CompareError> {
    let sides = [(Net::A, a), (Net::B, b)].into_iter();
    let without_clock = sides.filter(|(_, capture)| capture.readings.is_empty());
    let mut found: Vec<_> = without_clock
        .map(|(net, _)| CompareError::NoClock(net))
        .collect();
    if found.is_empty() && a.boot != b.boot {
        found.push(CompareError::Boots);
    }
    if !table.vls.iter().any(is_compared) {
        found.push(CompareError::NoVl);
    }
    found
}

/// The time `a` and `b` both cover and what the comparison takes of each, or why they cannot be
/// compared.
///
/// Implements: TOR-TXCAP-118
fn sides<'c, 'a>(
    table: &Table,
    a: &'c Capture<'a>,
    b: &'c Capture<'a>,
) -> Result<(CommonTime, [Side<'c, 'a>; 2]), CompareError> {
    if let Some(first) = refusals(table, a, b).first() {
        return Err(*first);
    }
    let clock_a = HostClock::new(&a.readings, &a.setup).ok_or(CompareError::NoClock(Net::A))?;
    let clock_b = HostClock::new(&b.readings, &b.setup).ok_or(CompareError::NoClock(Net::B))?;
    let common = CommonTime::of(&clock_a, &clock_b);
    let a = Side::of(table, Net::A, a, &clock_a, &common);
    let b = Side::of(table, Net::B, b, &clock_b, &common);
    Ok((common, [a, b]))
}

#[cfg(test)]
#[expect(
    clippy::arithmetic_side_effects,
    reason = "test arithmetic on the times of the captures it builds"
)]
pub(crate) mod tests;
