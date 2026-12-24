// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! Restarts of the End System: where a channel shows one and the parts they divide the channels
//! into ([`divide`]).
//!
//! After a restart the table begins again and every VL counts its SNs from 0, so the frames of one
//! part are matched and judged without those of another.

use std::collections::BTreeMap;
use std::ops::Range;

use super::work::Work;
use crate::fit::{self, FrameIn, TemplateEntry, VlSlots, f, steps};

/// Most error of the time between two frames by the clocks of the board and of a port, as a part of
/// it (200 ppm).
const CLOCK_ERROR: f64 = 2e-4;

/// A restart of the End System as one channel shows it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Restart {
    /// The first frame after it, as an index into the frames of the channel.
    pub(super) frame: usize,
    /// When the table began again as the most VLs tell from that frame on, in the time of the
    /// frames, ns.
    pub(super) at: i64,
}

/// A frame of a VL with slots.
#[derive(Debug, Clone, Copy)]
struct Seen {
    /// Its index in its channel.
    frame: usize,
    /// Its stamp, ns.
    t: i64,
    /// VL row.
    row: usize,
    sn: u8,
}

/// What a channel received, to ask where the End System started again.
struct Received {
    seen: Vec<Seen>,
    /// The frames of each VL row, as places in `seen`.
    of_vl: Vec<Vec<usize>>,
    /// The VL of each row.
    ids: Vec<u16>,
    vls: Vec<VlSlots>,
    /// How long after the first frame of a part the first one of a VL tells its start, ns.
    window: i64,
    /// Frames of the channel, also those that are not in `seen`.
    frames: usize,
    /// The allowed jitter, ns.
    jitter: i64,
}

/// What the VLs of a channel say about a start of the End System at one of its frames.
struct Votes {
    /// VLs that started again there.
    started: usize,
    /// VLs that go on there.
    go_on: usize,
}

/// VLs that all tell the same start, and how their frames stand to the part before.
struct SameStart {
    /// How many VLs tell it.
    asked: usize,
    /// VLs that go on exactly ([`Follows::exactly`]).
    exactly: usize,
    /// All go on, as far from their slots ([`Follows::distance`]) as each other within twice the
    /// allowed jitter, each measured from the last frame of its VL.
    together: bool,
}

/// How a frame follows the last one of its VL before it, without a start between them
/// ([`Received::goes_on`]).
struct Follows {
    /// How long after its slot it comes, ns: the slot that the SNs count, whole SN cycles more
    /// allowed, where it is that near; else the later one it goes on at. A clock that drifts puts
    /// all VLs off the slots that their SNs count by the same time, but off the nearest ones by
    /// that time less whole BAGs.
    distance: f64,
    /// It comes as near as the SNs tell: as far apart as they say, whole SN cycles more allowed, or
    /// with the next SN at any later slot. A frame after both lost frames and slots left out
    /// between them does not.
    exactly: bool,
}

/// The first of `of`, places in [`Received::seen`] in order, from place `i` on.
fn first_from(of: &[usize], i: usize) -> Option<usize> {
    of.get(of.partition_point(|&k| k < i)).copied()
}

impl SameStart {
    /// Whether two VLs or more show a restart: after a lost link all go on, and the drift of the
    /// clock puts them off their slots by the same time.
    fn apart(&self) -> bool {
        self.asked >= 2 && !self.together
    }

    /// Whether three VLs or more show a restart, also where the new table falls on the slots of the
    /// part before: slots left out put off the start that each VL tells by a time of its own.
    fn by_three(&self) -> bool {
        self.asked >= 3 && 2 * self.exactly <= self.asked
    }
}

impl Received {
    /// `frames` are those of one channel, in the order of [`FrameIn::y`], `template` is that of the
    /// channel, `of_row` the VL and the BAG, ns, of each row, and `jitter` the allowed jitter.
    fn new(
        frames: &[FrameIn],
        template: &[TemplateEntry],
        of_row: &[(u16, i64)],
        jitter: i64,
    ) -> Self {
        let window = 2 * of_row.iter().map(|row| row.1).max().unwrap_or(0);
        let vls = (0u16..).take(of_row.len());
        let vls: Vec<VlSlots> = vls.map(|row| VlSlots::new(template, row)).collect();
        let seen = |(frame, fr): (usize, &FrameIn)| {
            let row = fr.row.map(usize::from)?;
            let has_slots = !vls.get(row)?.is_empty();
            let (t, sn) = (fr.y, fr.sn);
            has_slots.then_some(Seen { frame, t, row, sn })
        };
        let seen: Vec<Seen> = frames.iter().enumerate().filter_map(seen).collect();
        let mut of_vl = vec![Vec::new(); vls.len()];
        for (i, fr) in seen.iter().enumerate() {
            of_vl[fr.row].push(i);
        }
        Self {
            seen,
            of_vl,
            ids: of_row.iter().map(|row| row.0).collect(),
            vls,
            window,
            frames: frames.len(),
            jitter,
        }
    }

    /// When the End System started by the SN of `fr`, whole SN cycles left out: the table and the
    /// SN tell it, as SN 0 is the first frame of the VL after a start.
    fn told_start(&self, fr: &Seen) -> i64 {
        let due = self.vls[fr.row].place(i64::from(fr.sn)).e_ns;
        fr.t.saturating_sub(due)
    }

    /// The start of the part that begins with frame `i`: the one that the most VLs tell by their
    /// first frames in two of the longest BAGs from there, as the first frame alone can be out of
    /// time.
    fn start_at(&self, i: usize) -> i64 {
        let Some(until) = self.seen.get(i).map(|fr| fr.t.saturating_add(self.window)) else {
            return 0;
        };
        let first = self.of_vl.iter().filter_map(|of| first_from(of, i));
        let mut first: Vec<usize> = first.collect();
        first.sort_unstable();
        let first = first.iter().map(|&i| &self.seen[i]);
        let told = first.take_while(|fr| fr.t <= until);
        let told: Vec<i64> = told.map(|fr| self.told_start(fr)).collect();
        let same = |a: i64, b: i64| a.abs_diff(b) <= self.jitter.unsigned_abs();
        let votes = |start: i64| told.iter().filter(|&&t| same(t, start)).count();
        // of equal ones the latest: the first frame of two VLs can be early
        let best = told.iter().max_by_key(|&&start| (votes(start), start));
        best.copied().unwrap_or(0)
    }

    /// How far a frame `gap` after the last one of its VL can be from its slot and still follow it,
    /// ns.
    fn allowed(&self, gap: i64) -> f64 {
        // not wider: after 10 s the clock error alone is 2 ms, half the distance of two slots with
        // BAG 4 ms, so any time is at a slot and a restart without SN 0 can look like a lost link
        f(self.jitter) + CLOCK_ERROR * f(gap)
    }

    /// How long after a slot `next` comes, ns, when it follows `last`, the last frame of its VL
    /// before it, without a start between them: it has another SN than 0 and comes at a slot, and
    /// at least as many slots have passed as the SNs have counted. Frames between them can be lost
    /// and slots left out.
    fn goes_on(&self, last: &Seen, next: &Seen) -> Option<f64> {
        let gap = next.t - last.t;
        let off = self.vls[next.row].off_later_slot(last.sn, next.sn, gap);
        (next.sn != 0 && off.abs() <= self.allowed(gap)).then_some(off)
    }

    /// How `next` follows `last`, when it goes on from it ([`Self::goes_on`]).
    fn follows(&self, last: &Seen, next: &Seen) -> Option<Follows> {
        let off = self.goes_on(last, next)?;
        let gap = next.t - last.t;
        let counted = self.vls[next.row].apart(last.sn, next.sn, gap);
        let as_counted = counted.abs() <= self.allowed(gap);
        Some(Follows {
            distance: if as_counted { counted } else { off },
            exactly: as_counted || steps(last.sn, next.sn) == 1,
        })
    }

    /// What the first frames from frame `i` on of the VLs with a frame in the part so far
    /// (`before`: the last one of each) show, when all tell the start `start`.
    fn all_tell(&self, i: usize, start: i64, before: &[Option<Seen>]) -> Option<SameStart> {
        let (mut asked, mut exactly, mut off) = (0, 0, Vec::new());
        for (of, last) in self.of_vl.iter().zip(before) {
            let Some((last, next)) = last.as_ref().zip(first_from(of, i)) else {
                continue;
            };
            let fr = &self.seen[next];
            if self.told_start(fr).abs_diff(start) > self.jitter.unsigned_abs() {
                return None;
            }
            asked += 1;
            if let Some(follows) = self.follows(last, fr) {
                exactly += usize::from(follows.exactly);
                off.push(follows.distance);
            }
        }
        let least = off.iter().copied().fold(f64::INFINITY, f64::min);
        let most = off.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        Some(SameStart {
            asked,
            exactly,
            // each distance holds the jitter of two frames
            together: off.len() == asked && most - least <= 2.0 * f(self.jitter),
        })
    }

    /// What the VLs with a frame in the part so far (`before`: the last one of each) say about a
    /// start at frame `i`, each by its first frame from there on. A VL that does not go on started
    /// again when that frame has SN 0, or tells the same start as that of another one that does
    /// not. With `asks` frame `i` itself counts as one that did.
    fn votes(&self, i: usize, before: &[Option<Seen>], asks: bool) -> Votes {
        let (mut started, mut go_on) = (0, 0);
        let mut told = Vec::new();
        for (of, last) in self.of_vl.iter().zip(before) {
            let first = first_from(of, i);
            let Some(next) = first.filter(|&k| last.is_some() || (asks && k == i)) else {
                continue;
            };
            let fr = &self.seen[next];
            if asks && next == i {
                started += 1;
                told.push((self.told_start(fr), false));
            } else if last.is_some_and(|last| self.goes_on(&last, fr).is_some()) {
                go_on += 1;
            } else {
                started += usize::from(fr.sn == 0);
                told.push((self.told_start(fr), fr.sn != 0));
            }
        }
        told.sort_unstable();
        let near = |a: usize, b: usize| {
            let (a, b) = (told.get(a), told.get(b));
            a.zip(b)
                .is_some_and(|(a, b)| a.0.abs_diff(b.0) <= self.jitter.unsigned_abs())
        };
        let with_another = |&k: &usize| told[k].1 && (near(k.wrapping_sub(1), k) || near(k, k + 1));
        started += (0..told.len()).filter(with_another).count();
        Votes { started, go_on }
    }

    /// Whether the channel goes on at frame `i`, `before` being the last frame of each VL before
    /// it: more VLs go on there than started again, and they do not all tell a new start.
    fn goes_on_at(&self, i: usize, before: &[Option<Seen>]) -> bool {
        let votes = self.votes(i, before, false);
        let told = self.seen.get(i).map(|fr| self.told_start(fr));
        let told = told.and_then(|start| self.all_tell(i, start, before));
        votes.go_on > votes.started && !told.is_some_and(|told| told.apart() || told.by_three())
    }
}

/// How far a channel is looked through for restarts.
struct Scan<'a> {
    received: &'a Received,
    /// The next frame, as a place in [`Received::seen`].
    next: usize,
    /// When the End System started in the present part, as its first frames tell.
    start: i64,
    /// The last frame of each VL in the present part.
    before: Vec<Option<Seen>>,
}

impl<'a> Scan<'a> {
    fn new(received: &'a Received) -> Self {
        Self {
            received,
            next: 0,
            start: received.start_at(0),
            before: vec![None; received.vls.len()],
        }
    }

    fn next(&self) -> Option<&'a Seen> {
        self.received.seen.get(self.next)
    }

    /// The start that the next frame tells, when the End System started again there by the frames
    /// of the channel: more VLs started again than go on, at least two. A frame that goes on from
    /// the last one of its VL does not ask, nor one that tells the start of the present part; with
    /// another SN than 0 the start it tells must also be after the last frame before it. Where only
    /// one VL has sent in the present part, its SN 0 is enough. A start that all VLs tell can be
    /// one by itself ([`SameStart`]).
    fn restart(&self) -> Option<i64> {
        let fr = self.next()?;
        let last = &self.received.seen[self.next.checked_sub(1)?];
        let start = self.received.told_start(fr);
        if start <= self.start.saturating_add(self.received.jitter)
            || (fr.sn != 0 && start <= last.t)
        {
            return None;
        }
        let follows = self.before[fr.row].and_then(|last| self.received.follows(&last, fr));
        let exactly = follows.as_ref().is_some_and(|follows| follows.exactly);
        let told = self.received.all_tell(self.next, start, &self.before);
        if told.is_some_and(|told| told.apart() || (told.by_three() && !exactly)) {
            return Some(start);
        }
        if follows.is_some() {
            return None;
        }
        let votes = self.received.votes(self.next, &self.before, true);
        let sends = self.before.iter().flatten().count();
        let alone = fr.sn == 0 && sends == 1 && self.before[fr.row].is_some();
        let enough = votes.started >= if alone { 1 } else { 2 };
        (enough && votes.started > votes.go_on).then_some(start)
    }

    /// Where a restart with the frame `first` of another channel is on this one: at the copy of
    /// that frame, when it came less than `near` before it, or at the next frame.
    fn place(&self, first: &Seen, vl: u16, near: i64) -> usize {
        let is_copy = |fr: &Seen| self.received.ids[fr.row] == vl && fr.sn == first.sn;
        let past = self.received.seen[..self.next].iter().enumerate().rev();
        let mut late = past.take_while(|(_, fr)| first.t.saturating_sub(fr.t) < near);
        let copy = late.find(|(_, fr)| is_copy(fr));
        copy.map_or(self.next, |(i, _)| i)
    }

    /// Takes the next frame into the present part.
    fn take(&mut self) {
        if let Some(fr) = self.next() {
            self.before[fr.row] = Some(*fr);
            self.next += 1;
        }
    }

    /// Begins a part with frame `i`, at the start that the most VLs tell ([`Received::start_at`]).
    fn begin(&mut self, i: usize) -> Restart {
        self.next = i;
        self.start = self.received.start_at(i);
        self.before.fill(None);
        let frame = self.next().map_or(self.received.frames, |fr| fr.frame);
        Restart {
            frame,
            at: self.start,
        }
    }
}

/// The restarts of `channels`, whose stamps are on one time base, in order, as many on each: one
/// that a channel shows ([`Scan::restart`]) divides them all, as the End System starts once for
/// both networks, unless more VLs of another one go on there than started again. `near` is the most
/// time between two copies of a frame, ns.
fn restarts(channels: &[&Received], near: i64) -> Vec<Vec<Restart>> {
    let mut scans: Vec<Scan> = channels
        .iter()
        .map(|received| Scan::new(received))
        .collect();
    let mut out = vec![Vec::new(); scans.len()];
    loop {
        let next = scans.iter().enumerate();
        let next = next.filter_map(|(c, scan)| Some((scan.next()?.t, c, *scan.next()?)));
        let Some((_, c, fr)) = next.min_by_key(|&(t, c, _)| (t, c)) else {
            return out;
        };
        if scans[c].restart().is_some() {
            let vl = scans[c].received.ids[fr.row];
            let place = |(o, scan): (usize, &Scan)| {
                if o == c {
                    scan.next
                } else {
                    scan.place(&fr, vl, near)
                }
            };
            let places: Vec<usize> = scans.iter().enumerate().map(place).collect();
            let goes_on = |(o, (scan, &i)): (usize, (&Scan, &usize))| {
                o != c && scan.received.goes_on_at(i, &scan.before)
            };
            if !scans.iter().zip(&places).enumerate().any(goes_on) {
                for ((scan, i), out) in scans.iter_mut().zip(places).zip(&mut out) {
                    out.push(scan.begin(i));
                }
            }
        }
        scans[c].take();
    }
}

/// Divides the channels `work` into parts at the restarts of the End System that they show
/// ([`restarts`]); parts with the same number in [`Work::parts`] stand side by side. `templates`
/// are those of the channels.
///
/// With the stamps on one time base the channels are divided together; one without a frame between
/// two restarts has no such part. Otherwise each is divided by itself and the parts are in their
/// order.
pub(super) fn divide(work: &mut [Work], templates: &[Vec<TemplateEntry>]) -> Division {
    let received = work.iter().zip(templates).map(|(w, template)| {
        let mut frames = w.inputs(0);
        for fr in &mut frames {
            fr.y += w.y_ref;
        }
        let rows = (0u16..).zip(w.bags()).map(|(row, bag)| (w.vl_id(row), bag));
        Received::new(&frames, template, &rows.collect::<Vec<_>>(), w.jitter_ns)
    });
    let received: Vec<Received> = received.collect();
    let one_clock = work.iter().all(|w| w.clock.is_some());
    let found: Vec<Vec<Restart>> = if one_clock {
        let bags = work.iter().flat_map(Work::bags).filter(|&bag| bag > 0);
        restarts(
            &received.iter().collect::<Vec<_>>(),
            bags.min().unwrap_or(0) / 2,
        )
    } else {
        let each = received.iter().map(|received| restarts(&[received], 0));
        each.flatten().collect()
    };
    let parts = 1 + found.iter().map(Vec::len).max().unwrap_or(0);
    if parts > 1 {
        for (w, found) in work.iter_mut().zip(&found) {
            w.divide(found.iter().map(|r| r.frame), parts);
        }
    }
    let starts = found.iter().map(|of| of.iter().map(|r| r.at).collect());
    Division {
        parts,
        one_clock,
        starts: starts.collect(),
    }
}

/// How the channels of a run are divided into parts ([`divide`]).
pub(super) struct Division {
    /// The most parts of a channel.
    pub(super) parts: usize,
    /// The stamps are on one time base.
    one_clock: bool,
    /// When the table began again on each channel, in the time of its stamps, ns.
    starts: Vec<Vec<i64>>,
}

impl Division {
    /// Whether the parts of channels `a` and `b` with the same number belong together. Without one
    /// time base they do when both channels have as many parts and the starts are as far apart on
    /// both. When the first part started is told by the last frame of each VL in it, whole SN
    /// cycles left out; more than half of the VLs that both have must agree.
    pub(super) fn together(
        &self,
        work: &[Work],
        templates: &[Vec<TemplateEntry>],
        (a, b): (usize, usize),
    ) -> bool {
        if self.one_clock || self.parts == 1 {
            return true;
        }
        let (of_a, of_b) = (&self.starts[a], &self.starts[b]);
        if of_a.len() != of_b.len() {
            return false;
        }
        let Some((&first_a, &first_b)) = of_a.first().zip(of_b.first()) else {
            return true;
        };
        let jitter = work[a].jitter_ns.max(work[b].jitter_ns);
        let allowed = |apart: i64| f(jitter) + CLOCK_ERROR * f(apart);
        let same = |(&at_a, &at_b): (&i64, &i64)| {
            let apart = at_a - first_a;
            f(apart - (at_b - first_b)).abs() <= allowed(apart)
        };
        if !of_a.iter().zip(of_b).all(same) {
            return false;
        }
        let (last_a, last_b) = (last_of_vls(&work[a]), last_of_vls(&work[b]));
        let agrees = |&(row, t, sn): &(u16, i64, u8)| {
            let vl = VlSlots::new(&templates[a], row);
            let id = work[a].vl_id(row);
            let (_, u, other) = last_b.iter().find(|l| work[b].vl_id(l.0) == id)?;
            let before = |start: i64, t: i64, sn: u8| start - t + vl.place(i64::from(sn)).e_ns;
            let apart = before(first_a, t, sn) - before(first_b, *u, *other);
            let cycle = (vl.place(fit::SN_CYCLE).e_ns - vl.place(0).e_ns).max(1);
            let off = (apart + cycle / 2).rem_euclid(cycle) - cycle / 2;
            Some(f(off).abs() <= allowed(first_a - t))
        };
        let agree: Vec<bool> = last_a.iter().filter_map(agrees).collect();
        2 * agree.iter().filter(|&&a| a).count() > agree.len()
    }
}

/// The last frame of each VL in the first part of `w`: its row, stamp and SN.
fn last_of_vls(w: &Work) -> Vec<(u16, i64, u8)> {
    let Some(part) = &w.parts[0] else {
        return Vec::new();
    };
    let mut last = BTreeMap::new();
    for fr in w.inputs(0) {
        if let Some(row) = fr.row {
            last.insert(row, (row, part.y_ref + fr.y, fr.sn));
        }
    }
    last.into_values().collect()
}

/// A part of a finished channel.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct Stretch {
    /// Its frames.
    pub(super) frames: Range<usize>,
    /// The periods of its slots ([`super::Slot::period`]).
    pub(super) periods: Range<u32>,
    /// It cannot be compared with the other network.
    pub(super) ambiguous: bool,
}

/// The parts of each channel.
pub(super) type Stretches = [Vec<Option<Stretch>>];

#[cfg(test)]
mod tests;
