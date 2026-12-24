// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! Where `view` opens a run: the target of `--find`, `--at`, `--vl` and `--net`, the query of
//! the search bar and the markers of `--m1` / `--m2`. No window: the errors end the program
//! before one opens.

use scope_core::model::Run;
use scope_core::query::{self, Query, Target};

use crate::ViewFlags;

/// What the window starts on: the target shown with its details, the query of the open search
/// bar, and the markers.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Start {
    /// The frame or slot revealed at once; a frame is also selected.
    pub target: Option<Target>,
    /// The query the search bar opens with; `None` keeps the bar closed.
    pub query: Option<Query>,
    /// The matches of `query` in the run, sorted by time ([`query::find`]); empty without one.
    pub matches: Vec<Target>,
    /// M1, ns on the viewer's axis.
    pub m1: Option<i64>,
    /// M2, ns on the viewer's axis.
    pub m2: Option<i64>,
}

/// The start of `run` for `args`.
///
/// With `--find`, or with `--vl`/`--net` but no `--at`, the target is a match of the query
/// (`--find` plus the terms of `--vl`/`--net`; `--net` alone adds `vlframes`): the first one at
/// or after `--at`, wrapping round to the first match, or the first one without `--at`. With
/// `--at` and no `--find`, it is the VL frame nearest to `--at` ([`scope_core::pick::pick`]).
///
/// # Errors
///
/// The text for stderr: a term that does not parse, a term given twice, a VL or network the
/// run does not have, no match, or no frame to pick.
pub fn resolve(run: &Run, args: &ViewFlags) -> Result<Start, String> {
    let mut start = Start {
        m1: args.m1,
        m2: args.m2,
        ..Start::default()
    };
    let by_query =
        args.find.is_some() || (args.at.is_none() && (args.vl.is_some() || args.net.is_some()));
    if by_query {
        let q = start_query(args)?;
        let targets = query::find(run, &q).map_err(|e| e.to_string())?;
        let i = query::first_from_wrapping(&targets, args.at.unwrap_or(i64::MIN));
        let Some(&target) = i.and_then(|i| targets.get(i)) else {
            return Err(format!("nothing matches `{q}`"));
        };
        start.target = Some(target);
        start.query = Some(q);
        start.matches = targets;
    } else if let Some(at) = args.at {
        let (channel, frame) =
            scope_core::pick::pick(run, at, args.vl, args.net).map_err(|e| e.to_string())?;
        start.target = Target::frame(run, channel, frame);
    }
    Ok(start)
}

/// `--find` (none: every frame) with the terms of `--vl`/`--net`; `--net` alone adds `vlframes`.
fn start_query(args: &ViewFlags) -> Result<Query, String> {
    let mut q = match &args.find {
        Some(t) => query::parse(t).map_err(|e| e.to_string())?,
        None if args.vl.is_none() => Query::vl_frames(),
        None => Query::default(),
    };
    q.add_terms(args.vl, args.net).map_err(|e| e.to_string())?;
    Ok(q)
}

#[cfg(test)]
mod tests;
