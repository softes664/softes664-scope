// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! Strict decoder of a capture of the capture agent (TOR-TXCAP-004, 102 to 106, 108, 116, 128,
//! 131): a pcapng file (draft-ietf-opsawg-pcapng-06) of, in this order, one Section Header Block,
//! one Interface Description Block, Enhanced Packet Blocks with clock blocks among them, and the
//! closing block. The last two are Interface Statistics Blocks: the closing block ends the file.
//!
//! [`decode`] walks the file once and stops at its first defect, a [`PcapngError`] with its
//! place; there is no partly read capture. A block or an option the agent does not write is a
//! defect, never skipped. No length of the file is trusted before it is checked against the bytes
//! present, so time and memory are linear in the size of the file. The snap length is returned, not
//! judged: its bound comes from the table.

use std::fmt;

use crate::NS_PER_US;
use crate::result::codes::Code;
use blocks::{Block, INTERFACE, PACKET, SECTION, STATISTICS, Walk, padded};
use clocks::Clocks;
use text::Totals;

mod blocks;
mod clocks;
mod options;
mod text;

pub use clocks::Reading;
pub use text::Setup;

/// The version of the format (draft 4.1): major, minor.
const VERSION: (u16, u16) = (1, 0);
/// The section length of a section whose size is not given: -1 (draft 4.1).
const SECTION_LENGTH_UNKNOWN: u64 = u64::MAX;
/// Link type Ethernet (TOR-TXCAP-004).
const LINK_TYPE_ETHERNET: u16 = 1;

/// Offsets in the Section Header Block (draft 4.1, Figure 9).
const SHB_MAJOR: usize = 12;
const SHB_MINOR: usize = 14;
const SHB_SECTION_LENGTH: usize = 16;
const SHB_OPTIONS: usize = 24;
/// Offsets in the Interface Description Block (draft 4.2, Figure 10).
const IDB_LINK_TYPE: usize = 8;
const IDB_RESERVED: usize = 10;
const IDB_SNAPLEN: usize = 12;
const IDB_OPTIONS: usize = 16;
/// Offsets of the interface ID and the stamp in a packet and in the statistics (draft 4.3 and 4.6,
/// Figures 11 and 14).
const AT_INTERFACE: usize = 8;
const AT_STAMP_UPPER: usize = 12;
const AT_STAMP_LOWER: usize = 16;
/// Offsets in an Enhanced Packet Block (draft 4.3, Figure 11).
const EPB_CAPTURED: usize = 20;
const EPB_ORIGINAL: usize = 24;
const EPB_DATA: usize = 28;
/// Offset of the options in the Interface Statistics Block (draft 4.6, Figure 14).
const ISB_OPTIONS: usize = 20;

/// The unit of the stamps of a capture (`if_tsresol`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Resolution {
    /// Microseconds.
    Micros,
    /// Nanoseconds.
    Nanos,
}

impl Resolution {
    /// The time of `units` in ns; `None` from 2^63 ns on.
    ///
    /// Implements: TOR-TXCAP-106
    fn stamp_ns(self, units: u64) -> Option<i64> {
        let units = i64::try_from(units).ok()?;
        match self {
            Resolution::Micros => units.checked_mul(NS_PER_US),
            Resolution::Nanos => Some(units),
        }
    }
}

/// One frame of a capture.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Record<'a> {
    /// Its number in the file, from 1.
    pub number: u64,
    /// The time of its reception, ns since the epoch.
    pub stamp_ns: i64,
    /// The losses of the link marked on it, all after the record before it; 0 without a mark.
    pub losses: u32,
    /// The whole frame, without its FCS.
    pub data: &'a [u8],
}

/// A decoded capture.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Capture<'a> {
    /// The unit its stamps are written in.
    pub resolution: Resolution,
    /// The most bytes captured of a frame; 0 for no limit.
    pub snaplen: u32,
    /// The set-up it was taken with.
    pub setup: Setup<'a>,
    /// Its frames, in file order.
    pub records: Vec<Record<'a>>,
    /// The losses of the link over the whole capture, at least the sum of those of its records.
    pub losses: u32,
    /// The damaged frames the agent counted while the link was lost.
    pub damaged: u32,
    /// The readings of the card clock against that of the host, in file order.
    pub readings: Vec<Reading>,
    /// The boot of the host they were taken in; `None` without a reading.
    pub boot: Option<&'a str>,
}

/// What a defect of a capture is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PcapngErrorKind {
    /// The file ends where a block has to follow.
    MissingBlock,
    /// The file ends inside this block.
    CutBlock,
    /// A block of this type cannot stand here; at the start of the file: no pcapng file.
    BlockType(u32),
    /// The byte-order magic is another value (read big-endian).
    ByteOrderMagic(u32),
    /// The block total length is no multiple of 4 or too short for the fields of the block.
    BlockLength(u32),
    /// The two block total lengths differ.
    BlockLengths {
        /// The one at the start of the block.
        first: u32,
        /// The one at its end.
        last: u32,
    },
    /// The version of the format is not 1.0.
    Version {
        /// Major version.
        major: u16,
        /// Minor version.
        minor: u16,
    },
    /// The section length is neither -1 (all bits set) nor the length of the file after the block.
    SectionLength(u64),
    /// The link type is not Ethernet.
    LinkType(u16),
    /// The reserved field of the interface is not 0.
    Reserved(u16),
    /// The block belongs to another interface than 0.
    Interface(u32),
    /// The stamp, in units of the resolution, is 2^63 ns or more.
    Stamp(u64),
    /// The packet data of this captured length, padded to 32 bits, do not fit in the block.
    PacketData(u32),
    /// The captured length is not the original length.
    PacketLengths {
        /// Captured length.
        captured: u32,
        /// Original length.
        original: u32,
    },
    /// The block takes no option of this type.
    UnknownOption(u16),
    /// The option is given a second time.
    RepeatedOption(&'static str),
    /// The option has another length than its type has.
    OptionLength {
        /// Its name.
        name: &'static str,
        /// The length written.
        length: u16,
    },
    /// The value of the option, padded to 32 bits, runs past the end of the block.
    CutOption(&'static str),
    /// The option has a value the agent never writes.
    OptionValue(&'static str),
    /// Bytes follow the end of the options.
    AfterOptions,
    /// The block lacks this option.
    MissingOption(&'static str),
    /// The comment lacks this field (or its marker) here, or the field has a value the agent never
    /// writes.
    CommentField(&'static str),
    /// Bytes follow the last field of the comment.
    AfterComment,
    /// The card of the set-up line is not the one of `if_hardware`.
    Card,
    /// The agent of the set-up line has another version than `shb_userappl`.
    AgentVersion,
    /// The stamp is this many ns below the largest one before it, more than the accuracy of the
    /// stamps allows.
    StampStep(i64),
    /// The marks of the packets give more losses than the totals of the capture.
    MarkedLosses {
        /// The sum of the marks.
        marked: u64,
        /// The losses of the totals.
        total: u32,
    },
    /// The capture has a clock block, but its stamps are not written in ns.
    ClockResolution,
    /// The stamp of the clock block is not above this one, ns, of the clock block before it.
    ClockOrder(i64),
    /// The clock block is of another boot of the host than the first one.
    ClockBoot,
    /// The times of the clock block do not fit those of one before it: the clock of the card or
    /// that of the host did not run at its rate.
    ClockRates,
    /// The stamp of the packet is this many ns below that of a clock block before it, more than
    /// the accuracy of the stamps.
    BehindClock(i64),
}

impl fmt::Display for PcapngErrorKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PcapngErrorKind::MissingBlock => {
                f.write_str("the file ends where a block has to follow")
            }
            PcapngErrorKind::CutBlock => f.write_str("the file ends inside this block"),
            PcapngErrorKind::BlockType(v) => write!(f, "block type 0x{v:08x} cannot stand here"),
            PcapngErrorKind::ByteOrderMagic(v) => write!(f, "byte-order magic 0x{v:08x}"),
            PcapngErrorKind::BlockLength(v) => write!(f, "block total length {v} not allowed"),
            PcapngErrorKind::BlockLengths { first, last } => {
                write!(f, "block total length {first}, {last} at the end")
            }
            PcapngErrorKind::Version { major, minor } => {
                let (known_major, known_minor) = VERSION;
                write!(
                    f,
                    "version {major}.{minor}, expected {known_major}.{known_minor}"
                )
            }
            PcapngErrorKind::SectionLength(v) => {
                write!(f, "section length {v} is not that of the file")
            }
            PcapngErrorKind::LinkType(v) => {
                write!(f, "link type {v}, expected Ethernet ({LINK_TYPE_ETHERNET})")
            }
            PcapngErrorKind::Reserved(v) => write!(f, "reserved field {v} is not 0"),
            PcapngErrorKind::Interface(v) => write!(f, "interface {v}, expected 0"),
            PcapngErrorKind::Stamp(v) => write!(f, "stamp of {v} units is 2^63 ns or more"),
            PcapngErrorKind::StampStep(ns) => write!(
                f,
                "stamp is {ns} ns below the largest before it, more than twice stamp_acc_ns"
            ),
            PcapngErrorKind::PacketData(v) => write!(f, "captured length {v} runs past the block"),
            PcapngErrorKind::PacketLengths { captured, original } => {
                write!(f, "captured length {captured}, original length {original}")
            }
            PcapngErrorKind::UnknownOption(v) => write!(f, "option {v} not allowed"),
            PcapngErrorKind::RepeatedOption(name) => write!(f, "{name} given twice"),
            PcapngErrorKind::OptionLength { name, length } => {
                write!(f, "{name} of {length} bytes not allowed")
            }
            PcapngErrorKind::CutOption(name) => write!(f, "{name} runs past the block"),
            PcapngErrorKind::OptionValue(name) => write!(f, "value of {name} not allowed"),
            PcapngErrorKind::AfterOptions => f.write_str("bytes after the end of the options"),
            PcapngErrorKind::MissingOption(name) => write!(f, "{name} missing"),
            PcapngErrorKind::CommentField(name) => {
                write!(f, "opt_comment has no {name} here or a value not allowed")
            }
            PcapngErrorKind::AfterComment => {
                f.write_str("opt_comment goes on after its last field")
            }
            PcapngErrorKind::Card => f.write_str("card is not that of if_hardware"),
            PcapngErrorKind::AgentVersion => f.write_str("agent is not that of shb_userappl"),
            PcapngErrorKind::MarkedLosses { marked, total } => {
                write!(f, "losses={total}, but the packets mark {marked}")
            }
            PcapngErrorKind::ClockResolution => {
                f.write_str("a clock block in a file whose if_tsresol is not 9 (ns)")
            }
            PcapngErrorKind::ClockOrder(ns) => write!(
                f,
                "stamp of a clock block is not above the {ns} ns of the one before it"
            ),
            PcapngErrorKind::ClockBoot => f.write_str("boot is not that of the first clock block"),
            PcapngErrorKind::ClockRates => f.write_str(
                "before_ns and after_ns do not fit an earlier clock block at the rates of the two \
                 clocks",
            ),
            PcapngErrorKind::BehindClock(ns) => write!(
                f,
                "stamp is {ns} ns below that of a clock block before it, more than stamp_acc_ns"
            ),
        }
    }
}

/// The first defect of a capture, with its place.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PcapngError {
    /// File offset of the field, option or byte at fault; of the block for a cut block, a missing
    /// option and a clock block in a file of us stamps, of the first length field for a wrong or
    /// unequal block total length, of the comment when it contradicts another part of the file.
    pub offset: usize,
    /// The number (from 1) of the Enhanced Packet Block it is in; `None` in any other block.
    pub record: Option<u64>,
    /// What is wrong.
    pub kind: PcapngErrorKind,
    /// Its code in the result file, which tells more kinds apart than the text.
    pub code: Code,
}

impl fmt::Display for PcapngError {
    /// The place, then what is wrong.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(record) = self.record {
            write!(f, "record {record} ")?;
        }
        write!(f, "at byte {}: ", self.offset)?;
        match self.kind {
            // The file begins with something else than a Section Header Block.
            PcapngErrorKind::BlockType(v) if self.offset == 0 => {
                write!(f, "not a pcapng file, it begins with 0x{v:08x}")
            }
            kind => kind.fmt(f),
        }
    }
}

impl std::error::Error for PcapngError {}

/// Decodes the capture `bytes`.
///
/// # Errors
/// The first defect of the file, block by block: in a block the fields and the options in their
/// order, then an option missing or a text that contradicts another part.
///
/// Implements: TOR-TXCAP-004, TOR-TXCAP-102, TOR-TXCAP-103, TOR-TXCAP-104, TOR-TXCAP-105,
/// TOR-TXCAP-106, TOR-TXCAP-108, TOR-TXCAP-116, TOR-TXCAP-128, TOR-TXCAP-131
pub fn decode(bytes: &[u8]) -> Result<Capture<'_>, PcapngError> {
    let mut walk = Walk::new(bytes)?;
    let section = walk.block(&SECTION)?;
    let agent = agent_version(&section, walk.rest().len())?;
    let interface = interface(&walk.block(&INTERFACE)?, agent)?;
    let mut stamps = Stamps::new(&interface);
    let mut clocks = Clocks::new(&interface);
    let mut records = Vec::new();
    let mut number: u64 = 0;
    let mut marked: u64 = 0;
    let totals = loop {
        if walk.next_type()? != PACKET.code {
            // A block that is no statistics either is refused here by its type.
            let block = walk.block(&STATISTICS)?;
            if walk.rest().is_empty() {
                break totals(&block, marked)?;
            }
            clocks.take(&block)?;
            continue;
        }
        // A block takes at least 32 bytes of the file, so the count stays far below `u64::MAX`.
        number = number.saturating_add(1);
        let record = walk
            .block(&PACKET)
            .and_then(|block| record(&block, number, &mut stamps, &clocks))
            .map_err(|e| PcapngError {
                record: Some(number),
                ..e
            })?;
        // Below 2^64: a 32-bit number per block of at least 32 bytes.
        marked = marked.saturating_add(record.losses.into());
        records.push(record);
    };
    Ok(Capture {
        resolution: interface.resolution,
        snaplen: interface.snaplen,
        setup: interface.setup,
        records,
        losses: totals.losses,
        damaged: totals.damaged,
        readings: clocks.readings,
        boot: clocks.boot,
    })
}

/// The version of the capture agent, which wrote the Section Header Block `block`, followed by
/// `rest` bytes.
///
/// Implements: TOR-TXCAP-004, TOR-TXCAP-103
fn agent_version<'a>(block: &Block<'a>, rest: usize) -> Result<&'a [u8], PcapngError> {
    let (major, minor) = (block.u16(SHB_MAJOR)?, block.u16(SHB_MINOR)?);
    if (major, minor) != VERSION {
        return Err(block.error(
            SHB_MAJOR,
            PcapngErrorKind::Version { major, minor },
            Code::Cap004,
        ));
    }
    let length = block.u64(SHB_SECTION_LENGTH)?;
    if length != SECTION_LENGTH_UNKNOWN && u64::try_from(rest) != Ok(length) {
        let kind = PcapngErrorKind::SectionLength(length);
        return Err(block.error(SHB_SECTION_LENGTH, kind, Code::Cap005));
    }
    let options = options::read(block, SHB_OPTIONS, &options::SECTION)?;
    let writer = options.needed(block, options::SHB_USERAPPL, Code::Cap026)?;
    writer.read(block, text::agent_version)
}

/// What the Interface Description Block says of the records.
struct Interface<'a> {
    resolution: Resolution,
    snaplen: u32,
    setup: Setup<'a>,
}

/// Reads the Interface Description Block `block` of a capture written by version `agent` of the
/// capture agent.
///
/// Implements: TOR-TXCAP-004, TOR-TXCAP-103, TOR-TXCAP-105
fn interface<'a>(block: &Block<'a>, agent: &[u8]) -> Result<Interface<'a>, PcapngError> {
    let link_type = block.u16(IDB_LINK_TYPE)?;
    if link_type != LINK_TYPE_ETHERNET {
        let kind = PcapngErrorKind::LinkType(link_type);
        return Err(block.error(IDB_LINK_TYPE, kind, Code::Cap008));
    }
    let reserved = block.u16(IDB_RESERVED)?;
    if reserved != 0 {
        let kind = PcapngErrorKind::Reserved(reserved);
        return Err(block.error(IDB_RESERVED, kind, Code::Cap009));
    }
    let snaplen = block.u32(IDB_SNAPLEN)?;
    let options = options::read(block, IDB_OPTIONS, &options::INTERFACE)?;
    let resolution = match options.get(options::IF_TSRESOL) {
        // The resolution of a capture that names none (draft 4.2).
        None => Resolution::Micros,
        // The value is one of the two since `read` took it; an error keeps this without a default.
        Some(o) => options::resolution(o.value).ok_or_else(|| {
            let kind = PcapngErrorKind::OptionValue(options::IF_TSRESOL.name);
            block.error(IDB_OPTIONS, kind, Code::Cap032)
        })?,
    };
    let comment = options.needed(block, options::COMMENT, Code::Cap030)?;
    let line = comment.read(block, text::setup)?;
    let card = options.needed(block, options::IF_HARDWARE, Code::Cap029)?;
    if line.card != card.value {
        return Err(block.error(comment.at, PcapngErrorKind::Card, Code::Setup003));
    }
    if line.agent != agent {
        return Err(block.error(comment.at, PcapngErrorKind::AgentVersion, Code::Setup010));
    }
    Ok(Interface {
        resolution,
        snaplen,
        setup: line.setup,
    })
}

/// The stamps of the records, taken in file order.
struct Stamps {
    resolution: Resolution,
    /// The most a stamp may lie below one before it, ns.
    most_back_ns: i64,
    /// The largest stamp so far, ns; 0 before the first record, as no stamp is less.
    largest_ns: i64,
}

impl Stamps {
    /// Implements: TOR-TXCAP-106
    fn new(interface: &Interface<'_>) -> Self {
        let stamp_acc_ns = i64::from(interface.setup.stamp_acc_ns);
        Stamps {
            resolution: interface.resolution,
            // Each of two stamps is off by at most the accuracy; twice a `u32` fits.
            most_back_ns: stamp_acc_ns.saturating_mul(2),
            largest_ns: 0,
        }
    }

    /// The stamp of the Enhanced Packet Block `block`, the next one of the file, ns.
    ///
    /// Implements: TOR-TXCAP-106
    fn take(&mut self, block: &Block<'_>) -> Result<i64, PcapngError> {
        let units = stamp_units(block)?;
        let Some(stamp_ns) = self.resolution.stamp_ns(units) else {
            let kind = PcapngErrorKind::Stamp(units);
            return Err(block.error(AT_STAMP_UPPER, kind, Code::Cap047));
        };
        // Neither is negative, so the difference fits.
        let back_ns = self.largest_ns.saturating_sub(stamp_ns);
        if back_ns > self.most_back_ns {
            let kind = PcapngErrorKind::StampStep(back_ns);
            return Err(block.error(AT_STAMP_UPPER, kind, Code::Cap048));
        }
        self.largest_ns = self.largest_ns.max(stamp_ns);
        Ok(stamp_ns)
    }
}

/// Reads the Enhanced Packet Block `block`, the record `number` of the file, behind the clock
/// blocks `clocks`.
///
/// Implements: TOR-TXCAP-004, TOR-TXCAP-102, TOR-TXCAP-104, TOR-TXCAP-108
fn record<'a>(
    block: &Block<'a>,
    number: u64,
    stamps: &mut Stamps,
    clocks: &Clocks<'_>,
) -> Result<Record<'a>, PcapngError> {
    check_interface(block, Code::Cap011)?;
    let stamp_ns = stamps.take(block)?;
    clocks.check_behind(block, stamp_ns)?;
    let captured = block.u32(EPB_CAPTURED)?;
    let room = block.body_from(EPB_DATA);
    let len = usize::try_from(captured).ok();
    let written = len.and_then(padded).filter(|n| *n <= room.len());
    let data = len.and_then(|n| room.get(..n));
    let (Some(written), Some(data)) = (written, data) else {
        let kind = PcapngErrorKind::PacketData(captured);
        return Err(block.error(EPB_CAPTURED, kind, Code::Cap021));
    };
    let original = block.u32(EPB_ORIGINAL)?;
    if captured != original {
        let kind = PcapngErrorKind::PacketLengths { captured, original };
        return Err(block.error(EPB_ORIGINAL, kind, Code::Cap014));
    }
    // The end of the padded data, which lie in the block.
    let at_options = EPB_DATA.saturating_add(written);
    let options = options::read(block, at_options, &options::PACKET)?;
    let losses = match options.get(options::COMMENT) {
        None => 0,
        Some(mark) => mark.read(block, text::mark)?,
    };
    Ok(Record {
        number,
        stamp_ns,
        losses,
        data,
    })
}

/// Reads the totals in the closing block `block` of a capture whose packets mark `marked` losses.
/// The timestamp of the block is not judged.
///
/// Implements: TOR-TXCAP-004, TOR-TXCAP-104, TOR-TXCAP-108
fn totals(block: &Block<'_>, marked: u64) -> Result<Totals, PcapngError> {
    check_interface(block, Code::Cap012)?;
    let options = options::read(block, ISB_OPTIONS, &options::STATISTICS)?;
    let comment = options.needed(block, options::COMMENT, Code::Cap043)?;
    let totals = comment.read(block, text::totals)?;
    let total = totals.losses;
    if marked > u64::from(total) {
        let kind = PcapngErrorKind::MarkedLosses { marked, total };
        return Err(block.error(comment.at, kind, Code::Cap055));
    }
    Ok(totals)
}

/// Refuses a packet or statistics `block` of another interface than the one of the capture, with
/// `code`.
fn check_interface(block: &Block<'_>, code: Code) -> Result<(), PcapngError> {
    match block.u32(AT_INTERFACE)? {
        0 => Ok(()),
        id => Err(block.error(AT_INTERFACE, PcapngErrorKind::Interface(id), code)),
    }
}

/// The stamp of the packet or statistics `block` in units of the resolution: two 32-bit numbers,
/// the upper one first in either byte order (draft 4.3).
fn stamp_units(block: &Block<'_>) -> Result<u64, PcapngError> {
    let upper = u64::from(block.u32(AT_STAMP_UPPER)?);
    let lower = u64::from(block.u32(AT_STAMP_LOWER)?);
    Ok(upper << u32::BITS | lower)
}

#[cfg(test)]
#[expect(
    clippy::arithmetic_side_effects,
    reason = "test arithmetic on the sizes of the test files"
)]
mod tests;
