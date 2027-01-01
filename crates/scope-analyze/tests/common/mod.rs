// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! Helpers of the tests that run the `scope-analyze` binary: a run under a deadline that leaves no
//! process behind, the arguments of a run, the output form and scratch folders.

use std::ffi::OsString;
use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::process::{ExitStatus, Stdio};
use std::thread;
use std::time::Duration;

/// How long one run of the binary may take before it is killed.
const DEADLINE: Duration = Duration::from_secs(10);

/// What one run of the binary gave.
#[derive(Debug, PartialEq, Eq)]
pub struct Run {
    pub status: ExitStatus,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
}

/// The binary under test, to be given its arguments, environment and folder.
#[expect(
    clippy::disallowed_types,
    reason = "the tests run the binary under a deadline"
)]
pub fn binary() -> std::process::Command {
    std::process::Command::new(env!("CARGO_BIN_EXE_scope-analyze"))
}

/// Runs `cmd` with no standard input and waits at most [`DEADLINE`] for it; its output is read
/// while it runs. A child still running then is killed and reaped, and the test fails, naming
/// `what`.
#[expect(
    clippy::disallowed_types,
    reason = "the tests run the binary under a deadline"
)]
pub fn output(cmd: &mut std::process::Command, what: &dyn std::fmt::Debug) -> Run {
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = cmd.spawn().expect("start scope-analyze");
    let stdout = read_all(child.stdout.take().expect("stdout piped"));
    let stderr = read_all(child.stderr.take().expect("stderr piped"));
    let status = wait(&mut child, what);
    Run {
        status,
        stdout: stdout.join().expect("stdout reader").expect("read stdout"),
        stderr: stderr.join().expect("stderr reader").expect("read stderr"),
    }
}

/// Reads `pipe` to its end on a thread of its own.
fn read_all(mut pipe: impl Read + Send + 'static) -> thread::JoinHandle<io::Result<Vec<u8>>> {
    thread::spawn(move || {
        let mut out = Vec::new();
        pipe.read_to_end(&mut out).map(|_| out)
    })
}

/// Waits at most [`DEADLINE`] for `child`; a child still running then, or one that cannot be
/// waited for, is killed and reaped, and the test fails, naming `what`.
#[expect(
    clippy::disallowed_types,
    clippy::disallowed_methods,
    reason = "the tests run the binary under a deadline"
)]
pub fn wait(child: &mut std::process::Child, what: &dyn std::fmt::Debug) -> ExitStatus {
    let start = std::time::Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return status,
            Ok(None) if start.elapsed() <= DEADLINE => thread::sleep(Duration::from_millis(10)),
            waited => {
                let _ = child.kill();
                let _ = child.wait();
                panic!(
                    "scope-analyze {what:?}: {waited:?} after {:?}",
                    start.elapsed()
                );
            }
        }
    }
}

/// The arguments of a run with the files at `table` and `capture`.
pub fn run_args(table: &str, capture: &str) -> Vec<OsString> {
    ["--table", table, "--capture", capture, "--net", "A"]
        .iter()
        .map(OsString::from)
        .collect()
}

/// The arguments of a comparison of the captures at `a` and `b` with the table at `table`.
pub fn compare_args(table: &str, a: &str, b: &str) -> Vec<OsString> {
    ["--table", table, "--capture-a", a, "--capture-b", b]
        .iter()
        .map(OsString::from)
        .collect()
}

/// Why `out` with exit status `status` is not of the tool's output form, or `None`: UTF-8 lines,
/// each ended with a line feed and without a carriage return; the `tool` line first; then either
/// option and input lines and one `ERROR` line (status 2), or no `ERROR` line and a last line
/// `PASS` (status 0) or `FAIL` (status 1).
pub fn form_error(out: &[u8], status: u8) -> Option<String> {
    let Ok(text) = std::str::from_utf8(out) else {
        return Some("not UTF-8".to_owned());
    };
    if !text.ends_with('\n') {
        return Some("no line end at the end".to_owned());
    }
    // `lines` below takes a carriage return for a part of the line end.
    if text.contains('\r') {
        return Some("a carriage return".to_owned());
    }
    let lines: Vec<&str> = text.lines().collect();
    if lines.first() != Some(&format!("tool {}", env!("CARGO_PKG_VERSION")).as_str()) {
        return Some("no tool line first".to_owned());
    }
    let last = lines[lines.len() - 1];
    let errors = lines.iter().filter(|l| l.starts_with("ERROR")).count();
    let expected = match last {
        "PASS" if errors == 0 => 0,
        "FAIL" if errors == 0 => 1,
        l if l.starts_with("ERROR ") && errors == 1 => {
            let middle = &lines[1..lines.len() - 1];
            if !middle
                .iter()
                .all(|l| l.starts_with("option ") || l.starts_with("input "))
            {
                return Some("other lines before ERROR".to_owned());
            }
            2
        }
        _ => return Some(format!("last line {last:?}, {errors} ERROR lines")),
    };
    (status != expected).then(|| format!("status {status} after {last:?}"))
}

/// A new, empty folder under the tests' scratch folder, named `name` and the test process's id so
/// that two runs of the tests never share it; removed when dropped.
pub struct Scratch(PathBuf);

impl Scratch {
    pub fn new(name: &str) -> Scratch {
        let dir =
            Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("{name}-{}", std::process::id()));
        if dir.exists() {
            fs::remove_dir_all(&dir).unwrap();
        }
        fs::create_dir_all(&dir).unwrap();
        Scratch(dir)
    }

    pub fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
