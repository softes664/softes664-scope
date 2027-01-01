// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! Oracle over the fault scenario catalogue (`tests/data/scenarios.toml`): each fault must change the
//! frames or the table, and the recordings made of a scenario must open with the planned frames
//! (`catalogue`). The ignored test `the_analyzer_finds_the_faults` runs the analyzer on them: it has to
//! give the reasons that the scenario's `result` expects, no other number of any code, and each at a
//! frame or an entry that a fault touched (`analyzer`, `trace`).
//!
//! The bench check (`bench`, an ignored test) does the same with the recordings of a bench run.
//!
//! What the oracle does not reach: whether a reason names the right one of several touched places, and
//! the values of a reason.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use scope_core::frame::Net;
use scope_core::judgement::{Kind, Place, Verdict};
use scope_core::model::Run;
use scope_file::results::{Results, Slot};
use scope_file::scenario::{self, Change, Entry, Expected, Fault, Frames, Nets, Planned, Touched};

use line_up::Lined;
use recording::Recorded;

mod analyzer;
mod bench;
mod catalogue;
mod line_up;
mod made;
#[path = "../common/recording.rs"]
mod recording;
mod trace;

fn catalogue() -> Vec<Entry> {
    let p = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/data/scenarios.toml");
    scenario::load(&p).unwrap_or_else(|e| panic!("{e}"))
}

fn by_id(id: &str) -> Entry {
    let found = catalogue().into_iter().find(|e| e.id == id);
    found.unwrap_or_else(|| panic!("no scenario {id}"))
}

/// Scenario `id` with `faults` instead of its own.
fn with_faults(id: &str, faults: Vec<Fault>) -> Entry {
    let mut e = by_id(id);
    e.scenario.faults = faults;
    e
}

/// Writes the recordings of `e` with its frames `f` into `dir` and opens them.
///
/// # Errors
/// As [`Lined::open`].
fn recorded<'a>(dir: &Path, e: &Entry, f: &'a Frames) -> Result<Lined<'a>, String> {
    let capture = Recorded {
        swap_ports: e.swap_ports,
        ..Recorded::new(f.planned.iter().collect(), &f.table, f.speed_mbps)
    };
    let files = capture.files(&e.id).map_err(|err| err.to_string())?;
    files.write(dir).map_err(|err| err.to_string())?;
    Lined::open(&dir.join(format!("{}-A.pcapng", e.id)), f)
}
