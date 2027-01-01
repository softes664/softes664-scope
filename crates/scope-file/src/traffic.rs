// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The traffic file (`NAME-A.traffic.pcapng`, `NAME-B.traffic.pcapng`): the frames that a sender
//! puts on one network, each with the time it starts. [`write()`] makes one, [`read`] takes no other.
//!
//! It is a little-endian pcapng of a section header, whose comment is the line
//! `softes664-traffic/1 network=... speed=... periods=... frames=... table_sha256=... scenario_sha256=...`,
//! one interface and one enhanced packet block per frame. A frame to be sent with a wrong FCS has
//! the "CRC error" bit in its `epb_flags`; no other frame has an option.

use std::fmt;

use scope_core::frame::Net;
use scope_core::wire::wire_ns;
use scope_decode::crc::crc32;

use crate::blocks::{pad4, wrap};
use crate::pcapng::{
    BYTE_ORDER_MAGIC, EPB, IDB, IF_NAME, IF_TSRESOL, OPT_COMMENT, OPT_END, SHB, SHB_USERAPPL,
    end_options, push_option,
};
use crate::scenario::Planned;
use crate::sum;

/// The latest time of a frame, ns: 2^62.
pub const LATEST_NS: u64 = 1 << 62;
/// The fewest bytes of a frame, without its FCS.
pub const LEAST_BYTES: u16 = 60;
/// The most bytes of a frame, without its FCS.
pub const MOST_BYTES: u16 = 1514;
/// The link speeds a file may have, Mb/s.
pub const SPEEDS_MBPS: [u32; 3] = [10, 100, 1000];

/// First word of the comment.
const MARKER: &str = "softes664-traffic/1";
/// What [`Traffic::tool`] begins with, before the version.
const TOOL: &str = "scope-traffic ";
/// `scenario_sha256` without a scenario.
const NO_SCENARIO: &str = "none";
/// Link type Ethernet.
const ETHERNET: u16 = 1;
/// `if_tsresol`: 10^-9 s.
const NANOSECONDS: u8 = 9;
/// Option code of `epb_flags`.
const EPB_FLAGS: u16 = 2;
/// `epb_flags` of a frame with a wrong FCS: bit 24, "CRC error", alone.
const CRC_ERROR: u32 = 1 << 24;
/// Bytes of the shortest block: its type and its two lengths.
const MIN_BLOCK_LEN: u32 = 12;

/// The traffic of one network: what a traffic file holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Traffic {
    /// The network the frames are for.
    pub net: Net,
    /// The link speed, Mb/s: one of [`SPEEDS_MBPS`].
    pub speed_mbps: u32,
    /// The schedule periods asked for, from 1.
    pub periods: u64,
    /// The program that made the traffic: `scope-traffic VERSION`, the version one word of ASCII.
    pub tool: String,
    /// SHA-256 of the configuration table file.
    pub table_sha256: [u8; 32],
    /// SHA-256 of the scenario file; `None` for traffic without a scenario.
    pub scenario_sha256: Option<[u8; 32]>,
    /// The frames, in the order they are sent.
    pub frames: Vec<Frame>,
}

/// A frame of a [`Traffic`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frame {
    /// When its preamble starts, ns from the begin common to both networks; at most [`LATEST_NS`].
    pub t_ns: u64,
    /// Its bytes from the destination address on, without the FCS: [`LEAST_BYTES`] to [`MOST_BYTES`].
    pub bytes: Vec<u8>,
    /// It is to be sent with the FCS [`wrong_fcs`].
    pub bad_fcs: bool,
}

impl Frame {
    /// The frame `p` as a traffic file holds it.
    ///
    /// # Errors
    /// `p` is planned before the begin; the text names its time.
    pub fn planned(p: Planned) -> Result<Self, String> {
        let t_ns = u64::try_from(p.t_ns).map_err(|_| format!("a frame at {} ns", p.t_ns))?;
        Ok(Self {
            t_ns,
            bytes: p.bytes,
            bad_fcs: p.bad_fcs,
        })
    }
}

/// Why bytes are no traffic file, or a [`Traffic`] cannot be one.
///
/// `at` is the offset of a block in the file, `frame` a place in [`Traffic::frames`], from 0.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrafficError {
    /// The file ends where a block has to begin, or inside it.
    Cut {
        /// Offset of the block.
        at: u64,
    },
    /// A block of another type than the one that has its place there.
    Kind {
        /// Offset of the block.
        at: u64,
        /// Its type.
        found: u32,
        /// The type it has to have.
        want: u32,
    },
    /// A length that no block has.
    BlockLength {
        /// Offset of the block.
        at: u64,
        /// The length at its start.
        len: u32,
    },
    /// The two lengths of a block differ.
    BlockLengths {
        /// Offset of the block.
        at: u64,
        /// The length at its start.
        first: u32,
        /// The length at its end.
        last: u32,
    },
    /// A block that is too short for its fields, its frame or its options.
    Short {
        /// Offset of the block.
        at: u64,
    },
    /// Padding that is not zero.
    Padding {
        /// Offset of the block.
        at: u64,
    },
    /// Other options than the block has to have, or in another order.
    Options {
        /// Offset of the block.
        at: u64,
    },
    /// The byte-order magic is not that of a little-endian section.
    ByteOrder(u32),
    /// A version of the section other than 1.0.
    Version(u16, u16),
    /// The section gives its length.
    SectionLength(i64),
    /// The comment of the section header does not begin with `softes664-traffic/1`.
    Marker,
    /// This field of the comment is not in its place, or its value is malformed.
    Field(&'static str),
    /// The comment goes on after its last field.
    AfterFields,
    /// The program is not `scope-traffic VERSION`.
    Tool,
    /// A link speed that is none of [`SPEEDS_MBPS`].
    Speed(u32),
    /// No schedule period.
    Periods,
    /// The comment gives another number of frames than the file has.
    Count {
        /// The number in the comment.
        told: u64,
        /// The packet blocks of the file.
        found: u64,
    },
    /// The link type of the interface is not Ethernet (1).
    LinkType {
        /// Offset of the block.
        at: u64,
        /// The link type.
        found: u16,
    },
    /// The interface has a snap length.
    SnapLength {
        /// Offset of the block.
        at: u64,
        /// The snap length.
        found: u32,
    },
    /// The name of the interface is not the network of the comment.
    InterfaceName {
        /// Offset of the block.
        at: u64,
    },
    /// The unit of the time stamps is not 1 ns.
    Resolution {
        /// Offset of the block.
        at: u64,
    },
    /// A frame of another interface than 0.
    Interface {
        /// Offset of the block.
        at: u64,
        /// The interface.
        found: u32,
    },
    /// The captured and the original length of a frame differ.
    OriginalLength {
        /// Offset of the block.
        at: u64,
        /// The captured length.
        captured: u32,
        /// The original length.
        original: u32,
    },
    /// `epb_flags` with another value than the "CRC error" bit alone.
    Flags {
        /// Offset of the block.
        at: u64,
    },
    /// A frame shorter than [`LEAST_BYTES`] or longer than [`MOST_BYTES`].
    Length {
        /// Place of the frame.
        frame: usize,
        /// Its bytes.
        len: usize,
    },
    /// A frame later than [`LATEST_NS`].
    Time {
        /// Place of the frame.
        frame: usize,
        /// Its time, ns.
        t_ns: u64,
    },
    /// A frame that does not start later than the one before it.
    NotRising {
        /// Place of the frame.
        frame: usize,
        /// Its time, ns.
        t_ns: u64,
    },
    /// A frame that starts before the one before it has ended, with its FCS and the gap.
    Overlap {
        /// Place of the frame.
        frame: usize,
        /// Its time, ns.
        t_ns: u64,
        /// The earliest time it could have, ns.
        free_ns: u64,
    },
}

impl fmt::Display for TrafficError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Cut { at } => write!(f, "the file ends before the end of the block at byte {at}"),
            Self::Kind { at, found, want } => write!(
                f,
                "block at byte {at}: type 0x{found:08x}, expected 0x{want:08x}"
            ),
            Self::BlockLength { at, len } => {
                write!(f, "block at byte {at}: a length of {len} bytes")
            }
            Self::BlockLengths { at, first, last } => write!(
                f,
                "block at byte {at}: its two lengths differ ({first} and {last})"
            ),
            Self::Short { at } => write!(f, "block at byte {at}: too short for what is in it"),
            Self::Padding { at } => write!(f, "block at byte {at}: padding that is not zero"),
            Self::Options { at } => write!(
                f,
                "block at byte {at}: not the options that a traffic file has there"
            ),
            Self::ByteOrder(magic) => write!(
                f,
                "byte-order magic 0x{magic:08x}, expected 0x{BYTE_ORDER_MAGIC:08x}"
            ),
            Self::Version(major, minor) => {
                write!(f, "pcapng version {major}.{minor}, expected 1.0")
            }
            Self::SectionLength(len) => write!(f, "section length {len}, expected -1"),
            Self::Marker => write!(f, "the comment does not begin with `{MARKER}`"),
            Self::Field(name) => write!(
                f,
                "comment: `{name}` is not in its place or has a malformed value"
            ),
            Self::AfterFields => write!(f, "comment: more than its fields"),
            Self::Tool => write!(f, "the program is not `{TOOL}VERSION`"),
            Self::Speed(mbps) => write!(f, "speed {mbps} Mb/s, expected 10, 100 or 1000"),
            Self::Periods => write!(f, "0 periods, expected 1 or more"),
            Self::Count { told, found } => {
                write!(f, "{found} frames, but the comment gives {told}")
            }
            Self::LinkType { at, found } => write!(
                f,
                "interface at byte {at}: link type {found}, expected Ethernet (1)"
            ),
            Self::SnapLength { at, found } => {
                write!(f, "interface at byte {at}: snap length {found}, expected 0")
            }
            Self::InterfaceName { at } => write!(
                f,
                "interface at byte {at}: its name is not the network of the comment"
            ),
            Self::Resolution { at } => {
                write!(f, "interface at byte {at}: its time stamps are not in ns")
            }
            Self::Interface { at, found } => {
                write!(f, "frame at byte {at}: interface {found}, expected 0")
            }
            Self::OriginalLength {
                at,
                captured,
                original,
            } => write!(
                f,
                "frame at byte {at}: captured length {captured}, original length {original}"
            ),
            Self::Flags { at } => write!(
                f,
                "frame at byte {at}: flags other than 0x{CRC_ERROR:08x} (a wrong FCS)"
            ),
            Self::Length { frame, len } => write!(
                f,
                "frame {frame}: {len} bytes without FCS, expected {LEAST_BYTES} to {MOST_BYTES}"
            ),
            Self::Time { frame, t_ns } => {
                write!(
                    f,
                    "frame {frame}: at {t_ns} ns, the latest is {LATEST_NS} ns"
                )
            }
            Self::NotRising { frame, t_ns } => write!(
                f,
                "frame {frame}: at {t_ns} ns, not later than the frame before it"
            ),
            Self::Overlap {
                frame,
                t_ns,
                free_ns,
            } => write!(
                f,
                "frame {frame}: at {t_ns} ns, but the frame before it takes the wire until {free_ns} ns"
            ),
        }
    }
}

impl std::error::Error for TrafficError {}

/// The FCS of a frame [`Frame::bad_fcs`] of `bytes`, in the order it is sent: the right one with every
/// bit inverted, least significant byte first.
#[must_use]
pub fn wrong_fcs(bytes: &[u8]) -> [u8; 4] {
    (!crc32(bytes)).to_le_bytes()
}

/// The traffic file of `traffic`; the same traffic gives the same bytes.
///
/// # Errors
/// [`TrafficError`] when `traffic` breaks a rule that [`read`] holds a file to.
pub fn write(traffic: &Traffic) -> Result<Vec<u8>, TrafficError> {
    check(traffic)?;
    let mut section = Vec::new();
    section.extend_from_slice(&BYTE_ORDER_MAGIC.to_le_bytes());
    section.extend_from_slice(&1u16.to_le_bytes());
    section.extend_from_slice(&0u16.to_le_bytes());
    section.extend_from_slice(&(-1i64).to_le_bytes());
    push_option(&mut section, OPT_COMMENT, comment(traffic).as_bytes());
    push_option(&mut section, SHB_USERAPPL, traffic.tool.as_bytes());
    end_options(&mut section);
    let mut file = wrap(SHB, &section);

    let mut interface = Vec::new();
    interface.extend_from_slice(&ETHERNET.to_le_bytes());
    interface.extend_from_slice(&0u16.to_le_bytes()); // reserved
    interface.extend_from_slice(&0u32.to_le_bytes()); // snap length: no limit
    push_option(&mut interface, IF_NAME, traffic.net.name().as_bytes());
    push_option(&mut interface, IF_TSRESOL, &[NANOSECONDS]);
    end_options(&mut interface);
    file.extend(wrap(IDB, &interface));

    for frame in &traffic.frames {
        file.extend(wrap(EPB, &packet_body(frame)));
    }
    Ok(file)
}

/// The body of the packet block of `frame`, whose length [`check`] has seen.
fn packet_body(frame: &Frame) -> Vec<u8> {
    let len = (frame.bytes.len() as u32).to_le_bytes();
    let mut body = Vec::with_capacity(frame.bytes.len() + 36);
    body.extend_from_slice(&0u32.to_le_bytes()); // interface
    body.extend_from_slice(&((frame.t_ns >> 32) as u32).to_le_bytes());
    body.extend_from_slice(&(frame.t_ns as u32).to_le_bytes());
    body.extend_from_slice(&len);
    body.extend_from_slice(&len);
    body.extend_from_slice(&frame.bytes);
    body.resize(body.len() + pad4(frame.bytes.len()), 0);
    if frame.bad_fcs {
        push_option(&mut body, EPB_FLAGS, &CRC_ERROR.to_le_bytes());
        end_options(&mut body);
    }
    body
}

/// The comment of the section header.
fn comment(traffic: &Traffic) -> String {
    let scenario = traffic.scenario_sha256.as_ref();
    format!(
        "{MARKER} network={} speed={} periods={} frames={} table_sha256={} scenario_sha256={}",
        traffic.net.name(),
        traffic.speed_mbps,
        traffic.periods,
        traffic.frames.len(),
        hex(&traffic.table_sha256),
        scenario.map_or_else(|| NO_SCENARIO.to_owned(), hex),
    )
}

/// The SHA-256 of `bytes`, as a traffic file names its table and its scenario.
#[must_use]
pub fn sha256(bytes: &[u8]) -> [u8; 32] {
    sum::of(bytes)
}

/// `sum` as 64 lower case hex digits.
#[must_use]
pub fn hex(sum: &[u8; 32]) -> String {
    let digit = |half| char::from_digit(u32::from(half), 16);
    sum.iter()
        .flat_map(|byte| [byte >> 4, byte & 0xF])
        .filter_map(digit)
        .collect()
}

/// The traffic that the traffic file `data` holds.
///
/// Strict: a file with anything that [`write()`] does not write is refused, but for the reserved field of
/// the interface, which pcapng tells a reader to ignore.
///
/// # Errors
/// [`TrafficError`], the first one in the order of the file. What [`TrafficError::Tool`],
/// [`TrafficError::Speed`], [`TrafficError::Periods`] and the variants with a `frame` say is looked for after
/// all blocks are read.
pub fn read(data: &[u8]) -> Result<Traffic, TrafficError> {
    let mut blocks = Blocks { rest: data, at: 0 };
    let (mut traffic, told) = section(blocks.next(SHB)?)?;
    interface(blocks.next(IDB)?, traffic.net)?;
    while !blocks.rest.is_empty() {
        traffic.frames.push(packet(blocks.next(EPB)?)?);
    }
    let found = traffic.frames.len() as u64;
    if told != found {
        return Err(TrafficError::Count { told, found });
    }
    check(&traffic)?;
    Ok(traffic)
}

/// Checks the values of `traffic`, for [`write()`] and [`read`] alike: program, speed, periods, and of each
/// frame its length and its time.
fn check(traffic: &Traffic) -> Result<(), TrafficError> {
    let version = traffic.tool.strip_prefix(TOOL).unwrap_or_default();
    let word = !version.is_empty() && version.bytes().all(|b| b.is_ascii_graphic());
    // an option holds no more
    if !word || traffic.tool.len() > usize::from(u16::MAX) {
        return Err(TrafficError::Tool);
    }
    let speed = traffic.speed_mbps;
    if !SPEEDS_MBPS.contains(&speed) {
        return Err(TrafficError::Speed(speed));
    }
    if traffic.periods == 0 {
        return Err(TrafficError::Periods);
    }
    // the start of the frame before and the end of what it takes of the wire
    let mut before: Option<(u64, u64)> = None;
    for (frame, Frame { t_ns, bytes, .. }) in traffic.frames.iter().enumerate() {
        let (t_ns, len) = (*t_ns, bytes.len());
        let taken = u16::try_from(len).ok();
        let taken = taken
            .filter(|n| (LEAST_BYTES..=MOST_BYTES).contains(n))
            .ok_or(TrafficError::Length { frame, len })?;
        if t_ns > LATEST_NS {
            return Err(TrafficError::Time { frame, t_ns });
        }
        if let Some((start, free_ns)) = before {
            if t_ns <= start {
                return Err(TrafficError::NotRising { frame, t_ns });
            }
            if t_ns < free_ns {
                return Err(TrafficError::Overlap {
                    frame,
                    t_ns,
                    free_ns,
                });
            }
        }
        let wire = wire_ns(taken, Some(speed)).ok_or(TrafficError::Speed(speed))?;
        before = Some((t_ns, t_ns.saturating_add_signed(wire)));
    }
    Ok(())
}

/// Reads the section header: the traffic without its frames, and how many the comment gives.
fn section(mut block: Fields) -> Result<(Traffic, u64), TrafficError> {
    let at = block.at;
    let magic = block.u32()?;
    if magic != BYTE_ORDER_MAGIC {
        return Err(TrafficError::ByteOrder(magic));
    }
    let version = (block.u16()?, block.u16()?);
    if version != (1, 0) {
        return Err(TrafficError::Version(version.0, version.1));
    }
    let len = i64::from_le_bytes(block.take()?);
    if len != -1 {
        return Err(TrafficError::SectionLength(len));
    }
    let [(OPT_COMMENT, comment), (SHB_USERAPPL, tool)] = block.options()?[..] else {
        return Err(TrafficError::Options { at });
    };
    let comment = str::from_utf8(comment).map_err(|_| TrafficError::Marker)?;
    let tool = str::from_utf8(tool).map_err(|_| TrafficError::Tool)?;
    parse_comment(comment, tool)
}

/// Reads the comment of a file that `tool` made, as [`section`] gives it.
fn parse_comment(comment: &str, tool: &str) -> Result<(Traffic, u64), TrafficError> {
    let mut words = comment.split(' ');
    if words.next() != Some(MARKER) {
        return Err(TrafficError::Marker);
    }
    // the value of the next word, which has to be `NAME=VALUE`
    let mut value = |name: &'static str| {
        let word = words.next().and_then(|w| w.strip_prefix(name));
        word.and_then(|w| w.strip_prefix('='))
            .ok_or(TrafficError::Field(name))
    };
    let number = |name, word| decimal(word).ok_or(TrafficError::Field(name));
    let net = match value("network")? {
        "A" => Net::A,
        "B" => Net::B,
        _ => return Err(TrafficError::Field("network")),
    };
    let speed = number("speed", value("speed")?)?;
    let speed_mbps = u32::try_from(speed).map_err(|_| TrafficError::Field("speed"))?;
    let periods = number("periods", value("periods")?)?;
    let told = number("frames", value("frames")?)?;
    let table = value("table_sha256")?;
    let table_sha256 = sum(table).ok_or(TrafficError::Field("table_sha256"))?;
    let scenario_sha256 = match value("scenario_sha256")? {
        NO_SCENARIO => None,
        word => Some(sum(word).ok_or(TrafficError::Field("scenario_sha256"))?),
    };
    if words.next().is_some() {
        return Err(TrafficError::AfterFields);
    }
    let traffic = Traffic {
        net,
        speed_mbps,
        periods,
        tool: tool.to_owned(),
        table_sha256,
        scenario_sha256,
        frames: Vec::new(),
    };
    Ok((traffic, told))
}

/// The number that `word` writes with decimal digits alone, without a leading zero.
fn decimal(word: &str) -> Option<u64> {
    let digits = word.bytes().all(|b| b.is_ascii_digit());
    let zero = word.starts_with('0') && word != "0";
    (digits && !zero).then(|| word.parse().ok())?
}

/// The sum that `word` writes as [`hex`] does.
fn sum(word: &str) -> Option<[u8; 32]> {
    let digit = |b: u8| match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        _ => None,
    };
    let (pairs, []) = word.as_bytes().as_chunks::<2>() else {
        return None;
    };
    let bytes: Option<Vec<u8>> = pairs
        .iter()
        .map(|&[high, low]| Some(digit(high)? << 4 | digit(low)?))
        .collect();
    bytes?.try_into().ok()
}

/// Checks the description of the interface, which is that of `net`.
fn interface(mut block: Fields, net: Net) -> Result<(), TrafficError> {
    let at = block.at;
    let found = block.u16()?;
    if found != ETHERNET {
        return Err(TrafficError::LinkType { at, found });
    }
    block.u16()?; // reserved: a reader has to ignore it
    let found = block.u32()?;
    if found != 0 {
        return Err(TrafficError::SnapLength { at, found });
    }
    let [(IF_NAME, name), (IF_TSRESOL, unit)] = block.options()?[..] else {
        return Err(TrafficError::Options { at });
    };
    if name != net.name().as_bytes() {
        return Err(TrafficError::InterfaceName { at });
    }
    if unit != [NANOSECONDS] {
        return Err(TrafficError::Resolution { at });
    }
    Ok(())
}

/// Reads a packet block.
fn packet(mut block: Fields) -> Result<Frame, TrafficError> {
    let at = block.at;
    let found = block.u32()?;
    if found != 0 {
        return Err(TrafficError::Interface { at, found });
    }
    let (high, low) = (block.u32()?, block.u32()?);
    let (captured, original) = (block.u32()?, block.u32()?);
    if captured != original {
        return Err(TrafficError::OriginalLength {
            at,
            captured,
            original,
        });
    }
    let bytes = block.padded(captured as usize)?.to_vec();
    let bad_fcs = !block.rest.is_empty();
    if bad_fcs {
        match block.options()?[..] {
            [(EPB_FLAGS, flags)] if flags == CRC_ERROR.to_le_bytes() => {}
            [(EPB_FLAGS, _)] => return Err(TrafficError::Flags { at }),
            _ => return Err(TrafficError::Options { at }),
        }
    }
    Ok(Frame {
        t_ns: u64::from(high) << 32 | u64::from(low),
        bytes,
        bad_fcs,
    })
}

/// The blocks of a file, taken one by one.
struct Blocks<'a> {
    /// The file from the next block on.
    rest: &'a [u8],
    /// Offset of the next block.
    at: u64,
}

impl<'a> Blocks<'a> {
    /// The body of the next block, which has to be of type `want`.
    ///
    /// # Errors
    /// `Cut`, `Kind`, `BlockLength`, `BlockLengths`.
    fn next(&mut self, want: u32) -> Result<Fields<'a>, TrafficError> {
        let at = self.at;
        let cut = TrafficError::Cut { at };
        let mut head = Fields {
            rest: self.rest,
            at,
        };
        let found = head.u32().map_err(|_| cut)?;
        if found != want {
            return Err(TrafficError::Kind { at, found, want });
        }
        let len = head.u32().map_err(|_| cut)?;
        if len < MIN_BLOCK_LEN || !len.is_multiple_of(4) {
            return Err(TrafficError::BlockLength { at, len });
        }
        // `len` counts the type and the first length, which are read
        let behind = (len as usize).saturating_sub(8);
        let (block, rest) = head.rest.split_at_checked(behind).ok_or(cut)?;
        let (body, last) = block.split_last_chunk().ok_or(cut)?;
        let last = u32::from_le_bytes(*last);
        if last != len {
            return Err(TrafficError::BlockLengths {
                at,
                first: len,
                last,
            });
        }
        self.rest = rest;
        self.at = at.saturating_add(u64::from(len));
        Ok(Fields { rest: body, at })
    }
}

/// The body of a block, taken field by field.
struct Fields<'a> {
    /// What is not taken yet.
    rest: &'a [u8],
    /// Offset of the block in the file.
    at: u64,
}

impl<'a> Fields<'a> {
    /// The next `N` bytes; `Short` when there are fewer, as from every other method.
    fn take<const N: usize>(&mut self) -> Result<[u8; N], TrafficError> {
        let short = TrafficError::Short { at: self.at };
        let (field, rest) = self.rest.split_first_chunk().ok_or(short)?;
        self.rest = rest;
        Ok(*field)
    }

    fn u16(&mut self) -> Result<u16, TrafficError> {
        self.take().map(u16::from_le_bytes)
    }

    fn u32(&mut self) -> Result<u32, TrafficError> {
        self.take().map(u32::from_le_bytes)
    }

    /// The next `len` bytes, with the padding behind them taken too.
    ///
    /// # Errors
    /// Also `Padding`.
    fn padded(&mut self, len: usize) -> Result<&'a [u8], TrafficError> {
        let short = TrafficError::Short { at: self.at };
        let (value, rest) = self.rest.split_at_checked(len).ok_or(short)?;
        let (padding, rest) = rest.split_at_checked(pad4(len)).ok_or(short)?;
        if padding.iter().any(|&b| b != 0) {
            return Err(TrafficError::Padding { at: self.at });
        }
        self.rest = rest;
        Ok(value)
    }

    /// The options that are the rest of the block, each with its code; `opt_endofopt`, not among them, has
    /// to end the block.
    ///
    /// # Errors
    /// Also `Padding`, and `Options` for an `opt_endofopt` with a value or something behind it.
    fn options(mut self) -> Result<Vec<(u16, &'a [u8])>, TrafficError> {
        let mut found = Vec::new();
        loop {
            let (code, len) = (self.u16()?, self.u16()?);
            if code != OPT_END {
                found.push((code, self.padded(usize::from(len))?));
            } else if len == 0 && self.rest.is_empty() {
                return Ok(found);
            } else {
                return Err(TrafficError::Options { at: self.at });
            }
        }
    }
}

#[cfg(test)]
mod tests;
