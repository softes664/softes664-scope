// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The five blocks of a capture, in the form the analyzer reads (TOR-CAPAG-012 to 014, 019, 020,
//! 022, 026, 029, 030, 035; draft-ietf-opsawg-pcapng-06, "the draft").
//!
//! Input: the facts of the recording, each frame as the socket gives it, the readings of the clock
//! of the card, the totals. Output: the bytes of the blocks, little endian. One Section Header Block
//! and one Interface Description Block begin the file, an Enhanced Packet Block follows per frame,
//! and the closing block, an Interface Statistics Block with the drops and the totals, ends it. In
//! mode adapter there are clock blocks among the frames: Interface Statistics Blocks too, each with
//! one reading of the clock and nothing else.
//!
//! A block is made whole or not at all: an error leaves nothing of it behind.

use std::borrow::Cow;

use crate::clock::Reading;
use crate::ends::{Abort, OsError, PROGRAM, Refusal};
use crate::environment::BootId;

#[cfg(test)]
pub(crate) mod walk;

/// The type of a Section Header Block (draft 4.1).
const SECTION_HEADER: u32 = 0x0A0D_0D0A;
/// The type of an Interface Description Block (draft 4.2).
const INTERFACE_DESCRIPTION: u32 = 1;
/// The type of an Interface Statistics Block (draft 4.6).
const INTERFACE_STATISTICS: u32 = 5;
/// The type of an Enhanced Packet Block (draft 4.3).
const ENHANCED_PACKET: u32 = 6;
/// The bytes of a block beside its body: its type and its length twice (draft 3.1).
const FRAMING_BYTES: usize = 12;
/// Every field of a block begins at a multiple of these bytes (draft 3.1, 3.5).
const ALIGNMENT_BYTES: usize = 4;

/// Room for what the body of an Enhanced Packet Block has beside the frame, a mark included: with
/// it no frame makes the body grow.
const BESIDE_FRAME_BYTES: usize = 80;

/// The magic number that shows the byte order (draft 4.1).
const BYTE_ORDER_MAGIC: u32 = 0x1A2B_3C4D;
/// The version of the format (draft 4.1).
const VERSION_MAJOR: u16 = 1;
/// See [`VERSION_MAJOR`].
const VERSION_MINOR: u16 = 0;
/// The section length that says it is not given (draft 4.1): the file is written while it is
/// recorded.
const SECTION_LENGTH_UNKNOWN: i64 = -1;
/// The link type of Ethernet (TOR-CAPAG-012).
const LINK_TYPE_ETHERNET: u16 = 1;
/// The snaplen that sets no limit (draft 4.2).
const SNAPLEN_NO_LIMIT: u32 = 0;
/// The one interface of the file, the first described (draft 4.2).
const INTERFACE_ID: u32 = 0;
/// The resolution of the stamps, 10^-9 s (TOR-CAPAG-012).
const NANOSECONDS: u8 = 9;

/// The end of an option list: code 0, length 0 (draft 3.5).
const OPT_ENDOFOPT: [u8; 4] = [0; 4];
/// Option codes with their names, for every block (draft 3.5).
const OPT_COMMENT: Code = Code(1, "opt_comment");
/// Of the Section Header Block (draft 4.1).
const SHB_OS: Code = Code(3, "shb_os");
/// Of the Section Header Block (draft 4.1).
const SHB_USERAPPL: Code = Code(4, "shb_userappl");
/// Of the Interface Description Block (draft 4.2).
const IF_NAME: Code = Code(2, "if_name");
/// Of the Interface Description Block (draft 4.2).
const IF_TSRESOL: Code = Code(9, "if_tsresol");
/// Of the Interface Description Block (draft 4.2).
const IF_HARDWARE: Code = Code(15, "if_hardware");
/// Of the Interface Statistics Block (draft 4.6).
const ISB_IFDROP: Code = Code(5, "isb_ifdrop");
/// Of the Interface Statistics Block (draft 4.6).
const ISB_OSDROP: Code = Code(7, "isb_osdrop");

/// The first word of the marks and the totals, with the version of their form (TOR-CAPAG-029,
/// TOR-CAPAG-030).
const LINK_MARKER: &str = "softes664-link/1";
/// The first word of a reading of the clock, with the version of its form (TOR-CAPAG-035). A reader
/// tells the clock blocks from the closing block by it.
const CLOCK_MARKER: &str = "softes664-clock/1";

/// The bytes before a VLAN tag: the destination and the source address (IEEE 802.3).
const ADDRESSES_BYTES: usize = 12;
/// The TPID of a tag whose TPID the kernel does not give (TOR-CAPAG-026).
const TPID_NOT_GIVEN: u16 = 0x8100;

/// An option: its code and its name in the draft.
#[derive(Debug, Clone, Copy)]
struct Code(u16, &'static str);

/// The error of `what`, whose `bytes` do not fit in the field of the draft that gives its length.
fn too_long(what: &str, bytes: usize) -> OsError {
    OsError {
        what: format!("{what} of the capture"),
        why: format!("{bytes} bytes, too many for its length field"),
    }
}

/// What the first two blocks say of the recording.
#[derive(Debug, Clone, Copy)]
pub struct Section<'a> {
    /// The interface recorded.
    pub interface: &'a str,
    /// Its card, such as `8086:1521`.
    pub card: &'a str,
    /// The environment ([`crate::environment::shb_os`]).
    pub system: &'a str,
    /// The set-up line ([`crate::setup_line::text`]).
    pub set_up: &'a str,
}

/// A VLAN tag that the kernel took out of a frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Tag {
    /// The tag protocol identifier.
    pub tpid: u16,
    /// The tag control information.
    pub tci: u16,
}

impl Tag {
    /// The tag of a frame by its socket metadata: `tci`, and `tpid` when the kernel marks it valid
    /// (`TP_STATUS_VLAN_TPID_VALID`).
    ///
    /// Implements: TOR-CAPAG-026
    #[must_use]
    pub fn of_socket(tci: u16, tpid: Option<u16>) -> Tag {
        Tag {
            tpid: tpid.unwrap_or(TPID_NOT_GIVEN),
            tci,
        }
    }
}

/// A frame as the socket gave it whole.
#[derive(Debug, Clone, Copy)]
pub struct Packet<'a> {
    /// Its number in the order of delivery, counted from 1.
    pub number: u64,
    /// Its stamp.
    pub stamp_ns: u64,
    /// The tag the kernel took out of it.
    pub tag: Option<Tag>,
    /// Its bytes without that tag and without its FCS.
    pub data: &'a [u8],
    /// The losses of the link since the frame before, 0 for none.
    pub losses: u32,
}

/// A reading of the clock of the card, as the file holds it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClockBlock<'a> {
    /// The reading.
    pub reading: Reading,
    /// Whether the carrier was absent at a read of it since the reading before.
    pub link_down: bool,
    /// The boot of the host, whose clock begins anew at each.
    pub boot: &'a BootId,
}

/// The totals of a recording.
#[derive(Debug, Clone, Copy)]
pub struct Totals {
    /// The stamp of the last frame, 0 without a frame.
    pub stamp_ns: u64,
    /// The frames the card dropped (`isb_ifdrop`).
    pub card_drops: u64,
    /// The frames the socket dropped (`isb_osdrop`).
    pub socket_drops: u64,
    /// The losses of the link.
    pub losses: u32,
    /// The damaged frames of those losses.
    pub damaged: u32,
}

/// The Section Header Block and the Interface Description Block that begin a capture.
///
/// # Errors
/// The refusal when a text is longer than an option can be. Made before the bind, they can still
/// refuse the recording.
///
/// Implements: TOR-CAPAG-012, TOR-CAPAG-013, TOR-CAPAG-014
pub fn first_blocks(section: &Section<'_>) -> Result<Vec<u8>, Refusal> {
    let mut file = Vec::new();
    section_header(section, &mut file)
        .and_then(|()| interface_description(section, &mut file))
        .map_err(Refusal::SetUp)?;
    Ok(file)
}

/// Appends the Section Header Block to `file`.
///
/// Implements: TOR-CAPAG-012, TOR-CAPAG-014
fn section_header(section: &Section<'_>, file: &mut Vec<u8>) -> Result<(), OsError> {
    let mut body = Vec::new();
    body.extend(BYTE_ORDER_MAGIC.to_le_bytes());
    body.extend(VERSION_MAJOR.to_le_bytes());
    body.extend(VERSION_MINOR.to_le_bytes());
    body.extend(SECTION_LENGTH_UNKNOWN.to_le_bytes());
    option(SHB_USERAPPL, PROGRAM.as_bytes(), &mut body)?;
    option(SHB_OS, section.system.as_bytes(), &mut body)?;
    body.extend(OPT_ENDOFOPT);
    block(SECTION_HEADER, &body, file)
}

/// Appends the Interface Description Block to `file`.
///
/// Implements: TOR-CAPAG-012, TOR-CAPAG-013
fn interface_description(section: &Section<'_>, file: &mut Vec<u8>) -> Result<(), OsError> {
    let mut body = Vec::new();
    body.extend(LINK_TYPE_ETHERNET.to_le_bytes());
    // Reserved, 0 (draft 4.2).
    body.extend([0; 2]);
    body.extend(SNAPLEN_NO_LIMIT.to_le_bytes());
    option(IF_NAME, section.interface.as_bytes(), &mut body)?;
    option(IF_HARDWARE, section.card.as_bytes(), &mut body)?;
    option(IF_TSRESOL, &[NANOSECONDS], &mut body)?;
    option(OPT_COMMENT, section.set_up.as_bytes(), &mut body)?;
    body.extend(OPT_ENDOFOPT);
    block(INTERFACE_DESCRIPTION, &body, file)
}

/// Appends the Enhanced Packet Block of `packet` to `file`: the frame whole, its tag put back after
/// the source address, and the mark when the link was lost since the frame before.
///
/// # Errors
/// The abort when the frame has a tag and is shorter than its two addresses, or when its length
/// does not fit in 32 bits.
///
/// Implements: TOR-CAPAG-012, TOR-CAPAG-022, TOR-CAPAG-026, TOR-CAPAG-029
pub fn enhanced_packet(packet: &Packet<'_>, file: &mut Vec<u8>) -> Result<(), Abort> {
    let frame = with_tag(packet)?;
    packet_block(packet, &frame, file).map_err(|error| Abort::FrameUnread {
        frame: packet.number,
        error,
    })
}

/// The bytes of `packet` as they were on the wire.
///
/// Implements: TOR-CAPAG-026
fn with_tag<'a>(packet: &Packet<'a>) -> Result<Cow<'a, [u8]>, Abort> {
    let Some(tag) = packet.tag else {
        return Ok(packet.data.into());
    };
    let Some((addresses, rest)) = packet.data.split_at_checked(ADDRESSES_BYTES) else {
        return Err(Abort::TagWithoutAddresses {
            frame: packet.number,
            // Below ADDRESSES_BYTES here, so the number is always the length.
            frame_bytes: u32::try_from(packet.data.len()).unwrap_or(u32::MAX),
        });
    };
    let tpid = tag.tpid.to_be_bytes();
    let tci = tag.tci.to_be_bytes();
    Ok([addresses, &tpid, &tci, rest].concat().into())
}

/// Appends the Enhanced Packet Block that holds `frame`, the bytes of `packet` on the wire.
///
/// Implements: TOR-CAPAG-012, TOR-CAPAG-022, TOR-CAPAG-029
fn packet_block(packet: &Packet<'_>, frame: &[u8], file: &mut Vec<u8>) -> Result<(), OsError> {
    let frame_bytes = u32::try_from(frame.len()).map_err(|_| too_long("a frame", frame.len()))?;
    let mut body = Vec::with_capacity(frame.len().saturating_add(BESIDE_FRAME_BYTES));
    body.extend(INTERFACE_ID.to_le_bytes());
    body.extend(timestamp(packet.stamp_ns));
    // The captured length, then the original one: a frame cut never comes here.
    body.extend(frame_bytes.to_le_bytes());
    body.extend(frame_bytes.to_le_bytes());
    body.extend(frame);
    pad(&mut body);
    if packet.losses > 0 {
        let mark = format!("{LINK_MARKER} losses={}", packet.losses);
        option(OPT_COMMENT, mark.as_bytes(), &mut body)?;
        body.extend(OPT_ENDOFOPT);
    }
    block(ENHANCED_PACKET, &body, file)
}

/// The clock block of a reading: an Interface Statistics Block with one comment and no counter.
///
/// # Errors
/// The abort when a length does not fit in its field; the text here is far below that.
///
/// Implements: TOR-CAPAG-012, TOR-CAPAG-035
pub fn clock_block(block: &ClockBlock<'_>) -> Result<Vec<u8>, Abort> {
    let text = format!(
        "{CLOCK_MARKER} before_ns={} after_ns={} link={} boot={}",
        block.reading.before_ns,
        block.reading.after_ns,
        if block.link_down { "down" } else { "up" },
        block.boot,
    );
    let mut file = Vec::new();
    statistics_block(
        block.reading.card_ns,
        &[(OPT_COMMENT, text.as_bytes())],
        &mut file,
    )
    .map_err(Abort::Output)?;
    Ok(file)
}

/// The closing block, the Interface Statistics Block that ends a whole capture.
///
/// # Errors
/// The abort when a length does not fit in its field; the texts here are far below that.
///
/// Implements: TOR-CAPAG-012, TOR-CAPAG-019, TOR-CAPAG-020, TOR-CAPAG-030
pub fn statistics(totals: &Totals) -> Result<Vec<u8>, Abort> {
    let text = format!(
        "{LINK_MARKER} losses={} damaged={}",
        totals.losses, totals.damaged
    );
    let options = [
        (ISB_IFDROP, &totals.card_drops.to_le_bytes()[..]),
        (ISB_OSDROP, &totals.socket_drops.to_le_bytes()),
        (OPT_COMMENT, text.as_bytes()),
    ];
    let mut file = Vec::new();
    statistics_block(totals.stamp_ns, &options, &mut file).map_err(Abort::Output)?;
    Ok(file)
}

/// Appends an Interface Statistics Block of the time `stamp_ns` with `options`.
///
/// Implements: TOR-CAPAG-012
fn statistics_block(
    stamp_ns: u64,
    options: &[(Code, &[u8])],
    file: &mut Vec<u8>,
) -> Result<(), OsError> {
    let mut body = Vec::new();
    body.extend(INTERFACE_ID.to_le_bytes());
    body.extend(timestamp(stamp_ns));
    for (code, value) in options {
        option(*code, value, &mut body)?;
    }
    body.extend(OPT_ENDOFOPT);
    block(INTERFACE_STATISTICS, &body, file)
}

/// The timestamp field of `stamp_ns`: its upper 32 bits, then its lower ones (draft 4.3).
///
/// Implements: TOR-CAPAG-012
fn timestamp(stamp_ns: u64) -> [u8; 8] {
    let [l0, l1, l2, l3, u0, u1, u2, u3] = stamp_ns.to_le_bytes();
    [u0, u1, u2, u3, l0, l1, l2, l3]
}

/// Appends an option with its padding to `body` (draft 3.5).
///
/// Implements: TOR-CAPAG-012
fn option(code: Code, value: &[u8], body: &mut Vec<u8>) -> Result<(), OsError> {
    let Code(number, name) = code;
    let bytes = u16::try_from(value.len()).map_err(|_| too_long(name, value.len()))?;
    body.extend(number.to_le_bytes());
    body.extend(bytes.to_le_bytes());
    body.extend(value);
    pad(body);
    Ok(())
}

/// Fills `body` with zeros up to the next 32-bit boundary (draft 3.6.2).
///
/// Implements: TOR-CAPAG-012
fn pad(body: &mut Vec<u8>) {
    while !body.len().is_multiple_of(ALIGNMENT_BYTES) {
        body.push(0);
    }
}

/// Appends a block with `body`, which is padded already, to `file` (draft 3.1).
///
/// Implements: TOR-CAPAG-012
fn block(kind: u32, body: &[u8], file: &mut Vec<u8>) -> Result<(), OsError> {
    let total = u32::try_from(body.len().saturating_add(FRAMING_BYTES))
        .map_err(|_| too_long("a block", body.len()))?;
    file.extend(kind.to_le_bytes());
    file.extend(total.to_le_bytes());
    file.extend(body);
    file.extend(total.to_le_bytes());
    Ok(())
}

#[cfg(test)]
mod tests;
