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
    let mut finished = Finished::default();
    let until = Instant::now() + FILES_LIMIT;
    settle(store::give_name, dir, &all, &mut finished, until);
    let named = FileInfo {
        name: "a".into(),
        size: 3,
    };
    assert_eq!(finished.recordings, [named]);
    let missing: Vec<&String> = finished.missing.keys().collect();
    assert_eq!(missing, ["pb", "pc", "pd"]);
    let why = &finished.missing["pb"];
    assert!(why.contains("taken") && why.contains(".pb.rec"), "{why}");
    assert_eq!(fs::read(dir.join("taken")).unwrap(), b"old");
}

/// Lets [`stalled`] go on.
static GATE: AtomicBool = AtomicBool::new(false);

/// Lets [`stalled_note`] go on.
static NOTE_GATE: AtomicBool = AtomicBool::new(false);

/// How long a stalled disk holds up a file at most.
const STALL: Duration = Duration::from_secs(20);

/// Waits for `gate`, at most [`STALL`].
fn wait_at(gate: &AtomicBool) {
    let t0 = Instant::now();
    while !gate.load(Ordering::SeqCst) && t0.elapsed() < STALL {
        thread::sleep(Duration::from_millis(10));
    }
}

/// A rename stuck on a stalled disk, until [`GATE`] is open.
fn stalled(dir: &Path, hidden: &str, to: &str) -> io::Result<Option<u64>> {
    wait_at(&GATE);
    store::give_name(dir, hidden, to)
}

/// A note stuck on a stalled disk, until [`NOTE_GATE`] is open.
fn stalled_note(dir: &Path, capture: &str, note: &Note) -> io::Result<()> {
    wait_at(&NOTE_GATE);
    store::write_note(dir, capture, note)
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
    let mut finished = Finished::default();
    let limit = Duration::from_millis(300);
    let t0 = Instant::now();
    settle(stalled, dir, &all, &mut finished, t0 + limit);
    // far below what the stall lasts
    let took = t0.elapsed();
    assert!(took >= limit && took < STALL / 2, "{took:?}");
    assert_eq!(finished.recordings, []);
    // both names, for the rename goes on; what was left of the limit is not known here
    for r in &all {
        let why = &finished.missing[&r.port];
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

/// A note that is stuck when no time is left is not waited for, and is written once the disk goes on.
#[test]
fn a_late_note_does_not_hold_the_agent() {
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path();
    let late = Unwritten {
        dir: dir.to_owned(),
        capture: "f".into(),
        note: Box::new(Note {
            format: scope_file::capture::FORMAT,
            agent: "0".into(),
            end_system: "es".into(),
            speed_mbps: 10,
            ports: Vec::new(),
            clocks: None,
            cards_set: String::new(),
            cards_back: None,
            reached_max_mb: None,
            agent_toml_sha256: String::new(),
        }),
        within: Duration::ZERO,
    };
    let t0 = Instant::now();
    let why = late.write_with(stalled_note, None).unwrap_err();
    // far below what the stall lasts
    assert!(t0.elapsed() < STALL / 2, "{:?}", t0.elapsed());
    assert!(why.contains("f.capture.json"), "{why}");
    assert!(!dir.join("f.capture.json").exists());
    NOTE_GATE.store(true, Ordering::SeqCst);
    let t0 = Instant::now();
    while !dir.join("f.capture.json").exists() {
        assert!(t0.elapsed() < Duration::from_secs(10), "no note");
        thread::sleep(Duration::from_millis(10));
    }
}
