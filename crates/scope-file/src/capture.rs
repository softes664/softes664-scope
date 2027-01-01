// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! A capture as it lies: the files of one name in one folder. `NAME-A.pcapng` and `NAME-B.pcapng`
//! are the recordings of the capture recorder (with `.failed` behind it when the recorder failed),
//! `NAME.capture.json` the agent's [`Note`], `NAME.user.json` what the [`User`] typed,
//! `NAME.table.bin` the configuration table. Either recording opens the whole capture; every other
//! file may be missing.
//!
//! A recording is known by its content, the set-up line in the comment of its interface, not by its
//! name.

use std::fmt;
use std::fs::{self, File};
use std::io::{self, BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use scope_core::model::{
    Fact, FactKind, IfaceStats, Meta, Net, RawChannel, RecordingFile, RunStats,
};
use scope_core::table::{self, TableError};

use crate::blocks::ClockOffsets;
use crate::open::{OpenError, OpenErrorKind, Source, drops_facts, parse_table, set_clocks};
use crate::pcap::{self, RecordError};
use crate::pcapng::{Block, Growing, PcapngError};
use crate::sum::Summed;
use crate::trio::may_exist;

mod note;

pub use note::{Clocks, FORMAT, Note, NoteError, Port, User};

/// What the name of a recording ends in.
const RECORDING_SUFFIX: &str = ".pcapng";
/// What follows the name of a recording whose recorder failed.
pub const FAILED_SUFFIX: &str = ".failed";
/// What the name of the agent's [`Note`] ends in.
pub const NOTE_SUFFIX: &str = ".capture.json";
/// What the name of the file with what the [`User`] typed ends in.
pub const USER_SUFFIX: &str = ".user.json";
/// What the name of the configuration table ends in.
pub const TABLE_SUFFIX: &str = ".table.bin";

/// First word of the recorder's set-up line.
const MARKER: &str = "softes664-capture/1";

/// The most bytes of a recording read at once.
const PIECE: usize = 64 << 10;

/// The files of a capture, found by their names alone.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Files {
    /// The recordings, A first, each with the network of its name; `None` for one named otherwise.
    pub recordings: Vec<(Option<Net>, PathBuf)>,
    /// The agent's [`Note`].
    pub note: Option<PathBuf>,
    /// What the [`User`] typed.
    pub user: Option<PathBuf>,
    /// The configuration table.
    pub table: Option<PathBuf>,
    /// See [`Files::name`].
    name: String,
}

impl Files {
    /// The files of the capture that `recording` belongs to: `recording` itself, whether it is there
    /// or not, and those that lie beside it. Of the other network a whole recording goes before a
    /// `.failed` one. For a recording named otherwise none of another network is looked for.
    #[must_use]
    pub fn of(recording: &Path) -> Self {
        let (own, name) = name_of(recording);
        let beside = |end: &str| {
            let path = recording.with_file_name(format!("{name}{end}"));
            may_exist(&path).then_some(path)
        };
        let mut recordings = vec![(own, recording.to_owned())];
        if let Some(net) = own {
            let other = if net == Net::A { Net::B } else { Net::A };
            let whole = recording_suffix(other);
            let found = beside(&whole).or_else(|| beside(&format!("{whole}{FAILED_SUFFIX}")));
            recordings.extend(found.map(|path| (Some(other), path)));
            recordings.sort_by_key(|(net, _)| *net);
        }
        Self {
            recordings,
            note: beside(NOTE_SUFFIX),
            user: beside(USER_SUFFIX),
            table: beside(TABLE_SUFFIX),
            name,
        }
    }

    /// The name of the capture: that of a recording before `-A.pcapng` or `-B.pcapng`.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }
}

/// The path of the capture that the recording `path` belongs to: [`Files::name`] in its folder.
/// `path` itself when it is no recording or cannot be read.
#[must_use]
pub fn capture_path(path: &Path) -> PathBuf {
    let files = Files::of(path);
    if !files.name().is_empty() && is_recording_at(path).unwrap_or(false) {
        path.with_file_name(files.name())
    } else {
        path.to_owned()
    }
}

/// The network that the name of `recording` tells, `None` for one named otherwise, and the name of its
/// capture.
pub(crate) fn name_of(recording: &Path) -> (Option<Net>, String) {
    let file = recording
        .file_name()
        .map_or_default(|n| n.to_string_lossy().into_owned());
    let base = file.strip_suffix(FAILED_SUFFIX).unwrap_or(&file);
    let named = |net: Net| {
        let name = base.strip_suffix(&recording_suffix(net))?;
        (!name.is_empty()).then(|| (Some(net), name.to_owned()))
    };
    let otherwise = || base.strip_suffix(RECORDING_SUFFIX).unwrap_or(base);
    (named(Net::A).or_else(|| named(Net::B))).unwrap_or_else(|| (None, otherwise().to_owned()))
}

/// What the name of the recording of `net` ends in, before [`FAILED_SUFFIX`].
#[must_use]
pub fn recording_suffix(net: Net) -> String {
    format!("-{}{RECORDING_SUFFIX}", net.name())
}

/// The blocks of a recording, read piece by piece.
struct Blocks<R> {
    file: R,
    growing: Growing,
    piece: Vec<u8>,
    /// Bytes read from `file`.
    read: u64,
}

impl<R: Read> Blocks<R> {
    fn new(file: R) -> Self {
        Self {
            file,
            growing: Growing::new(),
            piece: Vec::with_capacity(PIECE),
            read: 0,
        }
    }

    /// The next whole block; `None` at the end of the file.
    ///
    /// # Errors
    /// `Io`, and `Pcapng` for a block that is damaged.
    fn next_block(&mut self) -> Result<Option<Block>, OpenErrorKind> {
        loop {
            if let Some(block) = self.growing.next().map_err(OpenErrorKind::Pcapng)? {
                return Ok(Some(block));
            }
            self.piece.clear();
            let mut piece = self.file.by_ref().take(PIECE as u64);
            let n = piece
                .read_to_end(&mut self.piece)
                .map_err(OpenErrorKind::Io)?;
            if n == 0 {
                return Ok(None);
            }
            self.read += n as u64;
            self.growing.push(&self.piece);
        }
    }

    /// Whether the file, read to its end, ends inside a block.
    fn cut(&self) -> bool {
        self.growing.at() < self.read
    }
}

/// Whether `file` is a recording of the capture recorder: a pcapng whose one interface has the
/// recorder's set-up line as its comment. Reads no further than the block after that.
///
/// # Errors
/// I/O errors of `file`.
fn is_recording(file: impl Read) -> io::Result<bool> {
    let mut blocks = Blocks::new(file);
    let mut marked = false;
    loop {
        match blocks.next_block() {
            Ok(Some(Block::Interface { comment, .. })) => {
                marked = comment.is_some_and(|c| c.split(' ').next() == Some(MARKER));
                if !marked {
                    return Ok(false);
                }
            }
            Err(OpenErrorKind::Io(e)) => return Err(e),
            // recordings that another program has merged into one file
            Err(OpenErrorKind::Pcapng(PcapngError::Interfaces)) => return Ok(false),
            _ => return Ok(marked),
        }
    }
}

/// [`is_recording`] of the file `path`.
///
/// # Errors
/// [`OpenError`] when it cannot be read.
pub(crate) fn is_recording_at(path: &Path) -> Result<bool, OpenError> {
    File::open(path)
        .and_then(is_recording)
        .map_err(OpenError::of(path, OpenErrorKind::Io))
}

/// A recording as it was read.
struct Recording {
    channel: RawChannel,
    /// Without the network, which the frames may have to tell.
    stats: IfaceStats,
    /// `FileTruncated` when the reading ended before the end of the last block.
    cut: Option<FactKind>,
}

/// Reads the recording `path` of the network `net`, up to its end or the first damaged block; its sum
/// is that of the whole file all the same. Its totals count only when it is whole and its recorder did
/// not fail.
///
/// # Errors
/// [`OpenError`] when the file cannot be read.
fn read_recording(path: &Path, net: Option<Net>) -> Result<Recording, OpenError> {
    let file = File::open(path).map_err(OpenError::of(path, OpenErrorKind::Io))?;
    let mut blocks = Blocks::new(Summed::new(file));
    let mut channel = RawChannel::new("", net);
    let mut end = None;
    let damaged_block = loop {
        match blocks.next_block() {
            Ok(Some(Block::Interface { name, .. })) => channel.iface = name,
            Ok(Some(Block::Frame {
                stamp_ns,
                data,
                losses,
            })) => {
                channel.push(stamp_ns, &data);
                let marked = losses.filter(|&n| n > 0);
                channel.losses.extend(marked.map(|n| (Some(stamp_ns), n)));
            }
            Ok(Some(block @ Block::End { .. })) => end = Some(block),
            Ok(None) => break false,
            Err(OpenErrorKind::Pcapng(_)) => break true,
            Err(kind) => return Err(OpenError::of(path, |k| k)(kind)),
        }
    };
    let whole = blocks.growing.is_whole();
    let cut = damaged_block || blocks.cut();
    let sha256 = (blocks.file.finish()).map_err(OpenError::of(path, OpenErrorKind::Io))?;
    channel.file = Some(RecordingFile {
        path: path.to_owned(),
        net,
        sha256,
    });
    let frames = channel.stamps.len() as u64;
    let failed = path
        .file_name()
        .is_some_and(|n| n.to_string_lossy().ends_with(FAILED_SUFFIX));
    let (drops, link_losses, damaged) = match end {
        Some(Block::End {
            ifdrop,
            osdrop,
            losses,
            damaged,
        }) if whole && !failed => {
            let drops = ifdrop.zip(osdrop);
            let sum = drops.map(|(card, socket)| card.saturating_add(socket));
            (sum, losses, damaged)
        }
        _ => (None, None, None),
    };
    // no frame came after the losses that the total has and no mark tells
    let marked = (channel.losses.iter()).fold(0, |sum: u64, (_, n)| sum.saturating_add(*n));
    let unmarked = link_losses.unwrap_or(0).saturating_sub(marked);
    if unmarked > 0 {
        channel.losses.push((None, unmarked));
    }
    Ok(Recording {
        stats: IfaceStats {
            iface: channel.iface.clone(),
            net: None,
            frames: Some(frames),
            drops,
            link_losses,
            damaged,
        },
        channel,
        cut: cut.then_some(FactKind::FileTruncated { frames }),
    })
}

/// The clock offsets of `note` for `channels`, by their networks and against the first of them;
/// `None` when the note has none, and for one channel, which has nothing to be compared with.
fn clock_offsets(note: &Note, channels: &[RawChannel]) -> Option<ClockOffsets> {
    let clocks = note.clocks.as_ref().filter(|_| channels.len() > 1)?;
    let place = |c: &RawChannel| note.ports.iter().position(|p| Some(p.network) == c.net);
    let places: Vec<usize> = channels.iter().map(place).collect::<Option<_>>()?;
    let against_first = |read: &[i64]| -> Option<Vec<i64>> {
        let zero = *read.get(*places.first()?)?;
        let offset = |&p: &usize| Some(read.get(p)?.saturating_sub(zero));
        places.iter().map(offset).collect()
    };
    Some(ClockOffsets {
        start: against_first(&clocks.first)?,
        stop: against_first(&clocks.last)?,
        error_ns: clocks.error_ns,
    })
}

/// The run values that `note` and `user` give; every other one is unknown.
fn meta(note: Option<&Note>, user: Option<User>) -> Meta {
    let user = user.unwrap_or_default();
    Meta {
        start_utc_ns: note.and_then(Note::started_ns),
        board: note.map(|n| n.end_system.clone()),
        speed_mbps: note.map(|n| n.speed_mbps),
        note: user.note,
        periods: user.periods.filter(|&n| n > 0),
        ..Meta::default()
    }
}

/// Reads the file `path`, when there is one, and what `parse` finds in it.
///
/// # Errors
/// [`OpenError`] naming the file.
fn read_beside<T>(
    path: Option<&Path>,
    parse: fn(&[u8]) -> Result<T, NoteError>,
) -> Result<Option<T>, OpenError> {
    let Some(path) = path else {
        return Ok(None);
    };
    let bytes = fs::read(path).map_err(OpenError::of(path, OpenErrorKind::Io))?;
    parse(&bytes)
        .map(Some)
        .map_err(OpenError::of(path, OpenErrorKind::Note))
}

/// Adds to `stats` the ports of `note` that have no channel in `channels`: their recording is not here, or
/// is none. Gives a fact for each, so that a part of a capture does not pass for the whole.
fn add_missing(stats: &mut RunStats, note: &Note, channels: &[RawChannel]) -> Vec<Fact> {
    let is_missing = |p: &&Port| channels.iter().all(|c| c.net != Some(p.network));
    let missing: Vec<IfaceStats> = (note.ports.iter().filter(is_missing))
        .map(|p| IfaceStats {
            iface: p.port.clone(),
            net: Some(p.network),
            frames: None,
            drops: None,
            link_losses: None,
            damaged: None,
        })
        .collect();
    let unknown = FactKind::DropsUnknown { partly: true };
    let facts = missing.iter().map(|i| Fact::of_net(unknown, i.net));
    let facts = facts.collect();
    stats.ifaces.extend(missing);
    stats.ifaces.sort_by_key(|i| i.net);
    facts
}

/// Reads the capture that the recording `recording` belongs to ([`Files::of`]). A file of the other
/// network that is no recording is left out; a port of the note without a recording has no counts and a
/// `DropsUnknown` fact, and one that failed by the note has no known drops.
///
/// # Errors
/// [`OpenError`] naming the file that cannot be read.
pub(crate) fn read(recording: &Path) -> Result<Source, OpenError> {
    let files = Files::of(recording);
    let note = read_beside(files.note.as_deref(), Note::from_json)?;
    let user = read_beside(files.user.as_deref(), User::from_json)?;
    let table_bytes = read_beside(files.table.as_deref(), |b| Ok(b.to_vec()))?;
    let mut facts = Vec::new();
    let table = parse_table(table_bytes.as_deref(), &mut facts);

    let mut channels = Vec::new();
    let mut ifaces = Vec::new();
    let mut cuts = Vec::new();
    for (net, path) in files.recordings {
        if path != recording && !is_recording_at(&path)? {
            continue;
        }
        let read = read_recording(&path, net)?;
        channels.push(read.channel);
        ifaces.push(read.stats);
        cuts.push(read.cut);
    }
    channels.iter_mut().for_each(RawChannel::find_net);
    for (iface, channel) in ifaces.iter_mut().zip(&channels) {
        iface.net = channel.net;
        // a recorder that something else than the agent ended can leave a whole file all the same
        let mut ports = note.iter().flat_map(|n| &n.ports);
        if ports.any(|p| p.failed.is_some() && Some(p.network) == iface.net) {
            iface.drops = None;
        }
    }
    let cut = |(cut, channel): (Option<FactKind>, &RawChannel)| {
        cut.map(|kind| Fact::of_net(kind, channel.net))
    };
    facts.extend(cuts.into_iter().zip(&channels).filter_map(cut));
    let mut stats = RunStats {
        ifaces,
        stop_utc_ns: note.as_ref().and_then(Note::ended_ns),
    };
    facts.extend(drops_facts(Some(&stats)));
    if let Some(note) = &note {
        facts.extend(add_missing(&mut stats, note, &channels));
    }
    let offsets = note.as_ref().and_then(|n| clock_offsets(n, &channels));
    if let Some(offsets) = offsets {
        set_clocks(&mut channels, &offsets);
    }
    Ok(Source {
        meta: meta(note.as_ref(), user),
        table_file: files.table,
        console_file: None,
        table_bytes,
        table,
        channels,
        facts,
        stats: Some(stats),
    })
}

/// Why [`give_table`] gave no table.
#[derive(Debug)]
pub enum GiveTableError {
    /// The bytes are no table that the viewer can use.
    NoTable(TableError),
    /// The file, by its path, cannot be written or is there already.
    Write(PathBuf, io::Error),
}

impl fmt::Display for GiveTableError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoTable(e) => e.fmt(f),
            Self::Write(path, e) => write!(f, "{}: {e}", path.display()),
        }
    }
}

impl std::error::Error for GiveTableError {}

/// Gives the capture that `recording` belongs to the table `bytes`: writes `NAME.table.bin` beside the
/// recordings. A file of that name stays as it is.
///
/// # Errors
/// [`GiveTableError`]: nothing was written.
pub fn give_table(recording: &Path, bytes: &[u8]) -> Result<(), GiveTableError> {
    table::parse(bytes).map_err(GiveTableError::NoTable)?;
    let (_, name) = name_of(recording);
    let path = recording.with_file_name(format!("{name}{TABLE_SUFFIX}"));
    let failed = |e| GiveTableError::Write(path.clone(), e);
    let mut file = File::create_new(&path).map_err(failed)?;
    let written = file.write_all(bytes).and_then(|()| file.sync_all());
    written.map_err(|e| {
        let _ = fs::remove_file(&path);
        failed(e)
    })
}

/// Why [`to_pcap`] made no pcap.
#[derive(Debug)]
pub enum ToPcapError {
    /// The recording cannot be read.
    Read(OpenErrorKind),
    /// A frame that a pcap cannot hold.
    Frame(RecordError),
    /// The pcap cannot be written.
    Write(io::Error),
    /// `cancel` was set.
    Cancelled,
}

impl fmt::Display for ToPcapError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Read(e) => e.fmt(f),
            Self::Frame(e) => e.fmt(f),
            Self::Write(e) => e.fmt(f),
            Self::Cancelled => write!(f, "cancelled"),
        }
    }
}

impl std::error::Error for ToPcapError {}

/// Writes the frames of the recording `recording` to `out` as a classic pcap with ns stamps, block by
/// block, until `cancel` is set. Gives how many and, when the recording ends inside a block or has a damaged
/// one, why the pcap ends there. `out` needs no buffer.
///
/// # Errors
/// [`ToPcapError`]: `out` is no whole pcap.
pub fn to_pcap<W: Write>(
    recording: &Path,
    out: W,
    cancel: &AtomicBool,
) -> Result<(u64, Option<String>), ToPcapError> {
    let file = File::open(recording).map_err(|e| ToPcapError::Read(OpenErrorKind::Io(e)))?;
    let mut blocks = Blocks::new(file);
    let mut out = BufWriter::with_capacity(PIECE, out);
    out.write_all(&pcap::file_header())
        .map_err(ToPcapError::Write)?;
    let mut frames = 0;
    let mut record = Vec::new();
    let cut = loop {
        if cancel.load(Ordering::Relaxed) {
            return Err(ToPcapError::Cancelled);
        }
        match blocks.next_block() {
            Ok(Some(Block::Frame { stamp_ns, data, .. })) => {
                record.clear();
                pcap::push_record(stamp_ns, &data, &mut record).map_err(ToPcapError::Frame)?;
                out.write_all(&record).map_err(ToPcapError::Write)?;
                frames += 1;
            }
            Ok(Some(_)) => {}
            Ok(None) => {
                let cut = blocks.cut();
                break cut.then(|| format!("the recording is cut after {frames} frames"));
            }
            Err(OpenErrorKind::Pcapng(e)) => {
                break Some(format!(
                    "the recording is damaged after {frames} frames: {e}"
                ));
            }
            Err(kind) => return Err(ToPcapError::Read(kind)),
        }
    };
    out.flush().map_err(ToPcapError::Write)?;
    Ok((frames, cut))
}

#[cfg(test)]
mod tests;
