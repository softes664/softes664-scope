// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! Writer of a classic pcap file of whole Ethernet frames, little-endian with ns stamps:
//! [`file_header`], then one [`push_record`] per frame. It does no I/O.

use std::fmt;

use super::decode::{HEADER_LEN, LINKTYPE_ETHERNET, MAGIC_NS};

/// Format version, major and minor.
const VERSION: [u16; 2] = [2, 4];

/// Snap length in the file header, the most bytes of a frame: that of the usual capture programs.
pub const SNAPLEN: u32 = 262_144;

/// Nanoseconds in a second.
const NS_PER_S: i64 = 1_000_000_000;

/// Why a frame cannot be a record.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecordError {
    /// Its stamp, ns since the epoch, does not fit: before 1970 or after 2106.
    Stamp(i64),
    /// It has more than [`SNAPLEN`] bytes.
    Length(usize),
}

impl fmt::Display for RecordError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Stamp(ns) => write!(f, "a pcap file cannot hold the time stamp {ns} ns"),
            Self::Length(n) => write!(f, "a frame of {n} bytes, above the {SNAPLEN} of a pcap"),
        }
    }
}

impl std::error::Error for RecordError {}

/// The header every file begins with.
#[must_use]
pub fn file_header() -> [u8; HEADER_LEN] {
    let mut head = [0; HEADER_LEN];
    head[..4].copy_from_slice(&MAGIC_NS.to_le_bytes());
    head[4..6].copy_from_slice(&VERSION[0].to_le_bytes());
    head[6..8].copy_from_slice(&VERSION[1].to_le_bytes());
    // 8..16: the time zone and the accuracy of the stamps, always 0
    head[16..20].copy_from_slice(&SNAPLEN.to_le_bytes());
    head[20..].copy_from_slice(&LINKTYPE_ETHERNET.to_le_bytes());
    head
}

/// Appends the record of the whole frame `data`, stamped `stamp_ns` since the epoch, to `out`.
///
/// # Errors
/// [`RecordError`]; `out` is as before then.
pub fn push_record(stamp_ns: i64, data: &[u8], out: &mut Vec<u8>) -> Result<(), RecordError> {
    let stamp = |part: i64| u32::try_from(part).map_err(|_| RecordError::Stamp(stamp_ns));
    let sec = stamp(stamp_ns.div_euclid(NS_PER_S))?;
    let frac = stamp(stamp_ns.rem_euclid(NS_PER_S))?;
    let len = u32::try_from(data.len())
        .ok()
        .filter(|len| *len <= SNAPLEN)
        .ok_or(RecordError::Length(data.len()))?;
    for word in [sec, frac, len, len] {
        out.extend_from_slice(&word.to_le_bytes());
    }
    out.extend_from_slice(data);
    Ok(())
}

#[cfg(test)]
mod tests;
