// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The trace: what a reason of the analyzer names in planned terms, and whether a fault explains that it
//! stands there. It does at a frame the fault touched, at the copy of one, at another fragment of its
//! message, at the next frame of its VL, and at the entry of the schedule one was planned for.

use super::*;

/// How far the time of an entry and that of a frame planned for it may lie apart, ns: over all errors of
/// the clocks of a bench run, and under the least time between two entries of a VL (4 ms).
const NEAR_NS: u64 = 1_000_000;

/// What a reason names, in planned terms.
#[derive(Debug, Clone, Copy)]
pub(super) enum Target<'a> {
    /// A frame that was sent.
    Frame(&'a Planned),
    /// An entry of the schedule.
    Entry { net: Net, vl: u16, t_ns: i64 },
    /// A VL.
    Vl(u16),
    /// The whole run.
    Run,
    /// Nothing that a scenario has: a file, a record that is no frame of it, an entry the result does not
    /// place.
    Nothing,
}

/// What the reason at `place` of the result `slot` among `results` names in the capture `lined`.
pub(super) fn target<'a>(
    lined: &Lined<'a>,
    results: &Results,
    slot: Slot,
    place: Place,
) -> Target<'a> {
    // the recording of the run; a comparison names it at the place
    let file = match slot {
        Slot::A => Some(Net::A),
        Slot::B => Some(Net::B),
        Slot::Ab => None,
    };
    match place {
        Place::Frame { net, record } => net
            .or(file)
            .and_then(|file| lined.planned(file, record))
            .map_or(Target::Nothing, Target::Frame),
        // the results tell the places of the first part alone
        Place::Entry {
            part: 1,
            period,
            entry,
        } => file
            .and_then(|file| entry_at(lined, results, file, (period, entry)))
            .unwrap_or(Target::Nothing),
        Place::Vl(vl) => Target::Vl(vl),
        Place::Run => Target::Run,
        Place::Entry { .. } | Place::File(_) => Target::Nothing,
    }
}

/// The entry `entry` of the period `period` as the result on the recording of `file` places it.
fn entry_at<'a>(
    lined: &Lined<'_>,
    results: &Results,
    file: Net,
    (period, entry): (u32, u32),
) -> Option<Target<'a>> {
    let channel = line_up::channel_of(&lined.run, file)?;
    let (row, index) = results.entry(channel, period, entry)?;
    let due = results.layer(channel)?.row(row).get(index)?;
    let (first, planned) = lined.sent(file).first()?;
    Some(Target::Entry {
        net: lined.carried(file),
        vl: lined.run.channels[channel].vls.get(row)?.vl_id,
        t_ns: due.t_ns - first.t_ns + planned.t_ns,
    })
}

/// The touched frames of `lined` that explain a reason. A frame whose SN only moved on past frames that a
/// fault added is none: its SN is right.
fn at_fault<'a>(lined: &'a Lined<'_>, faults: &[Fault]) -> impl Iterator<Item = &'a Touched> {
    let own_sn = |t: &Touched| matches!(faults.get(t.fault), Some(Fault::SnFrom { .. }));
    let touched = lined.frames.touched.iter();
    touched.filter(move |t| t.change != Change::Renumbered || own_sn(t))
}

/// The planned times a touched frame stands for: where it is, and where it was if moved.
fn times(t: &Touched) -> impl Iterator<Item = i64> + use<> {
    let from = match t.change {
        Change::Moved { from_ns } => Some(from_ns),
        _ => None,
    };
    [t.t_ns].into_iter().chain(from)
}

/// Whether one of the faults `faults` explains a reason at `target` in `lined`.
pub(super) fn explained(lined: &Lined<'_>, faults: &[Fault], target: Target<'_>) -> bool {
    let mut touched = at_fault(lined, faults);
    match target {
        Target::Run => true,
        Target::Nothing => false,
        Target::Vl(vl) => touched.any(|t| t.vl == vl),
        Target::Entry { net, vl, t_ns } => touched
            .any(|t| (t.net, t.vl) == (net, vl) && times(t).any(|at| at.abs_diff(t_ns) <= NEAR_NS)),
        Target::Frame(p) => {
            let sent = &lined.frames.planned;
            touched.any(|t| {
                (t.net, t.vl, t.t_ns) == (p.net, p.vl, p.t_ns)
                    || is_copy(t, p)
                    || same_message(sent, t, p)
                    || times(t).any(|at| is_next(sent, t, at, p))
            })
        }
    }
}

/// Whether `p` is the copy of the touched frame `t`: on the other network, where the schedule has it.
fn is_copy(t: &Touched, p: &Planned) -> bool {
    let of_vl = t.net != p.net && t.vl == p.vl;
    of_vl && times(t).any(|at| at == p.t_ns)
}

/// Whether `p` is the first frame of the VL of `t` on its network after the time `at`.
fn is_next(sent: &[Planned], t: &Touched, at: i64, p: &Planned) -> bool {
    let of_vl = |q: &&Planned| (q.net, q.vl) == (t.net, t.vl) && !q.bad_fcs;
    let after = sent.iter().filter(of_vl).filter(|q| q.t_ns > at);
    let next = after.map(|q| q.t_ns).min();
    of_vl(&p) && next == Some(p.t_ns)
}

/// Whether `t` is another fragment of the message of `p`: same network, VL and identification, and
/// every frame of that VL sent between them carries that identification too (the identification wraps, so
/// alone it names no message).
fn same_message(sent: &[Planned], t: &Touched, p: &Planned) -> bool {
    let (lo, hi) = (t.t_ns.min(p.t_ns), t.t_ns.max(p.t_ns));
    let mut between = sent
        .iter()
        .filter(|q| q.net == p.net && q.vl == p.vl && (lo..=hi).contains(&q.t_ns));
    (t.net, t.vl, t.ip_id) == (p.net, p.vl, p.ip_id()) && between.all(|q| q.ip_id() == p.ip_id())
}

/// `target` in a message: what it is and its planned time.
pub(super) fn describe(target: Target<'_>) -> String {
    match target {
        Target::Frame(p) => {
            let nth = p.nth.map_or("added".to_owned(), |n| format!("nth {n}"));
            let (net, at) = (p.net.name(), p.t_ns);
            let (vl, sn) = (p.vl, p.sn());
            format!("network {net} VL {vl} SN {sn} ({nth}) planned {at} ns")
        }
        Target::Entry { net, vl, t_ns } => {
            let net = net.name();
            format!("entry of network {net} VL {vl} at {t_ns} ns")
        }
        Target::Vl(vl) => format!("VL {vl}"),
        Target::Run => "the run".to_owned(),
        Target::Nothing => "no frame or entry of the scenario".to_owned(),
    }
}
