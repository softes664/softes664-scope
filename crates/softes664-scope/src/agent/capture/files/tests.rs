// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
use std::sync::atomic::{AtomicBool, Ordering};

use super::*;

/// The file of the port `port`, to be named `to`.
fn recording(port: &str, to: &str) -> Recording {
    Recording {
        port: port.into(),
        hidden: format!(".{port}.rec"),
        to: to.into(),
        keep: true,
    }
}

/// Each port has its file, or the reason why not.
#[test]
fn every_port_has_a_file_or_a_reason() {
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path();
    let ports = [
        ("pa", "a"),
        ("pb", "taken"),
        ("pc", "empty"),
        ("pd", "none"),
    ];
    let all = ports.map(|(port, to)| recording(port, to));
    for (name, bytes) in [
        (".pa.rec", "abc"),
        (".pb.rec", "new"),
        ("taken", "old"),
        (".pc.rec", ""),
    ] {
        fs::write(dir.join(name), bytes).unwrap();
    }
    let mut recorded = Recorded::default();
    let until = Instant::now() + ASIDE_LIMIT;
    settle(store::give_name, dir, &all, &mut recorded, until);
    let named = FileInfo {
        name: "a".into(),
        size: 3,
    };
    assert_eq!(recorded.recording, [named]);
    let missing: Vec<&String> = recorded.recording_missing.keys().collect();
    assert_eq!(missing, ["pb", "pc", "pd"]);
    let why = &recorded.recording_missing["pb"];
    assert!(why.contains("taken") && why.contains(".pb.rec"), "{why}");
    assert_eq!(fs::read(dir.join("taken")).unwrap(), b"old");
}

/// Lets [`stalled`] go on.
static GATE: AtomicBool = AtomicBool::new(false);

/// How long the rename of [`stalled`] takes at most.
const STALL: Duration = Duration::from_secs(20);

/// A rename stuck on a stalled disk: waits for [`GATE`], at most [`STALL`].
fn stalled(dir: &Path, hidden: &str, to: &str) -> io::Result<Option<u64>> {
    let t0 = Instant::now();
    while !GATE.load(Ordering::SeqCst) && t0.elapsed() < STALL {
        thread::sleep(Duration::from_millis(10));
    }
    store::give_name(dir, hidden, to)
}

/// The limit is one for all files; each gets its name when the disk goes on.
#[test]
fn a_stalled_rename_does_not_hold_the_stop() {
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path();
    let all = [recording("pa", "a"), recording("pb", "b")];
    for r in &all {
        fs::write(dir.join(&r.hidden), b"abc").unwrap();
    }
    let mut recorded = Recorded::default();
    let limit = Duration::from_millis(300);
    let t0 = Instant::now();
    settle(stalled, dir, &all, &mut recorded, t0 + limit);
    // far below what the stall lasts
    let took = t0.elapsed();
    assert!(took >= limit && took < STALL / 2, "{took:?}");
    assert_eq!(recorded.recording, []);
    // both names, for the rename goes on; what was left of the limit is not known here
    for r in &all {
        let why = &recorded.recording_missing[&r.port];
        let named = format!("{} did not get its name {} in time", r.hidden, r.to);
        assert!(why.contains(&named), "{why}");
    }
    GATE.store(true, Ordering::SeqCst);
    let t0 = Instant::now();
    while !(dir.join("a").exists() && dir.join("b").exists()) {
        assert!(t0.elapsed() < Duration::from_secs(10), "not named");
        thread::sleep(Duration::from_millis(10));
    }
}
