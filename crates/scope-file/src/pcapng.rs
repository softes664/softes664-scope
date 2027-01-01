// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! Our capture file (`*.scope.pcapng`, `docs/file-format.md`): the incremental [`Writer`] and
//! the reader [`read`], which also reads the pcapng of another program.
//!
//! Written little-endian: SHB, `meta`, `table` (optional), one IDB per interface, EPBs, `stats`
//! at the end. Every block is written and flushed whole, so an interrupted file stays readable up
//! to its last block; the reader reads up to the last whole block with the fact `FileTruncated`.
//! [`Growing`] reads the capture recorder's file while it is written.

use std::fmt;
use std::fs::File;
use std::io::{self, Write};
use std::path::Path;

use scope_core::model::{Fact, FactKind, Meta, Net, RawChannel};

use crate::blocks::{self, BlockError, Stats, pad4, u16_at, u32_at};

mod growing;

pub use growing::{Block, Growing, ISB, MAX_BLOCK_BYTES};

/// Everything read from a pcapng file, ours or another program's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Capture {
    /// `shb_userappl` of the section header.
    pub userappl: Option<String>,
    /// `None` without a `meta` block (e.g. a file saved by Wireshark).
    pub meta: Option<Meta>,
    /// Raw configuration table bytes.
    pub table: Option<Vec<u8>>,
    /// Whether the file holds a custom block of ours, of any kind, whatever is in it.
    pub ours: bool,
    /// One per IDB, in interface id order; iface = `if_name` (`if<id>` without it), network
    /// from `meta` tag 6.
    pub channels: Vec<RawChannel>,
    /// `None` when the writer was interrupted before `finish`.
    pub stats: Option<Stats>,
    /// `FileTruncated` when the file ends inside a block.
    pub facts: Vec<Fact>,
}

/// Why a pcapng file cannot be read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PcapngError {
    /// Shorter than its section header block.
    Short,
    /// The first block is no section header (first 4 bytes, big-endian).
    NotPcapng(u32),
    /// A big-endian section (only little-endian is read).
    BigEndian,
    /// The byte-order magic is neither order of `0x1A2B3C4D`.
    ByteOrder(u32),
    /// Section version other than 1.x.
    Version(u16, u16),
    /// A second section header.
    Sections,
    /// An interface whose link type is not Ethernet (1).
    LinkType {
        /// Interface id.
        iface: u32,
        /// Its link type.
        linktype: u16,
    },
    /// An EPB names an interface without an IDB before it.
    Interface(u32),
    /// An EPB whose captured length runs past its block (offset of the block).
    Epb(u64),
    /// Frames in a block type that is not read (the type): a Simple Packet Block ([`SPB`]) or the
    /// obsolete Packet Block ([`PB`]).
    PacketBlock(u32),
    /// One of our custom blocks cannot be read.
    Block(BlockError),
    /// The block at byte `at` gives a length that no block has or that [`Growing`] does not take.
    Length {
        /// Offset of the block.
        at: u64,
        /// The length it gives.
        len: u32,
    },
    /// The two lengths of the block at byte `at` differ ([`Growing`] only).
    Lengths {
        /// Offset of the block.
        at: u64,
        /// The length at its start.
        first: u32,
        /// The length at its end.
        last: u32,
    },
    /// A second interface ([`Growing`] only: the recorder describes one).
    Interfaces,
    /// A statistics block too short for its fields (offset of the block).
    Statistics(u64),
}

impl fmt::Display for PcapngError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Short => write!(f, "pcapng file shorter than its section header"),
            Self::NotPcapng(m) => write!(f, "not a pcapng file (first block type 0x{m:08x})"),
            Self::BigEndian => write!(
                f,
                "big-endian pcapng section; only little-endian sections are read"
            ),
            Self::ByteOrder(m) => write!(f, "pcapng byte-order magic 0x{m:08x} is invalid"),
            Self::Version(a, b) => write!(f, "pcapng version {a}.{b}, expected 1.x"),
            Self::Sections => write!(f, "pcapng file with more than one section"),
            Self::LinkType { iface, linktype } => write!(
                f,
                "pcapng interface {iface}: link type {linktype}, expected Ethernet (1)"
            ),
            Self::Interface(i) => write!(f, "pcapng frame of interface {i} before its description"),
            Self::Epb(at) => write!(
                f,
                "pcapng frame block at byte {at}: captured length runs past the block"
            ),
            Self::PacketBlock(t) => write!(
                f,
                "frames in a block type that is not read ({t}); save the capture as pcap"
            ),
            Self::Block(e) => e.fmt(f),
            Self::Length { at, len } => {
                write!(f, "pcapng block at byte {at}: a length of {len} bytes")
            }
            Self::Lengths { at, first, last } => write!(
                f,
                "pcapng block at byte {at}: its two lengths differ ({first} and {last})"
            ),
            Self::Interfaces => write!(f, "pcapng file with more than one interface"),
            Self::Statistics(at) => write!(
                f,
                "pcapng statistics block at byte {at}: shorter than its fields"
            ),
        }
    }
}

impl std::error::Error for PcapngError {}

impl From<BlockError> for PcapngError {
    fn from(e: BlockError) -> Self {
        Self::Block(e)
    }
}

/// Section Header Block type.
pub const SHB: u32 = 0x0A0D_0D0A;
/// Interface Description Block type.
pub const IDB: u32 = 1;
/// Packet Block type (obsolete, draft-ietf-opsawg-pcapng-06, appendix A).
pub const PB: u32 = 2;
/// Simple Packet Block type.
pub const SPB: u32 = 3;
/// Enhanced Packet Block type.
pub const EPB: u32 = 6;
/// Byte-order magic.
pub const BYTE_ORDER_MAGIC: u32 = 0x1A2B_3C4D;

/// Option codes.
pub(crate) const OPT_END: u16 = 0;
pub(crate) const OPT_COMMENT: u16 = 1;
pub(crate) const SHB_USERAPPL: u16 = 4;
pub(crate) const IF_NAME: u16 = 2;
const IF_MACADDR: u16 = 6;
pub(crate) const IF_TSRESOL: u16 = 9;

/// Bytes of the shortest block: its type and its two lengths.
const MIN_BLOCK_LEN: usize = 12;

/// Default `if_tsresol`: 10^-6 s.
const TSRESOL_DEFAULT: u8 = 6;

/// Options of a block body from `p`: (code, value) until `opt_endofopt` or the end.
fn options(body: &[u8], mut p: usize) -> Vec<(u16, &[u8])> {
    let mut v = Vec::new();
    while p + 4 <= body.len() {
        let code = u16_at(body, p);
        let len = usize::from(u16_at(body, p + 2));
        if code == OPT_END {
            break;
        }
        let Some(value) = body.get(p + 4..p + 4 + len) else {
            break;
        };
        v.push((code, value));
        p += 4 + len + pad4(len);
    }
    v
}

/// A stamp in units of `tsresol` as ns (saturating).
fn stamp_ns(ts: u64, tsresol: u8) -> i64 {
    let e = u32::from(tsresol & 0x7F);
    let ns = if tsresol & 0x80 == 0 {
        if e <= 9 {
            u128::from(ts) * 10u128.pow(9 - e)
        } else {
            u128::from(ts) / 10u128.pow((e - 9).min(38))
        }
    } else {
        let e = e.min(127);
        (u128::from(ts) * 1_000_000_000) >> e
    };
    i64::try_from(ns).unwrap_or(i64::MAX)
}

/// Reads a pcapng file, ours or another program's, from its bytes: one little-endian section,
/// Ethernet interfaces, frames in Enhanced Packet Blocks. Blocks that hold no frames are skipped.
///
/// # Errors
/// `PcapngError` when the file is not such a section, holds frames in another block type or a
/// block is malformed.
pub fn read(data: &[u8]) -> Result<Capture, PcapngError> {
    let (shb_len, userappl) = section_header(data)?;
    let mut cap = Capture {
        userappl,
        meta: None,
        table: None,
        ours: false,
        channels: Vec::new(),
        stats: None,
        facts: Vec::new(),
    };
    let mut nets: Vec<Option<Net>> = Vec::new();
    let mut tsresol: Vec<u8> = Vec::new();
    let mut pos = shb_len;
    while pos < data.len() {
        // A block that is not whole (or whose lengths disagree) ends the readable file.
        let whole = (pos + 8 <= data.len())
            .then(|| u32_at(data, pos + 4))
            .and_then(block_len)
            .filter(|&len| len <= data.len() - pos)
            .filter(|&len| u32_at(data, pos + len - 4) as usize == len);
        let Some(len) = whole else {
            let frames = cap.channels.iter().map(|c| c.stamps.len() as u64).sum();
            cap.facts
                .push(Fact::of_run(FactKind::FileTruncated { frames }));
            break;
        };
        let body = &data[pos + 8..pos + len - 4];
        match u32_at(data, pos) {
            SHB => return Err(PcapngError::Sections),
            IDB => {
                let iface = u32::try_from(cap.channels.len()).unwrap_or(u32::MAX);
                let (ch, res) = interface(body, iface)?;
                cap.channels.push(ch);
                tsresol.push(res);
            }
            EPB => {
                let p = packet(body, pos as u64, &tsresol)?;
                cap.channels[p.iface].push_cut(p.stamp_ns, p.bytes, p.original);
            }
            t @ (PB | SPB) => return Err(PcapngError::PacketBlock(t)),
            blocks::BLOCK_TYPE => {
                if let Some((kind, tlvs)) = blocks::parse(body)? {
                    cap.ours = true;
                    match kind {
                        blocks::KIND_META => {
                            let (m, n) = blocks::decode_meta(&tlvs)?;
                            cap.meta = Some(m);
                            nets = n;
                        }
                        blocks::KIND_TABLE => cap.table = blocks::decode_table(&tlvs),
                        blocks::KIND_STATS => cap.stats = Some(blocks::decode_stats(&tlvs)?),
                        _ => {}
                    }
                }
            }
            _ => {}
        }
        pos += len;
    }
    for (c, n) in cap.channels.iter_mut().zip(nets) {
        c.net = n;
    }
    Ok(cap)
}

/// The length field `len` of a block when a block can have it: with its type and both lengths, in
/// whole 32-bit words.
fn block_len(len: u32) -> Option<usize> {
    let len = len as usize;
    (len >= MIN_BLOCK_LEN && len.is_multiple_of(4)).then_some(len)
}

/// A frame as its Enhanced Packet Block holds it.
struct Packet<'a> {
    /// Its interface, one that is described.
    iface: usize,
    stamp_ns: i64,
    bytes: &'a [u8],
    /// Its length before its capture cut it.
    original: u32,
    /// Where the options begin in the body.
    options_at: usize,
}

/// Reads the body of the Enhanced Packet Block at byte `at` of the file; `tsresol` holds the
/// `if_tsresol` of each interface described so far.
///
/// # Errors
/// `PcapngError::Epb` when the block is too short for its fields or its frame,
/// `PcapngError::Interface` when its interface is not described.
fn packet<'a>(body: &'a [u8], at: u64, tsresol: &[u8]) -> Result<Packet<'a>, PcapngError> {
    if body.len() < 20 {
        return Err(PcapngError::Epb(at));
    }
    let id = u32_at(body, 0);
    let iface = id as usize;
    let res = *tsresol.get(iface).ok_or(PcapngError::Interface(id))?;
    let ts = u64::from(u32_at(body, 4)) << 32 | u64::from(u32_at(body, 8));
    let caplen = u32_at(body, 12) as usize;
    let bytes = (body.get(20..))
        .and_then(|b| b.get(..caplen))
        .ok_or(PcapngError::Epb(at))?;
    Ok(Packet {
        iface,
        stamp_ns: stamp_ns(ts, res),
        bytes,
        original: u32_at(body, 16),
        options_at: 20 + caplen + pad4(caplen),
    })
}

/// Whether `data` starts as a pcapng does, with the type of its section header block.
pub(crate) fn starts_pcapng(data: &[u8]) -> bool {
    data.starts_with(&SHB.to_le_bytes())
}

/// Checks the first [`MIN_BLOCK_LEN`] bytes of a file, `data`: the type of the section header block
/// and its byte order, without which its length cannot be read.
///
/// # Errors
/// `PcapngError` when they do not begin a little-endian pcapng section, or are fewer.
fn section_start(data: &[u8]) -> Result<(), PcapngError> {
    if data.len() < MIN_BLOCK_LEN {
        return Err(PcapngError::Short);
    }
    let first = u32_at(data, 0);
    if first != SHB {
        return Err(PcapngError::NotPcapng(first.swap_bytes()));
    }
    match u32_at(data, 8) {
        BYTE_ORDER_MAGIC => Ok(()),
        m if m == BYTE_ORDER_MAGIC.swap_bytes() => Err(PcapngError::BigEndian),
        m => Err(PcapngError::ByteOrder(m)),
    }
}

/// Checks the section header block at the start of `data`; returns its length and the
/// `shb_userappl` option.
///
/// # Errors
/// `PcapngError` when `data` is not a little-endian pcapng section of version 1.
fn section_header(data: &[u8]) -> Result<(usize, Option<String>), PcapngError> {
    section_start(data)?;
    let shb_len = u32_at(data, 4) as usize;
    if shb_len < 28 || !shb_len.is_multiple_of(4) || shb_len > data.len() {
        return Err(PcapngError::Short);
    }
    let (major, minor) = (u16_at(data, 12), u16_at(data, 14));
    if major != 1 {
        return Err(PcapngError::Version(major, minor));
    }
    let shb_body = &data[8..shb_len - 4];
    let userappl = options(shb_body, 16)
        .into_iter()
        .find(|(c, _)| *c == SHB_USERAPPL)
        .map(|(_, v)| String::from_utf8_lossy(v).into_owned());
    Ok((shb_len, userappl))
}

/// Reads the interface description block `body` of interface `iface` into its channel and its
/// `if_tsresol`.
///
/// # Errors
/// `PcapngError::LinkType` when the link type is not Ethernet.
fn interface(body: &[u8], iface: u32) -> Result<(RawChannel, u8), PcapngError> {
    let linktype = if body.len() >= 8 { u16_at(body, 0) } else { 0 };
    if linktype != 1 {
        return Err(PcapngError::LinkType { iface, linktype });
    }
    let opts = options(body, 8);
    let name = opts.iter().find(|(c, _)| *c == IF_NAME).map_or_else(
        || format!("if{iface}"),
        |(_, v)| String::from_utf8_lossy(v).into_owned(),
    );
    let res = opts
        .iter()
        .find(|(c, v)| *c == IF_TSRESOL && v.len() == 1)
        .map_or(TSRESOL_DEFAULT, |(_, v)| v[0]);
    // a MAC that is not 6 bytes is no MAC (the frames still read)
    let mac = opts
        .iter()
        .find(|(c, v)| *c == IF_MACADDR && v.len() == 6)
        .and_then(|(_, v)| <[u8; 6]>::try_from(*v).ok());
    let mut ch = RawChannel::new(&name, None);
    ch.mac = mac;
    Ok((ch, res))
}

/// Appends an option (code, value, padding).
pub(crate) fn push_option(body: &mut Vec<u8>, code: u16, value: &[u8]) {
    let len = u16::try_from(value.len()).unwrap_or(u16::MAX);
    body.extend_from_slice(&code.to_le_bytes());
    body.extend_from_slice(&len.to_le_bytes());
    body.extend_from_slice(&value[..usize::from(len)]);
    body.resize(body.len() + pad4(usize::from(len)), 0);
}

/// Appends `opt_endofopt`.
pub(crate) fn end_options(body: &mut Vec<u8>) {
    body.extend_from_slice(&[0; 4]);
}

/// An `InvalidInput` error with message `msg`.
pub(crate) fn invalid(msg: String) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, msg)
}

/// Incremental writer of our file; every block is flushed when written.
#[derive(Debug)]
pub struct Writer<W: Write> {
    out: W,
    frames: Vec<u64>,
}

impl Writer<File> {
    /// Creates (or truncates) `path` and writes SHB, `meta` and `table`.
    ///
    /// # Errors
    /// I/O errors of creating or writing the file.
    pub fn create(
        path: &Path,
        meta: &Meta,
        nets: &[Option<Net>],
        table: Option<&[u8]>,
    ) -> io::Result<Self> {
        Self::new(File::create(path)?, meta, nets, table)
    }
}

impl<W: Write> Writer<W> {
    /// Writes SHB, `meta` (with `nets`, the network per interface id to be added) and `table`.
    ///
    /// # Errors
    /// I/O errors of `out`.
    pub fn new(
        out: W,
        meta: &Meta,
        nets: &[Option<Net>],
        table: Option<&[u8]>,
    ) -> io::Result<Self> {
        let mut w = Self {
            out,
            frames: Vec::new(),
        };
        let mut shb = Vec::new();
        shb.extend_from_slice(&BYTE_ORDER_MAGIC.to_le_bytes());
        shb.extend_from_slice(&1u16.to_le_bytes());
        shb.extend_from_slice(&0u16.to_le_bytes());
        shb.extend_from_slice(&(-1i64).to_le_bytes());
        let appl = concat!("softes664-scope ", env!("CARGO_PKG_VERSION"));
        push_option(&mut shb, SHB_USERAPPL, appl.as_bytes());
        end_options(&mut shb);
        w.put(&blocks::wrap(SHB, &shb))?;
        w.put(&blocks::block(
            blocks::KIND_META,
            &blocks::meta_tlvs(meta, nets),
        ))?;
        if let Some(t) = table {
            let tlv = blocks::Tlv::new(blocks::TABLE_TAG, t);
            w.put(&blocks::block(blocks::KIND_TABLE, &[tlv]))?;
        }
        Ok(w)
    }

    /// Writes one whole block and flushes it.
    fn put(&mut self, block: &[u8]) -> io::Result<()> {
        self.out.write_all(block)?;
        self.out.flush()
    }

    /// Writes the IDB of the next interface without a MAC and returns its id.
    ///
    /// # Errors
    /// I/O errors of the output.
    pub fn add_interface(&mut self, name: &str) -> io::Result<u32> {
        self.add_interface_with_mac(name, None)
    }

    /// Writes the IDB of the next interface, with `if_MACaddr` when `mac` is given, and returns
    /// its id.
    ///
    /// # Errors
    /// I/O errors of the output.
    pub fn add_interface_with_mac(&mut self, name: &str, mac: Option<[u8; 6]>) -> io::Result<u32> {
        let id =
            u32::try_from(self.frames.len()).map_err(|_| invalid("too many interfaces".into()))?;
        let mut idb = Vec::new();
        idb.extend_from_slice(&1u16.to_le_bytes()); // Ethernet
        idb.extend_from_slice(&0u16.to_le_bytes());
        // Snap length 262144 (libpcap maximum): Apple libpcap 1.10.1 rejects every frame with 0.
        idb.extend_from_slice(&262_144u32.to_le_bytes());
        push_option(&mut idb, IF_NAME, name.as_bytes());
        if let Some(mac) = mac {
            push_option(&mut idb, IF_MACADDR, &mac);
        }
        push_option(&mut idb, IF_TSRESOL, &[9]);
        end_options(&mut idb);
        self.put(&blocks::wrap(IDB, &idb))?;
        self.frames.push(0);
        Ok(id)
    }

    /// Writes one frame (EPB) of interface `iface`, captured at `stamp_ns` (UTC ns).
    ///
    /// # Errors
    /// `InvalidInput` for an unknown interface, a negative stamp or a frame of 4 GiB or more;
    /// I/O errors of the output.
    pub fn write_frame(&mut self, iface: u32, stamp_ns: i64, bytes: &[u8]) -> io::Result<()> {
        self.write_cut_frame(iface, stamp_ns, bytes, 0)
    }

    /// As [`Self::write_frame`], for a frame of `original` bytes of which its capture kept `bytes`; an
    /// `original` below their number counts as that.
    ///
    /// # Errors
    /// Those of [`Self::write_frame`].
    pub fn write_cut_frame(
        &mut self,
        iface: u32,
        stamp_ns: i64,
        bytes: &[u8],
        original: u32,
    ) -> io::Result<()> {
        let i = iface as usize;
        if i >= self.frames.len() {
            return Err(invalid(format!(
                "frame of interface {iface}, which was not added"
            )));
        }
        let ts =
            u64::try_from(stamp_ns).map_err(|_| invalid(format!("negative stamp {stamp_ns}")))?;
        let len =
            u32::try_from(bytes.len()).map_err(|_| invalid("frame of 4 GiB or more".into()))?;
        let mut epb = Vec::with_capacity(bytes.len() + 24);
        epb.extend_from_slice(&iface.to_le_bytes());
        epb.extend_from_slice(&((ts >> 32) as u32).to_le_bytes());
        epb.extend_from_slice(&(ts as u32).to_le_bytes());
        epb.extend_from_slice(&len.to_le_bytes());
        epb.extend_from_slice(&original.max(len).to_le_bytes());
        epb.extend_from_slice(bytes);
        epb.resize(epb.len() + pad4(bytes.len()), 0);
        self.put(&blocks::wrap(EPB, &epb))?;
        self.frames[i] += 1;
        Ok(())
    }

    /// Frames written so far per interface id.
    #[must_use]
    pub fn frames(&self) -> &[u64] {
        &self.frames
    }

    /// Writes the `stats` block and returns the output.
    ///
    /// # Errors
    /// I/O errors of the output.
    pub fn finish(mut self, stats: &Stats) -> io::Result<W> {
        self.put(&blocks::block(
            blocks::KIND_STATS,
            &blocks::stats_tlvs(stats),
        ))?;
        Ok(self.out)
    }
}
