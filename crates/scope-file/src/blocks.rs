// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! Our custom pcapng blocks `meta`, `table` and `stats` (`docs/file-format.md`).
//!
//! A custom block is type `0x00000BAD`, PEN u32, then our payload: `kind u16`, `reserved u16`
//! and TLVs `tag u16, flags u16, len u32, value, pad to 4`. Unknown tags and kinds are skipped.

use std::fmt;

use scope_core::model::{LbSource, Meta, Net};

/// Custom block type ("may be copied").
pub const BLOCK_TYPE: u32 = 0x0000_0BAD;
/// Private Enterprise Number: 0, a placeholder until a PEN is registered.
pub const PEN: u32 = 0;
/// Format version written in `meta` tag 1.
pub const FORMAT_VERSION: u16 = 1;

/// Kind of the run's metadata block.
pub const KIND_META: u16 = 1;
/// Kind of the configuration table block.
pub const KIND_TABLE: u16 = 2;
/// Kind of the end-of-capture statistics block.
pub const KIND_STATS: u16 = 3;

/// Tags of the `meta` block.
pub mod meta_tag {
    /// Format version, u16.
    pub const VERSION: u16 = 1;
    /// Start time of the capture, i64 UTC ns.
    pub const START: u16 = 2;
    /// Board name, UTF-8.
    pub const BOARD: u16 = 3;
    /// Free note, UTF-8.
    pub const NOTE: u16 = 4;
    /// Timer ticks per ms, u32.
    pub const TPM: u16 = 5;
    /// Network per interface, one byte per interface id (`A`, `B` or [`super::NET_UNKNOWN`]).
    pub const NETS: u16 = 6;
    /// Lb of network A, i64 ns.
    pub const LB_A: u16 = 7;
    /// Lb of network B, i64 ns.
    pub const LB_B: u16 = 8;
    /// Lb source, u8: 0 manual, 1 console.
    pub const LB_SOURCE: u16 = 9;
    /// `late_max` of network A, i64 ns.
    pub const LATE_MAX_A: u16 = 10;
    /// `late_max` of network B, i64 ns.
    pub const LATE_MAX_B: u16 = 11;
    /// Expected period count, u32.
    pub const PERIODS: u16 = 12;
    /// Link speed, u32 Mb/s.
    pub const SPEED: u16 = 13;
    /// Origin, u8: [`super::ORIGIN_CAPTURE`] or [`super::ORIGIN_TRIO`].
    pub const ORIGIN: u16 = 14;
    /// Who stamped the frames, u8: [`super::STAMPS_CARD`], as an absent tag says, or
    /// [`super::STAMPS_COMPUTER`], which is refused. Never written.
    pub const STAMPS: u16 = 15;
}

/// `meta` tag 14: the file was captured (absent tag means the same).
pub const ORIGIN_CAPTURE: u8 = 0;
/// `meta` tag 14: the file was packed from an old trio (no capture statistics).
pub const ORIGIN_TRIO: u8 = 1;
/// `meta` tag 15: the capture cards stamped the frames (absent tag means the same).
pub const STAMPS_CARD: u8 = 0;
/// `meta` tag 15: the computer stamped the frames ([`BlockError::ComputerStamps`]).
pub const STAMPS_COMPUTER: u8 = 1;

/// Tag of the `table` block: the raw table bytes.
pub const TABLE_TAG: u16 = 1;

/// Tags of the `stats` block.
pub mod stats_tag {
    /// Frames written, u64 per interface.
    pub const FRAMES: u16 = 1;
    /// Frames dropped by the capture, u64 per interface.
    pub const DROPS: u16 = 2;
    /// Stop time of the capture, i64 UTC ns.
    pub const STOP: u16 = 3;
    /// Port clock minus interface 0's once every port has had a frame, i64 ns per interface.
    pub const CLOCK_START: u16 = 4;
    /// The same after the streams of all ports have ended, i64 ns per interface.
    pub const CLOCK_STOP: u16 = 5;
    /// Error of one reading of the port clocks, u64 ns.
    pub const CLOCK_ERROR: u16 = 6;
}

/// Byte of `meta` tag 6 for an interface whose network is unknown.
pub const NET_UNKNOWN: u8 = b'?';

/// One TLV of a custom block.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tlv {
    /// Tag of the TLV.
    pub tag: u16,
    /// Value, without padding.
    pub value: Vec<u8>,
}

impl Tlv {
    /// A TLV of `tag` holding `value`.
    #[must_use]
    pub fn new(tag: u16, value: impl Into<Vec<u8>>) -> Self {
        Self {
            tag,
            value: value.into(),
        }
    }
}

/// Clock of each capture port minus interface 0's, read after the first frames and after the last
/// one of a capture (`stats` block).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ClockOffsets {
    /// Offsets once every port has had a frame, ns, in interface id order (the first is 0).
    pub start: Vec<i64>,
    /// Offsets after the streams of all ports have ended, ns, in interface id order.
    pub stop: Vec<i64>,
    /// Error of one reading (either way), ns: the largest of all.
    pub error_ns: u64,
}

/// End-of-capture statistics (`stats` block).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Stats {
    /// Frames written per interface, in interface id order.
    pub frames: Vec<u64>,
    /// Frames dropped per interface (capture drops), in interface id order.
    pub drops: Vec<u64>,
    /// Stop time, UTC ns.
    pub stop_utc_ns: Option<i64>,
    /// Offsets of the port clocks; `None` when they were not read.
    pub clocks: Option<ClockOffsets>,
}

/// Why a custom block of ours cannot be read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BlockError {
    /// A TLV runs past its block, or a known tag has a value of the wrong length or range.
    Tlv {
        /// Kind of the block.
        kind: u16,
        /// Tag of the TLV.
        tag: u16,
    },
    /// The payload is shorter than PEN, kind and reserved.
    Short,
    /// `meta` names a format version this reader does not know.
    Version(u16),
    /// `meta` says that the computer stamped the frames, not the capture cards.
    ComputerStamps,
}

impl fmt::Display for BlockError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Tlv { kind, tag } => write!(
                f,
                "custom block {}: tag {tag} has a bad length or value",
                kind_name(*kind)
            ),
            Self::Short => write!(f, "custom block shorter than its PEN and kind"),
            Self::Version(v) => write!(
                f,
                "file format version {v}, this program reads version {FORMAT_VERSION}"
            ),
            Self::ComputerStamps => write!(
                f,
                "the computer stamped these frames, not a capture card: their times are too \
                 coarse to judge the schedule by, so the file is not opened (any program that \
                 reads pcapng shows its frames)"
            ),
        }
    }
}

impl std::error::Error for BlockError {}

fn kind_name(kind: u16) -> String {
    match kind {
        KIND_META => "meta".into(),
        KIND_TABLE => "table".into(),
        KIND_STATS => "stats".into(),
        k => format!("kind {k}"),
    }
}

/// Padding to a multiple of 4.
pub(crate) const fn pad4(n: usize) -> usize {
    (4 - n % 4) % 4
}

/// The whole custom block (type, lengths, PEN, kind, TLVs).
///
/// # Panics
/// When the block would reach 4 GiB.
#[must_use]
pub fn block(kind: u16, tlvs: &[Tlv]) -> Vec<u8> {
    let mut body = Vec::new();
    body.extend_from_slice(&PEN.to_le_bytes());
    body.extend_from_slice(&kind.to_le_bytes());
    body.extend_from_slice(&0u16.to_le_bytes());
    for t in tlvs {
        let len = u32::try_from(t.value.len()).expect("TLV value under 4 GiB");
        body.extend_from_slice(&t.tag.to_le_bytes());
        body.extend_from_slice(&0u16.to_le_bytes());
        body.extend_from_slice(&len.to_le_bytes());
        body.extend_from_slice(&t.value);
        body.resize(body.len() + pad4(t.value.len()), 0);
    }
    wrap(BLOCK_TYPE, &body)
}

/// A pcapng block of `block_type` around `body` (already padded to 4).
///
/// # Panics
/// When the block would reach 4 GiB.
#[must_use]
pub fn wrap(block_type: u32, body: &[u8]) -> Vec<u8> {
    debug_assert_eq!(body.len() % 4, 0);
    let len = u32::try_from(body.len() + 12).expect("block under 4 GiB");
    let mut b = Vec::with_capacity(body.len() + 12);
    b.extend_from_slice(&block_type.to_le_bytes());
    b.extend_from_slice(&len.to_le_bytes());
    b.extend_from_slice(body);
    b.extend_from_slice(&len.to_le_bytes());
    b
}

/// Little-endian u16 at `p`.
pub(crate) fn u16_at(d: &[u8], p: usize) -> u16 {
    u16::from_le_bytes([d[p], d[p + 1]])
}

/// Little-endian u32 at `p`.
pub(crate) fn u32_at(d: &[u8], p: usize) -> u32 {
    u32::from_le_bytes([d[p], d[p + 1], d[p + 2], d[p + 3]])
}

/// Kind and TLVs of a custom block body (the bytes between the length and the trailing length);
/// `None` for another PEN's block.
///
/// # Errors
/// `BlockError` when the body is too short or a TLV runs past it.
pub fn parse(body: &[u8]) -> Result<Option<(u16, Vec<Tlv>)>, BlockError> {
    if body.len() < 4 {
        return Err(BlockError::Short);
    }
    if u32_at(body, 0) != PEN {
        return Ok(None);
    }
    if body.len() < 8 {
        return Err(BlockError::Short);
    }
    let kind = u16_at(body, 4);
    let mut tlvs = Vec::new();
    let mut p = 8;
    // Trailing zero padding shorter than a TLV header is tolerated.
    while p + 8 <= body.len() {
        let tag = u16_at(body, p);
        let len = u32_at(body, p + 4) as usize;
        let start = p + 8;
        let end = start
            .checked_add(len)
            .filter(|&e| e <= body.len())
            .ok_or(BlockError::Tlv { kind, tag })?;
        tlvs.push(Tlv::new(tag, &body[start..end]));
        p = end + pad4(len);
    }
    Ok(Some((kind, tlvs)))
}

/// TLVs of the `meta` block; `nets` is the network per interface id.
#[must_use]
pub fn meta_tlvs(meta: &Meta, nets: &[Option<Net>]) -> Vec<Tlv> {
    use meta_tag as t;
    let mut v = vec![Tlv::new(t::VERSION, FORMAT_VERSION.to_le_bytes())];
    let i64s = |v: &mut Vec<Tlv>, tag, x: Option<i64>| {
        if let Some(x) = x {
            v.push(Tlv::new(tag, x.to_le_bytes()));
        }
    };
    let u32s = |v: &mut Vec<Tlv>, tag, x: Option<u32>| {
        if let Some(x) = x {
            v.push(Tlv::new(tag, x.to_le_bytes()));
        }
    };
    i64s(&mut v, t::START, meta.start_utc_ns);
    if let Some(b) = &meta.board {
        v.push(Tlv::new(t::BOARD, b.as_bytes()));
    }
    if let Some(n) = &meta.note {
        v.push(Tlv::new(t::NOTE, n.as_bytes()));
    }
    u32s(&mut v, t::TPM, meta.tpm);
    if !nets.is_empty() {
        let b: Vec<u8> = nets
            .iter()
            .map(|n| match n {
                Some(Net::A) => b'A',
                Some(Net::B) => b'B',
                None => NET_UNKNOWN,
            })
            .collect();
        v.push(Tlv::new(t::NETS, b));
    }
    i64s(&mut v, t::LB_A, meta.lb_a_ns);
    i64s(&mut v, t::LB_B, meta.lb_b_ns);
    if let Some(s) = meta.lb_source {
        v.push(Tlv::new(
            t::LB_SOURCE,
            [match s {
                LbSource::Manual => 0,
                LbSource::Console => 1,
            }],
        ));
    }
    i64s(&mut v, t::LATE_MAX_A, meta.late_max_a_ns);
    i64s(&mut v, t::LATE_MAX_B, meta.late_max_b_ns);
    u32s(&mut v, t::PERIODS, meta.periods);
    u32s(&mut v, t::SPEED, meta.speed_mbps);
    if meta.from_trio {
        v.push(Tlv::new(t::ORIGIN, [ORIGIN_TRIO]));
    }
    v
}

/// Value of a known tag as `N` bytes.
fn fixed<const N: usize>(kind: u16, t: &Tlv) -> Result<[u8; N], BlockError> {
    t.value
        .as_slice()
        .try_into()
        .map_err(|_| BlockError::Tlv { kind, tag: t.tag })
}

fn text(kind: u16, t: &Tlv) -> Result<String, BlockError> {
    String::from_utf8(t.value.clone()).map_err(|_| BlockError::Tlv { kind, tag: t.tag })
}

/// Run values and network per interface id of a `meta` block.
///
/// # Errors
/// `BlockError` on a known tag of the wrong length or value, an unknown format version, or frames
/// that the computer stamped.
pub fn decode_meta(tlvs: &[Tlv]) -> Result<(Meta, Vec<Option<Net>>), BlockError> {
    use meta_tag as t;
    const K: u16 = KIND_META;
    let mut m = Meta::default();
    let mut nets = Vec::new();
    for x in tlvs {
        let i64v = || fixed::<8>(K, x).map(i64::from_le_bytes);
        let u32v = || fixed::<4>(K, x).map(u32::from_le_bytes);
        match x.tag {
            t::VERSION => {
                let v = u16::from_le_bytes(fixed::<2>(K, x)?);
                if v != FORMAT_VERSION {
                    return Err(BlockError::Version(v));
                }
            }
            t::START => m.start_utc_ns = Some(i64v()?),
            t::BOARD => m.board = Some(text(K, x)?),
            t::NOTE => m.note = Some(text(K, x)?),
            t::TPM => m.tpm = Some(u32v()?),
            t::NETS => {
                nets = x
                    .value
                    .iter()
                    .map(|b| match b {
                        b'A' => Some(Net::A),
                        b'B' => Some(Net::B),
                        _ => None,
                    })
                    .collect();
            }
            t::LB_A => m.lb_a_ns = Some(i64v()?),
            t::LB_B => m.lb_b_ns = Some(i64v()?),
            t::LB_SOURCE => {
                m.lb_source = Some(match fixed::<1>(K, x)? {
                    [0] => LbSource::Manual,
                    [1] => LbSource::Console,
                    _ => {
                        return Err(BlockError::Tlv {
                            kind: K,
                            tag: x.tag,
                        });
                    }
                });
            }
            t::LATE_MAX_A => m.late_max_a_ns = Some(i64v()?),
            t::LATE_MAX_B => m.late_max_b_ns = Some(i64v()?),
            t::PERIODS => m.periods = Some(u32v()?),
            t::SPEED => m.speed_mbps = Some(u32v()?),
            t::ORIGIN => {
                m.from_trio = match fixed::<1>(K, x)? {
                    [ORIGIN_CAPTURE] => false,
                    [ORIGIN_TRIO] => true,
                    _ => {
                        return Err(BlockError::Tlv {
                            kind: K,
                            tag: x.tag,
                        });
                    }
                };
            }
            t::STAMPS => match fixed::<1>(K, x)? {
                [STAMPS_CARD] => {}
                [STAMPS_COMPUTER] => return Err(BlockError::ComputerStamps),
                _ => {
                    return Err(BlockError::Tlv {
                        kind: K,
                        tag: x.tag,
                    });
                }
            },
            _ => {}
        }
    }
    Ok((m, nets))
}

/// Raw table bytes of a `table` block (`None` without tag 1).
#[must_use]
pub fn decode_table(tlvs: &[Tlv]) -> Option<Vec<u8>> {
    tlvs.iter()
        .rev()
        .find(|t| t.tag == TABLE_TAG)
        .map(|t| t.value.clone())
}

fn u64s(v: &[u64]) -> Vec<u8> {
    v.iter().flat_map(|x| x.to_le_bytes()).collect()
}

fn i64s(v: &[i64]) -> Vec<u8> {
    v.iter().flat_map(|x| x.to_le_bytes()).collect()
}

/// TLVs of the `stats` block (empty per-interface lists are left out).
#[must_use]
pub fn stats_tlvs(stats: &Stats) -> Vec<Tlv> {
    use stats_tag as t;
    let mut v = Vec::new();
    if !stats.frames.is_empty() {
        v.push(Tlv::new(t::FRAMES, u64s(&stats.frames)));
    }
    if !stats.drops.is_empty() {
        v.push(Tlv::new(t::DROPS, u64s(&stats.drops)));
    }
    if let Some(s) = stats.stop_utc_ns {
        v.push(Tlv::new(t::STOP, s.to_le_bytes()));
    }
    if let Some(c) = &stats.clocks {
        v.push(Tlv::new(t::CLOCK_START, i64s(&c.start)));
        v.push(Tlv::new(t::CLOCK_STOP, i64s(&c.stop)));
        v.push(Tlv::new(t::CLOCK_ERROR, c.error_ns.to_le_bytes()));
    }
    v
}

/// Value of a known tag of block `kind` as a list of 8-byte values.
fn list(kind: u16, t: &Tlv) -> Result<&[[u8; 8]], BlockError> {
    match t.value.as_chunks::<8>() {
        (values, []) => Ok(values),
        _ => Err(BlockError::Tlv { kind, tag: t.tag }),
    }
}

/// Statistics of a `stats` block; [`Stats::clocks`] is `None` unless all three of its tags are
/// there.
///
/// # Errors
/// `BlockError` on a known tag of the wrong length.
pub fn decode_stats(tlvs: &[Tlv]) -> Result<Stats, BlockError> {
    use stats_tag as t;
    const K: u16 = KIND_STATS;
    let unsigned = |x| -> Result<Vec<u64>, BlockError> {
        Ok(list(K, x)?.iter().map(|v| u64::from_le_bytes(*v)).collect())
    };
    let signed = |x| -> Result<Vec<i64>, BlockError> {
        Ok(list(K, x)?.iter().map(|v| i64::from_le_bytes(*v)).collect())
    };
    let mut s = Stats::default();
    let (mut start, mut stop, mut error_ns) = (None, None, None);
    for x in tlvs {
        match x.tag {
            t::FRAMES => s.frames = unsigned(x)?,
            t::DROPS => s.drops = unsigned(x)?,
            t::STOP => s.stop_utc_ns = Some(i64::from_le_bytes(fixed::<8>(K, x)?)),
            t::CLOCK_START => start = Some(signed(x)?),
            t::CLOCK_STOP => stop = Some(signed(x)?),
            t::CLOCK_ERROR => error_ns = Some(u64::from_le_bytes(fixed::<8>(K, x)?)),
            _ => {}
        }
    }
    if let (Some(start), Some(stop), Some(error_ns)) = (start, stop, error_ns) {
        s.clocks = Some(ClockOffsets {
            start,
            stop,
            error_ns,
        });
    }
    Ok(s)
}
