// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The old trio: `<case>.pcap`, `<case>.table.bin` and `<case>.console.log` side by side.
//!
//! The capture may also be a pcapng of another program (as Wireshark saves it), each interface a
//! channel; one of our capture files is refused.
//!
//! A board run's folder has a second layout, where the name carries the table file's `.bin`:
//! `<case>.bin.pcap`, `tables/<case>.bin` and `<case>.bin.log`. [`find_table`] and
//! [`find_console`] try the trio name first, then the run folder name (only for a `.bin` stem);
//! `<case>.bin.tcpdump.log` is never the console log.
//!
//! Without the table: channels only, no slots, a `NoTable` warning; a table that cannot be read
//! (bad magic or version, cut, an entry outside the period): the same, with a `TableUnusable`
//! warning naming the table file; without the console log: Lb and `late_max` unknown, a
//! `NoConsole` warning; Lb source console. The capture gives no count of lost frames:
//! always a `DropsUnknown` warning. The network of each interface comes from the source MAC of
//! its first frame that names one.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use scope_core::console;
use scope_core::model::{Meta, RawChannel, Warning, WarningKind};

use crate::open::{OpenError, OpenErrorKind, Source, drops_warnings, parse_table, set_networks};
use crate::pcap;
use crate::pcapng;

/// The case name of a trio's capture (`tx_100` of `data/tx_100.pcap` and of
/// `run/tx_100.bin.pcap`): the stem without one trailing `.bin`.
#[must_use]
pub fn case(capture: &Path) -> String {
    let stem = stem(capture);
    bin_case(&stem).map_or_else(|| stem.clone(), str::to_owned)
}

/// The file stem of the capture (`tx_100.bin` of `tx_100.bin.pcap`).
fn stem(capture: &Path) -> String {
    capture
        .file_stem()
        .map_or_default(|s| s.to_string_lossy().into_owned())
}

/// The stem without its trailing `.bin`, when it has one and something before it.
fn bin_case(stem: &str) -> Option<&str> {
    stem.strip_suffix(".bin").filter(|c| !c.is_empty())
}

/// `<case>.<ext>` next to the capture.
fn sibling(capture: &Path, ext: &str) -> PathBuf {
    capture.with_file_name(format!("{}.{ext}", case(capture)))
}

/// `<case>.table.bin` next to the capture.
#[must_use]
pub fn table_path(capture: &Path) -> PathBuf {
    sibling(capture, "table.bin")
}

/// `<case>.console.log` next to the capture.
#[must_use]
pub fn console_path(capture: &Path) -> PathBuf {
    sibling(capture, "console.log")
}

/// `<case>.scope.pcapng` next to the capture (default output of `pack`).
#[must_use]
pub fn packed_path(capture: &Path) -> PathBuf {
    sibling(capture, "scope.pcapng")
}

/// Whether `p` may exist: an error other than "absent" (no permission) counts as yes, so that
/// reading it reports the error naming the file.
fn may_exist(p: &Path) -> bool {
    p.try_exists().unwrap_or(true)
}

/// The first of `old` and the run folder's name that exists, else `old`.
fn first_existing(old: PathBuf, run: Option<PathBuf>) -> PathBuf {
    if may_exist(&old) {
        return old;
    }
    run.filter(|p| may_exist(p)).unwrap_or(old)
}

/// The table of the capture: [`table_path`] if it exists, else `tables/<stem>` (for a `.bin`
/// stem, e.g. `tables/tx_100.bin`) if that exists, else [`table_path`].
#[must_use]
pub fn find_table(capture: &Path) -> PathBuf {
    let stem = stem(capture);
    let run = bin_case(&stem)
        .is_some()
        .then(|| capture.with_file_name("tables").join(&stem));
    first_existing(table_path(capture), run)
}

/// The console log of the capture: [`console_path`] if it exists, else `<stem>.log` (for a `.bin`
/// stem, e.g. `tx_100.bin.log`) if that exists, else [`console_path`].
#[must_use]
pub fn find_console(capture: &Path) -> PathBuf {
    let stem = stem(capture);
    let run = bin_case(&stem)
        .is_some()
        .then(|| capture.with_file_name(format!("{stem}.log")));
    first_existing(console_path(capture), run)
}

/// Reads a file; `Ok(None)` when it is an absent default sibling (`optional`).
fn read_file(path: &Path, optional: bool) -> Result<Option<Vec<u8>>, OpenError> {
    match fs::read(path) {
        Ok(d) => Ok(Some(d)),
        Err(e) if optional && e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(OpenError::of(path, OpenErrorKind::Io)(err)),
    }
}

/// The channels of the capture `file`, a classic pcap or a pcapng of another program, and the
/// warnings of reading it. The networks are not set.
///
/// # Errors
/// [`OpenError`] when the file cannot be read or is one of our capture files.
fn read_channels(file: &Path) -> Result<(Vec<RawChannel>, Vec<Warning>), OpenError> {
    let data = read_file(file, false)?.unwrap_or_default();
    if !pcapng::starts_pcapng(&data) {
        let cap = pcap::read(&data).map_err(OpenError::of(file, OpenErrorKind::Pcap))?;
        return Ok((vec![cap.channel], cap.warnings));
    }
    let cap = pcapng::read(&data).map_err(OpenError::of(file, OpenErrorKind::Pcapng))?;
    if cap.ours {
        return Err(OpenError {
            file: file.to_owned(),
            kind: OpenErrorKind::CaptureFile,
        });
    }
    Ok((cap.channels, cap.warnings))
}

/// Reads a trio, its `capture` a classic pcap or a pcapng of another program. `table`/`log`
/// `None` take [`find_table`] and [`find_console`], which may be absent (`NoTable`, `NoConsole`); a
/// path given must exist.
///
/// # Errors
/// [`OpenError`] naming the capture, table or console file that cannot be read, or the capture
/// when it is one of our capture files.
pub fn read(capture: &Path, table: Option<&Path>, log: Option<&Path>) -> Result<Source, OpenError> {
    let (mut channels, capture_warnings) = read_channels(capture)?;

    let mut warnings = Vec::new();
    let table_file = table.map_or_else(|| find_table(capture), Path::to_owned);
    let table_bytes = read_file(&table_file, table.is_none())?;
    let parsed = parse_table(table_bytes.as_deref(), &mut warnings);

    let log_file = log.map_or_else(|| find_console(capture), Path::to_owned);
    let log_bytes = read_file(&log_file, log.is_none())?;
    let mut meta = if let Some(b) = &log_bytes {
        let c = console::parse(&String::from_utf8_lossy(b));
        warnings.extend(Warning::console(&c));
        Meta::from_console(&c)
    } else {
        warnings.push(Warning::run(WarningKind::NoConsole));
        Meta::default()
    };
    meta.start_utc_ns = channels.iter().flat_map(|c| &c.stamps).copied().min();
    meta.from_trio = true;
    warnings.extend(capture_warnings);
    warnings.extend(drops_warnings(None));

    set_networks(&mut channels, parsed.as_ref());
    Ok(Source {
        meta,
        table_file: table_bytes.is_some().then_some(table_file),
        console_file: log_bytes.is_some().then_some(log_file),
        table_bytes,
        table: parsed,
        channels,
        warnings,
        stats: None,
    })
}
