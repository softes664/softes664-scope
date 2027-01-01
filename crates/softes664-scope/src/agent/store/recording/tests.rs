// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
use std::collections::HashSet;

use super::super::{free_name, list_files};
use super::*;

/// The names in `dir`, hidden ones too, sorted.
fn names(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

#[test]
fn a_hidden_name_gives_its_capture_back() {
    let hidden = hidden_name("s-es", Network::A);
    assert_eq!(hidden, ".s-es-A.rec");
    let failed = failed_name(&hidden);
    assert_eq!(failed.as_deref(), Some("s-es-A.pcapng.failed"));
}

/// Each name of a recorder's file, of either network, and a note take the name for a capture of any port.
#[test]
fn a_name_with_a_recorders_file_or_a_note_is_taken() {
    for name in [
        ".s-es-A.rec",
        ".s-es-B.rec",
        "s-es-A.pcapng",
        "s-es-B.pcapng",
        "s-es-A.pcapng.failed",
        "s-es-B.pcapng.failed",
        "s-es.capture.json",
    ] {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join(name), b"").unwrap();
        let next = free_name(dir.path(), "s-es", &HashSet::new());
        assert_eq!(next.as_deref(), Ok("s-es-2"), "{name}");
    }
}

#[test]
fn a_file_gets_its_name_and_an_empty_one_goes() {
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path();
    fs::write(dir.join(".s-es-A.rec"), b"abc").unwrap();
    fs::write(dir.join(".s-es-B.rec"), b"").unwrap();
    let named = give_name(dir, ".s-es-A.rec", "s-es-A.pcapng").unwrap();
    assert_eq!(named, Some(3));
    let named = give_name(dir, ".s-es-B.rec", "s-es-B.pcapng").unwrap();
    assert_eq!(named, None);
    assert_eq!(names(dir), ["s-es-A.pcapng"]);
}

#[test]
fn a_name_that_is_taken_is_not_replaced() {
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path();
    fs::write(dir.join(".s-es-A.rec"), b"new").unwrap();
    fs::write(dir.join("s-es-A.pcapng"), b"old").unwrap();
    let err = give_name(dir, ".s-es-A.rec", "s-es-A.pcapng").unwrap_err();
    assert_eq!(err.kind(), io::ErrorKind::AlreadyExists);
    assert_eq!(fs::read(dir.join("s-es-A.pcapng")).unwrap(), b"old");
    assert_eq!(fs::read(dir.join(".s-es-A.rec")).unwrap(), b"new");
}

/// A note that is there stays, and nothing hidden is left of the one that was not written.
#[test]
fn a_note_is_written_whole_or_not_at_all() {
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path();
    let mut note = Note {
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
    };
    write_note(dir, "s-es", &note).unwrap();
    let written = fs::read(dir.join("s-es.capture.json")).unwrap();
    assert_eq!(Note::from_json(&written).unwrap(), note);
    note.speed_mbps = 100;
    let err = write_note(dir, "s-es", &note).unwrap_err();
    assert_eq!(err.kind(), io::ErrorKind::AlreadyExists);
    assert_eq!(names(dir), ["s-es.capture.json"]);
    assert_eq!(fs::read(dir.join("s-es.capture.json")).unwrap(), written);
}

/// Writes `files` into `dir`.
fn write(dir: &Path, files: &[(&str, &[u8])]) {
    for (name, bytes) in files {
        fs::write(dir.join(name), bytes).unwrap();
    }
}

/// The names that `files` gives for `dir`.
fn listed(dir: &Path) -> Vec<String> {
    let files = list_files(dir).unwrap().into_iter();
    files.map(|f| f.name).collect()
}

/// The recordings of a killed agent are named for every port and listed. An empty one goes, one whose
/// name is taken stays hidden, at the next start too, and nothing else is touched.
#[test]
fn what_the_recorders_left_is_named() {
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path();
    let not_the_agents: [(&str, &[u8]); 4] = [
        (".-A.rec", b"x"),
        (".s es-A.rec", b"x"),
        (".s-es.rec", b"x"),
        ("s-es-A.rec", b"x"),
    ];
    let left: [(&str, &[u8]); 5] = [
        (".s-es-A.rec", b"a"),
        (".s-es-B.rec", b""),
        (".s-old-B.rec", b"b"),
        (".s-two-A.rec", b"new"),
        ("s-two-A.pcapng.failed", b"old"),
    ];
    write(dir, &[&not_the_agents[..], &left].concat());
    fs::create_dir(dir.join(".s-dir-A.rec")).unwrap();
    for _ in 0..2 {
        take_over(dir);
        assert_eq!(
            names(dir),
            [
                ".-A.rec",
                ".s es-A.rec",
                ".s-dir-A.rec",
                ".s-es.rec",
                ".s-two-A.rec",
                "s-es-A.pcapng.failed",
                "s-es-A.rec",
                "s-old-B.pcapng.failed",
                "s-two-A.pcapng.failed",
            ]
        );
    }
    let read = |name: &str| fs::read(dir.join(name)).unwrap();
    assert_eq!(read("s-es-A.pcapng.failed"), b"a");
    assert_eq!(read("s-two-A.pcapng.failed"), b"old");
    assert_eq!(read(".s-two-A.rec"), b"new");
    let failed = ["s-es-A", "s-old-B", "s-two-A"].map(|name| format!("{name}.pcapng.failed"));
    assert_eq!(listed(dir), failed);

    let missing = dir.join("missing");
    take_over(&missing);
    assert!(!missing.exists());
}

/// A note that its agent had not finished goes, one that has its name stays.
#[test]
fn an_unfinished_note_is_removed() {
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path();
    let others = [
        "..capture.json.new",
        ".notes.new",
        "s-es.capture.json",
        "s-es.capture.json.new",
    ];
    write(dir, &others.map(|name| (name, &b"{"[..])));
    write(dir, &[(".s-es.capture.json.new", b"{")]);
    take_over(dir);
    assert_eq!(names(dir), others);
}

/// The folder of an agent 0.2.0, which wrote a file for the viewer and pcaps too, killed in its second
/// capture: only the recording it left hidden gets a name; the rest is neither listed nor touched.
#[test]
fn the_files_of_an_older_agent_stay_as_they_are() {
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path();
    let old: [(&str, &[u8]); 6] = [
        ("s-es-2-A.pcap", b"cut pcap"),
        ("s-es-2.scope.pcapng", b"cut"),
        ("s-es-3.scope.pcapng.failed", b"set aside"),
        ("s-es-A.pcap", b"pcap"),
        ("s-es-B.pcap", b""),
        ("s-es.scope.pcapng", b"whole"),
    ];
    write(dir, &old);
    write(dir, &[(".s-es-2-A.rec", b"a")]);
    take_over(dir);
    let named = "s-es-2-A.pcapng.failed";
    assert_eq!(listed(dir), [named]);
    for (name, bytes) in old {
        assert_eq!(fs::read(dir.join(name)).unwrap(), bytes, "{name}");
    }
    assert_eq!(names(dir).len(), old.len() + 1);
}
