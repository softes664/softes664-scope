// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! Opening a run: a recording with the files beside it ([`capture`]), another pcapng (our
//! `.scope.pcapng` or another program's) or the `.pcap` of an old trio, told apart by what is in the
//! file.

use std::fmt;
use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};

use scope_core::model::{
    ClockOffset, Fact, FactKind, IfaceStats, LbSource, Meta, Net, RawChannel, Run, RunStats,
};
use scope_core::table::{self, Table};

use crate::blocks::{ClockOffsets, Stats};
use crate::capture::{self, NoteError};
use crate::pcap::PcapError;
use crate::pcapng::{self, PcapngError, Writer};
use crate::{sum, trio};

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
    /// The file to pack is a recording.
    Recording,
    /// The agent's note or the user's file cannot be read.
    Note(NoteError),
}

impl fmt::Display for OpenErrorKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(e) => e.fmt(f),
            Self::Pcap(e) => e.fmt(f),
            Self::Pcapng(e) => e.fmt(f),
            Self::CaptureFile => write!(f, "is a capture file already"),
            Self::Recording => write!(f, "is a recording; open it with softes664-scope view"),
            Self::Note(e) => e.fmt(f),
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
        // these kinds go on the sentence that the file's name begins
        let colon = match self.kind {
            OpenErrorKind::CaptureFile | OpenErrorKind::Recording => "",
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
    /// The file the table bytes came from (the table file beside a recording or of a trio, or our
    /// file).
    pub table_file: Option<PathBuf>,
    /// The console log read (a trio's); `None` without one, for our file and for a recording.
    pub console_file: Option<PathBuf>,
    /// Each channel on the network that the name of its recording gives, else on that of
    /// [`RawChannel::find_net`], else on the one that our file names.
    pub channels: Vec<RawChannel>,
    /// The facts of reading the files (`NoTable`, `TableUnusable`, `NoConsole`, `ConsoleUnusable`,
    /// `FileTruncated`, `Drops`, `DropsUnknown`).
    pub facts: Vec<Fact>,
    /// Capture statistics; `None` for a run from an old trio.
    pub stats: Option<RunStats>,
}

impl Source {
    /// Builds the run ([`Run::build`]); the facts of the files come first.
    #[must_use]
    pub fn into_run(self) -> Run {
        let table_sha256 = self.table_bytes.as_deref().map(sum::of);
        let mut run = Run::build(self.meta, self.table, self.channels);
        run.facts.splice(..0, self.facts);
        run.stats = self.stats;
        run.table_file = self.table_file;
        run.table_sha256 = table_sha256;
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
            let i = next[c];
            let bytes = &ch.data[ch.ranges[i].clone()];
            let original = ch.cut.get(&i).copied().unwrap_or_default();
            let id = u32::try_from(c).map_err(|_| io::Error::other("too many interfaces"))?;
            w.write_cut_frame(id, ch.stamps[i], bytes, original)?;
            next[c] += 1;
        }
        let stats = Stats {
            frames: w.frames().to_vec(),
            ..Stats::default()
        };
        w.finish(&stats)
    }
}

/// Parses the table bytes: `NoTable` without them; `TableUnusable` (channels only)
/// when they cannot be read: a bad table does not stop the frames from being shown.
pub(crate) fn parse_table(bytes: Option<&[u8]>, facts: &mut Vec<Fact>) -> Option<Table> {
    let Some(b) = bytes else {
        facts.push(Fact::of_run(FactKind::NoTable));
        return None;
    };
    table::parse(b)
        .map_err(|e| facts.push(Fact::of_run(FactKind::TableUnusable(e))))
        .ok()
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
                link_losses: None,
                damaged: None,
            })
            .collect(),
        stop_utc_ns: stats.and_then(|s| s.stop_utc_ns),
    }
}

/// The facts about lost frames: a `Drops` per interface that lost some, and `DropsUnknown` where
/// the file has no count, once when it has none at all (also without statistics), else per
/// interface without one.
pub(crate) fn drops_facts(stats: Option<&RunStats>) -> Vec<Fact> {
    let ifaces = stats.map_or(&[][..], |s| &s.ifaces);
    if ifaces.iter().all(|i| i.drops.is_none()) {
        return vec![Fact::of_run(FactKind::DropsUnknown { partly: false })];
    }
    let of = |i: &IfaceStats| match i.drops {
        Some(0) => None,
        Some(n) => Some(Fact::of_net(FactKind::Drops { n }, i.net)),
        None => Some(Fact::of_net(FactKind::DropsUnknown { partly: true }, i.net)),
    };
    ifaces.iter().filter_map(of).collect()
}

/// Offset and error of a port clock read as `start` and `stop` (ns ahead of interface 0's), each
/// with `error_ns`: the mean of the two, rounded towards `start`, and half their difference more error.
fn clock_offset(start: i64, stop: i64, error_ns: u64) -> ClockOffset {
    let drift = stop.abs_diff(start);
    // never past `stop`, so nothing saturates
    let offset_ns = if stop < start {
        start.saturating_sub_unsigned(drift / 2)
    } else {
        start.saturating_add_unsigned(drift / 2)
    };
    let error_ns = error_ns.checked_add(drift.div_ceil(2));
    ClockOffset {
        offset_ns,
        error_ns: error_ns.and_then(|ns| i64::try_from(ns).ok()),
    }
}

/// Gives every channel its [`RawChannel::clock`] from the offsets of the file. Lists of
/// another length than the channels count as not recorded.
pub(crate) fn set_clocks(channels: &mut [RawChannel], offsets: &ClockOffsets) {
    let ClockOffsets {
        start,
        stop,
        error_ns,
    } = offsets;
    if start.len() != channels.len() || stop.len() != channels.len() {
        return;
    }
    for ((channel, &start), &stop) in channels.iter_mut().zip(start).zip(stop) {
        channel.clock = Some(clock_offset(start, stop, *error_ns));
    }
    // interface 0 is not read against itself
    if let Some(first) = channels.first_mut() {
        first.clock = Some(ClockOffset {
            offset_ns: 0,
            error_ns: Some(0),
        });
    }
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

/// Reads a pcapng file but a recording, ours or another program's; no table is looked for beside it.
fn read_pcapng(path: &Path) -> Result<Source, OpenError> {
    let data = fs::read(path).map_err(OpenError::of(path, OpenErrorKind::Io))?;
    let cap = pcapng::read(&data).map_err(OpenError::of(path, OpenErrorKind::Pcapng))?;
    let mut facts = Vec::new();
    let parsed = parse_table(cap.table.as_deref(), &mut facts);
    // as the trio: no console → no Lb source; a console without a usable `run` line (no tpm,
    // or tpm 0) → unusable. A capture of the agent never had a console log to miss.
    match &cap.meta {
        Some(m) if m.lb_source == Some(LbSource::Console) && m.tpm.is_none_or(|t| t == 0) => {
            facts.push(Fact::of_run(FactKind::ConsoleUnusable));
        }
        Some(m) if m.lb_source.is_some() || !m.from_trio => {}
        _ => facts.push(Fact::of_run(FactKind::NoConsole)),
    }
    facts.extend(cap.facts);
    let mut channels = cap.channels;
    for channel in &mut channels {
        // the network in the file only stands in for the frames
        let told = channel.net.take();
        channel.find_net();
        channel.net = channel.net.or(told);
    }
    // a file packed from an old trio has no capture statistics: none shown, as for the trio
    let from_trio = cap.meta.as_ref().is_some_and(|m| m.from_trio);
    let stats = (!from_trio).then(|| run_stats(&channels, cap.stats.as_ref()));
    facts.extend(drops_facts(stats.as_ref()));
    let offsets = cap.stats.as_ref().and_then(|s| s.clocks.as_ref());
    if let Some(offsets) = offsets {
        set_clocks(&mut channels, offsets);
    }
    Ok(Source {
        meta: cap.meta.unwrap_or_default(),
        table_file: cap.table.is_some().then(|| path.to_owned()),
        console_file: None,
        table_bytes: cap.table,
        table: parsed,
        channels,
        facts,
        stats,
    })
}

/// Reads the capture that a recording belongs to, another pcapng, or a trio `.pcap` (with its sibling
/// table and console log).
///
/// # Errors
/// [`OpenError`] naming the file that cannot be read.
pub fn read(path: &Path) -> Result<Source, OpenError> {
    if !is_pcapng(path)? {
        trio::read(path, None, None)
    } else if capture::is_recording_at(path)? {
        capture::read(path)
    } else {
        read_pcapng(path)
    }
}

/// Opens a run: [`read`], then [`Source::into_run`].
///
/// # Errors
/// [`OpenError`] naming the file that cannot be read.
pub fn open(path: &Path) -> Result<Run, OpenError> {
    Ok(read(path)?.into_run())
}
