// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! `scope-analyze`: the capture analyzer's command line (TOR-TXCAP-001, 008). Its arguments are
//! those of one run (`scope_analyze::run`), whose report goes to standard output.
//!
//! Exit status: 0 after `PASS`, 1 after `FAIL`, 2 after an input error and when a write to
//! standard output fails. Nothing goes to standard error. A standard output closed before the
//! start is no failed write: the Rust runtime opens it on `/dev/null`.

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

use std::ffi::OsString;
use std::io::{self, BufWriter, Write};
use std::path::Path;
use std::process::ExitCode;

/// The bytes of the output written at once: many lines, so that a long output takes few writes.
const OUTPUT_BUFFER_BYTES: usize = 64 * 1024;

/// Implements: TOR-TXCAP-008
fn main() -> ExitCode {
    let args: Vec<OsString> = std::env::args_os().skip(1).collect();
    let report = scope_analyze::run::run(&args, read);
    let mut out = BufWriter::with_capacity(OUTPUT_BUFFER_BYTES, io::stdout().lock());
    match report.write(&mut out).and_then(|()| out.flush()) {
        Ok(()) => ExitCode::from(report.status()),
        Err(_) => ExitCode::from(2),
    }
}

/// The bytes of the regular file at `path`; anything else (a folder, a device, a pipe) is not
/// opened, as a pipe could block the run and a device never end. The path is checked and then read
/// by its name, so a path replaced between the two is outside what this guards.
fn read(path: &Path) -> io::Result<Vec<u8>> {
    if !std::fs::metadata(path)?.is_file() {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    std::fs::read(path)
}
