// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! Decoding of one captured Ethernet frame (destination MAC to the last captured byte, no FCS):
//! its Ethernet header, its IPv4 header (RFC 791, section 3.1), its UDP header and the SN, and
//! rules that read them.
//!
//! [`decode`] reads every header the bytes hold and nothing past them; it judges nothing. The field
//! ranges are the places of the header fields in a frame whose IPv4 header has no options.
//! [`ipv4_at`], [`udp_at`], [`ip_total_at`] and [`addresses_at`] read a header or a field at these
//! places, whatever the `EtherType` and protocol.
//!
//! The rules are [`ipv4_checksum`], [`ipv4_checksum_field`], [`src_mac_constant_ok`] with its two
//! parts, [`port_matches`], [`with_fcs`] and [`captured_len`]; those on the Lmax and the
//! destination read [`crate::table::VlDef::lmax`] and [`crate::table::PortDef::dst_ip`].

use std::ops::Range;

use crate::bytes::be16;
use crate::table::PortDef;

/// Bytes of the Ethernet header.
pub const ETH_HDR: usize = 14;
/// Bytes of an IPv4 header without options.
pub const IP_HDR: usize = 20;
/// Bytes of the UDP header.
pub const UDP_HDR: usize = 8;
/// Bytes of the SN, the last byte of a VL frame.
pub const SN_LEN: usize = 1;
/// Bytes of the frame check sequence, which a capture does not hold.
pub const FCS_BYTES: usize = 4;
/// Bytes of the frame of a message of one frame besides its payload: MAC header 14, IPv4 header 20,
/// UDP header 8, SN 1 and FCS 4 (HLR-CFG-006). So a message of at most lmax - 47 bytes fits one.
pub const ONE_FRAME_EXTRA_BYTES: u16 = 47;
/// Least bytes of an Ethernet frame from the destination MAC to the FCS: a switch discards a
/// shorter one (ARINC 664 P7-1, 4.1.1.2 and 4.2.1).
pub const MIN_WIRE_FRAME: usize = 64;
/// Least IPv4 total length of a VL frame: the header and one byte (ARINC 664 P7-1, 3.3.3.2.1).
pub const MIN_IP_TOTAL: u16 = 21;

/// The IPv4 version of a VL frame.
pub const IP_VERSION: u8 = 4;
/// The IPv4 header length of a VL frame, 32-bit words: no options.
pub const IP_IHL: u8 = 5;
/// Least bytes of a MAC payload: the IP packet and the SN padded to it.
const MIN_MAC_PAYLOAD: usize = 46;

/// Ethertype of IPv4.
pub const ETHERTYPE_IPV4: u16 = 0x0800;
/// IP protocol number of UDP.
pub const IPPROTO_UDP: u8 = 17;
/// Reserved flag (bit 0 of the flags) in the IPv4 flags and fragment offset field.
pub const IP_RF: u16 = 0x8000;
/// Don't-fragment flag in the IPv4 flags and fragment offset field.
pub const IP_DF: u16 = 0x4000;
/// More-fragments flag in the IPv4 flags and fragment offset field.
pub const IP_MF: u16 = 0x2000;
/// The fragment offset in the IPv4 flags and fragment offset field, in units of 8 bytes.
pub const IP_FRAG_UNITS: u16 = 0x1FFF;

/// The constant field of every source MAC, its first three bytes (ARINC 664 P7-1, 3.2.5.2).
pub const SRC_MAC_CONST: [u8; 3] = [0x02, 0x00, 0x00];
/// The bits of the last source MAC byte that are 0, below the `Interface_ID` (P7-1, 3.2.5.2).
pub const SRC_MAC_ZERO_BITS: u8 = 0x1F;

/// Destination MAC.
pub const ETH_DST: Range<usize> = 0..6;
/// Source MAC.
pub const ETH_SRC: Range<usize> = 6..12;
/// Ethertype.
pub const ETH_TYPE: Range<usize> = 12..14;
/// Constant field of a VL's destination MAC (the table's MAC constant).
pub const DST_CONSTANT: Range<usize> = 0..4;
/// Virtual Link Identifier in a VL's destination MAC.
pub const DST_VL_ID: Range<usize> = 4..6;
/// Constant field of the source MAC ([`SRC_MAC_CONST`]).
pub const SRC_CONSTANT: Range<usize> = 6..9;
/// `User_Defined_ID` in the source MAC.
pub const SRC_USER_ID: Range<usize> = 9..11;
/// The last source MAC byte: the `Interface_ID` and the [`SRC_MAC_ZERO_BITS`].
pub const SRC_INTERFACE_ID: Range<usize> = 11..12;

/// IPv4 version and header length (IHL, 32-bit words).
pub const IP_VERSION_IHL: Range<usize> = 14..15;
/// The IHL, the low 4 bits of the [`IP_VERSION_IHL`] byte.
pub const IP_IHL_MASK: u8 = 0x0F;
/// IPv4 type of service.
pub const IP_TOS: Range<usize> = 15..16;
/// IPv4 total length.
pub const IP_TOTAL_LEN: Range<usize> = 16..18;
/// IPv4 identification.
pub const IP_ID: Range<usize> = 18..20;
/// IPv4 flags and fragment offset.
pub const IP_FLAGS_FRAG: Range<usize> = 20..22;
/// IPv4 time to live.
pub const IP_TTL: Range<usize> = 22..23;
/// IPv4 protocol.
pub const IP_PROTOCOL: Range<usize> = 23..24;
/// IPv4 header checksum.
pub const IP_CHECKSUM: Range<usize> = 24..26;
/// IPv4 source address.
pub const IP_SRC: Range<usize> = 26..30;
/// IPv4 destination address.
pub const IP_DST: Range<usize> = 30..34;
/// UDP source port.
pub const UDP_SRC: Range<usize> = 34..36;
/// UDP destination port.
pub const UDP_DST: Range<usize> = 36..38;
/// UDP length.
pub const UDP_LENGTH: Range<usize> = 38..40;
/// UDP checksum.
pub const UDP_CHECKSUM: Range<usize> = 40..42;

/// End of the IPv4 header in a frame whose IPv4 header has no options.
const IP_END: usize = ETH_HDR + IP_HDR;
/// Place of the UDP header in a frame whose IPv4 header has no options.
const UDP_AT: usize = IP_END;
/// The index of the checksum field among the 16-bit words of an IPv4 header.
const CHECKSUM_WORD: usize = (IP_CHECKSUM.start - ETH_HDR) / 2;

/// The Ethernet header of a frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ethernet {
    /// Destination MAC.
    pub dst: [u8; 6],
    /// Source MAC.
    pub src: [u8; 6],
    /// Ethertype.
    pub ethertype: u16,
}

/// The IPv4 header of a frame (RFC 791, section 3.1), its options not read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "the three flag bits of the header, each its own field, and one fact of the decoding"
)]
pub struct Ipv4 {
    /// Version, the high 4 bits of byte 14.
    pub version: u8,
    /// Internet header length in 32-bit words, the low 4 bits of byte 14.
    pub ihl: u8,
    /// Type of service.
    pub tos: u8,
    /// Total length, bytes of the header and the data.
    pub total_len: u16,
    /// Identification.
    pub id: u16,
    /// The reserved flag ([`IP_RF`]), which must be 0.
    pub reserved_flag: bool,
    /// Don't fragment ([`IP_DF`]).
    pub df: bool,
    /// More fragments ([`IP_MF`]).
    pub mf: bool,
    /// Fragment offset in units of 8 bytes.
    pub frag_units: u16,
    /// Time to live.
    pub ttl: u8,
    /// Protocol.
    pub protocol: u8,
    /// Header checksum as found.
    pub checksum: u16,
    /// Source address.
    pub src: [u8; 4],
    /// Destination address.
    pub dst: [u8; 4],
    /// Bytes of the header: [`Self::ihl`] × 4 when that is 20 or more and the header ends before
    /// the last byte of the frame (where a VL frame holds its SN), else 20.
    pub header_len: usize,
    /// Whether [`Self::header_len`] is the one [`Self::ihl`] gives.
    pub header_len_from_ihl: bool,
}

/// The UDP header of a frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Udp {
    /// Place of the header in the frame, after the IPv4 header.
    pub at: usize,
    /// Source port.
    pub src_port: u16,
    /// Destination port.
    pub dst_port: u16,
    /// Length, bytes of the header and the data.
    pub length: u16,
    /// Checksum as found (0: not used).
    pub checksum: u16,
}

/// What [`decode`] read of a frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DecodedFrame {
    /// Captured bytes.
    pub len: usize,
    /// The Ethernet header, when the frame holds it.
    pub eth: Option<Ethernet>,
    /// The IPv4 header, when the Ethertype is IPv4 and the frame holds its first 20 bytes.
    pub ipv4: Option<Ipv4>,
    /// The UDP header, when the IPv4 protocol is UDP, the fragment offset is 0 and the frame holds
    /// the 8 bytes after the IPv4 header.
    pub udp: Option<Udp>,
    /// The last byte, the SN of a VL frame, when the frame holds an IPv4 header and one byte more.
    pub sn: Option<u8>,
}

/// The value of a field of a frame and whether every byte of it is in the frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FieldValue {
    /// The big-endian value of the field's bytes, a byte past the frame's end read as 0.
    pub value: u64,
    /// Whether the frame holds every byte of the field.
    pub whole: bool,
}

/// Decodes the frame `b`: its Ethernet, IPv4 and UDP headers and its SN, as far as its bytes go.
#[must_use]
pub fn decode(b: &[u8]) -> DecodedFrame {
    let eth = ethernet(b);
    let ipv4 = eth
        .filter(|e| e.ethertype == ETHERTYPE_IPV4)
        .and_then(|_| ipv4_at(b));
    let udp = ipv4.and_then(|ip| udp(b, &ip));
    let sn = ipv4
        .filter(|_| b.len() > IP_END)
        .and_then(|_| b.last().copied());
    DecodedFrame {
        len: b.len(),
        eth,
        ipv4,
        udp,
        sn,
    }
}

/// The bytes of `range` in `b` as an array, or `None` when `b` ends before its end.
fn array<const N: usize>(b: &[u8], range: Range<usize>) -> Option<[u8; N]> {
    b.get(range)?.try_into().ok()
}

/// The byte at the start of `range` in `b`.
fn byte(b: &[u8], range: Range<usize>) -> Option<u8> {
    b.get(range.start).copied()
}

fn ethernet(b: &[u8]) -> Option<Ethernet> {
    Some(Ethernet {
        dst: array(b, ETH_DST)?,
        src: array(b, ETH_SRC)?,
        ethertype: be16(b, ETH_TYPE.start)?,
    })
}

/// The IPv4 header of frame `b` read at its place, bytes 14 to 33, whatever its Ethertype;
/// `None` when the frame ends before byte 34.
#[must_use]
pub fn ipv4_at(b: &[u8]) -> Option<Ipv4> {
    let version_ihl = byte(b, IP_VERSION_IHL)?;
    let ihl = version_ihl & IP_IHL_MASK;
    let flags_frag = be16(b, IP_FLAGS_FRAG.start)?;
    let (header_len, header_len_from_ihl) = header_len(b, ihl);
    Some(Ipv4 {
        version: version_ihl >> 4,
        ihl,
        tos: byte(b, IP_TOS)?,
        total_len: be16(b, IP_TOTAL_LEN.start)?,
        id: be16(b, IP_ID.start)?,
        reserved_flag: flags_frag & IP_RF != 0,
        df: flags_frag & IP_DF != 0,
        mf: flags_frag & IP_MF != 0,
        frag_units: flags_frag & IP_FRAG_UNITS,
        ttl: byte(b, IP_TTL)?,
        protocol: byte(b, IP_PROTOCOL)?,
        checksum: be16(b, IP_CHECKSUM.start)?,
        src: array(b, IP_SRC)?,
        dst: array(b, IP_DST)?,
        header_len,
        header_len_from_ihl,
    })
}

/// The IPv4 header length of frame `b` whose IHL is `ihl`, and whether it is the one the IHL
/// gives ([`Ipv4::header_len`]).
fn header_len(b: &[u8], ihl: u8) -> (usize, bool) {
    let from_ihl = usize::from(ihl).saturating_mul(4);
    let end = ETH_HDR.saturating_add(from_ihl).saturating_add(SN_LEN);
    if from_ihl >= IP_HDR && end <= b.len() {
        (from_ihl, true)
    } else {
        (IP_HDR, false)
    }
}

fn udp(b: &[u8], ip: &Ipv4) -> Option<Udp> {
    if ip.protocol != IPPROTO_UDP || ip.frag_units != 0 {
        return None;
    }
    udp_header(b, ETH_HDR.checked_add(ip.header_len)?)
}

/// The UDP header of frame `b` at byte `at`; `None` when the frame does not hold its 8 bytes.
fn udp_header(b: &[u8], at: usize) -> Option<Udp> {
    let h = b.get(at..at.checked_add(UDP_HDR)?)?;
    let field = |r: Range<usize>| be16(h, r.start.saturating_sub(UDP_AT));
    Some(Udp {
        at,
        src_port: field(UDP_SRC)?,
        dst_port: field(UDP_DST)?,
        length: field(UDP_LENGTH)?,
        checksum: field(UDP_CHECKSUM)?,
    })
}

/// Bytes of a unit of the fragment offset.
pub const FRAG_UNIT: usize = 8;

/// The IPv4 source and destination addresses of a frame.
pub type Addresses = ([u8; 4], [u8; 4]);

/// The UDP source and destination ports of a frame.
pub type UdpPorts = (u16, u16);

/// The UDP header of frame `b` behind an IPv4 header without options, whatever the `EtherType`,
/// protocol and fragment offset; `None` when the frame does not hold it.
#[must_use]
pub fn udp_at(b: &[u8]) -> Option<Udp> {
    udp_header(b, UDP_AT)
}

/// The IP total length of frame `b`.
#[must_use]
pub fn ip_total_at(b: &[u8]) -> Option<u16> {
    be16(b, IP_TOTAL_LEN.start)
}

/// The captured bytes of a VL frame of IP total length `total`: 14 + max(46, `total` + 1).
#[must_use]
pub fn captured_len(total: u16) -> usize {
    let packet = usize::from(total).saturating_add(SN_LEN);
    ETH_HDR.saturating_add(MIN_MAC_PAYLOAD.max(packet))
}

/// The IPv4 source and destination addresses of frame `b`.
#[must_use]
pub fn addresses_at(b: &[u8]) -> Option<Addresses> {
    Some((array(b, IP_SRC)?, array(b, IP_DST)?))
}

/// The big-endian value of the bytes of `range` in frame `b`, a byte past its end read as 0;
/// `None` when the frame holds no byte of it, or the range is empty or wider than 8 bytes.
#[must_use]
pub fn field_value(b: &[u8], range: Range<usize>) -> Option<FieldValue> {
    if range.is_empty() || range.len() > 8 || range.start >= b.len() {
        return None;
    }
    let whole = range.end <= b.len();
    let value = range.fold(0_u64, |v, i| {
        (v << 8) | u64::from(b.get(i).copied().unwrap_or(0))
    });
    Some(FieldValue { value, whole })
}

/// The IPv4 header of frame `b`, options included, by [`Ipv4::header_len`] of `ip`, the header
/// [`decode`] read of `b`.
#[must_use]
pub fn ip_header<'a>(b: &'a [u8], ip: &Ipv4) -> Option<&'a [u8]> {
    b.get(ETH_HDR..ETH_HDR.checked_add(ip.header_len)?)
}

/// The IPv4 header checksum over `header`: the 16-bit ones' complement of the ones' complement
/// sum of its 16-bit words (RFC 791, section 3.1; RFC 1071, section 1: an odd last byte is the
/// high byte of a last word). 0 over a header whose checksum is right; over a header whose
/// checksum field is 0, the checksum it should hold.
#[must_use]
pub fn ipv4_checksum(header: &[u8]) -> u16 {
    !ones_sum(header, None)
}

/// The checksum field that makes the IPv4 header `header` right: [`ipv4_checksum`] over it with
/// its checksum field (header bytes 10 and 11) taken as 0.
#[must_use]
pub fn ipv4_checksum_field(header: &[u8]) -> u16 {
    !ones_sum(header, Some(CHECKSUM_WORD))
}

/// The ones' complement sum of the 16-bit words of `bytes`, the word of index `skip` left out
/// (RFC 1071, section 1: an odd last byte is the high byte of a last word).
#[must_use]
pub fn ones_sum(bytes: &[u8], skip: Option<usize>) -> u16 {
    let (words, odd) = bytes.as_chunks::<2>();
    let last = odd.first().map(|&z| [z, 0]);
    words
        .iter()
        .chain(last.as_ref())
        .enumerate()
        .filter(|&(i, _)| Some(i) != skip)
        .fold(0_u16, |s, (_, &w)| ones_add(s, u16::from_be_bytes(w)))
}

/// The ones' complement sum of `a` and `b`: their sum with its carry added back.
#[must_use]
pub fn ones_add(a: u16, b: u16) -> u16 {
    let (sum, carry) = a.overflowing_add(b);
    sum.wrapping_add(u16::from(carry))
}

/// Bytes on the wire from the destination MAC to the FCS of a frame of `captured` bytes;
/// `None` when that overflows.
#[must_use]
pub fn with_fcs(captured: usize) -> Option<usize> {
    captured.checked_add(FCS_BYTES)
}

/// Whether the first three bytes of source MAC `src` are [`SRC_MAC_CONST`].
#[must_use]
pub fn src_mac_prefix_ok(src: [u8; 6]) -> bool {
    src.starts_with(&SRC_MAC_CONST)
}

/// Whether the [`SRC_MAC_ZERO_BITS`] of the last byte of source MAC `src` are 0.
#[must_use]
pub fn src_mac_zero_bits_ok(src: [u8; 6]) -> bool {
    src.last().is_some_and(|&b| b & SRC_MAC_ZERO_BITS == 0)
}

/// Whether the constant fields of source MAC `src` are right: its first three bytes and the bits
/// of its last byte below the `Interface_ID` (ARINC 664 P7-1, 3.2.5.2). The `User_Defined_ID` and
/// the `Interface_ID` are not looked at.
#[must_use]
pub fn src_mac_constant_ok(src: [u8; 6]) -> bool {
    src_mac_prefix_ok(src) && src_mac_zero_bits_ok(src)
}

/// Whether UDP ports `(src, dst)` are those of transmit port `port`: its source port, and its
/// destination port unless the partition gives that (a SAP port, P7-1, 3.4.1.5.2).
#[must_use]
pub fn port_matches(port: &PortDef, (src, dst): (u16, u16)) -> bool {
    port.src_udp == src && (port.is_sap() || port.dst_udp == dst)
}

#[cfg(test)]
mod tests;
