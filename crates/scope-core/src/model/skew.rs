// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The time between the two copies of a frame, one on each network, and its limit.

use std::cmp::{Ordering, Reverse};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::ops::{Range, RangeInclusive};

use super::work::Work;
use super::{Channel, Frame, FrameKind, Net, Warning, WarningKind, idx32, round};
use crate::fit::{self, Line, TemplateEntry, f};
use crate::table::{DIR_TX, Table};

mod pair;

/// Most time the two copies of a frame may be apart, ns (ARINC 664 P7-1, 3.2.6.1, p. 23);
/// exactly this much is allowed.
pub const MAX_COPY_SKEW_NS: i64 = 500_000;

/// Largest error, ns, with which the offset of a port clock ([`super::ClockOffset`]) is usable:
/// 2 % of [`MAX_COPY_SKEW_NS`].
pub const MAX_CLOCK_ERROR_NS: i64 = 10_000;

/// Time between the copies of the frames a run has on both networks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CopySkew {
    /// No table, no VL on both networks, or only one network captured.
    NotApplicable,
    /// The offsets of the port clocks are not known.
    NoClocks,
    /// Measured on one time base.
    Measured {
        /// The channels compared, of A and of B; the frames of any other have no value.
        channels: [usize; 2],
        /// Error that the offsets of the port clocks give every value (either way), ns.
        error_ns: i64,
        /// Frames with both copies.
        pairs: usize,
        /// B − A of the pair farthest apart, ns; `None` without a pair.
        max_ns: Option<i64>,
    },
}

impl CopySkew {
    /// Why the run has no largest skew, as the summary and `info` show it; `None` when it has one,
    /// and when there are no copies to compare.
    #[must_use]
    pub fn why_no_max(self) -> Option<&'static str> {
        match self {
            Self::NoClocks => Some("not measured (port clock offset unknown)"),
            Self::Measured { max_ns: None, .. } => Some("no pairs"),
            Self::NotApplicable | Self::Measured { .. } => None,
        }
    }
}

/// Farthest apart two frames may be and still be taken as copies, ns: less than half of the
/// 255 ms in which the SN of a VL of BAG 1 ms comes round.
pub const COPY_WINDOW_NS: i64 = 100_000_000;

/// A pair more than this off the usual skew of the run has a copy to match at the time of its
/// twin, ns. Less than [`MAX_COPY_SKEW_NS`], which is half of the shortest BAG: lateness that
/// both copies share adds to it, and a copy past half the BAG takes the next frame's slot.
const SUSPECT_NS: i64 = MAX_COPY_SKEW_NS / 2;

/// A pair at most this much off the usual skew shows when its VL is due, ns. Well under
/// [`SUSPECT_NS`]: a fault a little smaller than that is not to bend the line of its channel.
const USUAL_NS: i64 = MAX_COPY_SKEW_NS / 8;

/// Farthest from its slot a copy is on time, ns. Half of [`SUSPECT_NS`]: of the copies of a suspect
/// pair at most one is on time for the same slot.
const ON_TIME_NS: i64 = SUSPECT_NS / 2;

/// Most error the line of a [`Schedule`] may have where it is used, ns. Half of [`ON_TIME_NS`]: a
/// copy within as much of its slot is still on time by the line.
const LINE_ERROR_NS: i64 = ON_TIME_NS / 2;

/// The two copies of one frame, each by its place in its channel.
struct Pair {
    a: u32,
    b: u32,
    /// B − A, ns.
    skew_ns: i64,
    /// Paired by SN (the first pass); false for copies paired by IPv4 identification alone, whose
    /// SNs may differ.
    by_sn: bool,
}

/// The pairs of copies between channel `a` of network A and channel `b` of network B.
#[derive(Default)]
pub(super) struct Copies {
    a: usize,
    b: usize,
    /// In the order of A.
    pairs: Vec<Pair>,
}

impl Frame {
    /// More than [`MAX_COPY_SKEW_NS`] from its copy on the other network; false when the skew is
    /// not measured.
    #[must_use]
    pub fn is_apart(&self) -> bool {
        let limit = MAX_COPY_SKEW_NS.unsigned_abs();
        self.copy_skew_ns.is_some_and(|s| s.unsigned_abs() > limit)
    }
}

/// Pairs the copies of the frames sent on both networks and fills their
/// [`Frame::copy_skew_ns`]. The channels are those of A and of B with the most such frames;
/// nothing is paired when the stamps are not on one time base.
pub(super) fn measure(work: &mut [Work], table: Option<&Table>) -> (CopySkew, Copies) {
    let bags = table.map_or_default(sent_on_both);
    let channels = channel_of(work, Net::A, &bags).zip(channel_of(work, Net::B, &bags));
    let Some((a, b)) = channels.filter(|_| !bags.is_empty()) else {
        return (CopySkew::NotApplicable, Copies::default());
    };
    let Some((clock_a, clock_b)) = work[a].clock.zip(work[b].clock) else {
        return (CopySkew::NoClocks, Copies::default());
    };
    let pairs = pairs_of_parts(&work[a], &work[b], &bags);
    for p in &pairs {
        work[a].frames[p.a as usize].copy_skew_ns = Some(p.skew_ns);
        work[b].frames[p.b as usize].copy_skew_ns = Some(p.skew_ns);
    }
    let skew = CopySkew::Measured {
        channels: [a, b],
        error_ns: clock_a.error_ns.saturating_add(clock_b.error_ns),
        pairs: pairs.len(),
        max_ns: pairs
            .iter()
            .map(|p| p.skew_ns)
            .max_by_key(|s| s.unsigned_abs()),
    };
    (skew, Copies { a, b, pairs })
}

/// The pairs of copies between channels `a` and `b`, in the order of `a`: each between the same
/// parts of both, as the SNs begin again after a restart.
fn pairs_of_parts(a: &Work, b: &Work, bags: &HashMap<u16, i64>) -> Vec<Pair> {
    let mut out = Vec::new();
    for (pa, pb) in a.parts.iter().zip(&b.parts) {
        let Some((pa, pb)) = pa.as_ref().zip(pb.as_ref()) else {
            continue;
        };
        let (from_a, from_b) = (idx32(pa.frames.start), idx32(pb.frames.start));
        let [fa, fb] = [(a, pa), (b, pb)].map(|(w, part)| &w.frames[part.frames.clone()]);
        let pairs = pair::pair_copies(fa, fb, bags).into_iter();
        out.extend(pairs.map(|p| Pair {
            a: from_a + p.a,
            b: from_b + p.b,
            ..p
        }));
    }
    out
}

/// Has each stray copy matched to a slot at the time its twin gives: the twin's stamp and the
/// [`usual_skew`]. A pair more than [`SUSPECT_NS`] off the usual skew has one: the copy that is not
/// on time by the [`Schedule`] of the usual frames, when the other one is. Successive pairs of a VL
/// that are off by the same time are judged as one. A frame without a pair, or of a pair that does
/// not tell, is judged by itself against the shift of the stray copies of its VL next to it. Where
/// the schedule does not tell then either, the frames are left as they are. The pairs by SN are
/// judged by the slots their SNs count; a pair by identification, whose SNs may differ, alone by
/// time ([`stray_by_time`]). `templates` are those of the channels, `limit` is the run's
/// [`fit::period_limit`].
pub(super) fn match_stray_copies(
    work: &mut [Work],
    copies: &Copies,
    templates: &[Vec<TemplateEntry>],
    limit: u32,
) {
    let by_sn: Vec<&Pair> = copies.pairs.iter().filter(|p| p.by_sn).collect();
    let Some(usual) = usual_skew(&by_sn) else {
        return;
    };
    for p in 0..work[copies.a].parts.len() {
        let Some(part) = &work[copies.a].parts[p] else {
            continue;
        };
        let of_part = |i: u32| part.frames.contains(&(i as usize));
        let pairs = copies
            .pairs
            .partition_point(|q| (q.a as usize) < part.frames.start);
        let pairs = &copies.pairs[pairs..];
        let pairs = &pairs[..pairs.partition_point(|q| of_part(q.a))];
        let strays = strays(work, copies, p, pairs, usual, templates, limit);
        if let Some([stray_a, stray_b]) = strays {
            work[copies.a].match_at(p, &stray_a);
            work[copies.b].match_at(p, &stray_b);
        }
    }
}

/// Frames of a channel, each with the time to match it at.
type Times = Vec<(u32, i64)>;

/// The stray copies of part `p`, on A and on B, with the times that [`match_stray_copies`] matches
/// them at; `pairs` are those of the part, `usual` is the usual skew. `None` without any.
fn strays(
    work: &[Work],
    copies: &Copies,
    p: usize,
    pairs: &[Pair],
    usual: i64,
    templates: &[Vec<TemplateEntry>],
    limit: u32,
) -> Option<[Times; 2]> {
    let (a, b) = (&work[copies.a], &work[copies.b]);
    let by_sn: Vec<&Pair> = pairs.iter().filter(|p| p.by_sn).collect();
    let off = |p: &Pair| (p.skew_ns - usual).abs();
    let suspect = |p: &Pair| off(p) > SUSPECT_NS;
    if !pairs.iter().any(suspect) {
        return None;
    }
    let usual_a = by_sn.iter().filter(|p| off(p) <= USUAL_NS);
    let usual_a: Vec<u32> = usual_a.map(|p| p.a).collect();
    let schedule = Schedule::new(a, &usual_a, &templates[copies.a], limit)?;
    // the time each copy gives for A
    let by_a = |p: &Pair| a.frames[p.a as usize].t_ns;
    let by_b = |p: &Pair| b.frames[p.b as usize].t_ns - usual;
    let of_vl = pairs_of_vl(by_sn, |p| a.frames[p.a as usize].vl);
    let alike = |p: &&Pair, q: &&Pair| {
        suspect(p) && suspect(q) && (p.skew_ns - q.skew_ns).abs() <= USUAL_NS
    };
    let stretches = of_vl.values().flat_map(|pairs| pairs.chunk_by(alike));
    let (mut stray_a, mut stray_b) = (Vec::new(), Vec::new());
    // the pairs that do not tell which copy strayed, by their frames on A
    let mut untold: HashSet<u32> = HashSet::new();
    for stretch in stretches.filter(|s| suspect(s[0])) {
        let left_out = |time: &dyn Fn(&Pair) -> i64| {
            let sent = stretch.iter().map(|p| {
                let judged = schedule.holds(by_a(p), by_b(p)).then(|| time(p));
                (&a.frames[p.a as usize], by_a(p), judged)
            });
            let sent: Vec<_> = sent.collect();
            schedule.left_out(&sent).unwrap_or(i64::MAX)
        };
        match left_out(&by_a).cmp(&left_out(&by_b)) {
            Ordering::Less => stray_b.extend(stretch.iter().map(|p| (p.b, by_a(p) + usual))),
            Ordering::Greater => stray_a.extend(stretch.iter().map(|p| (p.a, by_b(p)))),
            Ordering::Equal => untold.extend(stretch.iter().map(|p| p.a)),
        }
    }
    let by_id = pairs.iter().filter(|p| !p.by_sn && suspect(p));
    for p in by_id {
        match stray_by_time(&schedule, &a.frames[p.a as usize], by_a(p), by_b(p)) {
            Some(Net::B) => stray_b.push((p.b, by_a(p) + usual)),
            Some(Net::A) => stray_a.push((p.a, by_b(p))),
            None => {
                untold.insert(p.a);
            }
        }
    }
    let told = |of: fn(&Pair) -> u32| {
        let pairs = pairs.iter().filter(|p| !untold.contains(&p.a));
        pairs.map(of).collect()
    };
    let part = |w: &Work| w.parts[p].as_ref().map(|part| part.frames.clone());
    let stray_a = with_untold(stray_a, told(|p| p.a), &a.frames, part(a)?, |f, by| {
        schedule.is_stray(f, f.t_ns, by)
    });
    let stray_b = with_untold(stray_b, told(|p| p.b), &b.frames, part(b)?, |f, by| {
        schedule.is_stray(f, f.t_ns - usual, by)
    });
    Some([stray_a, stray_b])
}

/// The copy of a pair, `f` its copy on A, that strayed: the one on time for no slot of the
/// [`Schedule`] when the other is on time for one, at `t_a` and `t_b`, the times the copies give
/// on the clock of the schedule; `None` when the line does not hold at both, or when the times do
/// not tell (both or neither on time).
fn stray_by_time(schedule: &Schedule, f: &Frame, t_a: i64, t_b: i64) -> Option<Net> {
    let row = schedule.row(f)?;
    if !schedule.holds(t_a, t_b) {
        return None;
    }
    let on_time = |t| schedule.slot_at(row, t).is_some();
    match (on_time(t_a), on_time(t_b)) {
        (true, false) => Some(Net::B),
        (false, true) => Some(Net::A),
        _ => None,
    }
}

/// `stray` (frames of `frames` and their match times) with the data frames of `part` beyond those
/// of `told` that strayed with them. `told` are the frames of the pairs that tell which copy
/// strayed. Any other is judged against the shift of those of its VL next to it, the one before and
/// the one after: it takes the first one it strayed by, `is_stray(frame, shift)`.
fn with_untold(
    mut stray: Vec<(u32, i64)>,
    told: Vec<u32>,
    frames: &[Frame],
    part: Range<usize>,
    is_stray: impl Fn(&Frame, i64) -> bool,
) -> Vec<(u32, i64)> {
    let by: HashMap<u32, i64> = stray
        .iter()
        .map(|&(i, t)| (i, t - frames[i as usize].t_ns))
        .collect();
    let mut of_vl: HashMap<u16, Vec<u32>> = HashMap::new();
    for i in told {
        of_vl.entry(frames[i as usize].vl).or_default().push(i);
    }
    for list in of_vl.values_mut() {
        list.sort_unstable();
    }
    for (i, f) in part.map(|i| (idx32(i), &frames[i])) {
        let Some(list) = of_vl.get(&f.vl).filter(|_| f.kind == FrameKind::Data) else {
            continue;
        };
        let Err(next) = list.binary_search(&i) else {
            continue;
        };
        let around = &list[next.saturating_sub(1)..list.len().min(next + 1)];
        let mut shifts = around.iter().filter_map(|j| by.get(j));
        if let Some(shift) = shifts.find(|&&shift| is_stray(f, shift)) {
            stray.push((i, f.t_ns + shift));
        }
    }
    stray
}

/// The slots of a channel by its usual frames alone.
struct Schedule<'a> {
    work: &'a Work,
    line: Line,
    /// Stamps the line holds for ([`reach`]).
    reach: RangeInclusive<i64>,
    /// Of each table row.
    vls: Vec<UsualSlots>,
}

/// The slots of one VL in a [`Schedule`].
#[derive(Default)]
struct UsualSlots {
    /// Table times of the entries in a period, in order, ns; when they are not `certain`, those
    /// at every place on the schedule that fits the usual frames.
    entries: Vec<i64>,
    /// The usual frames that are on time, in time order.
    usual: Vec<u32>,
    /// The usual frames leave no doubt which slots are those of the VL.
    certain: bool,
}

impl<'a> Schedule<'a> {
    /// `usual` are the usual frames of `work` in time order, `template` is that of the channel.
    /// `None` when none of them is on time on their own line.
    fn new(work: &'a Work, usual: &[u32], template: &[TemplateEntry], limit: u32) -> Option<Self> {
        let rows = template.iter().map(|e| usize::from(e.row) + 1).max()?;
        let mut vls: Vec<UsualSlots> = (0..rows).map(|_| UsualSlots::default()).collect();
        for e in template {
            vls[usize::from(e.row)].entries.push(e.e_ns);
        }
        for vl in &mut vls {
            vl.entries.sort_unstable();
        }
        let (line, assumed) = drift_within(work.line_of(usual, template, limit), work, usual);
        let mut out = Self {
            work,
            line,
            reach: i64::MIN..=i64::MAX,
            vls,
        };
        let mut taken: BTreeSet<(usize, usize)> = BTreeSet::new();
        let mut on_time = Vec::new();
        for &i in usual {
            let t = work.frames[i as usize].t_ns;
            if let Some(row) = out.row(&work.frames[i as usize])
                && let Some(n) = out.slot_at(row, t)
            {
                let vl = &mut out.vls[row];
                vl.usual.push(i);
                taken.insert((row, in_period(&vl.entries, n)));
                let x = out.line.x_of(f(t - work.y_ref));
                on_time.push((t, x - f(entry_at(&vl.entries, n))));
            }
        }
        let other_places = other_places(&out.vls, &taken)?;
        out.reach = reach(&on_time, assumed)?;
        for vl in &mut out.vls {
            let same = |by: &i64| vl.entries.iter().all(|e| is_slot(&vl.entries, e + by));
            vl.certain = other_places.iter().all(same);
            if !vl.certain {
                let here = vl.entries.clone();
                // frames that fit `by` later see the slots `by` earlier
                let there = other_places.iter().flat_map(|by| {
                    here.iter()
                        .map(move |e| (e - by).rem_euclid(fit::PERIOD_NS))
                });
                vl.entries.extend(there);
                vl.entries.sort_unstable();
                vl.entries.dedup();
            }
        }
        Some(out)
    }

    /// Table row of `f` when its VL has slots.
    fn row(&self, f: &Frame) -> Option<usize> {
        let row = self.work.row_of(f.vl).map(usize::from);
        row.filter(|&r| self.vls.get(r).is_some_and(|v| !v.entries.is_empty()))
    }

    /// Whether the line holds at both `t` and `u`, the times the two copies of a frame give.
    fn holds(&self, t: i64, u: i64) -> bool {
        self.reach.contains(&t) && self.reach.contains(&u)
    }

    /// Whether `f`, at `t` on the clock of the schedule, strayed by `by`: it fits the slots of its
    /// VL better at `t + by`, as [`Schedule::left_out`] tells.
    fn is_stray(&self, f: &Frame, t: i64, by: i64) -> bool {
        let left_out = |at: i64| self.left_out(&[(f, t, Some(at))]).unwrap_or(i64::MAX);
        left_out(t) > left_out(t + by)
    }

    /// Number ([`entry_at`]) of the slot of row `row` that a frame stamped `t` is on time for;
    /// `None` also beyond the reach of the line.
    fn slot_at(&self, row: usize, t: i64) -> Option<i64> {
        if !self.reach.contains(&t) {
            return None;
        }
        let x = round(self.line.x_of(f(t - self.work.y_ref)));
        let entries = &self.vls[row].entries;
        let n = nearest_entry(entries, x);
        (entry_at(entries, n).abs_diff(x) <= ON_TIME_NS.unsigned_abs()).then_some(n)
    }

    /// Slots that the board left out around `sent`, successive frames of one VL as `(frame, its
    /// time, time judged)` on the clock of the schedule, had they left at the times judged: those
    /// that the SNs do not count between them and the usual frames of the VL before and after them.
    /// A frame not judged (`None`) is on time for no slot. `None` unless most of them are on time
    /// then, and when the SNs do not fit. 0 when the slots of the VL are not certain: nothing can
    /// be counted.
    fn left_out(&self, sent: &[(&Frame, i64, Option<i64>)]) -> Option<i64> {
        let at = |i: u32| &self.work.frames[i as usize];
        let row = self.row(sent.first()?.0)?;
        let vl = &self.vls[row];
        let on_time = sent
            .iter()
            .filter_map(|&(f, own, t)| Some((f, own, self.slot_at(row, t?)?)));
        let on_time: Vec<(&Frame, i64, i64)> = on_time.collect();
        if 2 * on_time.len() <= sent.len() {
            return None;
        }
        if !vl.certain {
            return Some(0);
        }
        let (&first, &last) = on_time.first().zip(on_time.last())?;
        let place = |t: i64| vl.usual.partition_point(|&u| at(u).t_ns < t);
        let before = vl.usual[..place(first.1)].last().map(|&u| (u, first));
        let after = vl.usual[place(last.1)..].first().map(|&u| (u, last));
        let mut sum = 0;
        for (u, (f, own, slot)) in before.into_iter().chain(after) {
            let by_sn = frames_between(at(u), (f.sn, own), vl.entries.len());
            let left_out = (slot - self.slot_at(row, at(u).t_ns)? - by_sn) * by_sn.signum();
            if left_out < 0 {
                return None;
            }
            sum += left_out;
        }
        Some(sum)
    }
}

/// `line` of the `usual` frames of `work`, with slope 1 through their mean when they span less
/// than a period: so few frames do not tell the drift of the clock. Also their mean stamp when the
/// slope is 1 so.
fn drift_within(line: Line, work: &Work, usual: &[u32]) -> (Line, Option<i64>) {
    let ys: Vec<i64> = usual
        .iter()
        .map(|&i| work.frames[i as usize].t_ns)
        .collect();
    let (Some(lo), Some(hi)) = (ys.iter().min(), ys.iter().max()) else {
        return (line, None);
    };
    if hi - lo >= fit::PERIOD_NS {
        return (line, None);
    }
    let y = ys.iter().map(|&t| f(t - work.y_ref)).sum::<f64>() / f(i64::from(idx32(ys.len())));
    let line = Line {
        a: y - line.x_of(y),
        b: 1.0,
    };
    (line, Some(work.y_ref + round(y)))
}

/// Stamps where the line of a [`Schedule`] is within [`LINE_ERROR_NS`] of the clock, never farther
/// beyond the usual frames on time than they span and a period more. `on_time` are their stamps
/// and how far each is from its slot by the line, ns; `assumed` is the mean stamp the line has
/// slope 1 through ([`drift_within`]). `None` without such frames.
fn reach(on_time: &[(i64, f64)], assumed: Option<i64>) -> Option<RangeInclusive<i64>> {
    let stamps = on_time.iter().map(|&(t, _)| t);
    let (first, last) = stamps.clone().min().zip(stamps.max())?;
    let beyond = (last - first).saturating_add(fit::PERIOD_NS);
    let (centre, half) = match assumed {
        // the line meets the clock at the mean and the clock's slope is within MAX_DRIFT of 1, so
        // at t the line is off by at most MAX_DRIFT * |t - mean|: 62.5 ms either way
        Some(mean) => (mean, round(f(LINE_ERROR_NS) / fit::MAX_DRIFT)),
        None => fitted_reach(on_time),
    };
    let lo = first
        .saturating_sub(beyond)
        .max(centre.saturating_sub(half));
    let hi = last.saturating_add(beyond).min(centre.saturating_add(half));
    Some(lo..=hi)
}

/// Centre and half width of the stamps where a fitted line is within [`LINE_ERROR_NS`] of the
/// clock by three times its standard error, from `on_time` (not empty) as [`reach`] takes them;
/// the half width is negative where it is nowhere and `i64::MAX` when they do not scatter.
fn fitted_reach(on_time: &[(i64, f64)]) -> (i64, i64) {
    let n = f(i64::from(idx32(on_time.len())));
    let rel = |t: i64| f(t - on_time[0].0);
    let mean = on_time.iter().map(|&(t, _)| rel(t)).sum::<f64>() / n;
    let spread = on_time
        .iter()
        .map(|&(t, _)| (rel(t) - mean).powi(2))
        .sum::<f64>();
    let scatter = on_time.iter().map(|&(_, r)| r * r).sum::<f64>() / (n - 2.0).max(1.0);
    // squared standard error at t: scatter * (1/n + (t - mean)^2 / spread)
    let room = (f(LINE_ERROR_NS) / 3.0).powi(2) / scatter - 1.0 / n;
    let half = if scatter > 0.0 && room < 0.0 {
        -1
    } else if scatter > 0.0 {
        round((spread * room).sqrt())
    } else {
        i64::MAX
    };
    (on_time[0].0.saturating_add(round(mean)), half)
}

/// How far, in table time, the usual frames can be moved as a whole and still each have a slot of
/// its VL, ns: the other places they fit on the schedule. `taken` are the slots they have in
/// `vls`, as `(row, entry)`; `None` without any.
fn other_places(vls: &[UsualSlots], taken: &BTreeSet<(usize, usize)>) -> Option<Vec<i64>> {
    let fewest = taken.iter().min_by_key(|(row, _)| vls[*row].entries.len());
    let &(row, first) = fewest?;
    let entries = &vls[row].entries;
    let moves = entries.iter().map(|e| e - entries[first]);
    let fits = |by: &i64| {
        let mut taken = taken.iter().map(|&(row, k)| (&vls[row].entries, k));
        taken.all(|(entries, k)| is_slot(entries, entries[k] + by))
    };
    Some(moves.filter(|&by| by != 0).filter(fits).collect())
}

/// Whether a VL with `entries` in each period has a slot at table time `x`.
fn is_slot(entries: &[i64], x: i64) -> bool {
    entry_at(entries, nearest_entry(entries, x)).abs_diff(x) <= ON_TIME_NS.unsigned_abs()
}

/// Table time of entry `n` of a VL with `entries` (not empty) in each period, counted from the
/// first one of period 0, ns.
fn entry_at(entries: &[i64], n: i64) -> i64 {
    let periods = n.div_euclid(i64::from(idx32(entries.len())));
    periods * fit::PERIOD_NS + entries[in_period(entries, n)]
}

/// Index in `entries` of entry `n` ([`entry_at`]).
fn in_period(entries: &[i64], n: i64) -> usize {
    usize::try_from(n.rem_euclid(i64::from(idx32(entries.len())))).unwrap_or(0)
}

/// Number ([`entry_at`]) of the entry nearest to table time `x`.
fn nearest_entry(entries: &[i64], x: i64) -> i64 {
    let in_period = x.rem_euclid(fit::PERIOD_NS);
    let k = i64::from(idx32(entries.partition_point(|&e| e < in_period)));
    let next = x.div_euclid(fit::PERIOD_NS) * i64::from(idx32(entries.len())) + k;
    let off = |n: i64| entry_at(entries, n).abs_diff(x);
    if off(next - 1) <= off(next) {
        next - 1
    } else {
        next
    }
}

/// How many frames after `from` its VL sent the frame `(SN, stamp)` (negative: before), with
/// `per_period` frames a period: the SNs give the count within an SN cycle, the stamps the number
/// of whole cycles.
fn frames_between(from: &Frame, (sn, t): (u8, i64), per_period: usize) -> i64 {
    let by_sn = i64::from(sn) - i64::from(from.sn);
    let by_time = f(t - from.t_ns) / f(fit::PERIOD_NS) * f(i64::from(idx32(per_period)));
    by_sn + round((by_time - f(by_sn)) / f(fit::SN_CYCLE)) * fit::SN_CYCLE
}

/// The usual skew of a run, ns: the median of the most pairs that lie within twice [`USUAL_NS`]
/// of each other, of equally many the nearest to 0; `None` without a pair.
fn usual_skew(pairs: &[&Pair]) -> Option<i64> {
    let mut skews: Vec<i64> = pairs.iter().map(|p| p.skew_ns).collect();
    skews.sort_unstable();
    let spans = skews.iter().enumerate().map(|(i, &lowest)| {
        let n = skews[i..].partition_point(|&s| s <= lowest + 2 * USUAL_NS);
        (n, skews[i + n / 2])
    });
    spans
        .min_by_key(|&(n, median)| (Reverse(n), median.unsigned_abs()))
        .map(|(_, median)| median)
}

/// A `CopySkew` warning on the later copy of each pair that [`Frame::is_apart`], and a
/// `CopySnDiffers` on the first pair of each stretch of pairs of a VL whose SNs differ
/// ([`sn_differs`]), on its copy without an SN warning of its own ([`on_copy_without_sn`]);
/// `channels` are the finished channels of the [`Work`]s the pairs were measured on, and
/// `sn_warned` the `(channel, frame)` of each frame with an SN warning.
pub(super) fn warnings(
    copies: &Copies,
    channels: &[Channel],
    sn_warned: &HashSet<(usize, u32)>,
) -> Vec<Warning> {
    let frame = |(c, f): (usize, u32)| &channels[c].frames[f as usize];
    let apart = copies
        .pairs
        .iter()
        .filter(|p| frame((copies.a, p.a)).is_apart());
    let mut out: Vec<Warning> = apart
        .map(|p| on_later(WarningKind::CopySkew, copies, p, channels))
        .collect();
    let differs = sn_differs(copies, frame).into_iter();
    out.extend(differs.map(|p| on_copy_without_sn(copies, p, channels, sn_warned)));
    out
}

/// The first pair of each stretch of a VL's pairs (in the order of A) whose copies were paired by
/// identification alone and carry different SNs; `frame` gives a frame by (channel, frame).
fn sn_differs<'a, 'c>(
    copies: &'a Copies,
    frame: impl Fn((usize, u32)) -> &'c Frame,
) -> Vec<&'a Pair> {
    let differs = |p: &Pair| !p.by_sn && frame((copies.a, p.a)).sn != frame((copies.b, p.b)).sn;
    let mut out = Vec::new();
    for pairs in pairs_of_vl(&copies.pairs, |p| frame((copies.a, p.a)).vl).values() {
        for stretch in pairs.chunk_by(|p, q| differs(p) == differs(q)) {
            if differs(stretch[0]) {
                out.push(stretch[0]);
            }
        }
    }
    out
}

/// `pairs` by the VL `vl` gives each, in their order.
fn pairs_of_vl<'a>(
    pairs: impl IntoIterator<Item = &'a Pair>,
    vl: impl Fn(&Pair) -> u16,
) -> BTreeMap<u16, Vec<&'a Pair>> {
    let mut out: BTreeMap<u16, Vec<&Pair>> = BTreeMap::new();
    for p in pairs {
        out.entry(vl(p)).or_default().push(p);
    }
    out
}

/// A warning of `kind` on the later copy of `p`, a pair of `copies`, naming the earlier one; on A
/// when they are at the same time.
fn on_later(kind: WarningKind, copies: &Copies, p: &Pair, channels: &[Channel]) -> Warning {
    let (a, b) = ((copies.a, p.a), (copies.b, p.b));
    let (here, other) = if p.skew_ns > 0 { (b, a) } else { (a, b) };
    on_copy(kind, here, other, channels)
}

/// A `CopySnDiffers` warning on the copy of `p` without an SN warning of its own (in
/// `sn_warned`), naming the other copy, so that it gives the copy the colour of its chip; on the
/// later copy ([`on_later`]) when both copies or neither have one.
fn on_copy_without_sn(
    copies: &Copies,
    p: &Pair,
    channels: &[Channel],
    sn_warned: &HashSet<(usize, u32)>,
) -> Warning {
    let (a, b) = ((copies.a, p.a), (copies.b, p.b));
    let kind = WarningKind::CopySnDiffers;
    match (sn_warned.contains(&a), sn_warned.contains(&b)) {
        (true, false) => on_copy(kind, b, a, channels),
        (false, true) => on_copy(kind, a, b, channels),
        _ => on_later(kind, copies, p, channels),
    }
}

/// A warning of `kind` on frame `here` (channel, frame) naming the copy `other`.
fn on_copy(
    kind: WarningKind,
    (c, f): (usize, u32),
    other: (usize, u32),
    channels: &[Channel],
) -> Warning {
    let t_ns = channels[c].frames[f as usize].t_ns;
    Warning {
        other: Some(other),
        ..Warning::at(kind, channels[c].net, c, t_ns, Some(f))
    }
}

/// The VLs `table` sends on both networks, each with its BAG, ns (the shortest of a VL listed
/// more than once).
fn sent_on_both(table: &Table) -> HashMap<u16, i64> {
    let mut out: HashMap<u16, i64> = HashMap::new();
    let vls = table.tx_entries().filter_map(|(_, e)| table.entry_vl(e));
    for v in vls.filter(|v| v.dir == DIR_TX && v.on_both()) {
        let bag = out.entry(v.vl_id).or_insert(v.bag_ns());
        *bag = (*bag).min(v.bag_ns());
    }
    out
}

/// Whether a copy of `f` is expected on the other network: a data frame of one of the VLs of
/// `bags` that the host did not send.
fn has_copy(f: &Frame, bags: &HashMap<u16, i64>) -> bool {
    f.kind == FrameKind::Data && !f.from_host && bags.contains_key(&f.vl)
}

/// The channel of `net` with the most frames that [`has_copy`], the first of equal ones.
fn channel_of(work: &[Work], net: Net, bags: &HashMap<u16, i64>) -> Option<usize> {
    let of_net = (0..work.len()).filter(|&c| work[c].net == net);
    of_net.min_by_key(|&c| Reverse(work[c].frames.iter().filter(|f| has_copy(f, bags)).count()))
}

/// The item of `sorted` (by `time_of`) nearest to `t`, the earlier of two equally near.
pub(super) fn nearest_in_time<T>(sorted: &[T], t: i64, time_of: impl Fn(&T) -> i64) -> Option<&T> {
    // the nearest is next to the insertion point
    let k = sorted.partition_point(|x| time_of(x) < t);
    let around = &sorted[k.saturating_sub(1)..sorted.len().min(k + 1)];
    around.iter().min_by_key(|x| time_of(x).abs_diff(t))
}
