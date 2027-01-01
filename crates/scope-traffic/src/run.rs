// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! One run: the files read, the traffic made in memory, then its files written, all or none.

use std::fs::{self, File};
use std::io::Write;
use std::path::Path;

use scope_core::frame::Net;
use scope_core::table::{NETWORK_A, NETWORK_B};
use scope_decode::rules::rules;
use scope_decode::table::{Table, decode_first};
use scope_file::scenario::{Changes, generate};
use scope_file::traffic::{self, Frame, Traffic, hex, sha256};

use crate::{Args, words};

/// The program and its version, as every traffic file names them.
const TOOL: &str = concat!("scope-traffic ", env!("CARGO_PKG_VERSION"));

/// Makes the files that `args` asks for and writes to `out` a line for each file read and made, with
/// its SHA-256.
///
/// # Errors
/// The cause of the refusal, one line. No file of this run is left then.
pub fn run(args: &Args, out: &mut impl Write) -> Result<(), String> {
    let table_bytes = read("table", &args.table)?;
    let scenario_bytes = match &args.scenario {
        Some(path) => Some(read("scenario", path)?),
        None => None,
    };
    let table = judged(&table_bytes)?;
    let changes = scenario_bytes.as_deref().map(Changes::read).transpose();
    let changes = changes.map_err(|e| format!("scenario: {e}"))?;
    let traffic = generate(&table, args.periods, changes.as_ref()).map_err(|e| {
        let file = e.change.map_or("table", |_| "scenario");
        format!("{file}: {e}")
    })?;

    let table_sha256 = sha256(&table_bytes);
    let scenario_sha256 = scenario_bytes.as_deref().map(sha256);
    let mut report = vec![
        format!("tool {TOOL}\n"),
        format!("table {} {}\n", hex(&table_sha256), args.table),
        match (&scenario_sha256, &args.scenario) {
            (Some(sum), Some(path)) => format!("scenario {} {path}\n", hex(sum)),
            _ => "scenario none\n".to_owned(),
        },
    ];

    let mut files = Vec::new();
    let mut planned = traffic.planned;
    for (net, bit) in [(Net::A, NETWORK_A), (Net::B, NETWORK_B)] {
        let path = format!("{}-{}.traffic.pcapng", args.out, net.name());
        if !table.vls.iter().any(|v| v.transmits_on(bit)) {
            // a file of another run there would pass for one of this run
            if Path::new(&path).symlink_metadata().is_ok() {
                return Err(format!("{path}: exists already"));
            }
            continue;
        }
        let of_net = planned.extract_if(.., |p| p.net == net);
        let file = Traffic {
            net,
            speed_mbps: table.speed_mbps,
            periods: args.periods.into(),
            tool: TOOL.to_owned(),
            table_sha256,
            scenario_sha256,
            frames: of_net.map(Frame::planned).collect::<Result<_, _>>()?,
        };
        let bytes = traffic::write(&file).map_err(|e| format!("network {}: {e}", net.name()))?;
        files.push((format!("traffic-{}", net.name()), path, bytes));
    }
    let list = format!("{}.changes.txt", args.out);
    files.push(("changes".to_owned(), list, traffic.list.into_bytes()));
    for (role, path, bytes) in &files {
        report.push(format!("{role} {} {path}\n", hex(&sha256(bytes))));
    }

    let mut made = Made(Vec::new());
    for (_, path, bytes) in &files {
        if let Err(cause) = made.write(path, bytes) {
            return Err(made.undo(cause));
        }
    }
    let told = out.write_all(report.concat().as_bytes());
    let told = told.and_then(|()| out.flush());
    told.map_err(|e| made.undo(format!("standard output: {e}")))
}

/// The bytes of the file `path`, which is the `role` of the run.
fn read(role: &str, path: &str) -> Result<Vec<u8>, String> {
    fs::read(path).map_err(|e| format!("{role} {path}: {e}"))
}

/// The table that `bytes` hold, which keeps every rule of its format and sends something.
fn judged(bytes: &[u8]) -> Result<Table, String> {
    let decoded = decode_first(bytes).map_err(words::unreadable)?;
    if let Some(defect) = decoded.diagnostics.first() {
        return Err(words::defect(defect));
    }
    let table = decoded.table;
    if let Some(broken) = rules(&table).first() {
        return Err(words::broken_rule(broken));
    }
    if !table
        .vls
        .iter()
        .any(|v| v.transmits_on(NETWORK_A | NETWORK_B))
    {
        return Err("table: no transmit VL".into());
    }
    Ok(table)
}

/// The paths of the files that this run has made.
struct Made<'a>(Vec<&'a str>);

impl<'a> Made<'a> {
    /// Makes the file `path`, which must not exist, with `bytes`.
    fn write(&mut self, path: &'a str, bytes: &[u8]) -> Result<(), String> {
        let mut file = File::create_new(path).map_err(|e| match e.kind() {
            std::io::ErrorKind::AlreadyExists => format!("{path}: exists already"),
            _ => format!("{path}: {e}"),
        })?;
        self.0.push(path);
        file.write_all(bytes).map_err(|e| format!("{path}: {e}"))
    }

    /// Removes the files; gives `cause`, with those that could not be removed.
    fn undo(&self, mut cause: String) -> String {
        for path in &self.0 {
            if let Err(e) = fs::remove_file(path) {
                cause = format!("{cause}; {path} is left: {e}");
            }
        }
        cause
    }
}

#[cfg(test)]
mod tests;
