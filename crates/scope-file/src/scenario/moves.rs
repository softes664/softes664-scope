// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The faults that move frames in time: `shift`, `shift_from` and `restart`.

use super::faults::At;
use super::{Change, Planned, ScenarioError, Work, base, run_ns};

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

/// `restart`: removes every frame planned at or after `at_ns` and plans the base schedule again
/// from `gap_ns` later, which moves the end of the run. An `at_ns` outside the run is a `Field`
/// error; so is a `gap_ns` below 0 or one that puts the new end past the times an `i64` holds.
pub(super) fn restart(w: &mut Work, at_ns: i64, gap_ns: i64) -> Result<(), ScenarioError> {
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
    for i in 0..w.frames.len() {
        if w.frames[i].t_ns >= at_ns {
            w.touch(i, Change::Removed);
        }
    }
    w.frames.retain(|p| p.t_ns < at_ns);
    w.run += 1;
    for p in base(&w.parsed, w.periods) {
        let t_ns = start_ns + p.t_ns;
        w.frames.push(Planned {
            t_ns,
            nth: None,
            due_ns: Some(t_ns),
            run: w.run,
            ..p
        });
        w.touch(w.frames.len() - 1, Change::Added);
    }
    w.end_ns = end_ns;
    Ok(())
}
