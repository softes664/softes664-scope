// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The program itself: its output, its files and its exit status.

use std::fs;
use std::path::Path;
use std::process::Output;
use std::time::Duration;

use assert_cmd::Command;
use scope_file::synth;
use scope_file::traffic::{hex, read, sha256};

#[path = "../../scope-file/tests/common/table.rs"]
#[expect(dead_code, reason = "tests/analyzer.rs has a use for the rest")]
mod table;

use table::mixed;

/// The names of the files of a run with `--out x` whose table sends on both networks.
const FILES: [&str; 3] = ["x-A.traffic.pcapng", "x-B.traffic.pcapng", "x.changes.txt"];

/// The example of the scenario file in `docs/traffic-generator.md`.
const EXAMPLE: &str = r#"
format = 1                                      # version of this form; another one is refused
title = "Copy on B 3 ms late, two frames lost"  # one line, may be left out
# for the table of tx_100 with every VL on both networks, 3 periods of 128 ms or more

[[change]]
kind = "shift"
net = "B"          # "A", "B" or "both"
vl = 17            # vl_id of the table, not the index of its record; 0x0011 is the same
nth = 20           # place among the frames of the VL on that network, from 0
ns = 3_000_000

[[change]]
kind = "drop"
net = "A"
vl = 17
nth = 40
count = 2          # the frames from nth on; 1 when left out; "rest": to the last frame of the VL
"#;

/// Several kinds of change for [`mixed`], 2 periods.
const SEVERAL: &str = r#"
format = 1

[[change]]
kind = "message"
net = "both"
vl = 33
nth = 0
len = 190

[[change]]
kind = "bytes"
net = "B"
vl = 33
nth = 20
at = 24
hex = "00 63"
keep_checksum = true

[[change]]
kind = "fcs_bad"
net = "A"
vl = 34
nth = 3
count = 2

[[change]]
kind = "repeat"
net = "B"
vl = 291
nth = 1
ns = 500_000

[[change]]
kind = "sn"
net = "A"
vl = 34
nth = 9
value = 255
count = 2
"#;

/// The program, to be run in the folder `dir`.
fn program(dir: &Path) -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_scope-traffic"));
    c.current_dir(dir).timeout(Duration::from_secs(60));
    c
}

/// A folder with `table` as `t.bin` and `scenario` as `s.toml`.
fn folder(table: &[u8], scenario: Option<&str>) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("t.bin"), table).unwrap();
    if let Some(text) = scenario {
        fs::write(dir.path().join("s.toml"), text).unwrap();
    }
    dir
}

/// Arguments of a run in a [`folder`].
fn arguments(periods: &str, scenario: bool) -> Vec<&str> {
    let mut args = vec!["--table", "t.bin", "--periods", periods, "--out", "x"];
    if scenario {
        args.extend(["--scenario", "s.toml"]);
    }
    args
}

/// The standard output of a run that ended well and wrote nothing to standard error.
fn printed(output: Output) -> String {
    let errors = String::from_utf8(output.stderr).unwrap();
    assert_eq!((output.status.code(), errors.as_str()), (Some(0), ""));
    String::from_utf8(output.stdout).unwrap()
}

/// The names in `dir`, sorted.
fn names(dir: &Path) -> Vec<String> {
    let names = fs::read_dir(dir).unwrap();
    let mut names: Vec<_> = names
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

#[test]
fn the_output_names_every_file_with_its_sum() {
    let cases = [
        (synth::table_bytes(), None),
        (synth::table_bytes(), Some(EXAMPLE)),
        (mixed().table(100), Some(SEVERAL)),
    ];
    for (table, scenario) in cases {
        let dir = folder(&table, scenario);
        let args = arguments("3", scenario.is_some());
        let out = printed(program(dir.path()).args(args).output().unwrap());
        let line = |role: &str, name: &str| {
            let sum = hex(&sha256(&fs::read(dir.path().join(name)).unwrap()));
            format!("{role} {sum} {name}\n")
        };
        let [a, b, changes] = FILES;
        let want = [
            "tool scope-traffic 0.1.0\n".to_owned(),
            line("table", "t.bin"),
            scenario.map_or("scenario none\n".into(), |_| line("scenario", "s.toml")),
            line("traffic-A", a),
            line("traffic-B", b),
            line("changes", changes),
        ];
        assert_eq!(out, want.concat());

        let mut all = vec!["t.bin"];
        all.extend(scenario.map(|_| "s.toml"));
        all.extend(FILES);
        all.sort_unstable();
        assert_eq!(names(dir.path()), all);
        for name in [a, b] {
            let traffic = read(&fs::read(dir.path().join(name)).unwrap()).unwrap();
            assert_eq!(traffic.tool, "scope-traffic 0.1.0");
            assert_eq!((traffic.periods, traffic.speed_mbps), (3, 100));
            assert_eq!(traffic.table_sha256, sha256(&table));
            let sum = scenario.map(|text| sha256(text.as_bytes()));
            assert_eq!(traffic.scenario_sha256, sum);
        }
    }
}

/// The list of a run of `periods` on `table` with `scenario`.
fn list(table: &[u8], scenario: &str, periods: &str) -> String {
    let dir = folder(table, Some(scenario));
    let args = arguments(periods, true);
    printed(program(dir.path()).args(args).output().unwrap());
    fs::read_to_string(dir.path().join("x.changes.txt")).unwrap()
}

#[test]
fn the_example_of_the_document_gives_its_list() {
    assert_eq!(
        list(&synth::table_bytes(), EXAMPLE, "3"),
        "1 shift net=B vl=17 sn=20 t_ns=165000000\n\
         2 drop net=A vl=17 sn=40 t_ns=322000000\n\
         2 drop net=A vl=17 sn=41 t_ns=330000000\n"
    );
}

#[test]
fn several_kinds_have_their_lines() {
    // the first message of VL 33 is LONG on sub-VL 0, which has every other frame: 0, 2 and 4
    assert_eq!(
        list(&mixed().table(100), SEVERAL, "2"),
        "1 message net=A vl=33 sn=0 t_ns=0\n\
         1 message net=A vl=33 sn=2 t_ns=16000000\n\
         1 message net=A vl=33 sn=4 t_ns=32000000\n\
         1 message net=B vl=33 sn=0 t_ns=0\n\
         1 message net=B vl=33 sn=2 t_ns=16000000\n\
         1 message net=B vl=33 sn=4 t_ns=32000000\n\
         2 bytes net=B vl=33 sn=20 t_ns=160000000\n\
         3 fcs_bad net=A vl=34 sn=3 t_ns=50000000\n\
         3 fcs_bad net=A vl=34 sn=4 t_ns=66000000\n\
         4 repeat net=B vl=291 sn=1 t_ns=36500000\n\
         5 sn net=A vl=34 sn=255 t_ns=146000000\n\
         5 sn net=A vl=34 sn=1 t_ns=162000000\n"
    );
}

#[test]
fn the_same_inputs_give_the_same_bytes_anywhere() {
    let table = mixed().table(100);
    let run = |set: [(&str, &str); 3]| {
        let dir = folder(&table, Some(SEVERAL));
        let mut c = program(dir.path());
        let out = printed(c.envs(set).args(arguments("2", true)).output().unwrap());
        let files = FILES.map(|name| fs::read(dir.path().join(name)).unwrap());
        (out, files)
    };
    let here = run([("TZ", "UTC"), ("LANG", "C"), ("LC_ALL", "C")]);
    let there = run([
        ("TZ", "Pacific/Auckland"),
        ("LANG", "de_DE.UTF-8"),
        ("LC_ALL", "de_DE.UTF-8"),
    ]);
    assert_eq!(here, there);
}

/// The output for the table of `tx_100` with every VL on both networks, 2 periods without a scenario.
const WITHOUT_SCENARIO: &str = "\
tool scope-traffic 0.1.0
table e7b008b52e3bd1ad4fd49cd5426a356677344bf46eb1650df26ec2f3606041ad t.bin
scenario none
traffic-A 74ff57aed16e21b23b9190e35c0c61060a7d972e98692a3e66d1840dad0bc24e x-A.traffic.pcapng
traffic-B ad6d4bc620e80d7b4f4ef2e1f2a68abf5041c3b7be24d375a28743b487f268e7 x-B.traffic.pcapng
changes e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855 x.changes.txt
";
/// The output for [`mixed`] with [`SEVERAL`], 2 periods.
const WITH_SCENARIO: &str = "\
tool scope-traffic 0.1.0
table 40ab5801a1619d7a207565edb450b2f5cac448de1ea4fb9bfb27715843eb3b58 t.bin
scenario fbde69282c51fac9204722965b6ed735fcd0d12da24219f29bc4337f95ed9525 s.toml
traffic-A 8b3df40f5629c90f9355894c7273a255a019f77907a658adf610fefbd76e0443 x-A.traffic.pcapng
traffic-B 00678faea8457695335f87d135681fd57cdc93d8c4805bbe9ea86aa207793241 x-B.traffic.pcapng
changes e18b9d837e780e2a09bcb1eeccaefc2123080d88a2a47d902d206222742c168d x.changes.txt
";

/// When this test fails with the same sums of table and scenario, the program makes other bytes than
/// before: they need a new version of the crate, and its sums above.
#[test]
fn the_files_of_a_version_stay() {
    let run = |table: &[u8], scenario: Option<&str>| {
        let dir = folder(table, scenario);
        let args = arguments("2", scenario.is_some());
        printed(program(dir.path()).args(args).output().unwrap())
    };
    assert_eq!(run(&synth::table_bytes(), None), WITHOUT_SCENARIO);
    assert_eq!(run(&mixed().table(100), Some(SEVERAL)), WITH_SCENARIO);
}

#[test]
fn a_refusal_is_one_line_and_status_1() {
    let mut old = mixed().table(100);
    old[5] = 5;
    let dir = folder(&old, None);
    let args = arguments("1", false);
    let output = program(dir.path()).args(args).output().unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(output.stdout, b"");
    assert_eq!(
        String::from_utf8(output.stderr).unwrap(),
        "scope-traffic: table: format version 5, expected 6\n"
    );
    assert_eq!(names(dir.path()), ["t.bin"]);
}

#[test]
fn too_many_periods_are_refused_at_once() {
    let dir = folder(&mixed().table(100), None);
    let args = arguments("4294967295", false);
    let output = program(dir.path()).args(args).output().unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(output.stdout, b"");
    // 28 frames in a period
    assert_eq!(
        String::from_utf8(output.stderr).unwrap(),
        "scope-traffic: table: 4294967295 periods are too many for its schedule, at most 76695844\n"
    );
    assert_eq!(names(dir.path()), ["t.bin"]);
}

#[test]
fn wrong_arguments_have_status_2() {
    let dir = folder(&mixed().table(100), None);
    let right = arguments("1", false);
    let with = |at: usize, value| {
        let mut args = right.clone();
        args[at] = value;
        args
    };
    let mut twice = right.clone();
    twice.extend(["--periods", "1"]);
    for args in [
        vec![],
        right[2..].to_vec(),
        right[..4].to_vec(),
        twice,
        with(3, "0"),
        with(3, "-1"),
        with(3, "4294967296"),
        with(5, ""),
        with(5, "folder/"),
        with(5, "two\nlines"),
        with(1, "two\nlines"),
    ] {
        let output = program(dir.path()).args(&args).output().unwrap();
        assert_eq!(output.status.code(), Some(2), "{args:?}");
        assert_eq!(output.stdout, b"", "{args:?}");
        assert_ne!(output.stderr, b"", "{args:?}");
        assert_eq!(names(dir.path()), ["t.bin"], "{args:?}");
    }
}

/// The file of A is small, as its frames are left out; that of B is larger than any file may be here.
#[test]
fn a_write_that_fails_for_the_second_file_leaves_none() {
    let drop = |vl| {
        format!("[[change]]\nkind = \"drop\"\nnet = \"A\"\nvl = {vl}\nnth = 0\ncount = \"rest\"\n")
    };
    let scenario = format!("format = 1\n{}{}", drop(33), drop(34));
    let dir = folder(&mixed().table(100), Some(&scenario));
    let mut c = Command::new("sh");
    c.current_dir(dir.path()).timeout(Duration::from_secs(60));
    // the limit is 8 blocks of 512 or 1024 bytes; without the signal the write itself fails
    c.args(["-c", "trap '' XFSZ; ulimit -f 8; exec \"$@\"", "sh"]);
    c.arg(env!("CARGO_BIN_EXE_scope-traffic"));
    let output = c.args(arguments("2", true)).output().unwrap();
    let errors = String::from_utf8(output.stderr).unwrap();
    assert_eq!(output.status.code(), Some(1), "{errors}");
    let begin = "scope-traffic: x-B.traffic.pcapng: ";
    assert!(errors.starts_with(begin), "{errors}");
    assert_eq!(errors.lines().count(), 1, "{errors}");
    assert_eq!(output.stdout, b"");
    assert_eq!(names(dir.path()), ["s.toml", "t.bin"]);
}
