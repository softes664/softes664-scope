// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
use scope_core::model::Meta;
use scope_file::blocks::Stats;
use scope_file::pcapng::Writer;

use super::*;

const FILE: &str = "s-es.scope.pcapng";

/// The names in `dir`, hidden ones too, sorted.
fn names(dir: &Path) -> Vec<String> {
    let entries = fs::read_dir(dir).unwrap();
    let names = entries.map(|e| e.unwrap().file_name().into_string().unwrap());
    let mut names: Vec<String> = names.collect();
    names.sort();
    names
}

/// A capture file of the End System `es` with a frame; `ended` with its statistics.
fn capture(ended: bool) -> Vec<u8> {
    let meta = Meta {
        board: Some("es".into()),
        ..Meta::default()
    };
    let mut w = Writer::new(Vec::new(), &meta, &[None], None).unwrap();
    w.add_interface("p").unwrap();
    w.write_frame(0, 1, &[0xff; 60]).unwrap();
    if ended {
        w.finish(&Stats::default()).unwrap()
    } else {
        w.get_ref().clone()
    }
}

fn write(dir: &Path, files: &[(&str, &[u8])]) {
    for (name, bytes) in files {
        fs::write(dir.join(name), bytes).unwrap();
    }
}

/// Recorders' files are named for every port, an empty one goes, one whose name is taken stays, and
/// nothing else is touched.
#[test]
fn what_the_recorders_left_is_named() {
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path();
    write(
        dir,
        &[
            (".s-es-A.rec", b"a"),
            (".s-es-B.rec", b""),
            (".s-old-B.rec", b"b"),
            (".s-two-A.rec", b"new"),
            ("s-two-A.pcapng.failed", b"old"),
            // no names of the agent's
            (".-A.rec", b"x"),
            (".s-es.rec", b"x"),
            (".s es-A.rec", b"x"),
            ("s-es-A.rec", b"x"),
        ],
    );
    fs::create_dir(dir.join(".s-dir-A.rec")).unwrap();
    assert!(take_over(dir).is_empty());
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
    assert_eq!(fs::read(dir.join("s-two-A.pcapng.failed")).unwrap(), b"old");
    assert!(take_over(&dir.join("missing")).is_empty());
}

/// A capture that was cut anywhere, also in a block, before its first frame or before its first byte,
/// is set aside with its pcaps.
#[test]
fn a_cut_capture_is_set_aside_with_its_pcaps() {
    let (cut, ended) = (capture(false), capture(true));
    for bytes in [&cut[..], &ended[..ended.len() - 1], &cut[..70], &[]] {
        let dir = tempfile::tempdir().unwrap();
        let dir = dir.path();
        write(
            dir,
            &[
                (".s-es-A.rec", b""),
                (FILE, bytes),
                ("s-es-A.pcap", b"p"),
                ("s-es-2-A.pcap", b"of another"),
            ],
        );
        let left = take_over(dir);
        let [one] = &left[..] else {
            panic!("{}", left.len())
        };
        assert_eq!((one.file.as_str(), one.aside), (FILE, true));
        let read = bytes.len() > 70;
        assert_eq!(one.end_system.as_deref(), read.then_some("es"));
        let aside = ["s-es-A.pcap.failed", "s-es.scope.pcapng.failed"];
        assert_eq!(names(dir), ["s-es-2-A.pcap", aside[0], aside[1]]);
        assert!(aside.iter().all(|a| one.error.contains(a)), "{}", one.error);
    }
}

/// Killed between the end of the capture file and the end of its recorders' files: it is whole. And one
/// without a recorder's file may be of an older version, whatever it lacks.
#[test]
fn a_whole_capture_and_one_without_a_mark_stay() {
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path();
    let old = capture(false);
    write(
        dir,
        &[
            (".s-es-A.rec", b"a"),
            (FILE, &capture(true)),
            ("s-es-A.pcap", b"p"),
            ("s-old.scope.pcapng", &old),
            ("s-old-A.pcap", b"p"),
        ],
    );
    assert!(take_over(dir).is_empty());
    assert_eq!(
        names(dir),
        [
            "s-es-A.pcap",
            "s-es-A.pcapng.failed",
            FILE,
            "s-old-A.pcap",
            "s-old.scope.pcapng"
        ]
    );
}

/// A setting aside that was cut itself is brought to its end; one that fails leaves the mark for the
/// next start.
#[test]
fn a_set_that_is_half_aside_is_completed() {
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path();
    write(
        dir,
        &[
            (".s-es-A.rec", b"a"),
            ("s-es.scope.pcapng.failed", b"x"),
            ("s-es-A.pcap", b"p"),
        ],
    );
    assert_eq!(take_over(dir).len(), 1);
    let all = [
        "s-es-A.pcap.failed",
        "s-es-A.pcapng.failed",
        "s-es.scope.pcapng.failed",
    ];
    assert_eq!(names(dir), all);

    write(dir, &[(".s-es-A.rec", b"a"), (FILE, &capture(false))]);
    let left = take_over(dir);
    let [stuck] = &left[..] else {
        panic!("{}", left.len())
    };
    assert!(!stuck.aside, "the name is taken");
    assert_eq!(names(dir)[..1], [".s-es-A.rec"]);
    assert!(dir.join(FILE).exists());
}

/// Only the name of a pcap is taken: the capture file is aside, and the rest is withheld until a start
/// can rename it. A file that cannot be looked at is no whole one either.
#[test]
fn what_cannot_be_set_aside_is_withheld() {
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path();
    let mark = (".s-es-A.rec", &b"a"[..]);
    let cut = capture(false);
    let pcap = ("s-es-A.pcap", &b"p"[..]);
    let taken = ("s-es-A.pcap.failed", &b"old"[..]);
    write(dir, &[mark, (FILE, &cut), pcap, taken]);
    for _ in 0..2 {
        let left = take_over(dir);
        let [stuck] = &left[..] else {
            panic!("{}", left.len())
        };
        assert_eq!(
            (stuck.aside, stuck.end_system.as_deref()),
            (false, Some("es"))
        );
        let withheld =
            [FILE, "s-es-A.pcap", "s-es-B.pcap", "s-es-2-A.pcap"].map(|n| stuck.names(n));
        assert_eq!(withheld, [true, true, true, false]);
        let kept = [mark.0, pcap.0, taken.0, "s-es.scope.pcapng.failed"];
        assert_eq!(names(dir), kept);
    }
    fs::remove_file(dir.join(taken.0)).unwrap();
    assert!(take_over(dir)[0].aside);

    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path();
    write(dir, &[mark]);
    fs::create_dir(dir.join(FILE)).unwrap();
    assert!(!take_over(dir)[0].aside);
    assert_eq!(names(dir), [mark.0, FILE]);
}
