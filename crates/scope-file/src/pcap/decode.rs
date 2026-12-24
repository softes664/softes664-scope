// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! Decoder of a classic pcap file: the libpcap format of the IETF pcap draft
//! (draft-ietf-opsawg-pcap), either byte order, us or ns stamps.
//!
//! [`decode`] gives the file header, every whole record and whether the file ends inside one more.
//! Only a file that has no pcap header, or whose link type is not Ethernet, is a [`PcapError`]; the
//! format version, the FCS bits of the link type field, the original length and a stamp fraction of
//! a second or more are not judged. [`decode_header`] and [`decode_record_header`] are the two
//! steps a reader of a byte stream uses.

use std::fmt;

use scope_decode::bytes::{be32, le32};

/// Length of the file header.
pub const HEADER_LEN: usize = 24;

/// Length of a record header.
pub const RECORD_HEADER_LEN: usize = 16;

/// Magic of a file with us stamps, as its writer's `u32`.
pub const MAGIC_US: u32 = 0xA1B2_C3D4;

/// Magic of a file with ns stamps, as its writer's `u32`.
pub const MAGIC_NS: u32 = 0xA1B2_3C4D;

/// Link-layer type Ethernet.
pub const LINKTYPE_ETHERNET: u32 = 1;

/// The link-layer type in the link type field: its low 16 bits.
pub const LINKTYPE_MASK: u32 = 0x0000_FFFF;

/// Nanoseconds in a second.
const NS_PER_S: u32 = 1_000_000_000;

/// Nanoseconds in a microsecond.
const NS_PER_US: i64 = 1000;

/// Offset of the snap length in the file header.
const AT_SNAPLEN: usize = 16;

/// Offset of the link type field in the file header.
const AT_LINKTYPE: usize = 20;

/// Why a file is not a classic pcap of Ethernet frames.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PcapError {
    /// Shorter than the 24-byte file header.
    Short,
    /// The first 4 bytes are no pcap magic in either byte order (the value read big-endian).
    Magic(u32),
    /// A link-layer type other than Ethernet (1).
    LinkType(u32),
}

impl fmt::Display for PcapError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Short => write!(f, "pcap file shorter than its 24-byte header"),
            Self::Magic(m) => write!(f, "not a pcap file (magic 0x{m:08x})"),
            Self::LinkType(l) => write!(f, "pcap link type {l}, expected Ethernet (1)"),
        }
    }
}

impl std::error::Error for PcapError {}

/// The file header.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PcapHeader {
    /// The file is big-endian.
    pub big_endian: bool,
    /// Stamps are in ns (magic `MAGIC_NS`); else in us.
    pub nanos: bool,
    /// Snap length.
    pub snaplen: u32,
    /// Link-layer type (the field's low 16 bits).
    pub linktype: u32,
}

/// A record header.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RecordHeader {
    /// Stamp, whole seconds.
    pub sec: u32,
    /// Stamp, fraction of a second in us or ns (as the magic says).
    pub frac: u32,
    /// Captured length: the bytes of the record's data.
    pub caplen: u32,
    /// Original length: the frame's length on the link.
    pub origlen: u32,
}

impl RecordHeader {
    /// The stamp in ns since the epoch, the fraction read as ns (`nanos`) or us.
    ///
    /// The value fits in an `i64` for every `sec` and `frac` (at most about 4.3e18 ns), so the
    /// saturating steps never saturate.
    #[must_use]
    pub fn stamp_ns(&self, nanos: bool) -> i64 {
        let scale = if nanos { 1 } else { NS_PER_US };
        i64::from(self.sec)
            .saturating_mul(i64::from(NS_PER_S))
            .saturating_add(i64::from(self.frac).saturating_mul(scale))
    }
}

/// One whole record of a file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Record<'a> {
    /// The stamp in ns since the epoch.
    pub stamp_ns: i64,
    /// The captured bytes.
    pub data: &'a [u8],
}

/// A decoded file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Capture<'a> {
    /// The file header.
    pub header: PcapHeader,
    /// The whole records, in file order.
    pub records: Vec<Record<'a>>,
    /// The file ends inside a record after them.
    pub truncated: bool,
}

/// The file header from the first 24 bytes of `b`.
///
/// # Errors
/// `Short` when `b` holds fewer than 24 bytes, `Magic` when it begins with no pcap magic. The
/// link type is not judged here.
pub fn decode_header(b: &[u8]) -> Result<PcapHeader, PcapError> {
    let head = b.get(..HEADER_LEN).ok_or(PcapError::Short)?;
    let first = le32(head, 0).ok_or(PcapError::Short)?;
    let (big_endian, nanos) = magic(first).ok_or(PcapError::Magic(first.swap_bytes()))?;
    let read32 = |at| word(big_endian, head, at).ok_or(PcapError::Short);
    Ok(PcapHeader {
        big_endian,
        nanos,
        snaplen: read32(AT_SNAPLEN)?,
        linktype: read32(AT_LINKTYPE)? & LINKTYPE_MASK,
    })
}

/// The record header at the start of `b`, in the byte order of `header`; `None` when `b` holds
/// fewer than 16 bytes.
#[must_use]
pub fn decode_record_header(header: &PcapHeader, b: &[u8]) -> Option<RecordHeader> {
    let read32 = |at| word(header.big_endian, b, at);
    Some(RecordHeader {
        sec: read32(0)?,
        frac: read32(4)?,
        caplen: read32(8)?,
        origlen: read32(12)?,
    })
}

/// Decodes a classic pcap file of Ethernet frames.
///
/// # Errors
/// `Short` and `Magic` as `decode_header`; `LinkType` when the link-layer type is not Ethernet.
pub fn decode(data: &[u8]) -> Result<Capture<'_>, PcapError> {
    let header = decode_header(data)?;
    if header.linktype != LINKTYPE_ETHERNET {
        return Err(PcapError::LinkType(header.linktype));
    }
    let mut truncated = false;
    let mut records = Vec::new();
    let mut offset = HEADER_LEN;
    while let Some(rest) = data.get(offset..).filter(|r| !r.is_empty()) {
        let record = decode_record_header(&header, rest).and_then(|rh| {
            let len = usize::try_from(rh.caplen).ok()?;
            let bytes = rest.get(RECORD_HEADER_LEN..)?.get(..len)?;
            Some((rh, bytes))
        });
        let Some((rh, bytes)) = record else {
            truncated = true;
            break;
        };
        records.push(Record {
            stamp_ns: rh.stamp_ns(header.nanos),
            data: bytes,
        });
        // The record lies within `data`, so its end is at most `data.len()`.
        offset = offset
            .saturating_add(RECORD_HEADER_LEN)
            .saturating_add(bytes.len());
    }
    Ok(Capture {
        header,
        records,
        truncated,
    })
}

/// Byte order (true: big-endian) and stamp precision (true: ns) of the first 4 bytes read
/// little-endian; `None` for no pcap magic.
fn magic(le: u32) -> Option<(bool, bool)> {
    match le {
        MAGIC_US => Some((false, false)),
        MAGIC_NS => Some((false, true)),
        m if m == MAGIC_US.swap_bytes() => Some((true, false)),
        m if m == MAGIC_NS.swap_bytes() => Some((true, true)),
        _ => None,
    }
}

/// The `u32` at `at` of `b` in the file's byte order.
fn word(big_endian: bool, b: &[u8], at: usize) -> Option<u32> {
    if big_endian { be32(b, at) } else { le32(b, at) }
}

#[cfg(test)]
mod tests;
