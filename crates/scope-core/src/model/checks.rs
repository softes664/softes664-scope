// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! Checks of the length and the header fields of each VL data frame. The general ones follow the
//! Ethernet, IPv4 and ARINC 664 P7-1 rules and need no table: [`WarningKind::FrameShort`],
//! [`WarningKind::SourceMac`], [`WarningKind::IpChecksum`] and [`WarningKind::IpLength`]. The
//! table ones hold a frame of a VL the table sends against that VL's record and transmit ports:
//! [`WarningKind::FrameLong`], [`WarningKind::IpDestination`] and [`WarningKind::UdpPorts`].

use std::collections::HashMap;
use std::ops::Range;

use scope_decode::frame::{
    DecodedFrame, ETH_HDR, IP_CHECKSUM, IP_DST, IP_HDR, IP_TOTAL_LEN, MIN_IP_TOTAL, MIN_WIRE_FRAME,
    SN_LEN, SRC_CONSTANT, SRC_INTERFACE_ID, UDP_DST, UDP_SRC, decode, ip_header, ipv4_checksum,
    ipv4_checksum_field, port_matches, src_mac_constant_ok, src_mac_prefix_ok,
    src_mac_zero_bits_ok, with_fcs,
};
use scope_decode::table::{DIR_TX, PortDef, Table};

use super::{Channel, Frame, FrameKind, Warning, WarningKind, idx32};

/// Bytes of a frame that a warning of `kind` holds wrong: the constant fields of the source MAC
/// that are wrong, the IPv4 total length, checksum or destination, the two UDP ports. None for
/// a frame length out of its limits, which no field holds, or a kind that is no frame check.
#[must_use]
#[expect(
    clippy::single_range_in_vec_init,
    reason = "a list of byte ranges, most kinds holding one"
)]
pub fn field_bytes(kind: WarningKind) -> Vec<Range<usize>> {
    match kind {
        WarningKind::SourceMac { mac } => {
            let mut out = Vec::new();
            if !src_mac_prefix_ok(mac) {
                out.push(SRC_CONSTANT);
            }
            if !src_mac_zero_bits_ok(mac) {
                out.push(SRC_INTERFACE_ID);
            }
            out
        }
        WarningKind::IpLength { .. } => vec![IP_TOTAL_LEN],
        WarningKind::IpChecksum { .. } => vec![IP_CHECKSUM],
        WarningKind::IpDestination { .. } => vec![IP_DST],
        WarningKind::UdpPorts => vec![UDP_SRC.start..UDP_DST.end],
        _ => Vec::new(),
    }
}

/// What the table checks need of a VL the table sends: its first transmit record's Lmax and
/// the transmit ports of that record.
struct TxVl<'t> {
    lmax: u16,
    ports: Vec<&'t PortDef>,
}

/// The VLs `table` sends, by VL ID: of a VL listed more than once, its first transmit record.
fn tx_vls(table: &Table) -> HashMap<u16, TxVl<'_>> {
    let mut out = HashMap::new();
    for (i, v) in table
        .vls
        .iter()
        .enumerate()
        .filter(|(_, v)| v.dir == DIR_TX)
    {
        out.entry(v.vl_id).or_insert_with(|| TxVl {
            lmax: v.lmax,
            ports: table
                .ports
                .iter()
                .filter(|p| p.dir == DIR_TX && usize::from(p.vl) == i)
                .collect(),
        });
    }
    out
}

/// The warnings of the frame checks on `channels`: each check at most once per VL data frame;
/// the table checks only with a `table`, and only on a VL it sends. Frames sent by the host are
/// left out, as they can be captured before the card pads them.
pub(super) fn warnings(channels: &[Channel], table: Option<&Table>) -> Vec<Warning> {
    let vls = table.map_or_else(HashMap::new, tx_vls);
    let mut out = Vec::new();
    for (c, ch) in channels.iter().enumerate() {
        let checked = ch
            .frames
            .iter()
            .enumerate()
            .filter(|(_, f)| f.kind == FrameKind::Data && !f.from_host);
        for (i, f) in checked {
            let b = &ch.data[f.bytes.clone()];
            let d = decode(b);
            let vl = vls.get(&f.vl);
            let [ip_destination, udp_ports] = vl.map_or([None, None], |v| port_checks(&d, f, v));
            let kinds = [
                frame_short(&d),
                vl.and_then(|v| frame_long(&d, v)),
                source_mac(&d),
                ip_checksum(b, &d),
                ip_length(&d),
                ip_destination,
                udp_ports,
            ];
            for kind in kinds.into_iter().flatten() {
                out.push(Warning::at(kind, ch.net, c, f.t_ns, Some(idx32(i))));
            }
        }
    }
    out
}

/// Bytes of the decoded frame `d` with its FCS.
fn wire_len(d: &DecodedFrame) -> usize {
    with_fcs(d.len).unwrap_or(usize::MAX)
}

/// `FrameShort` when the decoded frame `d` with its FCS is under [`MIN_WIRE_FRAME`].
fn frame_short(d: &DecodedFrame) -> Option<WarningKind> {
    (wire_len(d) < MIN_WIRE_FRAME).then_some(WarningKind::FrameShort)
}

/// `FrameLong` when the decoded frame `d` with its FCS is over the Lmax of its VL `vl`.
fn frame_long(d: &DecodedFrame, vl: &TxVl<'_>) -> Option<WarningKind> {
    let lmax = vl.lmax;
    (wire_len(d) > usize::from(lmax)).then_some(WarningKind::FrameLong { lmax })
}

/// `SourceMac` when a constant field of the source MAC of the decoded frame `d` is wrong. The
/// `Interface_ID` in its last byte is left to `NetworkFromInterface`.
fn source_mac(d: &DecodedFrame) -> Option<WarningKind> {
    let mac = d.eth?.src;
    (!src_mac_constant_ok(mac)).then_some(WarningKind::SourceMac { mac })
}

/// `IpChecksum` when the checksum over the IPv4 header of frame `b` (decoded `d`, the header by
/// [`ip_header`]) is not 0, with the checksum the header should hold ([`ipv4_checksum_field`]).
fn ip_checksum(b: &[u8], d: &DecodedFrame) -> Option<WarningKind> {
    let ip = d.ipv4?;
    let header = ip_header(b, &ip)?;
    if ipv4_checksum(header) == 0 {
        return None;
    }
    Some(WarningKind::IpChecksum {
        found: ip.checksum,
        expected: ipv4_checksum_field(header),
    })
}

/// `IpLength` when the IPv4 total length of the decoded frame `d` is under [`MIN_IP_TOTAL`], over
/// the bytes up to the SN, or under them in a frame that needs no padding. What the padding holds
/// is not looked at.
fn ip_length(d: &DecodedFrame) -> Option<WarningKind> {
    let total = d.ipv4?.total_len;
    // a capture record can be longer than any total length; u32 holds every record length
    let room = u32::try_from(d.len - ETH_HDR - SN_LEN).unwrap_or(u32::MAX);
    let padded = wire_len(d) == MIN_WIRE_FRAME;
    let fits = u32::from(total) == room || (padded && u32::from(total) < room);
    (total < MIN_IP_TOTAL || !fits).then_some(WarningKind::IpLength { total, room })
}

/// The UDP ports of the decoded frame `d` that the port check judges: those of a first fragment
/// whose IPv4 header has no options (a VL frame has none; a frame with options gets no port check).
fn udp_of(d: &DecodedFrame) -> Option<(u16, u16)> {
    d.udp
        .filter(|_| d.ipv4.is_some_and(|ip| ip.header_len == IP_HDR))
        .map(|u| (u.src_port, u.dst_port))
}

/// `IpDestination` and `UdpPorts` of frame `f` (decoded `d`) against the transmit ports of its
/// VL `vl`; neither for a VL without one. `UdpPorts` when the UDP ports are read ([`udp_of`])
/// and match no port ([`port_matches`]). `IpDestination` when no port the frame may be from
/// allows its IPv4 destination: the ports its UDP ports match, or all of them when they match
/// none or are not read. A SAP port, or one whose kind of destination is unknown, allows any.
fn port_checks(d: &DecodedFrame, f: &Frame, vl: &TxVl<'_>) -> [Option<WarningKind>; 2] {
    let Some(ip) = d.ipv4.filter(|_| !vl.ports.is_empty()) else {
        return [None, None];
    };
    let udp = udp_of(d);
    let fit = |p: &PortDef| udp.is_some_and(|u| port_matches(p, u));
    let any_fits = vl.ports.iter().any(|p| fit(p));
    let addr = ip.dst;
    let allowed = vl
        .ports
        .iter()
        .filter(|p| !any_fits || fit(p))
        .any(|p| p.dst_ip(f.vl).is_none_or(|ip| ip == addr));
    [
        (!allowed).then_some(WarningKind::IpDestination { addr }),
        (udp.is_some() && !any_fits).then_some(WarningKind::UdpPorts),
    ]
}
