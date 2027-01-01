// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The verdict of a result file in the words of the window and of `info`.

use scope_core::judgement::{Kind, Reasons, Verdict};
use scope_file::results::Bound;

/// Who wrote a result of a form that is not known.
pub const NEWER: &str = "written by a newer analyzer";

/// How many reasons of `kind` the result `bound` has; `None` for a form that is not known.
#[must_use]
pub fn count(bound: &Bound, kind: Kind) -> Option<usize> {
    let list = Reasons::list(bound.reasons()?);
    Some(list.iter().filter(|r| r.kind == kind).count())
}

/// The verdict of `bound`: `PASS`, `FAIL, 3 faults`, `no verdict`.
#[must_use]
pub fn text(bound: &Bound) -> String {
    let text = match &bound.judgement.verdict {
        Verdict::Pass => "PASS".to_owned(),
        Verdict::Fail => match count(bound, Kind::Failure) {
            Some(1) => "FAIL, 1 fault".to_owned(),
            Some(n) => format!("FAIL, {n} faults"),
            None => "FAIL".to_owned(),
        },
        Verdict::Error(_) => match count(bound, Kind::InputError) {
            Some(1..) => "file cannot be used".to_owned(),
            _ => "no verdict".to_owned(),
        },
    };
    if bound.reasons().is_none() {
        return format!("{text}, details not shown");
    }
    text
}

/// `1 check not made`, `2 checks not made`.
#[must_use]
pub fn not_made(n: usize) -> String {
    let s = if n == 1 { "" } else { "s" };
    format!("{n} check{s} not made")
}
