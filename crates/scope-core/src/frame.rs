// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! Frame parsing: VL, network, IPv4 fragment fields, UDP ports and SN of one captured frame,
//! and the fragment numbering (k/n) of the messages of one channel.
//!
//! A frame that fails a step is kept as [`FrameKind::Unparsed`] with the reason. A frame that is
//! not VL traffic at all (ARP, IPv4 of another kind, other Ethertypes) is [`FrameKind::Other`]
//! with its protocol.

use std::collections::{HashMap, HashSet};
use std::ops::Range;

use scope_decode::bytes::be16;
use scope_decode::frame::{DST_VL_ID, DecodedFrame, ETH_SRC, SRC_INTERFACE_ID, decode};

use crate::table::{NETWORK_A, NETWORK_B};

pub use scope_decode::frame::{ETH_HDR, ETHERTYPE_IPV4, IP_HDR, IP_MF, IPPROTO_UDP, UDP_HDR};

/// Shortest frame we parse: Ethernet and IPv4 headers and one byte (the SN).
pub const MIN_FRAME: usize = ETH_HDR + IP_HDR + 1;
/// Ethertype of ARP.
pub const ETHERTYPE_ARP: u16 = 0x0806;
/// IP protocol number of ICMP.
pub const IPPROTO_ICMP: u8 = 1;
/// IP protocol number of TCP.
pub const IPPROTO_TCP: u8 = 6;
/// UDP port of TFTP requests (RRQ, WRQ); replies come from ephemeral ports.
pub const TFTP_PORT: u16 = 69;
/// TFTP opcodes of the requests that open a transfer.
pub(crate) const TFTP_RRQ: u16 = 1;
pub(crate) const TFTP_WRQ: u16 = 2;
/// First byte of a multicast VL destination MAC (`03:00:00:00`), used without a table.
pub const VL_MAC_FIRST: u8 = 0x03;
/// Place in a frame of the last byte of the source MAC, which names the network.
pub const SRC_NET_AT: usize = SRC_INTERFACE_ID.start;
/// Last byte of the source MAC on network A.
pub const SRC_NET_A: u8 = 0x20;
/// Last byte of the source MAC on network B.
pub const SRC_NET_B: u8 = 0x40;

/// Redundant network of a frame or channel.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Net {
    /// Network A.
    A,
    /// Network B.
    B,
}

impl Net {
    /// `A`/`B`.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::A => "A",
            Self::B => "B",
        }
    }

    /// Bit of the network in a VL's `networks` ([`NETWORK_A`], [`NETWORK_B`]).
    #[must_use]
    pub fn bit(self) -> u8 {
        match self {
            Self::A => NETWORK_A,
            Self::B => NETWORK_B,
        }
    }
}

/// Why a frame could not be parsed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unparsed {
    /// Shorter than [`MIN_FRAME`].
    Short,
    /// Destination MAC does not start with the table's MAC constant (or with `0x03` without
    /// a table).
    MacConstant,
    /// Ethertype is not IPv4, or the IP version is not 4.
    NotIpv4,
    /// IP protocol is not UDP.
    NotUdp,
    /// Source MAC names no network and the interface has none.
    NoNetwork,
}

/// Protocol of a frame that is not VL traffic.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Proto {
    /// ARP (Ethertype 0x0806).
    Arp,
    /// ICMP over IPv4.
    Icmp,
    /// TCP over IPv4.
    Tcp,
    /// UDP other than TFTP.
    Udp,
    /// TFTP: UDP to port 69 or from/to the client endpoint of a request ([`mark_tftp`]).
    Tftp,
    /// IPv4 with another protocol number.
    Ipv4 {
        /// IP protocol number.
        proto: u8,
    },
    /// Another Ethertype, or IPv4 without a whole IPv4 header.
    Ether {
        /// Ethertype of the frame.
        ethertype: u16,
    },
}

impl Proto {
    /// Name in the GUI and the CLI: `ARP`, `TFTP`, `IPv4 proto 89`, `Ethertype 0x86dd`.
    #[must_use]
    pub fn name(self) -> String {
        match self {
            Self::Arp => "ARP".into(),
            Self::Icmp => "ICMP".into(),
            Self::Tcp => "TCP".into(),
            Self::Udp => "UDP".into(),
            Self::Tftp => "TFTP".into(),
            Self::Ipv4 { proto } => format!("IPv4 proto {proto}"),
            Self::Ether { ethertype } => format!("Ethertype 0x{ethertype:04x}"),
        }
    }
}

/// Parsed, not VL traffic, or not parsed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FrameKind {
    /// VL traffic with its header fields parsed.
    Data,
    /// Not parsed, for the reason given.
    Unparsed(Unparsed),
    /// Not VL traffic: labelled by its protocol, not counted as unparsed.
    Other(Proto),
}

/// One captured frame with its header fields. Fields that belong to the schedule match
/// (`slot`, `late_ns`, `twin`) are filled later by the fit, `copy_skew_ns` by the run model;
/// `frag_k`/`frag_n` by [`number_fragments`]; `wire_ns` by the caller that knows the speed
/// ([`crate::wire::wire_ns`]).
#[derive(Debug, Clone, PartialEq)]
pub struct Frame {
    /// Time of the preamble start, ns (the capture stamp until the model rebases it).
    pub t_ns: i64,
    /// Time on the wire, ns; `None` when the speed is unknown.
    pub wire_ns: Option<i64>,
    /// Captured bytes (no FCS).
    pub captured: u16,
    /// Range of the frame bytes in the channel's byte buffer (`0..captured` from [`parse`]).
    pub bytes: Range<usize>,
    /// Parsed, not VL traffic, or not parsed.
    pub kind: FrameKind,
    /// Network from the source MAC, else the interface network; `None` when unparsed for it.
    pub net: Option<Net>,
    /// The network came from the interface, not from the source MAC (the run gets one
    /// `NetworkFromInterface` warning).
    pub net_from_iface: bool,
    /// VL number: the last two bytes of the destination MAC.
    pub vl: u16,
    /// Sequence number: the last captured byte.
    pub sn: u8,
    /// IPv4 identification.
    pub ip_id: u16,
    /// Fragment offset in bytes.
    pub frag_off: u16,
    /// More-fragments flag of the IPv4 header.
    pub more_frags: bool,
    /// Fragment number in its message, 1-based (0 until numbered).
    pub frag_k: u8,
    /// Fragments in its message (0 until numbered).
    pub frag_n: u8,
    /// UDP (source, destination) ports, from the fragment with offset 0, read after the IPv4
    /// header and its options ([`scope_decode::frame::Ipv4::header_len`]).
    pub udp: Option<(u16, u16)>,
    /// (VL row, slot index) of the matched slot.
    pub slot: Option<(u16, u32)>,
    /// Lateness against the slot, ns; negative for a frame sent before it.
    pub late_ns: Option<i64>,
    /// Index of the frame of the same schedule position on the other network.
    pub twin: Option<u32>,
    /// Time of the B copy minus the A copy, ns, the same value in both; `None` when not measured
    /// ([`crate::model::CopySkew`]) or when the frame has no copy.
    pub copy_skew_ns: Option<i64>,
    /// Source MAC is the capturing port's MAC ([`mark_host`]): sent by the host, whose stamps
    /// may come from another clock.
    pub from_host: bool,
}

impl Frame {
    /// Lateness above `allowed_ns`, the allowed jitter of its channel's network
    /// ([`crate::model::Run::allowed_jitter_ns`]); false without either.
    #[must_use]
    pub fn is_late(&self, allowed_ns: Option<i64>) -> bool {
        matches!((self.late_ns, allowed_ns), (Some(late), Some(allowed)) if late > allowed)
    }

    /// Whether its source MAC names the other network than `net`, its port's (a network taken
    /// from the interface names none); the model's `NetworksMixed` warning counts these frames.
    #[must_use]
    pub fn names_other_net(&self, net: Net) -> bool {
        !self.net_from_iface && self.net.is_some_and(|n| n != net)
    }
}

/// A VL number in decimal, as shown in the text: `VL 17`.
#[must_use]
pub fn fmt_vl(vl: u16) -> String {
    format!("VL {vl}")
}

/// Parses one captured frame stamped `stamp_ns`.
///
/// VL: bytes 4..6 of the destination MAC when bytes 0..4 equal `mac_const`; without a table
/// (`mac_const` None) when byte 0 is `0x03`. Network from the last source MAC byte (`0x20` A,
/// `0x40` B), else `iface_net` with `net_from_iface` set. Other frames get [`FrameKind::Other`]
/// and no network (the channel's applies).
#[must_use]
pub fn parse(
    bytes: &[u8],
    stamp_ns: i64,
    iface_net: Option<Net>,
    mac_const: Option<[u8; 4]>,
) -> Frame {
    let captured = u16::try_from(bytes.len()).unwrap_or(u16::MAX);
    let mut f = Frame {
        t_ns: stamp_ns,
        wire_ns: None,
        captured,
        bytes: 0..usize::from(captured),
        kind: FrameKind::Data,
        net: None,
        net_from_iface: false,
        vl: 0,
        sn: 0,
        ip_id: 0,
        frag_off: 0,
        more_frags: false,
        frag_k: 0,
        frag_n: 0,
        udp: None,
        slot: None,
        late_ns: None,
        twin: None,
        copy_skew_ns: None,
        from_host: false,
    };
    match parse_fields(bytes, iface_net, mac_const, &mut f) {
        Ok(()) => f,
        Err(reason) => Frame {
            kind: FrameKind::Unparsed(reason),
            ..f
        },
    }
}

fn parse_fields(
    b: &[u8],
    iface_net: Option<Net>,
    mac_const: Option<[u8; 4]>,
    f: &mut Frame,
) -> Result<(), Unparsed> {
    let d = decode(b);
    let eth = d.eth.ok_or(Unparsed::Short)?;
    let is_vl = match mac_const {
        Some(mc) => eth.dst.starts_with(&mc),
        None => eth.dst[0] == VL_MAC_FIRST,
    };
    if !is_vl {
        // malformed VL: IPv4 to a group address with the VL bits (both set) that is not the
        // broadcast address; any other destination is traffic of another kind
        let vl_bits = eth.dst[0] & 0x03 == 0x03;
        let broadcast = eth.dst == [0xff; 6];
        if vl_bits && !broadcast && eth.ethertype == ETHERTYPE_IPV4 {
            return Err(Unparsed::MacConstant);
        }
        f.kind = FrameKind::Other(classify_other(&d, f));
        return Ok(());
    }
    if b.len() < MIN_FRAME {
        return Err(Unparsed::Short);
    }
    // the decoder reads an IPv4 header only behind the IPv4 Ethertype
    let ip = d
        .ipv4
        .filter(|ip| ip.version == 4)
        .ok_or(Unparsed::NotIpv4)?;
    if ip.protocol != IPPROTO_UDP {
        return Err(Unparsed::NotUdp);
    }
    // the frame holds MIN_FRAME bytes, past the source MAC and the VL ID
    f.net = match b[SRC_NET_AT] {
        SRC_NET_A => Some(Net::A),
        SRC_NET_B => Some(Net::B),
        _ => {
            let net = iface_net.ok_or(Unparsed::NoNetwork)?;
            f.net_from_iface = true;
            Some(net)
        }
    };
    f.vl = be16(b, DST_VL_ID.start).unwrap_or_default();
    ipv4_fields(&d, f);
    f.sn = d.sn.unwrap_or_default();
    Ok(())
}

/// IPv4 identification, fragment fields and (fragment offset 0, UDP) UDP ports of the decoded
/// frame `d`, which holds a whole Ethernet and IPv4 header.
fn ipv4_fields(d: &DecodedFrame, f: &mut Frame) {
    let Some(ip) = d.ipv4 else {
        return;
    };
    f.ip_id = ip.id;
    f.frag_off = ip.frag_units * 8;
    f.more_frags = ip.mf;
    f.udp = d.udp.map(|u| (u.src_port, u.dst_port));
}

/// Protocol of a frame that is not VL traffic, from its Ethertype; IPv4 fields are filled in
/// `f` when a whole IPv4 header of version 4 is there.
fn classify_other(d: &DecodedFrame, f: &mut Frame) -> Proto {
    let ethertype = d.eth.map_or(0, |e| e.ethertype);
    match d.ipv4.filter(|ip| ip.version == 4) {
        Some(ip) => {
            ipv4_fields(d, f);
            match ip.protocol {
                IPPROTO_ICMP => Proto::Icmp,
                IPPROTO_TCP => Proto::Tcp,
                IPPROTO_UDP => Proto::Udp,
                proto => Proto::Ipv4 { proto },
            }
        }
        None if ethertype == ETHERTYPE_ARP => Proto::Arp,
        None => Proto::Ether { ethertype },
    }
}

/// An IPv4 address and a UDP port.
type Endpoint = ([u8; 4], u16);

/// Marks the frames of one channel whose source MAC (bytes 6..12) is `mac`, the capturing
/// port's MAC, as sent by the host (`from_host`); `data` is the channel's byte buffer that the
/// frames' `bytes` index.
pub fn mark_host(frames: &mut [Frame], data: &[u8], mac: [u8; 6]) {
    for f in frames {
        f.from_host = data
            .get(f.bytes.clone())
            .is_some_and(|b| is_sent_by(b, mac));
    }
}

/// Whether the source MAC (bytes 6..12) of the captured frame `bytes` is `mac`; false for a
/// frame cut before its end.
pub(crate) fn is_sent_by(bytes: &[u8], mac: [u8; 6]) -> bool {
    bytes.get(ETH_SRC).is_some_and(|src| src == mac)
}

/// Marks the TFTP frames of one channel as [`Proto::Tftp`]; `data` is the channel's byte
/// buffer that the frames' `bytes` index. Order-independent: the first pass collects the
/// client endpoints `(IPv4 address, UDP port)` of every request (UDP to [`TFTP_PORT`] with
/// opcode RRQ or WRQ), the second marks every UDP frame to [`TFTP_PORT`] and every UDP frame
/// from or to a client endpoint (the server's replies come from ephemeral ports).
pub fn mark_tftp(frames: &mut [Frame], data: &[u8]) {
    // index, source and destination endpoint (as in its record) and first two payload bytes of
    // each UDP frame
    let udp_frames: Vec<(usize, Endpoint, Endpoint, Option<u16>)> = frames
        .iter()
        .enumerate()
        .filter_map(|(i, f)| {
            let (sport, dport) = f.udp?;
            if f.kind != FrameKind::Other(Proto::Udp) {
                return None;
            }
            let b = data.get(f.bytes.clone())?;
            let d = decode(b);
            let (ip, udp) = (d.ipv4?, d.udp?);
            let opcode = be16(b, udp.at + UDP_HDR);
            Some((i, (ip.src, sport), (ip.dst, dport), opcode))
        })
        .collect();
    let clients: HashSet<Endpoint> = udp_frames
        .iter()
        .filter(|(_, _, dst, opcode)| {
            dst.1 == TFTP_PORT && matches!(opcode, Some(TFTP_RRQ | TFTP_WRQ))
        })
        .map(|&(_, src, _, _)| src)
        .collect();
    for (i, src, dst, _) in udp_frames {
        if dst.1 == TFTP_PORT || clients.contains(&src) || clients.contains(&dst) {
            frames[i].kind = FrameKind::Other(Proto::Tftp);
        }
    }
}

/// Numbers the fragments of the messages in `frames` (one channel, in capture order), as
/// `capture.reassemble()`: per VL, offset 0 opens a new message and MF clear closes it.
///
/// Returns the index of the first frame of each incomplete message (one per
/// `IncompleteMessage` warning): a message broken by a new offset 0, left open at the end, or
/// a tail whose offset-0 fragment is not in the capture. Unparsed frames are skipped.
pub fn number_fragments(frames: &mut [Frame]) -> Vec<u32> {
    // per VL: frame indices of the open message
    let mut open: HashMap<u16, Vec<usize>> = HashMap::new();
    let mut incomplete = Vec::new();
    let mut messages: Vec<Vec<usize>> = Vec::new();
    for (i, f) in frames.iter().enumerate() {
        if f.kind != FrameKind::Data {
            continue;
        }
        if f.frag_off == 0 {
            if let Some(cut) = open.remove(&f.vl) {
                incomplete.push(cut[0]);
                messages.push(cut);
            }
        } else if !open.contains_key(&f.vl) {
            // tail of a message whose first fragment is not in the capture
            incomplete.push(i);
        }
        let m = open.entry(f.vl).or_default();
        m.push(i);
        if !f.more_frags
            && let Some(done) = open.remove(&f.vl)
        {
            messages.push(done);
        }
    }
    let mut left: Vec<Vec<usize>> = open.into_values().collect();
    left.sort_by_key(|m| m[0]);
    for m in left {
        incomplete.push(m[0]);
        messages.push(m);
    }
    for m in messages {
        let n = u8::try_from(m.len()).unwrap_or(u8::MAX);
        for (k, &i) in m.iter().enumerate() {
            frames[i].frag_k = u8::try_from(k + 1).unwrap_or(u8::MAX);
            frames[i].frag_n = n;
        }
    }
    // a headless tail that stays open is reported once, not again when cut or left open
    incomplete.sort_unstable();
    incomplete.dedup();
    incomplete
        .into_iter()
        .map(|i| u32::try_from(i).unwrap_or(u32::MAX))
        .collect()
}

#[cfg(test)]
mod tests;
