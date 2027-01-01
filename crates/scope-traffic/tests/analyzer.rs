// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The traffic without a scenario is that of a right End System: the analyzer passes the recordings of it.
//! And it takes no traffic file for a recording.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Output;
use std::time::Duration;

use assert_cmd::Command;
use scope_core::frame::Net;
use scope_file::scenario::Planned;
use scope_file::synth::{self, Message};
use scope_file::traffic;

#[path = "../../scope-file/tests/common/recording.rs"]
mod recording;
#[path = "../../scope-file/tests/common/table.rs"]
mod table;

use recording::Recorded;
use table::{mixed, mixed_with_receive_vls, row};

/// The variable that names the program of the analyzer.
const PROGRAM: &str = "SCOPE_REAL_ANALYZER";
/// The longest that one run of a program may take.
const LIMIT: Duration = Duration::from_secs(60);

/// The output of the analyzer with `args` in the folder `dir`, and its exit status.
fn judged(analyzer: &Path, dir: &Path, args: &[&str]) -> (String, Option<i32>) {
    let mut c = Command::new(analyzer);
    let output = c.current_dir(dir).timeout(LIMIT).args(args).output();
    let Output { status, stdout, .. } = output.unwrap();
    (String::from_utf8(stdout).unwrap(), status.code())
}

/// The frames of the traffic file of `net` in `dir`, which has `periods`, as a network carries them.
fn sent(dir: &Path, net: Net, periods: u32) -> Vec<Planned> {
    let path = dir.join(format!("x-{}.traffic.pcapng", net.name()));
    let traffic = traffic::read(&fs::read(path).unwrap()).unwrap();
    assert_eq!((traffic.net, traffic.periods), (net, periods.into()));
    let frames = traffic.frames.into_iter().map(|f| Planned {
        net,
        t_ns: f.t_ns.try_into().unwrap(),
        bytes: f.bytes,
        bad_fcs: f.bad_fcs,
        // the recording is made of what the file holds alone
        vl: 0,
        message: Message {
            port: None,
            n: 1,
            at: 0,
        },
        nth: None,
        due_ns: None,
        run: 0,
    });
    frames.collect()
}

#[test]
#[ignore = "runs the analyzer that SCOPE_REAL_ANALYZER names; run by tools/verify.sh"]
fn the_analyzer_passes_the_traffic() {
    let analyzer = std::env::var_os(PROGRAM).expect("SCOPE_REAL_ANALYZER names the analyzer");
    let analyzer = PathBuf::from(analyzer).canonicalize().unwrap();
    let tables = [
        ("tx_100", synth::table_bytes(), 100, 40),
        // the least number of periods that has more frames than two of them
        ("tx_100, 3 periods", synth::table_bytes(), 100, 3),
        ("mixed", mixed().table(100), 100, 40),
        ("mixed at 10 Mb/s", mixed().table(10), 10, 40),
        (
            "mixed with receive VLs",
            mixed_with_receive_vls().table(100),
            100,
            40,
        ),
        ("a row", row(64, 7).table(100), 100, 40),
        ("a longer row", row(256, 7).table(100), 100, 40),
        ("a row at 10 Mb/s", row(64, 70).table(10), 10, 40),
    ];
    for (name, table, speed_mbps, periods) in tables {
        let dir = tempfile::tempdir().unwrap();
        let dir = dir.path();
        fs::write(dir.join("t.bin"), &table).unwrap();
        let mut c = Command::new(env!("CARGO_BIN_EXE_scope-traffic"));
        c.current_dir(dir).timeout(LIMIT);
        c.args(["--table", "t.bin", "--out", "x"]);
        c.args(["--periods", &periods.to_string()]);
        c.assert().success();

        let frames = [Net::A, Net::B].map(|net| sent(dir, net, periods)).concat();
        assert!(!frames.is_empty(), "{name}");
        let recorded = Recorded::new(frames.iter().collect(), &table, speed_mbps);
        recorded.files("x").unwrap().write(dir).unwrap();
        let passes = |args: &[&str]| {
            let (out, status) = judged(&analyzer, dir, &[&["--table", "t.bin"], args].concat());
            let verdict = out.lines().last();
            assert_eq!((verdict, status), (Some("PASS"), Some(0)), "{name}: {out}");
        };
        passes(&["--capture", "x-A.pcapng", "--net", "A"]);
        passes(&["--capture", "x-B.pcapng", "--net", "B"]);
        passes(&["--capture-a", "x-A.pcapng", "--capture-b", "x-B.pcapng"]);

        let file = ["--table", "t.bin", "--capture", "x-A.traffic.pcapng"];
        let (out, status) = judged(&analyzer, dir, &[&file[..], &["--net", "A"]].concat());
        let verdict = out.lines().last().unwrap();
        // the comment of the section header, its first option
        let cause = "ERROR capture at byte 24: ";
        assert!(verdict.starts_with(cause), "{name}: {out}");
        assert_eq!(status, Some(2), "{name}: {out}");
    }
}
