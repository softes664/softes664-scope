// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! A channel while the run is built ([`Work`]): parsing, slot match and clock fit, then
//! [`Work::finish`] makes the [`Channel`].

use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};
use std::ops::Range;

use scope_decode::jitter::JITTER_MOST_NS;

use super::parts::Stretch;
use super::skew::nearest_in_time;
use super::{
    Channel, ClockOffset, Ends, Fit, Frame, FrameKind, Meta, Net, RawChannel, Slot, VlRow, Warning,
    WarningKind, idx16, idx32, round,
};
use crate::fit::{self, FrameIn, Line, Matched, Pair, Seed, SlotDef, TemplateEntry};
use crate::frame as fr;
use crate::jitter::allowed_jitter_ns;
use crate::table::Table;
use crate::wire;

/// How many periods a part is given slots for ([`fit::run`]).
#[derive(Debug, Clone, Copy)]
pub(super) struct Periods {
    /// The number of periods of the run, when known.
    pub(super) known: Option<u32>,
    /// The most periods the part may be given slots for ([`fit::period_limit`]).
    pub(super) limit: u32,
}

/// A frame of the reference channel in its slot.
pub(super) struct Known {
    /// Its match time.
    t: i64,
    period: u32,
    entry: u16,
    /// It is in time with a frame beside it of its VL ([`fit::Series::any_in_time`]).
    in_time: bool,
    offset: fit::Offset,
}

/// `(vl, sn)` -> the matched frames of the reference channel, in time order.
pub(super) type SnIndex = HashMap<(u16, u8), Vec<Known>>;

/// A channel while the run is built: frames still on the capture clock (interface 0's when the
/// offsets of all port clocks are known, else the port's own).
pub(super) struct Work {
    pub(super) net: Net,
    /// The network the capture set for the port, if any.
    port_net: Option<Net>,
    iface: String,
    /// `t_ns` is the capture stamp until [`Work::finish`].
    pub(super) frames: Vec<Frame>,
    data: Vec<u8>,
    /// What was taken from the stamps ([`RawChannel::clock`]); `None`: they are the port's own.
    pub(super) clock: Option<ClockOffset>,
    /// Time each frame is matched to a slot at: its stamp, for a stray copy the time it would
    /// have had ([`Work::match_at`]).
    match_t: Vec<i64>,
    /// The parts that the restarts of the End System divide the frames into, one without any;
    /// `None` for one that the channel saw nothing of.
    pub(super) parts: Vec<Option<Part>>,
    incomplete: Vec<u32>,
    vls: Vec<VlRow>,
    /// Rows `0..table_rows` come from the table and have slots.
    table_rows: usize,
    /// VL id -> row of the table rows (the first row of an id).
    table_row: HashMap<u16, u16>,
    /// The first stamp.
    pub(super) y_ref: i64,
    /// How long after its slot a frame may start, ns; without a speed in the table the most any
    /// table allows.
    pub(super) jitter_ns: i64,
}

/// The frames of a channel between two restarts of the End System, matched to slots by themselves.
pub(super) struct Part {
    pub(super) frames: Range<usize>,
    /// Its frames in the order of their match times.
    order: Vec<u32>,
    /// Time the fit's `y` is relative to: the first match time.
    pub(super) y_ref: i64,
    /// Its slots by their place in `order`.
    pub(super) matched: Option<Matched>,
    /// It cannot be compared with the other network: phased by pairs with the reference channel,
    /// and they were missing or disagreed; or without a part there that belongs to it.
    pub(super) ambiguous: bool,
    /// Period of the run that its period 0 is.
    pub(super) first_period: u32,
}

impl Part {
    /// The frames `frames` of a channel, matched at `match_t`.
    pub(super) fn new(frames: Range<usize>, match_t: &[i64]) -> Self {
        let order: Vec<u32> = frames.clone().map(idx32).collect();
        Self {
            y_ref: order.first().map_or(0, |&i| match_t[i as usize]),
            frames,
            order,
            matched: None,
            ambiguous: false,
            first_period: 0,
        }
    }

    /// Capture stamp of time `y` of the fit; saturating: an extreme line or table time cannot wrap
    /// a slot time.
    pub(super) fn abs(&self, y: f64) -> i64 {
        self.y_ref.saturating_add(round(y))
    }

    /// Capture stamp of slot `s` of `m`, the fit of the part.
    fn slot_abs(&self, m: &Matched, s: &SlotDef) -> i64 {
        self.abs(m.begins(s.e_ns, s.entry))
    }

    /// Its fit, when it has one.
    fn fit(&self) -> Option<&Matched> {
        self.matched.as_ref().filter(|m| m.matched >= 2)
    }

    /// One past the last period of its slots, in those of the run.
    pub(super) fn next_period(&self) -> u32 {
        let last = self.matched.as_ref().and_then(|m| m.slots.last());
        let periods = last.map_or(0, |s| s.period + 1);
        self.first_period.saturating_add(periods)
    }
}

impl Work {
    pub(super) fn parse(
        raw: RawChannel,
        mac: Option<[u8; 4]>,
        speed: Option<u32>,
        table: Option<&Table>,
    ) -> Self {
        let mut order: Vec<usize> = (0..raw.stamps.len()).collect();
        order.sort_by_key(|&i| raw.stamps[i]);
        let mut frames: Vec<Frame> = order
            .into_iter()
            .map(|i| {
                let range = raw.ranges[i].clone();
                let bytes = raw.data.get(range.clone()).unwrap_or(&[]);
                let mut f = fr::parse(bytes, raw.stamps[i], raw.net, mac);
                f.bytes = range;
                f.wire_ns = wire::wire_ns(f.captured, speed);
                f
            })
            .collect();
        let incomplete = fr::number_fragments(&mut frames);
        fr::mark_tftp(&mut frames, &raw.data);
        if let Some(host) = raw.mac {
            fr::mark_host(&mut frames, &raw.data, host);
        }
        let net = net_of(&frames).or(raw.net).unwrap_or(Net::A);

        // rows: TX VLs of the table on this network (table order), then other VLs of frames
        let mut vls: Vec<VlRow> = Vec::new();
        if let Some(t) = table {
            let with_tx: HashSet<u16> = t.tx_entries().map(|(_, e)| e.vl).collect();
            for (i, v) in t.vls.iter().enumerate() {
                if with_tx.contains(&idx16(i)) && v.transmits_on(net.bit()) {
                    vls.push(VlRow {
                        vl_id: v.vl_id,
                        bag_ns: v.bag_ns(),
                        lmax: v.lmax,
                        slots: Vec::new(),
                        frames: Vec::new(),
                    });
                }
            }
        }
        let table_rows = vls.len();
        let mut extra: Vec<u16> = frames
            .iter()
            .filter(|f| f.kind == FrameKind::Data && !vls.iter().any(|r| r.vl_id == f.vl))
            .map(|f| f.vl)
            .collect();
        extra.sort_unstable();
        extra.dedup();
        vls.extend(extra.into_iter().map(|vl_id| VlRow {
            vl_id,
            bag_ns: 0,
            lmax: 0,
            slots: Vec::new(),
            frames: Vec::new(),
        }));
        let row_of: HashMap<u16, usize> =
            vls.iter().enumerate().map(|(r, v)| (v.vl_id, r)).collect();
        for (i, f) in frames.iter().enumerate() {
            if f.kind == FrameKind::Data
                && let Some(&r) = row_of.get(&f.vl)
            {
                vls[r].frames.push(idx32(i));
            }
        }
        let mut table_row: HashMap<u16, u16> = HashMap::new();
        for (r, v) in vls[..table_rows].iter().enumerate() {
            table_row.entry(v.vl_id).or_insert(idx16(r));
        }
        let match_t: Vec<i64> = frames.iter().map(|f| f.t_ns).collect();
        Self {
            net,
            port_net: raw.net,
            iface: raw.iface,
            y_ref: frames.first().map_or(0, |f| f.t_ns),
            parts: vec![Some(Part::new(0..frames.len(), &match_t))],
            match_t,
            frames,
            data: raw.data,
            clock: raw.clock,
            incomplete,
            vls,
            table_rows,
            table_row,
            jitter_ns: table
                .and_then(|t| allowed_jitter_ns(t, net))
                .unwrap_or(JITTER_MOST_NS),
        }
    }

    /// Divides the frames into `parts` parts, a new one from each of the frames `at` on, in order,
    /// and numbers the fragments of each part by itself: no message spans a restart.
    pub(super) fn divide(&mut self, at: impl Iterator<Item = usize>, parts: usize) {
        let mut from = 0;
        let mut out = Vec::new();
        self.incomplete.clear();
        for to in at.chain([self.frames.len()]) {
            if from < to {
                let cut = fr::number_fragments(&mut self.frames[from..to]);
                let at = cut.into_iter().map(|i| idx32(from + i as usize));
                self.incomplete.extend(at);
            }
            out.push((from < to).then(|| Part::new(from..to, &self.match_t)));
            from = from.max(to);
        }
        out.resize_with(parts, || None);
        self.parts = out;
    }

    /// Matches each frame of `times` (`(frame, time)`), all of part `p`, to a slot at that time,
    /// not at its stamp.
    pub(super) fn match_at(&mut self, p: usize, times: &[(u32, i64)]) {
        for &(i, t) in times {
            self.match_t[i as usize] = t;
        }
        let match_t = &self.match_t;
        if let Some(part) = &mut self.parts[p] {
            part.order.sort_by_key(|&i| match_t[i as usize]);
            part.y_ref = part.order.first().map_or(0, |&i| match_t[i as usize]);
        }
    }

    /// `(frame, match time)` of the frames of `part` in match-time order.
    fn by_match_time(&self, part: &Part) -> impl Iterator<Item = (usize, i64)> {
        let order = part.order.iter().map(|&i| i as usize);
        order.map(|i| (i, self.match_t[i]))
    }

    /// The fit of part `p`, with or without a matched frame.
    pub(super) fn matched(&self, p: usize) -> Option<&Matched> {
        self.parts[p].as_ref()?.matched.as_ref()
    }

    /// Part `p` cannot be compared with the other network.
    pub(super) fn ambiguous(&self, p: usize) -> bool {
        self.parts[p].as_ref().is_some_and(|part| part.ambiguous)
    }

    /// The BAG of each table row, ns.
    pub(super) fn bags(&self) -> Vec<i64> {
        let rows = &self.vls[..self.table_rows];
        rows.iter().map(|r| r.bag_ns).collect()
    }

    /// The VL of row `row`.
    pub(super) fn vl_id(&self, row: u16) -> u16 {
        self.vls[usize::from(row)].vl_id
    }

    /// Table row of VL `vl`.
    pub(super) fn row_of(&self, vl: u16) -> Option<u16> {
        self.table_row.get(&vl).copied()
    }

    /// Table row of a frame that can have a slot: a data frame of a VL of the table.
    fn scheduled_row(&self, f: &Frame) -> Option<u16> {
        self.row_of(f.vl).filter(|_| f.kind == FrameKind::Data)
    }

    /// The frames of part `p` as [`fit::run`] takes them, in match-time order.
    pub(super) fn inputs(&self, p: usize) -> Vec<FrameIn> {
        let Some(part) = &self.parts[p] else {
            return Vec::new();
        };
        let input = |(i, t): (usize, i64)| {
            let f = &self.frames[i];
            FrameIn {
                y: f.t_ns - part.y_ref,
                at: t - part.y_ref,
                row: self.scheduled_row(f),
                sn: f.sn,
            }
        };
        self.by_match_time(part).map(input).collect()
    }

    /// The matched frames of part `p` by VL and SN; `template` is that of the channel.
    pub(super) fn sn_index(&self, p: usize, template: &[TemplateEntry]) -> SnIndex {
        let mut out: SnIndex = HashMap::new();
        let Some((part, m)) = self.parts[p].as_ref().zip(self.matched(p)) else {
            return out;
        };
        let inputs = self.inputs(p);
        let offsets = m.offsets(&inputs, self.jitter_ns);
        let series = fit::Series::new(&inputs, template, self.table_rows, self.jitter_ns);
        for (place, (i, t)) in self.by_match_time(part).enumerate() {
            if let (Some(s), Some(offset)) = (m.slot_of[place], offsets[place]) {
                let (frame, s) = (&self.frames[i], m.slots[s as usize]);
                out.entry((frame.vl, frame.sn)).or_default().push(Known {
                    t,
                    period: s.period,
                    entry: s.entry,
                    in_time: series.any_in_time(place, s.entry),
                    offset,
                });
            }
        }
        out
    }

    /// Frames of part `p` of this channel paired with the reference channel's frame of the same VL
    /// and SN (`known`, of the part that belongs to it) whose match time is less than half the VL's
    /// SN cycle away (the nearest), over one period from the first frame that pairs. The frame is
    /// its place in match-time order, as [`Work::fit`] gives the frames to [`fit::run`].
    ///
    /// A pair counts only when each of its two copies is in time with a frame beside it of its VL,
    /// as one that was held up tells another phase; when none does, they all count.
    ///
    /// Assumption (needed only when the offsets of the port clocks are not known,
    /// [`RawChannel::clock`]): the two port clocks differ by less than half the SN cycle of
    /// every VL on both networks (the shortest time 255 consecutive frames of the VL take on
    /// the table, [`fit::sn_half_cycles`]; `tx_100` 510 ms), see `docs/trio-format.md`. Then a
    /// copy within that distance is the frame's own copy, and a copy from another SN cycle is
    /// never paired: frames captured on this channel only (the other capture started later, or
    /// its link was dead) pair nothing.
    pub(super) fn pairs(&self, p: usize, known: &SnIndex, template: &[TemplateEntry]) -> Vec<Pair> {
        let Some(part) = &self.parts[p] else {
            return Vec::new();
        };
        let half_cycle = fit::sn_half_cycles(template, self.table_rows);
        let inputs = self.inputs(p);
        let series = fit::Series::new(&inputs, template, self.table_rows, self.jitter_ns);
        let mut out = Vec::new();
        // the time of the first pair and the reference in force there
        let mut begin: Option<(i64, f64)> = None;
        for (place, (i, t)) in self.by_match_time(part).enumerate() {
            if begin.is_some_and(|(t0, _)| t >= t0 + fit::PERIOD_NS) {
                break;
            }
            let f = &self.frames[i];
            let Some(row) = self.scheduled_row(f) else {
                continue;
            };
            let Some(copies) = known.get(&(f.vl, f.sn)) else {
                continue;
            };
            let nearest = nearest_in_time(copies, t, |c| c.t)
                .filter(|c| c.t.abs_diff(t) < half_cycle[usize::from(row)].unsigned_abs());
            if let Some(c) = nearest {
                let (_, zero) = *begin.get_or_insert((t, c.offset.zero));
                let in_time = c.in_time && series.any_in_time(place, c.entry);
                let pair = Pair {
                    frame: idx32(place),
                    period: c.period,
                    entry: c.entry,
                    late_ns: c.offset.ns - zero,
                };
                out.push((in_time, pair));
            }
        }
        let any = out.iter().any(|p| p.0);
        out.retain(|p| p.0 || !any);
        out.into_iter().map(|(_, pair)| pair).collect()
    }

    /// The slot template of a period: the table's TX entries of this channel's rows.
    pub(super) fn template(&self, meta: &Meta, t: &Table) -> Vec<TemplateEntry> {
        t.tx_entries()
            .filter_map(|(i, e)| {
                let vl = t.entry_vl(e)?;
                Some(TemplateEntry {
                    e_ns: fit::entry_ns(e.time_us, meta.tpm),
                    entry: idx16(i),
                    row: self.row_of(vl.vl_id)?,
                })
            })
            .collect()
    }

    /// BAG/2 of each table row, ns.
    fn half_bags(&self) -> Vec<i64> {
        self.bags().iter().map(|bag| bag / 2).collect()
    }

    /// The line (table time to capture stamp less `y_ref`) through the mean of the frames `only`
    /// (in time order) alone that keep their first reference; whole periods of table time are left
    /// open. The period that holds the most of them gives the phase, as a few frames fit many
    /// slots, and all of them the line. Changes nothing here.
    pub(super) fn line_of(&self, only: &[u32], template: &[TemplateEntry], limit: u32) -> Line {
        let frames = only.iter().map(|&i| &self.frames[i as usize]);
        let frames: Vec<FrameIn> = frames
            .map(|f| FrameIn {
                y: f.t_ns - self.y_ref,
                at: f.t_ns - self.y_ref,
                row: self.scheduled_row(f),
                sn: f.sn,
            })
            .collect();
        let in_period = |&k: &usize| {
            let end = frames[k].y + fit::PERIOD_NS;
            Reverse(frames[k..].partition_point(|f| f.y < end))
        };
        let fullest = (0..frames.len()).min_by_key(in_period).unwrap_or(0);
        let half = self.half_bags();
        let run = |frames: &[FrameIn], seed: &Seed| {
            fit::run(frames, template, &half, None, limit, self.jitter_ns, seed)
        };
        let mut line = run(&frames[fullest..], &Seed::Anchor).walked;
        // the run starts in the period before the first frame, so that all of them are in it
        let first = frames.first().map_or(0.0, |f| line.x_of(fit::f(f.y)));
        let period = fit::f(fit::PERIOD_NS);
        line.a += line.b * period * ((first / period).floor() - 1.0);
        run(&frames, &Seed::Line { line, start: None }).line
    }

    /// Slot match and clock fit of part `p` on `template` ([`Work::template`]) over `periods`.
    pub(super) fn fit(
        &mut self,
        p: usize,
        template: &[TemplateEntry],
        periods: Periods,
        seed: &Seed,
    ) {
        let (half, frames, jitter) = (self.half_bags(), self.inputs(p), self.jitter_ns);
        if let Some(part) = &mut self.parts[p] {
            let Periods { known, limit } = periods;
            let m = fit::run(&frames, template, &half, known, limit, jitter, seed);
            part.ambiguous = m.pairs_rejected;
            part.matched = Some(m);
        }
    }

    /// Some frame of part `p` is a data frame of a VL with slots.
    pub(super) fn sends_in(&self, p: usize) -> bool {
        let frames = self.parts[p].as_ref().map(|part| part.frames.clone());
        let frames = &self.frames[frames.unwrap_or(0..0)];
        frames.iter().any(|f| self.scheduled_row(f).is_some())
    }

    /// Some frame is a data frame of a VL with slots (as the fit sees frames).
    pub(super) fn has_scheduled_frame(&self) -> bool {
        self.frames.iter().any(|f| self.scheduled_row(f).is_some())
    }

    /// Displayed time of the first slot of the channel's first part on the capture clock, when it
    /// has a fit.
    pub(super) fn run_start_abs(&self) -> Option<i64> {
        let part = self.parts.iter().flatten().next()?;
        let m = part.fit()?;
        Some(part.slot_abs(m, m.slots.first()?))
    }

    /// The parts of the channel as the steps after [`Work::finish`] see them.
    pub(super) fn stretches(&self) -> Vec<Option<Stretch>> {
        let stretch = |part: &Part| Stretch {
            frames: part.frames.clone(),
            periods: part.first_period..part.next_period(),
            ambiguous: part.ambiguous,
        };
        self.parts.iter().map(|p| p.as_ref().map(stretch)).collect()
    }

    /// Fills the slots of the VL rows from the parts, on an axis that begins at `origin`, and the
    /// slot and the lateness of each frame, still on the capture clock. The slots of a row are in
    /// the order of time: when the channel moved and came back, that is not the order of the table.
    fn place_slots(&mut self, origin: i64) {
        let mut of_row: Vec<Vec<(i64, Slot)>> = vec![Vec::new(); self.vls.len()];
        for part in self.parts.iter().flatten() {
            let Some(m) = &part.matched else {
                continue;
            };
            let mut frame_of = vec![None; m.slots.len()];
            for (&i, s) in part.order.iter().zip(&m.slot_of) {
                if let Some(s) = s {
                    frame_of[*s as usize] = Some(i);
                }
            }
            for (s, frame) in m.slots.iter().zip(frame_of) {
                let abs = part.slot_abs(m, s);
                let slot = Slot {
                    t_ns: abs.saturating_sub(origin),
                    period: part.first_period.saturating_add(s.period),
                    entry: s.entry,
                    frame,
                    outside: false,
                };
                of_row[usize::from(s.row)].push((abs, slot));
            }
        }
        for (r, mut slots) in (0u16..).zip(of_row) {
            slots.sort_by_key(|s| s.0); // stable: the order of the table at one time
            for (k, (abs, slot)) in (0u32..).zip(slots) {
                if let Some(i) = slot.frame {
                    let f = &mut self.frames[i as usize];
                    f.slot = Some((r, k));
                    f.late_ns = Some(f.t_ns - abs);
                }
                self.vls[usize::from(r)].slots.push(slot);
            }
        }
    }

    /// The clock fit of the first part that has one, with the widest spread of all parts.
    fn fit_out(&self) -> Option<Fit> {
        let mut parts = self.parts.iter().flatten();
        let (part, m) = parts.find_map(|part| Some((part, part.fit()?)))?;
        let fits = self.parts.iter().flatten().filter_map(Part::fit);
        let first = m.slot_of.iter().flatten().next();
        let to_port_clock = self.clock.map_or(0, |c| c.offset_ns);
        Some(Fit {
            offset_ns: part.abs(m.begins(0, 0)).saturating_add(to_port_clock),
            drift_ppm: (m.line.b - 1.0) * 1e6,
            spread_ns: round(fits.map(|m| m.spread).fold(0.0, f64::max)),
            entry: first.map_or(0, |&s| m.slots[s as usize].entry),
        })
    }

    /// Rebases on `origin`, fills slots and lateness; returns the channel, its warnings and the
    /// first `NetworkFromInterface` warning.
    pub(super) fn finish(
        mut self,
        c: usize,
        origin: i64,
        has_table: bool,
    ) -> (Channel, Vec<Warning>, Option<Warning>) {
        let net = self.net;
        let mut ws = Vec::new();
        self.place_slots(origin);
        let fit_out = self.fit_out();
        // a channel whose network has no scheduled VL has nothing to fit
        if has_table && self.table_rows > 0 && fit_out.is_none() {
            ws.push(Warning::at(WarningKind::NoFit, net, c, 0, None));
        }
        if self.parts.iter().flatten().any(|part| part.ambiguous) {
            ws.push(Warning::at(WarningKind::PhaseAmbiguous, net, c, 0, None));
        }
        for f in &mut self.frames {
            f.t_ns = f.t_ns.saturating_sub(origin);
        }
        let at = |kind, i: usize, f: &Frame| Warning::at(kind, net, c, f.t_ns, Some(idx32(i)));
        for &i in &self.incomplete {
            ws.push(at(
                WarningKind::IncompleteMessage,
                i as usize,
                &self.frames[i as usize],
            ));
        }
        let mut from_iface = None;
        let mut host = None;
        for (i, f) in self.frames.iter().enumerate() {
            match f.kind {
                FrameKind::Unparsed(_) => ws.push(at(WarningKind::Unparsed, i, f)),
                FrameKind::Other(_) => ws.push(at(WarningKind::Other, i, f)),
                FrameKind::Data => {}
            }
            // one warning per channel, on its first frame sent by the host (the count is `info`'s)
            if f.from_host && host.is_none() {
                host = Some(at(WarningKind::HostFrame, i, f));
            }
            if f.net_from_iface && from_iface.is_none() {
                from_iface = Some(at(WarningKind::NetworkFromInterface, i, f));
            }
        }
        ws.extend(host);
        ws.extend(self.net_warnings(c));
        let ch = Channel {
            net,
            iface: self.iface,
            fit: fit_out,
            frames: self.frames,
            vls: self.vls,
            data: self.data,
            twins: None,
            ends: Ends::default(),
        };
        (ch, ws, from_iface)
    }

    /// The channel's network warnings: its port set as the other network, and frames of the
    /// other network on the port (on the first of them). Call once frames are rebased.
    fn net_warnings(&self, c: usize) -> Vec<Warning> {
        let net = self.net;
        let mut ws = Vec::new();
        if let Some(port) = self.port_net.filter(|&p| p != net) {
            ws.push(Warning::at(
                WarningKind::PortNetworkDiffers { port },
                net,
                c,
                0,
                None,
            ));
        }
        let mut other = self
            .frames
            .iter()
            .enumerate()
            .filter(|(_, f)| f.names_other_net(net));
        if let Some((i, f)) = other.next() {
            let frames = 1 + u32::try_from(other.count()).unwrap_or(u32::MAX - 1);
            ws.push(Warning::at(
                WarningKind::NetworksMixed { frames },
                net,
                c,
                f.t_ns,
                Some(idx32(i)),
            ));
        }
        ws
    }
}

/// The network most frames of a port name in their source MAC (A on a tie); `None` when none
/// names one.
fn net_of(frames: &[Frame]) -> Option<Net> {
    let named = |n: Net| {
        frames
            .iter()
            .filter(|f| !f.net_from_iface && f.net == Some(n))
            .count()
    };
    let (a, b) = (named(Net::A), named(Net::B));
    match (a, b) {
        (0, 0) => None,
        _ if b > a => Some(Net::B),
        _ => Some(Net::A),
    }
}
