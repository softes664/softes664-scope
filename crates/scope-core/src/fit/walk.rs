// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The slot of each frame of a channel, from its SN and its time.
//!
//! SNs count the frames of one VL, so each VL is walked by itself ([`walk`]), in the order of time.
//! A frame's SN, counted from the frame with the highest slot so far, allows a slot ahead of that
//! one or one behind it, for a frame that later ones have overtaken; the time of the frame decides
//! between them. A frame whose SN fits no slot near its time gets the nearest slot.
//!
//! The End System sends nothing in a slot of a VL that has nothing to send, and its SNs do not
//! count that slot. The frames after a frame that comes whole slots late tell whether it was held
//! up or slots were left out.
//!
//! To compare times, the walk keeps how far the frames of the VL are from the line (its marks).
//! That says nothing about how late a frame is: the references of the channel do (`judge`).

use std::cell::Cell;
use std::collections::HashSet;
use std::ops::Range;

use super::vl_slots::{VlSlots, steps};
use super::{FrameIn, Line, SN_CYCLE, TemplateEntry, f, sn_half_cycles};

/// A slot of the table, repeated without end in both directions. The order is that of the table.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Place {
    /// Table time from the start of period 0, ns.
    pub(crate) e_ns: i64,
    /// Index of the entry in the table.
    pub(crate) entry: u16,
    /// Period; negative before period 0.
    pub(crate) period: i64,
}

/// The slot of each of `frames` (in the order of [`FrameIn::at`], the time slots are found by);
/// `None` for a frame without one.
///
/// `line` is the channel's line from table time to `at`. `half_by_row` is BAG/2 of each row and
/// `jitter_ns` the allowed jitter. No two frames of a row get the same slot. The slots have no
/// bounds: the caller moves the start of the run to the first one and drops those past its end.
pub(super) fn walk(
    frames: &[FrameIn],
    template: &[TemplateEntry],
    half_by_row: &[i64],
    line: Line,
    jitter_ns: i64,
) -> Vec<Option<Place>> {
    let mut out = vec![None; frames.len()];
    let mut of_row: Vec<Vec<usize>> = vec![Vec::new(); half_by_row.len()];
    for (i, fr) in frames.iter().enumerate() {
        if let Some(list) = fr.row.and_then(|r| of_row.get_mut(usize::from(r))) {
            list.push(i);
        }
    }
    let half_cycles = sn_half_cycles(template, half_by_row.len());
    for (row, list) in (0u16..).zip(&of_row) {
        let vl = VlSlots::new(template, row);
        if vl.is_empty() {
            continue;
        }
        let of_vl: Vec<FrameIn> = list.iter().map(|&i| frames[i]).collect();
        let walker = Walker {
            frames: &of_vl,
            sns: BySn::new(&of_vl),
            vl: &vl,
            line,
            half: f(half_by_row[usize::from(row)]),
            half_cycle: f(half_cycles[usize::from(row)]),
            jitter: f(jitter_ns),
            used: HashSet::new(),
            marks: Marks::default(),
            top: (0, 0),
            version: 0,
            goes_on: Cell::new(None),
        };
        for (&i, k) in list.iter().zip(walker.run()) {
            out[i] = k.map(|k| vl.place(k));
        }
    }
    out
}

/// Marks kept for one VL, the newest ones: each costs time at every frame that does not fit
/// the one in force.
const MOST_MARKS: usize = 8;

/// How far the frames of a VL are from the line: one value for each move of the VL, the one in
/// force last.
#[derive(Default)]
struct Marks {
    /// Each less `drift`, so a drifting clock moves them all at once.
    values: Vec<f64>,
    drift: f64,
    /// The distance of the last frame, when it did not keep the mark in force.
    strayed: Option<f64>,
}

impl Marks {
    fn in_force(&self) -> f64 {
        self.values.last().map_or(0.0, |v| v + self.drift)
    }

    /// All of them, the newest first.
    fn newest_first(&self) -> impl Iterator<Item = f64> {
        self.values.iter().rev().map(|v| v + self.drift)
    }

    /// Takes in the next frame with a slot, `r` from the line.
    fn add(&mut self, r: f64, jitter: f64) {
        let off = r - self.in_force();
        if off.abs() <= jitter {
            self.drift += off;
            self.strayed = None;
        } else if self.strayed.is_some_and(|s| (r - s).abs() <= jitter) {
            let new = r - self.drift;
            // the VL came back to an earlier one: it is the same mark
            self.values.retain(|v| (v - new).abs() > jitter);
            if self.values.len() == MOST_MARKS {
                self.values.remove(0);
            }
            self.values.push(new);
            self.strayed = None;
        } else {
            self.strayed = Some(r);
        }
    }
}

/// The frames of a VL by the class of their SN, the SN less whole cycles (0 and 255 alike).
struct BySn(Vec<Vec<usize>>);

impl BySn {
    fn new(frames: &[FrameIn]) -> Self {
        let classes = usize::try_from(SN_CYCLE).unwrap_or(255);
        let mut out = vec![Vec::new(); classes];
        for (i, fr) in frames.iter().enumerate() {
            out[usize::from(fr.sn) % classes].push(i);
        }
        Self(out)
    }

    /// Whether one of the frames `among` has an SN of class `class`, whole cycles left out.
    fn any(&self, class: i64, among: Range<usize>) -> bool {
        let class = usize::try_from(class.rem_euclid(SN_CYCLE)).unwrap_or_default();
        let list = self.0.get(class).map_or(&[][..], Vec::as_slice);
        let first = list.partition_point(|&i| i < among.start);
        list.get(first).is_some_and(|&i| i < among.end)
    }
}

/// What [`Walker::goes_on_among`] found out while nothing changed: none of the frames from `from`
/// to `scanned` goes on but `found`, the last of them.
#[derive(Clone, Copy)]
struct GoesOn {
    version: u64,
    from: usize,
    scanned: usize,
    found: Option<usize>,
}

/// The walk of one VL.
struct Walker<'a> {
    /// The frames of the VL, in the order of [`FrameIn::at`].
    frames: &'a [FrameIn],
    sns: BySn,
    vl: &'a VlSlots,
    line: Line,
    /// BAG/2.
    half: f64,
    /// Half an SN cycle.
    half_cycle: f64,
    /// The allowed jitter.
    jitter: f64,
    used: HashSet<i64>,
    marks: Marks,
    /// Slot and SN of the frame with the highest slot so far.
    top: (i64, u8),
    /// Counts the slots given on the way: what is known of the frames ahead holds as long as it
    /// stays the same.
    version: u64,
    goes_on: Cell<Option<GoesOn>>,
}

impl Walker<'_> {
    /// The slot number of each frame of the VL.
    fn run(mut self) -> Vec<Option<i64>> {
        let frames = self.frames;
        let mut out = vec![None; frames.len()];
        let Some((first, k0)) = self.first(frames) else {
            return out;
        };
        let FrameIn { at, sn: sn0, .. } = frames[first];
        let r0 = self.distance(at, k0);
        self.marks.values.push(r0);
        self.used.insert(k0);
        self.top = (k0, sn0);
        out[first] = Some(k0);

        for (fr, slot) in frames[..first].iter().zip(&mut out).rev() {
            let due = |fr: &FrameIn| k0 - steps(fr.sn, sn0);
            let k = self.cycle(fr.at, due(fr), (i64::MIN, 0), r0);
            // free where the frame comes, a slot is its own unless another frame has the SN of that
            // slot
            let sn_counts = self.free_at(fr.at).is_none_or(|near| {
                let off = |fr: &FrameIn| self.distance(fr.at, near) - r0;
                let from = frames[..first].partition_point(|fr| off(fr) < -self.half);
                let to = frames[..first].partition_point(|fr| off(fr) <= self.half);
                // due(fr) == near: as many steps from the SN of fr to sn0
                let steps = k0.saturating_sub(near);
                let sn = i64::from(sn0).saturating_sub(steps);
                near <= k || ((1..=SN_CYCLE).contains(&steps) && self.sns.any(sn, from..to))
            });
            *slot = Some(k).filter(|&k| sn_counts && self.counts(fr.at, k, r0));
            self.used.extend(*slot);
        }
        // after the SNs of them all: a frame far too early would take the slot of one before it
        for (fr, slot) in frames[..first].iter().zip(&mut out).rev() {
            if slot.is_none() {
                *slot = self.free_at(fr.at);
                self.used.extend(*slot);
            }
        }
        for (i, fr) in frames.iter().enumerate().skip(first + 1) {
            let by_sn = self.by_sn(i);
            let by_sn = by_sn.map(|k| self.past_left_out(i, k));
            out[i] = by_sn.or_else(|| self.by_time(i));
            if let Some(k) = out[i] {
                self.version += 1;
                self.used.insert(k);
                let r = self.distance(fr.at, k);
                self.marks.add(r, self.jitter);
                if k > self.top.0 {
                    self.top = (k, fr.sn);
                }
            }
        }
        out
    }

    /// The frame the walk starts at and its slot, the one nearest to the line within BAG/2: the
    /// first frame that the next one follows ([`Walker::followed`]), without one the first frame.
    fn first(&self, frames: &[FrameIn]) -> Option<(usize, i64)> {
        let start = |i: usize| {
            let k = self.vl.nearest(self.line.x_of(f(frames[i].at)));
            (self.distance(frames[i].at, k).abs() <= self.half).then_some((i, k))
        };
        let mut starts = (0..frames.len()).filter_map(start);
        let followed = starts.clone().find(|&(i, k)| self.followed(frames, i, k));
        followed.or_else(|| starts.next())
    }

    /// Whether the frame after frame `i`, in slot `k`, comes when their SNs say, or at a later slot
    /// with the next SN, as when slots were left out between them.
    fn followed(&self, frames: &[FrameIn], i: usize, k: i64) -> bool {
        let Some(next) = frames.get(i + 1) else {
            return false;
        };
        let own = frames[i];
        // in table time, as the slots are
        let b = self.line.b;
        let gap = |from: &FrameIn, to: &FrameIn| (f(to.at) - f(from.at)) / b;
        let before = i
            .checked_sub(1)
            .map(|i| (frames[i].sn, gap(&frames[i], &own)));
        let next = (next.sn, gap(&own, next));
        self.vl.followed(k, own.sn, next, before, self.jitter / b)
    }

    /// Time from slot `k` on the line to `at`.
    fn distance(&self, at: i64, k: i64) -> f64 {
        f(at) - self.line.at(f(self.vl.place(k).e_ns))
    }

    /// Whether a frame at `at` can have slot `k` by the mark `r`: the slot is free, and the
    /// frame at most BAG/2 before it and less than half an SN cycle after it.
    fn counts(&self, at: i64, k: i64, r: f64) -> bool {
        let off = self.distance(at, k) - r;
        -self.half <= off && off < self.half_cycle && !self.used.contains(&k)
    }

    /// Of the slots whole SN cycles from `k`, at least `bounds.0` and at most `bounds.1` of them,
    /// the one nearest to `at` by the mark `r`.
    fn cycle(&self, at: i64, k: i64, bounds: (i64, i64), r: f64) -> i64 {
        let near = self.vl.nearest(self.line.x_of(f(at) - r));
        let m = near.saturating_sub(k).div_euclid(SN_CYCLE);
        let slot = |m: i64| k + m.clamp(bounds.0, bounds.1) * SN_CYCLE;
        let away = |k: i64| (self.distance(at, k) - r).abs();
        let (below, above) = (slot(m), slot(m + 1));
        if away(above) < away(below) {
            above
        } else {
            below
        }
    }

    /// The slot that the SN of frame `i` allows it, by the newest mark that has one.
    fn by_sn(&self, i: usize) -> Option<i64> {
        let FrameIn { at, sn, .. } = self.frames[i];
        let (k, s) = self.top;
        let next = k + steps(s, sn);
        self.marks.newest_first().find_map(|r| {
            let ahead = self.cycle(at, next, (0, i64::MAX), r);
            let away = |k: &i64| (self.distance(at, *k) - r).abs();
            [ahead, next - SN_CYCLE]
                .into_iter()
                .filter(|&slot| self.counts(at, slot, r))
                .filter(|&slot| slot > k || self.overtaken(i))
                .min_by(|a, b| away(a).total_cmp(&away(b)))
        })
    }

    /// The slot of frame `i`, whose SN tells slot `k`, when the End System may have left out slots
    /// before it, so that it comes in time at a later one: the first of the later frames that
    /// fits one of the two by its SN decides. Without one the slots were left out.
    fn past_left_out(&self, i: usize, k: i64) -> i64 {
        let frame = &self.frames[i];
        let near = self.in_time_at(frame.at);
        let Some(near) = near.filter(|&near| near > k && k > self.top.0) else {
            return k;
        };
        let r = self.marks.in_force();
        let end = f(frame.at) + self.half_cycle;
        let mut later = self.frames[i + 1..].iter().take_while(|fr| f(fr.at) < end);
        let decided = later.find_map(|fr| {
            let d = steps(frame.sn, fr.sn);
            let fits = |k: &i64| (self.distance(fr.at, k + d) - r).abs() <= self.half;
            [k, near].into_iter().find(fits)
        });
        decided.unwrap_or(near)
    }

    /// Whether the VL went on without frame `i`, so that it can be one that later ones have
    /// overtaken: a later frame follows the highest one so far as their SNs count, and when a
    /// slot is free where the frame comes, the own frame of that slot still comes. Nothing tells
    /// when no frame comes in the next half of an SN cycle: then it can.
    ///
    /// Slots are free too where the capture has no frames, so a changed SN alone proves nothing.
    fn overtaken(&self, i: usize) -> bool {
        let at = self.frames[i].at;
        let end = f(at) + self.half_cycle;
        let later = &self.frames[i + 1..];
        let until = i + 1 + later.partition_point(|fr| f(fr.at) < end);
        if until == i + 1 {
            return true;
        }
        if let Some(k) = self.free_at(at) {
            return self.own_frame_comes(k, i);
        }
        self.goes_on_among(i + 1..until)
    }

    /// Whether one of frames `among` follows the highest one so far as their SNs count, off by at
    /// most BAG/2 by any mark: the later frames may have moved. What was found for the frames
    /// before is kept while no slot is given, so that each frame is asked once then.
    fn goes_on_among(&self, among: Range<usize>) -> bool {
        let known = self.goes_on.get();
        let known = known.filter(|g| g.version == self.version && g.from <= among.start);
        let (from, start) = match known {
            Some(GoesOn { found: Some(j), .. }) if j >= among.start => return j < among.end,
            Some(GoesOn {
                from,
                scanned,
                found: None,
                ..
            }) if scanned >= among.start => (from, scanned),
            _ => (among.start, among.start),
        };
        let (k, s) = self.top;
        let goes_on = |fr: &FrameIn| {
            self.marks.newest_first().any(|r| {
                let ahead = self.cycle(fr.at, k + steps(s, fr.sn), (0, i64::MAX), r);
                (self.distance(fr.at, ahead) - r).abs() <= self.half
            })
        };
        let rest = start..among.end.max(start);
        let found = rest.clone().find(|&j| goes_on(&self.frames[j]));
        self.goes_on.set(Some(GoesOn {
            version: self.version,
            from,
            scanned: found.map_or(rest.end, |j| j + 1),
            found,
        }));
        found.is_some()
    }

    /// Whether a frame after frame `i` comes within BAG/2 of slot `k` by the mark in force and
    /// has its SN, counted from the highest frame so far.
    fn own_frame_comes(&self, k: i64, i: usize) -> bool {
        let (top, s) = self.top;
        let off = |fr: &FrameIn| self.distance(fr.at, k) - self.marks.in_force();
        let from = self.frames.partition_point(|fr| off(fr) < -self.half);
        let to = self.frames.partition_point(|fr| off(fr) <= self.half);
        let sn = i64::from(s).saturating_add(k.saturating_sub(top));
        self.sns.any(sn, from.max(i + 1)..to)
    }

    /// The slot of frame `i`, whose SN tells none: the nearest one ([`Walker::free_at`]), unless
    /// its own frame comes later.
    fn by_time(&self, i: usize) -> Option<i64> {
        let free = self.free_at(self.frames[i].at);
        free.filter(|&k| !self.own_frame_comes(k, i))
    }

    /// The free slot that a frame at `at` comes in time at by the mark in force.
    fn in_time_at(&self, at: i64) -> Option<i64> {
        let off = |k: i64| self.distance(at, k) - self.marks.in_force();
        self.free_at(at).filter(|&k| off(k).abs() <= self.jitter)
    }

    /// The slot nearest to `at` by the mark in force, within BAG/2, if it is free.
    fn free_at(&self, at: i64) -> Option<i64> {
        let r = self.marks.in_force();
        let k = self.vl.nearest(self.line.x_of(f(at) - r));
        let near = (self.distance(at, k) - r).abs() <= self.half;
        (near && !self.used.contains(&k)).then_some(k)
    }
}

#[cfg(test)]
mod tests;
