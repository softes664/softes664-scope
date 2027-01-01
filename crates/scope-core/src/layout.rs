// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! P7 field layout of one captured frame: the groups and fields of its record, for the dump,
//! the details and the tree. Pure: no I/O, no GUI.
//!
//! The record runs from the destination MAC to the SN (no preamble, SFD or FCS). A VL frame
//! gets the ARINC 664 P7 fields (Part 7-1); other traffic gets the fields of its protocol and
//! `Data` for the rest. The fields of all groups cover the record exactly once.

use std::ops::Range;

use scope_decode::frame::{
    DST_CONSTANT, DST_VL_ID, ETH_DST, ETH_HDR, ETH_SRC, ETH_TYPE, ETHERTYPE_IPV4, IP_CHECKSUM,
    IP_DST, IP_FLAGS_FRAG, IP_FRAG_UNITS, IP_HDR, IP_ID, IP_IHL_MASK, IP_MF, IP_PROTOCOL, IP_SRC,
    IP_TOS, IP_TOTAL_LEN, IP_TTL, IP_VERSION_IHL, IPPROTO_UDP, SRC_CONSTANT, SRC_INTERFACE_ID,
    SRC_USER_ID, UDP_CHECKSUM, UDP_DST, UDP_HDR, UDP_LENGTH, UDP_SRC, decode, field_value,
};

use crate::frame::{
    ETHERTYPE_ARP, FrameKind, IPPROTO_ICMP, IPPROTO_TCP, Proto, TFTP_RRQ, TFTP_WRQ, fmt_vl,
};

/// Colour family of a group; the GUI maps each to a tint.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tint {
    /// Ethernet header.
    Ethernet,
    /// IPv4 header, and ARP.
    Ipv4,
    /// UDP header, and TFTP.
    Udp,
    /// UDP payload, and bytes no protocol claims.
    Payload,
    /// The SN byte.
    Sequence,
}

/// One field of a record: its bytes and its value as text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FieldSpan {
    /// Field name as shown.
    pub name: &'static str,
    /// Byte range in the record.
    pub bytes: Range<usize>,
    /// Value as shown.
    pub value: String,
}

/// A group of fields (a protocol layer or a P7 part of the record).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Group {
    /// Group name as shown.
    pub name: &'static str,
    /// Colour family of the group.
    pub tint: Tint,
    /// Fields in record order.
    pub fields: Vec<FieldSpan>,
}

/// Groups and fields of a frame record (`bytes` is the record, `kind` its [`FrameKind`]).
#[must_use]
pub fn layout(bytes: &[u8], kind: FrameKind) -> Vec<Group> {
    let n = bytes.len();
    let mut groups = Vec::new();
    match kind {
        FrameKind::Data => vl_groups(bytes, &mut groups),
        FrameKind::Unparsed(_) => {
            if n >= ETH_HDR {
                push_group(
                    &mut groups,
                    "Ethernet",
                    Tint::Ethernet,
                    plain_ethernet(bytes, n),
                );
            }
        }
        FrameKind::Other(proto) => other_groups(bytes, proto, &mut groups),
    }
    if kind != FrameKind::Data {
        // what no group covers is data
        let cursor = groups
            .iter()
            .flat_map(|g| &g.fields)
            .map(|f| f.bytes.end)
            .max()
            .unwrap_or(0);
        push_group(&mut groups, "Data", Tint::Payload, data_rest(cursor, n));
    }
    groups
}

/// Index of the group and of the field (in that group) whose bytes hold `at`.
#[must_use]
pub fn field_at(groups: &[Group], at: usize) -> Option<(usize, usize)> {
    groups.iter().enumerate().find_map(|(g, grp)| {
        grp.fields
            .iter()
            .position(|f| f.bytes.contains(&at))
            .map(|k| (g, k))
    })
}

/// The value of field `range` (at most 8 bytes) of record `b`, a byte past the record end read as
/// 0 (the value of a field clipped by the record end).
fn value_of(b: &[u8], range: Range<usize>) -> u64 {
    field_value(b, range).map_or(0, |v| v.value)
}

/// The bytes of field `range` (at most 8) of record `b`, as [`value_of`] reads them.
fn bytes_of(b: &[u8], range: Range<usize>) -> Vec<u8> {
    let len = range.len();
    value_of(b, range).to_be_bytes()[8 - len..].to_vec()
}

/// The value of the one-byte field `range` of record `b`.
fn u8_of(b: &[u8], range: Range<usize>) -> u8 {
    value_of(b, range) as u8
}

/// The value of the two-byte field `range` of record `b`.
fn u16_of(b: &[u8], range: Range<usize>) -> u16 {
    value_of(b, range) as u16
}

/// Hex bytes of field `range` joined by `:`.
fn hex_run(b: &[u8], range: Range<usize>) -> String {
    bytes_of(b, range)
        .iter()
        .map(|k| format!("{k:02x}"))
        .collect::<Vec<_>>()
        .join(":")
}

/// Dotted IPv4 address `a`.
fn dotted(a: &[u8]) -> String {
    format!("{}.{}.{}.{}", a[0], a[1], a[2], a[3])
}

fn ethertype(e: u16) -> String {
    match e {
        ETHERTYPE_IPV4 => "0x0800 IPv4".into(),
        ETHERTYPE_ARP => "0x0806 ARP".into(),
        other => format!("0x{other:04x}"),
    }
}

/// Adds a field over `bytes`, clipped to `limit`; a range that starts at or after `limit` is
/// no field.
fn push(
    fields: &mut Vec<FieldSpan>,
    limit: usize,
    name: &'static str,
    bytes: Range<usize>,
    value: String,
) {
    let end = bytes.end.min(limit);
    if bytes.start < end {
        fields.push(FieldSpan {
            name,
            bytes: bytes.start..end,
            value,
        });
    }
}

/// Adds a group unless it has no field.
fn push_group(groups: &mut Vec<Group>, name: &'static str, tint: Tint, fields: Vec<FieldSpan>) {
    if !fields.is_empty() {
        groups.push(Group { name, tint, fields });
    }
}

fn data_rest(from: usize, n: usize) -> Vec<FieldSpan> {
    let mut f = Vec::new();
    push(
        &mut f,
        n,
        "Data",
        from..n,
        format!("{} B", n.saturating_sub(from)),
    );
    f
}

/// Destination, source and type of a record (no VL split).
fn plain_ethernet(b: &[u8], limit: usize) -> Vec<FieldSpan> {
    let mut f = Vec::new();
    push(&mut f, limit, "Destination", ETH_DST, hex_run(b, ETH_DST));
    push(&mut f, limit, "Source", ETH_SRC, hex_run(b, ETH_SRC));
    push(
        &mut f,
        limit,
        "Type",
        ETH_TYPE,
        ethertype(u16_of(b, ETH_TYPE)),
    );
    f
}

/// The P7 split of a VL frame's Ethernet header.
fn vl_ethernet(b: &[u8], limit: usize) -> Vec<FieldSpan> {
    let mut f = Vec::new();
    push(
        &mut f,
        limit,
        "Destination: Constant field",
        DST_CONSTANT,
        hex_run(b, DST_CONSTANT),
    );
    push(
        &mut f,
        limit,
        "Destination: Virtual Link Identifier",
        DST_VL_ID,
        fmt_vl(u16_of(b, DST_VL_ID)),
    );
    push(
        &mut f,
        limit,
        "Source: Constant field",
        SRC_CONSTANT,
        hex_run(b, SRC_CONSTANT),
    );
    push(
        &mut f,
        limit,
        "Source: User_Defined_ID",
        SRC_USER_ID,
        format!("0x{:04x}", u16_of(b, SRC_USER_ID)),
    );
    push(
        &mut f,
        limit,
        "Source: Interface_ID",
        SRC_INTERFACE_ID,
        interface_id(u8_of(b, SRC_INTERFACE_ID)),
    );
    push(
        &mut f,
        limit,
        "Type",
        ETH_TYPE,
        ethertype(u16_of(b, ETH_TYPE)),
    );
    f
}

/// `Interface_ID` is bits 7–5 of byte 11; the bits 4–0 are constant 0.
fn interface_id(byte: u8) -> String {
    match byte & 0xE0 {
        0x20 => "A (bits 001)".into(),
        0x40 => "B (bits 010)".into(),
        _ => format!("other (bits {:03b})", byte >> 5),
    }
}

/// Where the IPv4 header of record `b` ends, its options included.
fn ipv4_end(b: &[u8]) -> usize {
    ETH_HDR + decode(b).ipv4.map_or(IP_HDR, |ip| ip.header_len)
}

/// Whether record `b` is a first fragment (offset 0), or holds no IPv4 header to say otherwise.
fn first_fragment(b: &[u8]) -> bool {
    decode(b).ipv4.is_none_or(|ip| ip.frag_units == 0)
}

/// Source or destination address `a`. A VL address (`10.u.u.p`, from the P7 address structure)
/// names its `User_Defined_ID` and partition.
fn address(a: &[u8], vl: bool) -> String {
    let d = dotted(a);
    if vl && a[0] == 10 {
        format!(
            "{d} · User_Defined_ID 0x{:04x} · partition {}",
            u16::from_be_bytes([a[1], a[2]]),
            a[3] & 0x1F
        )
    } else {
        d
    }
}

fn protocol(p: u8) -> String {
    match p {
        IPPROTO_ICMP => "1 ICMP".into(),
        IPPROTO_TCP => "6 TCP".into(),
        IPPROTO_UDP => "17 UDP".into(),
        other => other.to_string(),
    }
}

/// IPv4 header fields (from byte 14). `vl` marks the P7 address structure.
fn ipv4_fields(b: &[u8], limit: usize, vl: bool) -> Vec<FieldSpan> {
    let mut f = Vec::new();
    let flags = u16_of(b, IP_FLAGS_FRAG);
    let version_ihl = u8_of(b, IP_VERSION_IHL);
    let version = format!(
        "{} / {} B",
        version_ihl >> 4,
        (version_ihl & IP_IHL_MASK) * 4
    );
    push(&mut f, limit, "Version / IHL", IP_VERSION_IHL, version);
    let tos = format!("0x{:02x}", u8_of(b, IP_TOS));
    push(&mut f, limit, "Type of service", IP_TOS, tos);
    let total = u16_of(b, IP_TOTAL_LEN).to_string();
    push(&mut f, limit, "Total length", IP_TOTAL_LEN, total);
    let id = u16_of(b, IP_ID).to_string();
    push(&mut f, limit, "Identification", IP_ID, id);
    let mf = u8::from(flags & IP_MF != 0);
    let offset = usize::from(flags & IP_FRAG_UNITS) * 8;
    let frag = format!("MF={mf} · offset {offset}");
    push(
        &mut f,
        limit,
        "Flags / Fragment offset",
        IP_FLAGS_FRAG,
        frag,
    );
    let ttl = u8_of(b, IP_TTL).to_string();
    push(&mut f, limit, "Time to live", IP_TTL, ttl);
    let proto = protocol(u8_of(b, IP_PROTOCOL));
    push(&mut f, limit, "Protocol", IP_PROTOCOL, proto);
    let sum = format!("0x{:04x}", u16_of(b, IP_CHECKSUM));
    push(&mut f, limit, "Header checksum", IP_CHECKSUM, sum);
    let src = address(&bytes_of(b, IP_SRC), vl);
    push(&mut f, limit, "Source address", IP_SRC, src);
    let dst = bytes_of(b, IP_DST);
    let multicast = vl && dst[0] == 224 && dst[1] == 224;
    let dst = if multicast {
        let vl_id = u16::from_be_bytes([dst[2], dst[3]]);
        format!("224.224.{}.{} · {}", dst[2], dst[3], fmt_vl(vl_id))
    } else {
        address(&dst, vl)
    };
    push(&mut f, limit, "Destination address", IP_DST, dst);
    let options = IP_DST.end..ipv4_end(b);
    let len = format!("{} B", options.len());
    push(&mut f, limit, "Options", options, len);
    f
}

/// UDP header fields, the 8 bytes after the IPv4 header.
fn udp_fields(b: &[u8], limit: usize) -> Vec<FieldSpan> {
    // the ranges are those behind an IPv4 header without options
    let options = ipv4_end(b) - UDP_SRC.start;
    let at = |field: Range<usize>| field.start + options..field.end + options;
    let mut f = Vec::new();
    let src = u16_of(b, at(UDP_SRC)).to_string();
    push(&mut f, limit, "Source port", at(UDP_SRC), src);
    let dst = u16_of(b, at(UDP_DST)).to_string();
    push(&mut f, limit, "Destination port", at(UDP_DST), dst);
    let len = u16_of(b, at(UDP_LENGTH)).to_string();
    push(&mut f, limit, "Length", at(UDP_LENGTH), len);
    let sum = u16_of(b, at(UDP_CHECKSUM));
    let note = if sum == 0 { " (not used)" } else { "" };
    let sum = format!("0x{sum:04x}{note}");
    push(&mut f, limit, "Checksum", at(UDP_CHECKSUM), sum);
    f
}

/// The P7 groups of a VL frame: Ethernet, IPv4, UDP (first fragment), UDP payload with
/// padding, and the sequence number last.
fn vl_groups(b: &[u8], groups: &mut Vec<Group>) {
    let n = b.len();
    // every field but the SN ends before the SN, the last byte
    let limit = n.saturating_sub(1);
    push_group(groups, "Ethernet", Tint::Ethernet, vl_ethernet(b, limit));
    push_group(groups, "IPv4", Tint::Ipv4, ipv4_fields(b, limit, true));
    let first = first_fragment(b);
    if first {
        push_group(groups, "UDP", Tint::Udp, udp_fields(b, limit));
    }
    // the payload starts after the UDP header of the first fragment, else after the IPv4 header
    let start = ipv4_end(b) + if first { UDP_HDR } else { 0 };
    // the IPv4 total length counts from byte 14; the padding follows it up to the SN
    let end = (ETH_HDR + usize::from(u16_of(b, IP_TOTAL_LEN))).max(start);
    let mut pay = Vec::new();
    let shown = end.min(limit).saturating_sub(start);
    push(
        &mut pay,
        limit,
        "UDP payload",
        start..end,
        format!("{shown} B"),
    );
    push(
        &mut pay,
        limit,
        "Padding",
        end..limit,
        format!("{} B", limit.saturating_sub(end)),
    );
    push_group(groups, "UDP payload", Tint::Payload, pay);
    if let Some(&sn) = b.last() {
        let fields = vec![FieldSpan {
            name: "Sequence Number",
            bytes: n - 1..n,
            value: sn.to_string(),
        }];
        push_group(groups, "Sequence Number", Tint::Sequence, fields);
    }
}

/// Groups of other traffic: Ethernet, then the fields of its protocol (ARP; IPv4 with UDP and
/// TFTP where present). `Data` for the rest is added by [`layout`].
fn other_groups(b: &[u8], proto: Proto, groups: &mut Vec<Group>) {
    let n = b.len();
    push_group(groups, "Ethernet", Tint::Ethernet, plain_ethernet(b, n));
    match proto {
        Proto::Arp => push_group(groups, "ARP", Tint::Ipv4, arp_fields(b, n)),
        Proto::Ether { .. } => {}
        _ => {
            if n >= ETH_HDR + IP_HDR {
                push_group(groups, "IPv4", Tint::Ipv4, ipv4_fields(b, n, false));
            }
            if first_fragment(b) {
                if matches!(proto, Proto::Udp | Proto::Tftp) {
                    push_group(groups, "UDP", Tint::Udp, udp_fields(b, n));
                }
                if proto == Proto::Tftp {
                    push_group(groups, "TFTP", Tint::Udp, tftp_fields(b, n));
                }
            }
        }
    }
}

/// ARP fields (bytes 14..42).
fn arp_fields(b: &[u8], limit: usize) -> Vec<FieldSpan> {
    let mut f = Vec::new();
    let op = match u16_of(b, 20..22) {
        1 => "1 request".to_string(),
        2 => "2 reply".to_string(),
        other => other.to_string(),
    };
    push(
        &mut f,
        limit,
        "Hardware type",
        14..16,
        u16_of(b, 14..16).to_string(),
    );
    push(
        &mut f,
        limit,
        "Protocol type",
        16..18,
        format!("0x{:04x}", u16_of(b, 16..18)),
    );
    push(
        &mut f,
        limit,
        "Hardware size",
        18..19,
        u8_of(b, 18..19).to_string(),
    );
    push(
        &mut f,
        limit,
        "Protocol size",
        19..20,
        u8_of(b, 19..20).to_string(),
    );
    push(&mut f, limit, "Opcode", 20..22, op);
    push(&mut f, limit, "Sender MAC", 22..28, hex_run(b, 22..28));
    push(
        &mut f,
        limit,
        "Sender IP",
        28..32,
        dotted(&bytes_of(b, 28..32)),
    );
    push(&mut f, limit, "Target MAC", 32..38, hex_run(b, 32..38));
    push(
        &mut f,
        limit,
        "Target IP",
        38..42,
        dotted(&bytes_of(b, 38..42)),
    );
    f
}

/// TFTP opcode, after the UDP header, and, for a request, its file name (NUL-terminated). A record
/// that ends before the opcode has none: its bytes are `Data`.
fn tftp_fields(b: &[u8], limit: usize) -> Vec<FieldSpan> {
    let mut f = Vec::new();
    let opcode = ipv4_end(b) + UDP_HDR;
    let start = opcode + 2;
    if limit < start {
        return f;
    }
    let op = u16_of(b, opcode..start);
    let name = match op {
        1 => "RRQ".to_string(),
        2 => "WRQ".to_string(),
        3 => "DATA".to_string(),
        4 => "ACK".to_string(),
        5 => "ERROR".to_string(),
        6 => "OACK".to_string(),
        other => other.to_string(),
    };
    let value = format!("{op} {name}");
    push(&mut f, limit, "Opcode", opcode..start, value);
    if op == TFTP_RRQ || op == TFTP_WRQ {
        let (text_end, field_end) = match b[start..limit].iter().position(|&c| c == 0) {
            Some(p) => (start + p, start + p + 1),
            None => (limit, limit),
        };
        let text = String::from_utf8_lossy(&b[start..text_end]).into_owned();
        push(&mut f, limit, "File name", start..field_end, text);
    }
    f
}

#[cfg(test)]
mod tests;
