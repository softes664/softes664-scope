// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! `pack`: a capture (`.pcap` or another program's `.pcapng`), its table and its console log into
//! one `.scope.pcapng` file.

use std::io;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use scope_core::model::FactKind;
use scope_file::trio;

/// Arguments of `pack`. The table and console log default to the files found next to the
/// capture, which may be absent.
#[derive(Debug, clap::Args)]
#[command(after_help = "\
Table and console log are looked up next to the capture in two layouts:
  trio:       <case>.pcap, <case>.table.bin, <case>.console.log
  run folder: <case>.bin.pcap, tables/<case>.bin, <case>.bin.log
The trio name is tried first and wins when both exist; the run folder names are tried only for
a capture named <case>.bin.pcap.
For a .pcapng the same names are tried. Each of its interfaces becomes a channel.
A recording of `capture` is refused: `view` and `info` open it as it is.")]
pub struct Args {
    /// The capture, a pcap or pcapng file: the `.pcap` of the trio or of a run folder, or another
    /// Ethernet capture.
    #[arg(value_name = "CAPTURE")]
    pub case: PathBuf,
    /// Configuration table (default: `<case>.table.bin`, else `tables/<case>.bin`).
    #[arg(long, value_name = "F")]
    pub table: Option<PathBuf>,
    /// Console log (default: `<case>.console.log`, else `<case>.bin.log`).
    #[arg(long, value_name = "F")]
    pub log: Option<PathBuf>,
    /// End System name recorded in the file.
    #[arg(long, value_name = "NAME")]
    pub end_system: Option<String>,
    /// Output file (default: `<case>.scope.pcapng`).
    #[arg(short = 'o', value_name = "OUT")]
    pub out: Option<PathBuf>,
    /// Overwrite an existing output file.
    #[arg(long)]
    pub force: bool,
}

/// The error text of an output file that exists without `--force`.
fn exists_text(out: &Path) -> String {
    format!(
        "softes664-scope pack: {} exists; use --force to overwrite it",
        out.display()
    )
}

pub fn run(a: &Args) -> ExitCode {
    let out = a.out.clone().unwrap_or_else(|| trio::packed_path(&a.case));
    // early answer before reading the trio; the write below checks again atomically
    if out.exists() && !a.force {
        eprintln!("{}", exists_text(&out));
        return ExitCode::FAILURE;
    }
    let mut src = match trio::read(&a.case, a.table.as_deref(), a.log.as_deref()) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("softes664-scope pack: {e}");
            return ExitCode::FAILURE;
        }
    };
    if let Some(name) = &a.end_system {
        src.meta.board = Some(name.clone());
    }
    for fact in &src.facts {
        let text = match (fact.kind, &src.table_file) {
            (FactKind::TableUnusable(_), Some(f)) => {
                format!("{} ({}; packed as it is)", fact.text(), f.display())
            }
            _ => fact.text(),
        };
        eprintln!("softes664-scope pack: warning: {text}");
    }
    match src.write(&out, a.force) {
        Ok(()) => {}
        // created meanwhile by someone else: kept
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists && !a.force => {
            eprintln!("{}", exists_text(&out));
            return ExitCode::FAILURE;
        }
        Err(e) => {
            eprintln!("softes664-scope pack: {}: {e}", out.display());
            return ExitCode::FAILURE;
        }
    }
    // the files found, as either layout may have given them
    if let Some(t) = &src.table_file {
        println!("table: {}", t.display());
    }
    if let Some(l) = &src.console_file {
        println!("console log: {}", l.display());
    }
    let frames: usize = src.channels.iter().map(|c| c.stamps.len()).sum();
    println!("wrote {}: {frames} frames", out.display());
    ExitCode::SUCCESS
}
