// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
use std::collections::HashSet;

use super::super::create_capture;
use super::*;

const FILE: &str = "s-es.scope.pcapng";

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
fn the_names_of_a_recorders_file() {
    assert_eq!(hidden_name(FILE, Network::A), ".s-es-A.rec");
    assert_eq!(final_name(FILE, Network::A, true), "s-es-A.pcapng");
    assert_eq!(final_name(FILE, Network::B, false), "s-es-B.pcapng.failed");
}

/// Each name of a recorder's file, of either network, takes the stem for a capture of any port.
#[test]
fn a_stem_with_a_recorders_file_is_taken() {
    for name in [
        ".s-es-A.rec",
        ".s-es-B.rec",
        "s-es-A.pcapng",
        "s-es-B.pcapng",
        "s-es-A.pcapng.failed",
        "s-es-B.pcapng.failed",
    ] {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join(name), b"").unwrap();
        let next = create_capture(dir.path(), "s", "es", &HashSet::new(), &[]).unwrap();
        assert_eq!(next.name, "s-es-2.scope.pcapng", "{name}");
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
