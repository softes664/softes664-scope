// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The copy on the other network of each frame to compare (TOR-TXCAP-120): two frames of one VL and
//! one sequence number, each the nearest of the other in host time.
//!
//! The frames of a VL and a number are searched in lists sorted by time, so many frames of one
//! number cost no more than as many of different ones.

use std::collections::BTreeMap;

use scope_decode::table::Table;

use super::frames::Frame;
use super::judge::Skew;

/// Twice the distance from which on two frames of a VL are no copies, ns for each ms of its BAG:
/// 127 BAG, less than half the 255 after which a number comes again (ARINC 664 P7, 3.2.6.1).
const TWICE_TOO_FAR_NS: i128 = 2 * 127 * 1_000_000;

/// The copies of the frames of both networks, that of A first.
#[derive(Debug)]
pub(super) struct Copies {
    /// For each frame the index of its copy among those of the other network.
    pub of: [Vec<Option<usize>>; 2],
    /// For each frame that of the nearest one; empty unless it is asked for.
    pub nearest: [Vec<Option<usize>>; 2],
}

/// The copies of the frames `a` of network A and `b` of network B, which are of VLs of `table`:
/// for each frame of either the index of its copy in the other, and that of the nearest one when it
/// is `wanted`. `beside_a` and `beside_b` tell for
/// each frame whether it lies beside a gap of the other capture.
///
/// Implements: TOR-TXCAP-120
pub(super) fn copies(
    table: &Table,
    [a, b]: [&[Frame<'_>]; 2],
    [beside_a, beside_b]: [&[Option<usize>]; 2],
    wanted: bool,
) -> Copies {
    let nearest_of_a = nearest(table, a, &ByNumber::of(b));
    let nearest_of_b = nearest(table, b, &ByNumber::of(a));
    let is_beside =
        |beside: &[Option<usize>], at: usize| beside.get(at).is_some_and(Option::is_some);
    let mut of_a = vec![None; a.len()];
    let mut of_b = vec![None; b.len()];
    for (x, nearest) in nearest_of_a.iter().enumerate() {
        let Some(y) = nearest.filter(|y| nearest_of_b.get(*y) == Some(&Some(x))) else {
            continue;
        };
        let (Some(frame), Some(other)) = (a.get(x), b.get(y)) else {
            continue;
        };
        // Beside a gap these are two frames, the copy of each lost.
        if Skew::between(frame.interval, other.interval).is_too_large()
            && (is_beside(beside_a, x) || is_beside(beside_b, y))
        {
            continue;
        }
        if let (Some(of_x), Some(of_y)) = (of_a.get_mut(x), of_b.get_mut(y)) {
            (*of_x, *of_y) = (Some(y), Some(x));
        }
    }
    Copies {
        of: [of_a, of_b],
        nearest: if wanted {
            [nearest_of_a, nearest_of_b]
        } else {
            Default::default()
        },
    }
}

/// For each of `frames` the index of the nearest one among `others`.
fn nearest(table: &Table, frames: &[Frame<'_>], others: &ByNumber) -> Vec<Option<usize>> {
    let bag_ms = |f: &Frame<'_>| table.vls.get(f.vl).map(|v| i128::from(v.bag_ms));
    let nearest = |f: &Frame<'_>| others.nearest(f, bag_ms(f)?.saturating_mul(TWICE_TOO_FAR_NS));
    frames.iter().map(nearest).collect()
}

/// The frames of one capture by their VL and number, each as twice the middle of its host times,
/// ns, and its index, in this order.
struct ByNumber(BTreeMap<(usize, u8), Vec<(i128, usize)>>);

impl ByNumber {
    /// Those of `frames` that have a number.
    fn of(frames: &[Frame<'_>]) -> ByNumber {
        let mut lists: BTreeMap<_, Vec<_>> = BTreeMap::new();
        for (at, frame) in frames.iter().enumerate() {
            if let Some(number) = frame.number {
                let list = lists.entry((frame.vl, number)).or_default();
                list.push((frame.interval.twice_middle_ns(), at));
            }
        }
        for list in lists.values_mut() {
            list.sort_unstable();
        }
        ByNumber(lists)
    }

    /// The index of the frame of the VL and number of `x` nearest to it, of equally near ones the
    /// first of the file; `None` when twice its distance is not below `twice_too_far_ns`.
    ///
    /// Implements: TOR-TXCAP-120
    fn nearest(&self, x: &Frame<'_>, twice_too_far_ns: i128) -> Option<usize> {
        let list = self.0.get(&(x.vl, x.number?))?;
        let middle = x.interval.twice_middle_ns();
        // Of the frames with one middle the first stands for all.
        let first_from = |ns: i128| list.partition_point(|(other, _)| *other < ns);
        let behind = first_from(middle);
        let before = behind.checked_sub(1).and_then(|i| list.get(i));
        let before = before.and_then(|(ns, _)| list.get(first_from(*ns)));
        let beside = before.into_iter().chain(list.get(behind));
        let apart = beside.map(|(ns, at)| (ns.saturating_sub(middle).saturating_abs(), *at));
        let (_, at) = apart.min().filter(|(ns, _)| *ns < twice_too_far_ns)?;
        Some(at)
    }
}
