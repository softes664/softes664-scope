// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! Oracle over the fault scenario catalogue (`tests/data/scenarios.toml`): each scenario's
//! synthetic capture is opened as a user opens it, its frames are checked to be the planned
//! bytes, its warnings are counted by key and compared with the scenario's `scope`, and every
//! warning that names a frame or a slot is traced to a frame a fault touched. Each fault must
//! also change the frames or the table, so a fault that does nothing fails its scenario.
//!
//! The rules of the trace, and what the check does not reach, are in `docs/fault-scenarios.md`,
//! "The check".
//!
//! The bench check (`bench`, an ignored test) compares scope's warnings on bench captures of the
//! scenarios with its warnings on their synthetic captures.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::fs::File;
use std::io::BufWriter;
use std::path::{Path, PathBuf};

use scope_core::fit::PERIOD_NS;
use scope_core::frame::{ETH_HDR, Net};
use scope_core::model::{Run, Warning, WarningKind};
use scope_file::scenario::{self, Change, Entry, Fault, Nets, Planned, Touched};

mod bench;
mod catalogue;
mod checks;
mod copy_sn;
mod ends;
mod late;
mod negatives;
mod slots;
mod sn;
mod trace;
mod unchecked;

fn catalogue() -> Vec<Entry> {
    let p = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/data/scenarios.toml");
    scenario::load(&p).unwrap_or_else(|e| panic!("{e}"))
}

fn by_id(id: &str) -> Entry {
    catalogue()
        .into_iter()
        .find(|e| e.id == id)
        .unwrap_or_else(|| panic!("no scenario {id}"))
}

/// Scenario `id` with `faults` instead of its own.
fn with_faults(id: &str, faults: Vec<Fault>) -> Entry {
    let mut e = by_id(id);
    e.scenario.faults = faults;
    e
}

/// Writes the synthetic capture of `e` (frames `f`) into `dir` and opens it.
fn open_capture(dir: &Path, e: &Entry, f: &scenario::Frames) -> Run {
    let path = dir.join(format!("{}.scope.pcapng", e.id));
    let out = BufWriter::new(File::create(&path).unwrap());
    scenario::write_capture(out, e, f).unwrap();
    scope_file::open(&path).unwrap_or_else(|err| panic!("{}: {err}", e.id))
}

/// The VL a planned frame is sent on: its destination MAC's last two bytes.
fn vl_of(p: &Planned) -> u16 {
    u16::from_be_bytes([p.bytes[4], p.bytes[5]])
}

/// Warning counts of `run` by key.
fn counts(run: &Run) -> BTreeMap<String, u32> {
    let mut out = BTreeMap::new();
    for w in &run.warnings {
        *out.entry(w.kind.key().to_owned()).or_insert(0) += 1;
    }
    out
}
