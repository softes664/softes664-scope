// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The references of a channel: what the lateness of its frames counts from.
//!
//! All VLs of a channel share one reference, as the table and its slots are those of the whole
//! channel. [`judge`] first goes through the frames in the order of the table and finds where the
//! reference moves: at a frame where its own VL moves and that the next one of the VL confirms,
//! once no VL keeps the reference any more. Then it settles the zero of each reference from all
//! frames that count by it, so that one early frame among them does not make the others late.

use std::ops::Range;

use super::walk::Place;
use super::{Line, f};

/// A frame that has a slot.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Seat {
    /// Its slot.
    pub(super) place: Place,
    /// VL row.
    pub(super) row: u16,
    /// Its stamp less the time of the slot on the channel's line, ns.
    pub(super) off: f64,
}

impl Seat {
    /// A frame of VL row `row` at `at` in slot `place`, against `line`.
    pub(super) fn on(place: Place, row: u16, at: i64, line: Line) -> Self {
        Self {
            place,
            row,
            off: f(at) - line.at(f(place.e_ns)),
        }
    }
}

/// A reference of a channel. A slot's time is the line at its table time plus the zero of the
/// reference in force there.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Reference {
    /// The slot of the frame that moved the reference here: this one is in force for the slots
    /// after it, up to the next reference's `after` and that slot included. `None` for the first
    /// reference, in force from the beginning.
    pub(super) after: Option<Place>,
    /// Where its slots begin, ns from the line. A frame in force more than the allowed jitter
    /// later is late.
    pub(super) zero: f64,
    /// The frames from the zero to the allowed jitter after it, in the order of the table, as
    /// indices into the frames judged.
    pub(super) followers: Vec<usize>,
}

/// The references of a channel with `frames` (in any order; `None` for one without a slot), in
/// the order of the table; none without a frame that has a slot. `jitter_ns` is the allowed jitter.
pub(super) fn judge(frames: &[Option<Seat>], jitter_ns: i64) -> Vec<Reference> {
    let seats = frames.iter().enumerate();
    let mut seats: Vec<(usize, Seat)> = seats.filter_map(|(i, s)| Some((i, (*s)?))).collect();
    if seats.is_empty() {
        return Vec::new();
    }
    seats.sort_unstable_by_key(|(_, s)| s.place);
    let mut channel = Ordered::new(&seats, f(jitter_ns));

    let mut out = Vec::new();
    let (mut after, mut begin) = (None, 0);
    let mut span = channel.choose(0);
    for (i, (_, seat)) in seats.iter().enumerate() {
        if span.keeps(seat.off, channel.jitter) {
            span = span.with(seat.off);
        } else if channel.moved(span, i) && !channel.held(span, i) {
            // the frame itself counts by the reference it leaves, but has no vote there
            out.push(channel.settle(after, span.least, begin..i, i + 1));
            (after, begin) = (Some(seat.place), i + 1);
            span = channel.choose(i);
        }
    }
    out.push(channel.settle(after, span.least, begin..seats.len(), seats.len()));
    out
}

/// The frames that keep a reference while the channel is gone through: their least and greatest
/// `off`.
#[derive(Clone, Copy)]
struct Span {
    least: f64,
    greatest: f64,
}

impl Span {
    /// With a frame at `off`.
    fn with(self, off: f64) -> Self {
        Self {
            least: self.least.min(off),
            greatest: self.greatest.max(off),
        }
    }

    /// Whether a frame at `off` keeps the reference: with it, all that do lie within `jitter` of
    /// each other.
    fn keeps(self, off: f64, jitter: f64) -> bool {
        let with = self.with(off);
        with.greatest - with.least <= jitter
    }
}

/// The frames of a channel in the order of the table, as indices into `seats`.
struct Ordered<'a> {
    /// Each with its index in the frames judged.
    seats: &'a [(usize, Seat)],
    /// Whether the next frame of its VL is as far from its slot as the frame, within the allowed
    /// jitter.
    confirmed: Vec<bool>,
    /// The frame before it of its VL.
    before: Vec<Option<usize>>,
    /// By VL row.
    vls: Vec<Vl>,
    /// The VL last seen to keep the reference: the first one to ask again.
    holder: usize,
    /// The allowed jitter, ns.
    jitter: f64,
}

/// The frames of one VL.
#[derive(Default)]
struct Vl {
    /// The confirmed ones.
    confirmed: Vec<usize>,
    /// How many of `confirmed` come before the frame last asked from.
    passed: usize,
    last: Option<usize>,
}

impl Vl {
    /// The first confirmed frame from frame `from` on; `from` never goes back.
    fn first_confirmed(&mut self, from: usize) -> Option<usize> {
        let ahead = &self.confirmed[self.passed..];
        self.passed += ahead.iter().take_while(|&&i| i < from).count();
        self.confirmed.get(self.passed).copied()
    }

    /// The frame that tells whether the VL keeps a reference from frame `from` on: the first
    /// confirmed one, without one the last, when it is still to come.
    fn asked(&mut self, from: usize) -> Option<usize> {
        let last = self.last.filter(|&i| i >= from);
        self.first_confirmed(from).or(last)
    }
}

impl<'a> Ordered<'a> {
    fn new(seats: &'a [(usize, Seat)], jitter: f64) -> Self {
        let rows = seats.iter().map(|(_, s)| usize::from(s.row) + 1).max();
        let mut vls: Vec<Vl> = Vec::new();
        vls.resize_with(rows.unwrap_or(0), Vl::default);
        let mut confirmed = vec![false; seats.len()];
        let mut before = vec![None; seats.len()];
        for (i, (_, seat)) in seats.iter().enumerate() {
            let vl = &mut vls[usize::from(seat.row)];
            before[i] = vl.last.replace(i);
            if let Some(b) = before[i]
                && (seat.off - seats[b].1.off).abs() <= jitter
            {
                confirmed[b] = true;
                vl.confirmed.push(b);
            }
        }
        Self {
            seats,
            confirmed,
            before,
            vls,
            holder: 0,
            jitter,
        }
    }

    /// The reference chosen at frame `from`: of the first confirmed frame of each VL from there on
    /// the one with the most of them in the allowed jitter after it; without any, frame `from`.
    fn choose(&mut self, from: usize) -> Span {
        let first = self
            .vls
            .iter_mut()
            .filter_map(|vl| vl.first_confirmed(from));
        let votes: Vec<(f64, u128)> = first.map(|i| (self.seats[i].1.off, VOTE)).collect();
        let zero = fullest(votes, self.jitter, |_| true);
        let zero = zero.unwrap_or(self.seats[from].1.off);
        Span {
            least: zero,
            greatest: zero,
        }
    }

    /// Whether the VL of frame `i`, which does not keep the reference of `span`, moves there: the
    /// next frame confirms it, and the one before it keeps the reference or is more than the
    /// allowed jitter away. Else the VL is out of time since before, which tells nothing of the
    /// channel; nor does the first frame of a VL.
    fn moved(&self, span: Span, i: usize) -> bool {
        let off = |i: usize| self.seats[i].1.off;
        let from_elsewhere =
            |b: usize| span.keeps(off(b), self.jitter) || (off(i) - off(b)).abs() > self.jitter;
        self.confirmed[i] && self.before[i].is_some_and(from_elsewhere)
    }

    /// Whether a VL still keeps the reference of `span` from frame `from` on.
    fn held(&mut self, span: Span, from: usize) -> bool {
        let vls = self.vls.len();
        let mut in_turn = (self.holder..vls).chain(0..self.holder);
        let holder = in_turn.find(|&v| {
            let asked = self.vls[v].asked(from);
            asked.is_some_and(|i| span.keeps(self.seats[i].1.off, self.jitter))
        });
        self.holder = holder.unwrap_or(self.holder);
        holder.is_some()
    }

    /// The reference in force after `after` for the frames from `voters.start` to `end`, its zero
    /// settled by `voters`: the `off` with the largest vote in the allowed jitter after it, at most
    /// the allowed jitter away from `zero`, the one found on the way. Each VL has one vote, shared
    /// evenly by its voters.
    fn settle(
        &self,
        after: Option<Place>,
        zero: f64,
        voters: Range<usize>,
        end: usize,
    ) -> Reference {
        let counting = &self.seats[voters.start..end];
        let voters = &self.seats[voters];
        let mut of_vl = vec![0u128; self.vls.len()];
        for (_, seat) in voters {
            of_vl[usize::from(seat.row)] += 1;
        }
        let votes = voters.iter();
        let votes = votes.map(|(_, s)| (s.off, VOTE / of_vl[usize::from(s.row)]));
        let near = |off: f64| (off - zero).abs() <= self.jitter;
        let zero = fullest(votes.collect(), self.jitter, near).unwrap_or(zero);
        let inside = |s: &Seat| (0.0..=self.jitter).contains(&(s.off - zero));
        let followers = counting.iter().filter(|(_, s)| inside(s));
        Reference {
            after,
            zero,
            followers: followers.map(|&(i, _)| i).collect(),
        }
    }
}

/// One vote. A whole number: adding and taking away shares of it leaves no rounding error behind.
const VOTE: u128 = 1 << 64;

/// Of `votes`, each an `off` and its share of votes, the `off` that `allowed` takes and that has
/// the largest sum from itself to `width` after it, of equal ones the least.
fn fullest(mut votes: Vec<(f64, u128)>, width: f64, allowed: impl Fn(f64) -> bool) -> Option<f64> {
    votes.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
    // thirds of a vote do not add up to one
    let equal = VOTE / 1_000_000_000;
    let mut best: Option<(u128, f64)> = None;
    let (mut sum, mut end) = (0, 0);
    for &(off, share) in &votes {
        while let Some((_, share)) = votes.get(end).filter(|v| v.0 - off <= width) {
            sum += share;
            end += 1;
        }
        if allowed(off) && best.is_none_or(|(most, _)| sum > most + equal) {
            best = Some((sum, off));
        }
        sum -= share;
    }
    best.map(|(_, off)| off)
}

#[cfg(test)]
mod tests;
