// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! Opening a run: a pcapng (our `.scope.pcapng` or another program's) or the `.pcap` of an old
//! trio, told apart by the file's first four bytes (a pcapng section header, else a classic pcap).

use std::fmt;
use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};

use scope_core::frame;
use scope_core::model::{
    ClockOffset, IfaceStats, LbSource, MAX_CLOCK_ERROR_NS, Meta, Net, RawChannel, Run, RunStats,
    Warning, WarningKind,
};
use scope_core::table::{self, Table};

use crate::blocks::{ClockOffsets, Stats};
use crate::pcap::PcapError;
use crate::pcapng::{self, PcapngError, Writer};
use crate::trio;

/// Why a run cannot be opened, and the file it is about.
#[derive(Debug)]
pub struct OpenError {
    /// The file the error is about.
    pub file: PathBuf,
    /// What went wrong.
    pub kind: OpenErrorKind,
}

/// What went wrong with [`OpenError::file`].
#[derive(Debug)]
pub enum OpenErrorKind {
    /// The file cannot be read.
    Io(io::Error),
    /// The classic pcap cannot be read.
    Pcap(PcapError),
    /// The pcapng file cannot be read.
    Pcapng(PcapngError),
    /// The file to pack is one of our capture files.
    CaptureFile,
}

impl fmt::Display for OpenErrorKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(e) => e.fmt(f),
            Self::Pcap(e) => e.fmt(f),
            Self::Pcapng(e) => e.fmt(f),
            Self::CaptureFile => write!(f, "is a capture file already"),
        }
    }
}

impl OpenError {
    /// A closure turning an error about `file` into an `OpenError` (for `map_err`).
    pub(crate) fn of<E>(file: &Path, kind: fn(E) -> OpenErrorKind) -> impl FnOnce(E) -> Self {
        let file = file.to_owned();
        move |e| Self {
            file,
            kind: kind(e),
        }
    }
}

impl fmt::Display for OpenError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // this kind goes on the sentence that the file's name begins
        let colon = match self.kind {
            OpenErrorKind::CaptureFile => "",
            _ => ":",
        };
        write!(f, "{}{colon} {}", self.file.display(), self.kind)
    }
}

impl std::error::Error for OpenError {}

/// Everything a run is built from, before [`Run::build`]: what `pack` writes.
#[derive(Debug, Clone, PartialEq)]
pub struct Source {
    /// Run values.
    pub meta: Meta,
    /// Raw table bytes (written to our file as they are, also when they cannot be read).
    pub table_bytes: Option<Vec<u8>>,
    /// The parsed table; `None` without one or when it cannot be read (`TableUnusable`).
    pub table: Option<Table>,
    /// The file the table bytes came from (a trio's table file, or our file).
    pub table_file: Option<PathBuf>,
    /// The console log read (a trio's); `None` without one and for our file.
    pub console_file: Option<PathBuf>,
    /// Each channel's network set (from the file, else the first parsable frame).
    pub channels: Vec<RawChannel>,
    /// File warnings (`NoTable`, `TableUnusable`, `NoConsole`, `ConsoleUnusable`,
    /// `FileTruncated`, `Drops`, `DropsUnknown`, `ClockOffsetUnusable`).
    pub warnings: Vec<Warning>,
    /// Capture statistics; `None` for a run from an old trio.
    pub stats: Option<RunStats>,
}

impl Source {
    /// Builds the run; the file warnings come first, with `CopySkewUnchecked` after them when the
    /// run lacks the port clocks and none of them says so.
    #[must_use]
    pub fn into_run(self) -> Run {
        let mut run = Run::build(self.meta, self.table, self.channels);
        let mut warnings = self.warnings;
        let said = |w: &Warning| matches!(w.kind, WarningKind::ClockOffsetUnusable { .. });
        if run.lacks_clocks() && !warnings.iter().any(said) {
            warnings.push(Warning::run(WarningKind::CopySkewUnchecked));
        }
        warnings.append(&mut run.warnings);
        run.warnings = warnings;
        run.stats = self.stats;
        run.table_file = self.table_file;
        run
    }

    /// Writes our pcapng file (`pack`): meta, table, one interface per channel, the frames
    /// merged by stamp (each channel's own order kept) and the stats.
    ///
    /// Without `overwrite` the file is created only when `path` does not exist (checked and
    /// created in one step: a file that appeared meanwhile is kept, `AlreadyExists`). With
    /// `overwrite` the file is written next to `path` under a temporary name and renamed onto
    /// it, so `path` is replaced whole or not at all. A file left half written by an error is
    /// removed.
    ///
    /// # Errors
    /// I/O errors of creating, writing or renaming the file; `AlreadyExists` without
    /// `overwrite` when `path` exists.
    pub fn write(&self, path: &Path, overwrite: bool) -> io::Result<()> {
        let target = if overwrite {
            let name = path
                .file_name()
                .map_or_else(|| "out".into(), |n| n.to_string_lossy().into_owned());
            path.with_file_name(format!(".{name}.{}.tmp", std::process::id()))
        } else {
            path.to_path_buf()
        };
        let file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&target)?;
        let done = self
            .write_to(io::BufWriter::new(file))
            .and_then(|out| out.into_inner().map_err(io::IntoInnerError::into_error))
            .and_then(|f| f.sync_all())
            .and_then(|()| {
                if overwrite {
                    fs::rename(&target, path)
                } else {
                    Ok(())
                }
            });
        if done.is_err() {
            let _ = fs::remove_file(&target);
        }
        done
    }

    /// Writes our pcapng file to `out` (see [`Source::write`]); returns `out`.
    ///
    /// # Errors
    /// I/O errors of `out`.
    pub fn write_to<W: io::Write>(&self, out: W) -> io::Result<W> {
        let nets: Vec<Option<Net>> = self.channels.iter().map(|c| c.net).collect();
        let mut w = Writer::new(out, &self.meta, &nets, self.table_bytes.as_deref())?;
        for c in &self.channels {
            w.add_interface_with_mac(&c.iface, c.mac)?;
        }
        let mut next = vec![0usize; self.channels.len()];
        loop {
            let pick = (0..self.channels.len())
                .filter(|&c| next[c] < self.channels[c].stamps.len())
                .min_by_key(|&c| self.channels[c].stamps[next[c]]);
            let Some(c) = pick else { break };
            let ch = &self.channels[c];
            let r = ch.ranges[next[c]].clone();
            let id = u32::try_from(c).map_err(|_| io::Error::other("too many interfaces"))?;
            w.write_frame(id, ch.stamps[next[c]], &ch.data[r])?;
            next[c] += 1;
        }
        let stats = Stats {
            frames: w.frames().to_vec(),
            ..Stats::default()
        };
        w.finish(&stats)
    }
}

/// Parses the table bytes: `NoTable` without them; `TableUnusable` (channels only, no slots)
/// when they cannot be read: a bad table does not stop the frames from being shown.
pub(crate) fn parse_table(bytes: Option<&[u8]>, warnings: &mut Vec<Warning>) -> Option<Table> {
    let Some(b) = bytes else {
        warnings.push(Warning::run(WarningKind::NoTable));
        return None;
    };
    table::parse(b)
        .map_err(|e| warnings.push(Warning::run(WarningKind::TableUnusable(e))))
        .ok()
}

/// Sets the network of each channel without one from the source MAC of its first frame that
/// names a network.
pub(crate) fn set_networks(channels: &mut [RawChannel], table: Option<&Table>) {
    let mac = table.map(|t| t.mac_const);
    for c in channels.iter_mut().filter(|c| c.net.is_none()) {
        c.net = c.stamps.iter().zip(&c.ranges).find_map(|(&s, r)| {
            let bytes = c.data.get(r.clone())?;
            frame::parse(bytes, s, None, mac).net
        });
    }
}

/// Capture statistics per interface of our file; without a `stats` block (interrupted
/// writer) or a tag of it, the values are unknown.
fn run_stats(channels: &[RawChannel], stats: Option<&Stats>) -> RunStats {
    let at = |v: Option<&Vec<u64>>, i: usize| v.and_then(|v| v.get(i)).copied();
    RunStats {
        ifaces: channels
            .iter()
            .enumerate()
            .map(|(i, c)| IfaceStats {
                iface: c.iface.clone(),
                net: c.net,
                frames: at(stats.map(|s| &s.frames), i),
                drops: at(stats.map(|s| &s.drops), i),
            })
            .collect(),
        stop_utc_ns: stats.and_then(|s| s.stop_utc_ns),
    }
}

/// The warnings about lost frames: a `Drops` per interface that lost some, and `DropsUnknown` where
/// the file has no count, once when it has none at all (also without statistics), else per
/// interface without one.
pub(crate) fn drops_warnings(stats: Option<&RunStats>) -> Vec<Warning> {
    let ifaces = stats.map_or(&[][..], |s| &s.ifaces);
    if ifaces.iter().all(|i| i.drops.is_none()) {
        return vec![Warning::run(WarningKind::DropsUnknown { partly: false })];
    }
    let of = |i: &IfaceStats| match i.drops {
        Some(0) => None,
        Some(n) => Some(Warning::net(WarningKind::Drops { n }, i.net)),
        None => Some(Warning::net(
            WarningKind::DropsUnknown { partly: true },
            i.net,
        )),
    };
    ifaces.iter().filter_map(of).collect()
}

/// Offset and error of a port clock read as `start` and `stop` (ns ahead of interface 0's), each
/// with `error_ns`: the mean of the two, and half their difference more error. Saturating: a
/// difference past `i64` has an error far above [`MAX_CLOCK_ERROR_NS`].
fn clock_offset(start: i64, stop: i64, error_ns: u64) -> ClockOffset {
    let half_drift = stop.abs_diff(start).div_ceil(2);
    ClockOffset {
        offset_ns: start.saturating_add(stop.saturating_sub(start) / 2),
        error_ns: i64::try_from(error_ns.saturating_add(half_drift)).unwrap_or(i64::MAX),
    }
}

/// Gives every channel its [`RawChannel::clock`] from the offsets of the `stats` block. Lists of
/// another length than the channels count as not recorded; an error above [`MAX_CLOCK_ERROR_NS`]
/// on any channel leaves all without a clock and is a `ClockOffsetUnusable` warning.
fn set_clocks(channels: &mut [RawChannel], offsets: &ClockOffsets) -> Option<Warning> {
    let ClockOffsets {
        start,
        stop,
        error_ns,
    } = offsets;
    if start.len() != channels.len() || stop.len() != channels.len() {
        return None;
    }
    let mut clocks: Vec<ClockOffset> = start
        .iter()
        .zip(stop)
        .map(|(&start, &stop)| clock_offset(start, stop, *error_ns))
        .collect();
    // interface 0 is not read against itself
    *clocks.first_mut()? = ClockOffset {
        offset_ns: 0,
        error_ns: 0,
    };
    let error_ns = clocks.iter().map(|c| c.error_ns).max()?;
    if error_ns > MAX_CLOCK_ERROR_NS {
        return Some(Warning::run(WarningKind::ClockOffsetUnusable { error_ns }));
    }
    for (channel, clock) in channels.iter_mut().zip(clocks) {
        channel.clock = Some(clock);
    }
    None
}

/// The first four bytes of a file are a pcapng section header.
fn is_pcapng(path: &Path) -> Result<bool, OpenError> {
    let mut head = [0u8; 4];
    let mut f = File::open(path).map_err(OpenError::of(path, OpenErrorKind::Io))?;
    let n = f
        .read(&mut head)
        .map_err(OpenError::of(path, OpenErrorKind::Io))?;
    Ok(pcapng::starts_pcapng(&head[..n]))
}

/// Reads a pcapng file, ours or another program's; no table is looked for beside it.
fn read_pcapng(path: &Path) -> Result<Source, OpenError> {
    let data = fs::read(path).map_err(OpenError::of(path, OpenErrorKind::Io))?;
    let cap = pcapng::read(&data).map_err(OpenError::of(path, OpenErrorKind::Pcapng))?;
    let mut warnings = Vec::new();
    let parsed = parse_table(cap.table.as_deref(), &mut warnings);
    // as the trio: no console → no Lb source; a console without a usable `run` line (no tpm,
    // or tpm 0) → unusable. A capture of the agent never had a console log to miss.
    match &cap.meta {
        Some(m) if m.lb_source == Some(LbSource::Console) && m.tpm.is_none_or(|t| t == 0) => {
            warnings.push(Warning::run(WarningKind::ConsoleUnusable));
        }
        Some(m) if m.lb_source.is_some() || !m.from_trio => {}
        _ => warnings.push(Warning::run(WarningKind::NoConsole)),
    }
    warnings.extend(cap.warnings);
    let mut channels = cap.channels;
    set_networks(&mut channels, parsed.as_ref());
    // a file packed from an old trio has no capture statistics: none shown, as for the trio
    let from_trio = cap.meta.as_ref().is_some_and(|m| m.from_trio);
    let stats = (!from_trio).then(|| run_stats(&channels, cap.stats.as_ref()));
    warnings.extend(drops_warnings(stats.as_ref()));
    let offsets = cap.stats.as_ref().and_then(|s| s.clocks.as_ref());
    warnings.extend(offsets.and_then(|o| set_clocks(&mut channels, o)));
    Ok(Source {
        meta: cap.meta.unwrap_or_default(),
        table_file: cap.table.is_some().then(|| path.to_owned()),
        console_file: None,
        table_bytes: cap.table,
        table: parsed,
        channels,
        warnings,
        stats,
    })
}

/// Reads a pcapng, or a trio `.pcap` (with its sibling table and console log).
///
/// # Errors
/// [`OpenError`] naming the file that cannot be read.
pub fn read(path: &Path) -> Result<Source, OpenError> {
    if is_pcapng(path)? {
        read_pcapng(path)
    } else {
        trio::read(path, None, None)
    }
}

/// Opens a run: [`read`], then [`Source::into_run`].
///
/// # Errors
/// [`OpenError`] naming the file that cannot be read.
pub fn open(path: &Path) -> Result<Run, OpenError> {
    Ok(read(path)?.into_run())
}
