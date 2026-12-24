// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The lateness rule of the trace: a frame has a `late` warning exactly when it is sent later
//! after its slot than the table allows on its network (ARINC 664 P7-1, 3.2.4.3), counted from
//! the reference of its channel in force at that slot.
//!
//! The limit, the reference and how late each frame is are worked out here once more on purpose,
//! from the planned frames alone ([`Judged`]): the oracle judges scope's warnings, and an oracle
//! that called the code it judges, or took the lateness scope gives, could not find an error of
//! that code. The lateness scope gives is only compared with it ([`wrong_values`]). It is written
//! to be read, not to be fast: it looks for the next frame of a VL each time it asks for one.

use std::cmp::Reverse;

use super::*;
use scope_core::table::Table;
use trace::Starts;

/// The allowed jitter of each network, A then B, ns; `None` without a link speed.
pub(super) type Limits = [Option<u64>; 2];

/// The allowed jitter that table `t` gives on each network: 40 us and the time of one frame of
/// each VL it sends there, of Lmax and 20 bytes, rounded down to a ns, at most 500 us.
pub(super) fn limits(t: &Table) -> Limits {
    const TX: u8 = 1;
    let mut bits = [0u64; 2];
    for v in t.vls.iter().filter(|v| v.dir == TX) {
        for (net, sum) in bits.iter_mut().enumerate() {
            if v.networks >> net & 1 == 1 {
                *sum += 8 * (20 + u64::from(v.lmax));
            }
        }
    }
    // a bit takes 1000 ns at 1 Mb/s
    bits.map(|n| {
        let frames = (n * 1000).checked_div(u64::from(t.speed_mbps))?;
        Some(500_000.min(40_000 + frames))
    })
}

/// A frame as the judgement of its channel sees it.
#[derive(Debug, Clone, Copy)]
struct Seen {
    /// Its VL.
    vl: u16,
    /// When the base schedule sends it, ns: its slot.
    due_ns: i64,
    /// When it is sent, ns.
    t_ns: i64,
}

impl Seen {
    /// Its time after its slot, ns, before any reference.
    fn off(&self) -> i64 {
        self.t_ns - self.due_ns
    }
}

/// A reference of a channel while its frames are looked at one after the other: the times after
/// their slots of the frames that keep it. The first of them is the frame it was chosen from.
struct Reference {
    /// The least of them, ns.
    earliest: i64,
    /// The greatest, ns.
    latest: i64,
}

impl Reference {
    /// Whether a frame `off` ns after its slot keeps it: with it, all that do lie within
    /// `allowed` of each other.
    fn keeps(&self, off: i64, allowed: i64) -> bool {
        self.latest.max(off) - self.earliest.min(off) <= allowed
    }
}

/// One run of the End System on one channel: its frames in the order of the table.
struct Judgement<'a> {
    frames: &'a [Seen],
    /// The VLs that have a frame.
    vls: BTreeSet<u16>,
    /// The allowed jitter, ns.
    allowed: i64,
}

impl Judgement<'_> {
    /// Whether the next frame of its VL confirms frame `i`: it is as far after its slot, within
    /// the allowed jitter.
    fn confirmed(&self, i: usize) -> bool {
        let own = self.frames[i];
        let next = self.frames[i + 1..].iter().find(|f| f.vl == own.vl);
        next.is_some_and(|n| (n.off() - own.off()).abs() <= self.allowed)
    }

    /// The first confirmed frame of VL `vl` from frame `from` on.
    fn first_confirmed(&self, vl: u16, from: usize) -> Option<usize> {
        (from..self.frames.len()).find(|&i| self.frames[i].vl == vl && self.confirmed(i))
    }

    /// The reference chosen at frame `from`: of the first confirmed frame of each VL from there
    /// on, the one with the most of them from its time after the slot to the allowed jitter past
    /// it, of equal ones the least late; without any, frame `from`.
    fn choose(&self, from: usize) -> Reference {
        let first = self.vls.iter().filter_map(|&vl| {
            let i = self.first_confirmed(vl, from)?;
            Some(self.frames[i].off())
        });
        let first: Vec<i64> = first.collect();
        let with = |zero: i64| {
            let near = first
                .iter()
                .filter(|&&r| (0..=self.allowed).contains(&(r - zero)));
            near.count()
        };
        let best = first.iter().copied().max_by_key(|&r| (with(r), Reverse(r)));
        let zero = best.unwrap_or_else(|| self.frames[from].off());
        Reference {
            earliest: zero,
            latest: zero,
        }
    }

    /// Whether the VL of frame `i` moves there, away from `now`: frame `i` is confirmed, and the
    /// frame before it of its VL keeps `now` or is further from it than the allowed jitter. The
    /// first frame of a VL is no move.
    fn moves(&self, now: &Reference, i: usize) -> bool {
        let own = self.frames[i];
        let before = self.frames[..i].iter().rfind(|f| f.vl == own.vl);
        self.confirmed(i)
            && before.is_some_and(|b| {
                now.keeps(b.off(), self.allowed) || (b.off() - own.off()).abs() > self.allowed
            })
    }

    /// Whether a VL still keeps `now` from frame `from` on: its first confirmed frame there, or
    /// its last one when none is confirmed, does.
    fn kept(&self, now: &Reference, from: usize) -> bool {
        self.vls.iter().any(|&vl| {
            let last = || (from..self.frames.len()).rfind(|&i| self.frames[i].vl == vl);
            let asked = self.first_confirmed(vl, from).or_else(last);
            asked.is_some_and(|i| now.keeps(self.frames[i].off(), self.allowed))
        })
    }

    /// How late each frame is, ns: its time after the slot less the zero of the reference in
    /// force at its place. A frame that does not keep the reference, and where its VL moves, moves
    /// it when no VL keeps it any more; the frame itself still counts by the old one. The zeros
    /// are settled at the end, from all frames that count by each reference.
    fn lateness(&self) -> Vec<i64> {
        if self.frames.is_empty() {
            return Vec::new();
        }
        let mut now = self.choose(0);
        let mut zeros = Vec::new();
        let mut begin = 0;
        for (i, f) in self.frames.iter().enumerate() {
            if now.keeps(f.off(), self.allowed) {
                now.earliest = now.earliest.min(f.off());
                now.latest = now.latest.max(f.off());
            } else if self.moves(&now, i) && !self.kept(&now, i) {
                // frame `i` counts by the reference it leaves and has no vote for its zero
                let zero = self.settled(&now, &self.frames[begin..i]);
                zeros.resize(i + 1, zero);
                begin = i + 1;
                now = self.choose(i);
            }
        }
        let zero = self.settled(&now, &self.frames[begin..]);
        zeros.resize(self.frames.len(), zero);
        let frames = self.frames.iter();
        frames.zip(zeros).map(|(f, zero)| f.off() - zero).collect()
    }

    /// The final zero of reference `now`, which the frames `voters` count by: of their times after
    /// the slot at most the allowed jitter away from its earliest, the one with the largest vote
    /// from itself to the allowed jitter past it, of equal ones the least. Each VL has one vote,
    /// shared evenly by its frames among `voters`.
    fn settled(&self, now: &Reference, voters: &[Seen]) -> i64 {
        let share = |list: &[&Seen], zero: i64| {
            let inside = |f: &&&Seen| (0..=self.allowed).contains(&(f.off() - zero));
            list.iter().filter(inside).count() as f64 / list.len() as f64
        };
        let of_vl = |&vl: &u16| voters.iter().filter(|f| f.vl == vl).collect::<Vec<_>>();
        let by_vl: Vec<Vec<&Seen>> = self.vls.iter().map(of_vl).collect();
        let by_vl: Vec<_> = by_vl.into_iter().filter(|list| !list.is_empty()).collect();
        let vote = |zero: i64| by_vl.iter().map(|list| share(list, zero)).sum::<f64>();

        let zeros: BTreeSet<i64> = voters.iter().map(Seen::off).collect();
        let mut best = None;
        for zero in zeros {
            let near = (zero - now.earliest).abs() <= self.allowed;
            // shares that should be equal can differ in their last digits
            if near && best.is_none_or(|(most, _)| vote(zero) > most + 1e-9) {
                best = Some((vote(zero), zero));
            }
        }
        best.map_or(now.earliest, |(_, zero)| zero)
    }
}

/// How late each of `frames`, one run of the End System on one channel in the order of the
/// table, is under the allowed jitter `allowed`, ns.
fn lateness(frames: &[Seen], allowed: i64) -> Vec<i64> {
    let vls = frames.iter().map(|f| f.vl).collect();
    Judgement {
        frames,
        vls,
        allowed,
    }
    .lateness()
}

/// How late the frames `sent` of one channel are under the allowed jitter `allowed`, ns, each run
/// of the End System judged on its own; `None` for a frame that is never due
/// ([`Planned::due_ns`]) or names another VL than its own.
fn of_channel(sent: &[&Planned], allowed: i64) -> Vec<Option<i64>> {
    let mut out = vec![None; sent.len()];
    let mut runs: BTreeMap<u32, Vec<(Seen, usize)>> = BTreeMap::new();
    for (i, p) in sent.iter().enumerate() {
        if let Some(due_ns) = p.due_ns.filter(|_| vl_of(p) == p.vl) {
            let (vl, t_ns) = (p.vl, p.t_ns);
            let seen = Seen { vl, due_ns, t_ns };
            runs.entry(p.run).or_default().push((seen, i));
        }
    }
    for mut run in runs.into_values() {
        run.sort_by_key(|(f, _)| f.due_ns);
        let (frames, at): (Vec<Seen>, Vec<usize>) = run.into_iter().unzip();
        for (i, late) in at.into_iter().zip(lateness(&frames, allowed)) {
            out[i] = Some(late);
        }
    }
    out
}

/// The judgement of a run's frames, from the planned frames alone.
pub(super) struct Judged {
    /// How late the frames of each channel are, ns ([`of_channel`]), in the channel's frame
    /// order; `None` too on a network without a limit.
    late_ns: Vec<Vec<Option<i64>>>,
    /// The allowed jitter of each channel, ns.
    allowed: Vec<Option<i64>>,
}

impl Judged {
    /// Judges `planned`, the planned frames of each channel in the channel's frame order, under
    /// `limits`.
    pub(super) fn new(planned: &[Vec<&Planned>], limits: &Limits) -> Self {
        let allowed = planned.iter().map(|sent| {
            let limit = limits[usize::from(sent.first()?.net == Net::B)]?;
            Some(i64::try_from(limit).expect("at most 500 us"))
        });
        let allowed: Vec<Option<i64>> = allowed.collect();
        let late_ns = planned.iter().zip(&allowed).map(|(sent, allowed)| {
            allowed.map_or_else(|| vec![None; sent.len()], |ns| of_channel(sent, ns))
        });
        Self {
            late_ns: late_ns.collect(),
            allowed,
        }
    }

    /// Whether frame `i` of channel `c` should have a `late` warning.
    fn due(&self, (c, i): (usize, u32)) -> bool {
        let late = self.late_ns[c][i as usize].zip(self.allowed[c]);
        late.is_some_and(|(late, most)| late > most)
    }
}

/// Whether the `late` warning `w` is true of its frame by `judged` (`None`: scope had no table, so
/// nothing is late).
pub(super) fn holds(w: &Warning, judged: Option<&Judged>) -> bool {
    let at = w.channel.zip(w.frame);
    at.zip(judged).is_some_and(|(at, j)| j.due(at))
}

/// The `late` warnings that the frames of `run` should have by `judged` and have not; `planned`
/// are the planned frames of each channel, in the channel's frame order.
pub(super) fn missing(
    run: &Run,
    planned: &[Vec<&Planned>],
    judged: Option<&Judged>,
) -> Vec<Warning> {
    let Some(judged) = judged else {
        return Vec::new();
    };
    let given: BTreeSet<_> = run
        .warnings
        .iter()
        .filter(|w| w.kind == WarningKind::Late)
        .map(|w| (w.channel, w.frame))
        .collect();
    let mut out = Vec::new();
    for (c, list) in planned.iter().enumerate() {
        for (p, i) in list.iter().zip(0u32..) {
            if judged.due((c, i)) && !given.contains(&(Some(c), Some(i))) {
                let t_ns = run.channels[c].frames[i as usize].t_ns;
                out.push(Warning::at(WarningKind::Late, p.net, c, t_ns, Some(i)));
            }
        }
    }
    out
}

/// How far scope's lateness of a frame may be from the one worked out here, ns: scope counts it
/// from a line fitted to the stamps, here the planned times are known.
const VALUE_SLACK_NS: u64 = 1_000;

/// One line for each frame of `run` whose lateness is not the one of `judged`, within
/// [`VALUE_SLACK_NS`]; for a frame that scope gives another slot than its own, counted from there
/// by `starts`, those of `planned`. A frame without a slot, or never due, has none to compare.
pub(super) fn wrong_values(
    run: &Run,
    planned: &[Vec<&Planned>],
    starts: &Starts,
    judged: Option<&Judged>,
) -> Vec<String> {
    let Some(judged) = judged else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for (c, list) in planned.iter().enumerate() {
        let frames = run.channels[c].frames.iter().zip(&judged.late_ns[c]);
        for (p, (f, want)) in list.iter().zip(frames) {
            let own = p.due_ns.zip(f.slot);
            let want = want
                .zip(own)
                .map(|(want, (due, s))| want + due - starts.slot_ns(run, c, s));
            if let Some((got, want)) = f.late_ns.zip(want)
                && got.abs_diff(want) > VALUE_SLACK_NS
            {
                out.push(format!(
                    "late_ns net {} VL {} SN {} planned {} ns: {got} ns  <- {want} ns",
                    p.net.name(),
                    p.vl,
                    p.sn(),
                    p.t_ns
                ));
            }
        }
    }
    out
}

mod tests;
