// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! `softes664-capture-agent`: records the frames received on one network interface into one pcapng
//! file for the capture analyzer. This file reads the arguments, prints the one line of a refusal
//! or an abort on standard error and gives the exit status; the crate's library does the rest.
//!
//! Exit status: 0 after a recording ended by the stop request, 1 after an abort, 2 after a refusal
//! (`softes664_capture_agent::ends`). Nothing goes to standard output.
//!
//! (TOR-CAPAG-001 to 005 at the edge of the program.)

#![forbid(unsafe_code)]
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::unreachable,
    clippy::todo,
    clippy::unimplemented,
    clippy::arithmetic_side_effects,
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss
)]

use std::io::Write;
use std::process::ExitCode;

use softes664_capture_agent::ends::{End, Refusal};
use softes664_capture_agent::request::{self, Request};

#[cfg(target_os = "linux")]
use softes664_capture_agent::{
    output::OutputFile,
    record,
    sys::{Linux, StopRequest},
};

/// Runs the program and reports its end.
///
/// Implements: TOR-CAPAG-003, TOR-CAPAG-004, TOR-CAPAG-005
fn main() -> ExitCode {
    let end = run();
    if let Some(line) = end.line() {
        // The exit status alone still tells the end when standard error cannot be written.
        let _ = std::io::stderr().write_all(format!("{line}\n").as_bytes());
    }
    ExitCode::from(end.status())
}

/// One run of the program with its arguments. The stop request is watched for before anything else,
/// so that one found during the set-up refuses with its line.
///
/// Implements: TOR-CAPAG-001, TOR-CAPAG-002, TOR-CAPAG-003
fn run() -> End {
    #[cfg(target_os = "linux")]
    let stop = StopRequest::watch();
    let request = match request::parse(std::env::args_os().skip(1)) {
        Ok(request) => request,
        Err(error) => return End::Refused(Refusal::Request(error)),
    };
    #[cfg(target_os = "linux")]
    let end = stop
        .and_then(|stop| Linux::new(&request.interface, stop))
        .map_or_else(
            |error| End::Refused(Refusal::SetUp(error)),
            |mut system| record_with(&request, &mut system),
        );
    #[cfg(not(target_os = "linux"))]
    let end = refuse(&request);
    end
}

/// Records on this Linux.
///
/// Implements: TOR-CAPAG-001
#[cfg(target_os = "linux")]
fn record_with(request: &Request, system: &mut Linux) -> End {
    record::run(request, system, &mut OutputFile::new(&request.output))
}

/// The refusal of a system that has no recorder; what is wrong with the configuration file is said
/// here too.
///
/// Implements: TOR-CAPAG-001
#[cfg(not(target_os = "linux"))]
fn refuse(request: &Request) -> End {
    match softes664_capture_agent::config::Config::read(&request.config) {
        Ok(_) => End::Refused(Refusal::NoRecorder),
        Err(refusal) => End::Refused(refusal),
    }
}
