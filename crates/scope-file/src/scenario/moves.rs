// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The faults that go by the time of the frames: `shift`, `shift_from`, `repeat`, `silent` and
//! `restart`.

use std::collections::BTreeMap;

use scope_core::frame::Net;

use super::faults::{At, Nets};
use super::{Cause, Change, Planned, ScenarioError, Touched, Work, base, next_messages, run_ns};

/// `shift`: moves one frame's planned time by `ns`.
pub(super) fn shift(w: &mut Work, at: At, ns: i64) -> Result<(), ScenarioError> {
    for &net in at.net.list() {
        let i = w.find(net, at.vl, at.nth)?;
        let from_ns = w.frames[i].t_ns;
        w.frames[i].t_ns = from_ns.checked_add(ns).ok_or_else(|| w.field("ns"))?;
        w.touch(i, Change::Moved { from_ns });
    }
    Ok(())
}

/// `shift_from`: moves frame `at` and the VL's frames planned after it by `ns`. Moved to or past
/// the VL's frame before them, or past the times an `i64` holds, they are a `Field` error on `ns`.
pub(super) fn shift_from(w: &mut Work, at: At, ns: i64) -> Result<(), ScenarioError> {
    for &net in at.net.list() {
        let i = w.find(net, at.vl, at.nth)?;
        let order = w.vl_order(net, at.vl);
        let first = order.iter().take_while(|&&j| j != i).count();
        let before_ns = first.checked_sub(1).map(|k| w.frames[order[k]].t_ns);
        for &j in &order[first..] {
            let from_ns = w.frames[j].t_ns;
            let to_ns = from_ns
                .checked_add(ns)
                .filter(|&t| before_ns.is_none_or(|b| t > b))
                .ok_or_else(|| w.field("ns"))?;
            w.frames[j].t_ns = to_ns;
            w.touch(j, Change::Moved { from_ns });
        }
    }
    Ok(())
}

/// `repeat`: sends the `count` frames from `at` on again, each `ns` after its planned time.
pub(super) fn repeat(w: &mut Work, at: At, count: u32, ns: i64) -> Result<(), ScenarioError> {
    for &net in at.net.list() {
        for i in w.find_range(net, at.vl, at.nth, count)? {
            let first = &w.frames[i];
            let t_ns = first.t_ns.checked_add(ns).ok_or_else(|| w.field("ns"))?;
            let second = Planned {
                t_ns,
                nth: None,
                due_ns: None,
                ..first.clone()
            };
            w.frames.push(second);
            w.touch(w.frames.len() - 1, Change::Added);
        }
    }
    Ok(())
}

/// `silent`: removes the frames of `nets` planned at or after `from_ns` and before `to_ns`, times
/// within the run.
pub(super) fn silent(
    w: &mut Work,
    nets: Nets,
    from_ns: i64,
    to_ns: i64,
) -> Result<(), ScenarioError> {
    if from_ns < 0 {
        return Err(w.field("from_ns"));
    }
    if to_ns <= from_ns || to_ns > w.end_ns {
        return Err(w.field("to_ns"));
    }
    remove(w, |p| {
        nets.list().contains(&p.net) && (from_ns..to_ns).contains(&p.t_ns)
    });
    Ok(())
}

/// Removes the frames that `gone` names.
fn remove(w: &mut Work, gone: impl Fn(&Planned) -> bool) {
    for i in 0..w.frames.len() {
        if gone(&w.frames[i]) {
            w.touch(i, Change::Removed);
        }
    }
    w.frames.retain(|p| !gone(p));
}

/// `restart`: removes every frame planned at or after `at_ns` and plans the base schedule again
/// from `gap_ns` later, which moves the end of the run; `lost` has the fault's `lost_net` and `lost`,
/// by which the first frames of each VL are left out again. An `at_ns` outside the run is a `Field`
/// error; so is a `gap_ns` below 0 or one that puts the new end past the times an `i64` holds.
pub(super) fn restart(
    w: &mut Work,
    at_ns: i64,
    gap_ns: i64,
    lost: (Option<Net>, Option<u32>),
) -> Result<(), ScenarioError> {
    if !(0..w.end_ns).contains(&at_ns) {
        return Err(w.field("at_ns"));
    }
    if gap_ns < 0 {
        return Err(w.field("gap_ns"));
    }
    let run_ns = run_ns(w.periods);
    let (start_ns, end_ns) = at_ns
        .checked_add(gap_ns)
        .and_then(|start| Some((start, start.checked_add(run_ns)?)))
        .ok_or_else(|| w.field("gap_ns"))?;
    remove(w, |p| p.t_ns >= at_ns);
    w.run += 1;
    let first_n = next_messages(&w.parsed, &w.frames);
    let again = base(&w.parsed, w.periods, w.data, &first_n);
    let lost = lost_frames(w, &again, lost)?;
    for p in again {
        let is_lost = lost.is_some_and(|(net, lost)| p.net == net && p.nth < Some(lost));
        let t_ns = start_ns + p.t_ns;
        let p = Planned {
            t_ns,
            nth: None,
            due_ns: Some(t_ns),
            run: w.run,
            ..p
        };
        if is_lost {
            let touched = Touched::new(w.fault, &p, Change::Removed);
            w.touched.push(touched);
        } else {
            w.frames.push(p);
            w.touch(w.frames.len() - 1, Change::Added);
        }
    }
    w.end_ns = end_ns;
    Ok(())
}

/// The network and the number of frames of each VL that a `restart` leaves out, if it does, checked
/// against `again`, the frames it sends.
fn lost_frames(
    w: &Work,
    again: &[Planned],
    lost: (Option<Net>, Option<u32>),
) -> Result<Option<(Net, u32)>, ScenarioError> {
    let (net, lost) = match lost {
        (None, None) => return Ok(None),
        (Some(net), Some(lost)) => (net, lost),
        _ => return Err(w.refuse(Cause::HalfLost)),
    };
    let mut frames: BTreeMap<u16, u32> = BTreeMap::new();
    for p in again.iter().filter(|p| p.net == net) {
        *frames.entry(p.vl).or_default() += 1;
    }
    // without a VL on the network no frame can be lost there
    let fewest = frames.values().min().ok_or_else(|| w.field("lost_net"))?;
    if !(1..=*fewest).contains(&lost) {
        return Err(w.field("lost"));
    }
    Ok(Some((net, lost)))
}
