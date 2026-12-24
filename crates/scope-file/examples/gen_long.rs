// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! Writes a synthetic long run (`tx_100`'s schedule on A and B) for a manual check of the viewer:
//!
//! `cargo run --release -p scope-file --example gen_long -- OUT.scope.pcapng [MINUTES]`
//! (MINUTES default 10, about 525,000 frames).

use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Instant;

fn main() -> ExitCode {
    let mut args = std::env::args_os().skip(1);
    let Some(out) = args.next().map(PathBuf::from) else {
        eprintln!("usage: gen_long OUT.scope.pcapng [MINUTES]");
        return ExitCode::from(2);
    };
    let minutes = match args.next().map(|m| m.to_string_lossy().parse::<u32>()) {
        None => 10,
        Some(Ok(m)) if m > 0 => m,
        Some(_) => {
            eprintln!("MINUTES must be a whole number above 0");
            return ExitCode::from(2);
        }
    };
    let t = Instant::now();
    match scope_file::synth::write_long(&out, minutes) {
        Ok(n) => {
            println!(
                "{}: {minutes} min, {n} frames, written in {:.2} s",
                out.display(),
                t.elapsed().as_secs_f64()
            );
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("{}: {e}", out.display());
            ExitCode::FAILURE
        }
    }
}
