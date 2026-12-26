// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The `softes664-capture-agent` binary run by the tests, under a deadline.

use std::ffi::OsString;
use std::io::Read;
use std::process::Stdio;
use std::thread;
use std::time::{Duration, Instant};

/// How long one run of the binary may take before it is killed.
pub const DEADLINE: Duration = Duration::from_secs(10);

/// What one run of the binary gave.
#[derive(Debug)]
pub struct Run {
    pub status: Option<i32>,
    pub stdout: String,
    pub stderr: String,
}

/// The binary while it runs; killed and reaped when a test drops it before its end.
pub struct Started(std::process::Child);

impl Drop for Started {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

impl Started {
    /// Starts the binary with `args` and its standard error at `stderr`.
    #[expect(
        clippy::disallowed_types,
        reason = "the tests run the binary under a deadline"
    )]
    pub fn new(args: &[OsString], stderr: Stdio) -> Started {
        let binary = env!("CARGO_BIN_EXE_softes664-capture-agent");
        let child = std::process::Command::new(binary)
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(stderr)
            .spawn();
        Started(child.expect("start the recorder"))
    }

    /// The number of its process.
    pub fn process(&self) -> u32 {
        self.0.id()
    }

    /// Waits for its end, at most [`DEADLINE`]. What it prints is a line or two, which the pipes
    /// hold until then; standard error is empty here when it went elsewhere.
    pub fn end(mut self) -> Run {
        let start = Instant::now();
        let status = loop {
            match self.0.try_wait() {
                Ok(Some(status)) => break status.code(),
                Ok(None) if start.elapsed() < DEADLINE => thread::sleep(Duration::from_millis(5)),
                waited => panic!(
                    "the recorder, process {}: {waited:?} after {:?}",
                    self.process(),
                    start.elapsed()
                ),
            }
        };
        let mut run = Run {
            status,
            stdout: String::new(),
            stderr: String::new(),
        };
        let mut stdout = self.0.stdout.take().expect("stdout is piped");
        stdout.read_to_string(&mut run.stdout).expect("read stdout");
        if let Some(mut stderr) = self.0.stderr.take() {
            stderr.read_to_string(&mut run.stderr).expect("read stderr");
        }
        run
    }
}

/// Runs the binary with `args`.
pub fn run(args: &[OsString]) -> Run {
    Started::new(args, Stdio::piped()).end()
}
