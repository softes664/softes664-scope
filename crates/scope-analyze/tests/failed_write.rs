// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! Exit 2 when the binary cannot write its output.
//!
//! Its own test binary with one test: a child that another test thread starts while the pipe
//! below is open would keep its reading end open until that child runs, and the write would not
//! fail.

#[expect(
    dead_code,
    reason = "this test takes a valid capture as the builder gives it"
)]
#[path = "common/pcapng.rs"]
mod agent_capture;
#[expect(
    dead_code,
    reason = "this test starts the binary itself and reads none of its output"
)]
mod common;

use std::ffi::OsString;
use std::fs;
use std::path::Path;
use std::process::Stdio;

use agent_capture::{AgentCapture, Order};
use common::{Scratch, binary, run_args, wait};

/// The path of a file of the repository's test data.
fn data(name: &str) -> String {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/data")
        .join(name)
        .to_str()
        .unwrap()
        .to_owned()
}

/// Standard output is a pipe whose reading end is closed before the binary starts, so its write
/// fails (the Rust runtime ignores SIGPIPE): the binary exits 2, after an input error, for a run
/// that ends `FAIL` and when an output longer than its buffer fails before its end.
#[cfg(unix)]
#[test]
fn tor_txcap_008_a_failed_write_exits_2() {
    let dir = Scratch::new("failed-write");
    let capture = dir.path().join("empty.pcapng");
    fs::write(
        &capture,
        AgentCapture::new(Order::Little, Vec::new()).bytes(),
    )
    .unwrap();
    let run = run_args(&data("tx_100.table.bin"), capture.to_str().unwrap());
    let long = ["--net".to_owned(), "a".repeat(100_000)].map(OsString::from);
    for args in [Vec::new(), run, long.to_vec()] {
        let (reader, writer) = std::io::pipe().expect("a pipe");
        drop(reader);
        let mut child = binary()
            .args(&args)
            .stdin(Stdio::null())
            .stdout(writer)
            .stderr(Stdio::null())
            .spawn()
            .expect("start scope-analyze");
        let status = wait(&mut child, &args);
        assert_eq!(status.code(), Some(2), "{status:?} {:?}", args.first());
    }
}
