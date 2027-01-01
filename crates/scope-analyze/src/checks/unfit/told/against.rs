// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! With how many frames, each at an entry of its VL, one more frame disagrees at an entry
//! (TOR-TXCAP-144).
//!
//! Of two frames let the entry of the one come e >= 0 after that of the other, and its stamp s.
//! They disagree when (s + Ls) x A < e x B or when (s - Ls) x C > e x D, A to D the bounds of the
//! rates of both clocks. With u = stamp x A - entry x B and v = stamp x C - entry x D each frame
//! has two numbers of its own, and the later frame disagrees when its u is more than Ls x A below
//! that of the earlier one, or its v more than Ls x C above. So the frames that disagree are
//! counted as numbers below a bound.

use std::ops::Range;

use super::super::super::tolerances::{RateBounds, Tolerances};
use super::super::ranks::Ranks;

/// The least number of frames whose ranks are made at once.
const LEAST_RANKED: usize = 4096;

/// How many of the stretches asked for fit into the frames whose ranks are made at once.
const STRETCHES_RANKED: usize = 8;

/// When two frames agree.
#[derive(Debug, Clone, Copy)]
pub(super) struct Agreement {
    /// The bounds of the rates of both clocks.
    bounds: RateBounds,
    /// What u may fall by from a frame to one of a later entry.
    u_most: i128,
    /// What v may rise by from a frame to one of a later entry.
    v_most: i128,
}

/// The two numbers of a frame at an entry.
#[derive(Debug, Clone, Copy)]
pub(super) struct Sides {
    /// Stamp x A - entry x B.
    u: i128,
    /// Stamp x C - entry x D.
    v: i128,
}

impl Agreement {
    /// That of a run with `tolerances`.
    ///
    /// Implements: TOR-TXCAP-144
    pub(super) fn of(tolerances: &Tolerances) -> Agreement {
        let bounds = tolerances.rate_bounds();
        // Products of two numbers of 64 bits: exact.
        let widened = |rate: i64| i128::from(tolerances.ls_ns).saturating_mul(i128::from(rate));
        Agreement {
            bounds,
            u_most: widened(bounds.es_fast),
            v_most: widened(bounds.es_slow),
        }
    }

    /// The numbers of the frame stamped `s_ns` at the entry of the time `e_ns`.
    ///
    /// Implements: TOR-TXCAP-144
    pub(super) fn sides(&self, s_ns: i64, e_ns: i64) -> Sides {
        // Differences of two products of numbers of 64 bits: exact.
        let side = |of_stamp: i64, of_entry: i64| {
            let stamp = i128::from(s_ns).saturating_mul(i128::from(of_stamp));
            stamp.saturating_sub(i128::from(e_ns).saturating_mul(i128::from(of_entry)))
        };
        Sides {
            u: side(self.bounds.es_fast, self.bounds.stamps_slow),
            v: side(self.bounds.es_slow, self.bounds.stamps_fast),
        }
    }
}

/// Frames at their entries, held against others.
#[derive(Debug, Clone, Default)]
pub(super) struct Held {
    /// The number u of each, in file order.
    u: Vec<i128>,
    /// The number v of each.
    v: Vec<i128>,
    /// The time of the entry of each, ns.
    e_ns: Vec<i64>,
    /// How many of these come before each frame that was taken in, then how many they are.
    before: Vec<usize>,
}

impl Held {
    /// None yet.
    pub(super) fn new() -> Held {
        Held {
            before: vec![0],
            ..Held::default()
        }
    }

    /// Takes in the next frame, stamped `s_ns`, when it has an entry, of the time `e_ns`.
    pub(super) fn push(&mut self, agreement: &Agreement, s_ns: i64, e_ns: Option<i64>) {
        if let Some(e_ns) = e_ns {
            let Sides { u, v } = agreement.sides(s_ns, e_ns);
            self.u.push(u);
            self.v.push(v);
            self.e_ns.push(e_ns);
        }
        self.before.push(self.e_ns.len());
    }

    /// The indexes of those of these that are among `frames`, by the numbers of the frames taken
    /// in; `None` when so many were not taken in.
    pub(super) fn among(&self, frames: &Range<usize>) -> Option<Range<usize>> {
        Some(*self.before.get(frames.start)?..*self.before.get(frames.end)?)
    }

    /// The index in `among` of the first of these with an entry after `e_ns`, the end of `among`
    /// when there is none; the entries never go back.
    pub(super) fn until(&self, among: &Range<usize>, e_ns: i64) -> Option<usize> {
        let until = (self.e_ns.get(among.clone())?).partition_point(|&held| held <= e_ns);
        among.start.checked_add(until)
    }
}

/// The counts of the frames held that disagree with one more. The stretches asked for one after
/// the other move on through the file.
#[derive(Debug)]
pub(super) struct Against<'a> {
    /// When two frames agree.
    agreement: Agreement,
    /// The frames held.
    held: &'a Held,
    /// Those whose ranks are made.
    ranked: Range<usize>,
    /// The ranks of their u.
    u: Ranks,
    /// The ranks of their v.
    v: Ranks,
}

impl<'a> Against<'a> {
    /// The counts of `held`.
    pub(super) fn new(agreement: Agreement, held: &'a Held) -> Option<Against<'a>> {
        Some(Against {
            agreement,
            held,
            ranked: 0..0,
            u: Ranks::new(&[])?,
            v: Ranks::new(&[])?,
        })
    }

    /// How many of the frames `earlier` and `later` held disagree with a frame of the numbers `at`,
    /// when the entries of the first are not after its own and those of the others not before it.
    ///
    /// Of two frames whose entries lie the other way round this counts one that disagrees, and it
    /// can count one that agrees; it counts none twice unless the stamps too go back by more than
    /// Ls.
    ///
    /// Implements: TOR-TXCAP-144
    pub(super) fn disagreeing(
        &mut self,
        earlier: Range<usize>,
        later: Range<usize>,
        at: Sides,
    ) -> Option<usize> {
        self.see(earlier.start..later.end)?;
        let Agreement { u_most, v_most, .. } = self.agreement;
        let (earlier, later) = (self.in_ranked(&earlier)?, self.in_ranked(&later)?);
        let too_early = above(&self.u, earlier.clone(), at.u.checked_add(u_most)?)?;
        let too_late = (self.v).count_below(earlier, at.v.checked_sub(v_most)?)?;
        let before_too_late = (self.u).count_below(later.clone(), at.u.checked_sub(u_most)?)?;
        let before_too_early = above(&self.v, later, at.v.checked_add(v_most)?)?;
        too_early
            .checked_add(too_late)?
            .checked_add(before_too_late)?
            .checked_add(before_too_early)
    }

    /// Makes the ranks of a part of the frames held that has all of `stretch`.
    ///
    /// The part is many times as long as the stretch and begins before it, so that few parts are
    /// made, each with ranks of few bits.
    fn see(&mut self, stretch: Range<usize>) -> Option<()> {
        if self.ranked.start <= stretch.start && stretch.end <= self.ranked.end {
            return Some(());
        }
        let start = stretch.start.saturating_sub(stretch.len());
        let len = (stretch.len().saturating_mul(STRETCHES_RANKED)).max(LEAST_RANKED);
        let end = start.saturating_add(len).min(self.held.u.len());
        self.u = Ranks::new(self.held.u.get(start..end)?)?;
        self.v = Ranks::new(self.held.v.get(start..end)?)?;
        self.ranked = start..end;
        Some(())
    }

    /// The indexes of the frames `stretch` among those whose ranks are made.
    fn in_ranked(&self, stretch: &Range<usize>) -> Option<Range<usize>> {
        let index = |held: usize| held.checked_sub(self.ranked.start);
        Some(index(stretch.start)?..index(stretch.end)?)
    }
}

/// How many of the values of `ranks` with an index in `stretch` are above `bound`.
fn above(ranks: &Ranks, stretch: Range<usize>, bound: i128) -> Option<usize> {
    let len = stretch.len();
    len.checked_sub(ranks.count_below(stretch, bound.checked_add(1)?)?)
}
