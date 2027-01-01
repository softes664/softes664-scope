// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! `scope-traffic`: makes the traffic files of a configuration table, one for each network it sends
//! on, with the changes of a scenario, and the list of these changes.
//!
//! Exit status: 0 the files are made, 1 a refusal with one line on stderr, 2 wrong arguments.

use std::io::{self, Write as _};
use std::path::is_separator;
use std::process::ExitCode;

use clap::Parser;

mod run;
mod words;

/// The command line. Every path is text of one line: it ends a line of the output.
#[derive(Debug, Parser)]
#[command(
    name = "scope-traffic",
    version,
    about = "Generates the traffic files of a configuration table and a scenario"
)]
struct Args {
    /// The configuration table of the sender, format version 6
    #[arg(long, value_name = "FILE", value_parser = one_line)]
    table: String,
    /// The scenario file; without it the traffic has no change
    #[arg(long, value_name = "FILE", value_parser = one_line)]
    scenario: Option<String>,
    /// Schedule periods of 128 ms, from 1
    #[arg(long, value_name = "N", value_parser = clap::value_parser!(u32).range(1..))]
    periods: u32,
    /// Folder, which has to exist, and first part of the names of the files
    #[arg(long, value_name = "DIR/NAME", value_parser = out_name)]
    out: String,
}

/// Takes a path without a control character.
fn one_line(path: &str) -> Result<String, String> {
    if path.contains(char::is_control) {
        return Err("a control character in the path".into());
    }
    Ok(path.to_owned())
}

/// Takes a path that ends with a name.
fn out_name(path: &str) -> Result<String, String> {
    if path.is_empty() || path.ends_with(is_separator) {
        return Err("no NAME at the end".into());
    }
    one_line(path)
}

fn main() -> ExitCode {
    let args = Args::parse();
    match run::run(&args, &mut io::stdout().lock()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(cause) => {
            // stderr may be closed; the exit status tells the refusal then
            let _ = writeln!(io::stderr(), "scope-traffic: {cause}");
            ExitCode::FAILURE
        }
    }
}
