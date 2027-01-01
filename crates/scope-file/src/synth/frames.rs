// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The frames a right End System sends on a VL: [`VlFrames`] gives them one after the other,
//! [`Part::frame`] builds one of them.
//!
//! The sub-VLs that the transmit ports of the VL name take turns frame by frame, the lowest first;
//! the ports of a sub-VL take turns message by message, in table order. A message has the
//! `max_msg` bytes of its port and goes in one frame when it fits, else in fragments.

use std::collections::BTreeMap;
use std::ops::Range;

use scope_core::frame::SRC_NET_A;
use scope_core::table::{DIR_TX, Table};
use scope_decode::frame::{
    DST_CONSTANT, DST_VL_ID, ETH_HDR, ETH_SRC, ETH_TYPE, ETHERTYPE_IPV4, FCS_BYTES, FRAG_UNIT,
    IP_CHECKSUM, IP_DST, IP_FLAGS_FRAG, IP_HDR, IP_ID, IP_MF, IP_PROTOCOL, IP_SRC, IP_TOS,
    IP_TOTAL_LEN, IP_TTL, IP_VERSION_IHL, IPPROTO_UDP, MIN_WIRE_FRAME, SN_LEN, UDP_CHECKSUM,
    UDP_DST, UDP_HDR, UDP_LENGTH, UDP_SRC, ipv4_checksum,
};

/// Shortest frame without its FCS: a switch discards a frame under 64 bytes, FCS included
/// (ARINC 664 P7-1, 4.1.1.2 and 4.2.1).
const MIN_FRAME_LEN: usize = MIN_WIRE_FRAME - FCS_BYTES;
/// Bytes of a frame, FCS included, around the IP payload; the sequence number is one of them.
const AROUND_PAYLOAD: usize = ETH_HDR + IP_HDR + SN_LEN + FCS_BYTES;
/// Bytes of a message sent on a VL without a transmit port.
const NO_PORT_MESSAGE: u16 = 64;
/// Bytes of a record of [`Data::Numbered`].
const RECORD_LEN: usize = 12;

/// What the bytes of a message are.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Data {
    /// Each byte its place, modulo 256: in the first frame of the message its place in the IP
    /// payload, from 8, in a later one its offset in the message.
    Offsets,
    /// Records of 12 bytes, big-endian, the last one cut: number of the message on its port (4),
    /// offset of the record in the message (2), length of the message (2), VL number (2),
    /// destination UDP port (2). A message of 1 to 3 bytes holds the low bytes of its number.
    Numbered,
}

/// The message a frame carries a part of, and which part.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Message {
    /// Index of its port in the table; `None` on a VL without a transmit port.
    pub port: Option<usize>,
    /// Its number on that port, from 1.
    pub n: u32,
    /// Where the frame begins in the IP payload, UDP header counted: 0 in the first frame.
    pub at: usize,
}

/// The most bytes of an IP payload of `datagram` bytes that one frame carries on the VL at index
/// `vl` of `t`: all of them when they fit, else whole units.
fn most_carried(t: &Table, vl: usize, datagram: usize) -> usize {
    let room = usize::from(t.vls[vl].lmax).saturating_sub(AROUND_PAYLOAD);
    if datagram <= room {
        datagram
    } else {
        // at least one unit, whatever Lmax a table that was not judged holds
        (room / FRAG_UNIT).max(1) * FRAG_UNIT
    }
}

/// How many frames a message of `len` bytes takes on the VL at index `vl` of `t`.
///
/// # Panics
/// When `t` has no such VL.
pub(crate) fn frames_needed(t: &Table, vl: usize, len: u16) -> usize {
    let datagram = UDP_HDR + usize::from(len);
    datagram.div_ceil(most_carried(t, vl, datagram))
}

/// Bytes of each message of the port at index `port` of `t`; `None` is a VL without a transmit port.
///
/// # Panics
/// When `t` has no such port.
pub(crate) fn message_len(t: &Table, port: Option<usize>) -> u16 {
    port.map_or(NO_PORT_MESSAGE, |i| t.ports[i].max_msg)
}

/// One frame of a VL, by what its bytes depend on beside the table.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Part {
    /// Index of the VL record.
    pub(crate) vl: usize,
    /// The message and the place of the frame in it.
    pub(crate) message: Message,
    /// Bytes of the message.
    pub(crate) len: u16,
    /// IPv4 identification of the message.
    pub(crate) ip_id: u16,
    /// Sequence number of the frame.
    pub(crate) sn: u8,
    /// What the message holds.
    pub(crate) data: Data,
}

impl Part {
    /// The places in the IP payload that the frame carries, and whether more frames follow.
    fn carries(&self, t: &Table) -> (Range<usize>, bool) {
        let datagram = UDP_HDR + usize::from(self.len);
        let end = (self.message.at + most_carried(t, self.vl, datagram)).min(datagram);
        (self.message.at..end, end < datagram)
    }

    /// Builds the frame, its source MAC naming network A, without FCS; a short one is padded with
    /// zeros before its SN to the shortest frame.
    ///
    /// # Panics
    /// When `t` has no such VL or port, or the message no such place.
    pub(crate) fn frame(&self, t: &Table) -> Vec<u8> {
        let vl_id = t.vls[self.vl].vl_id;
        let [vl_hi, vl_lo] = vl_id.to_be_bytes();
        let [uid_hi, uid_lo] = t.user_id.to_be_bytes();
        let port = self.message.port.map(|i| &t.ports[i]);
        let partition = port.map_or(0, |p| p.partition & 0x1F);
        let (src_udp, dst_udp) = port.map_or((0, 0), |p| (p.src_udp, p.dst_udp));
        let to = port.and_then(|p| p.dst_ip(vl_id));
        let (places, more) = self.carries(t);
        let total = u16::try_from(IP_HDR + places.len()).unwrap_or(u16::MAX);
        let units = u16::try_from(places.start / FRAG_UNIT).unwrap_or(0);
        let flags_off = units | if more { IP_MF } else { 0 };

        let mut f = vec![0u8; ETH_HDR + IP_HDR];
        f.reserve(places.len() + SN_LEN);
        f[DST_CONSTANT].copy_from_slice(&t.mac_const);
        f[DST_VL_ID].copy_from_slice(&[vl_hi, vl_lo]);
        f[ETH_SRC].copy_from_slice(&[0x02, 0x00, 0x00, uid_hi, uid_lo, SRC_NET_A]);
        f[ETH_TYPE].copy_from_slice(&ETHERTYPE_IPV4.to_be_bytes());
        f[IP_VERSION_IHL.start] = 0x45;
        f[IP_TOS.start] = t.tos;
        f[IP_TOTAL_LEN].copy_from_slice(&total.to_be_bytes());
        f[IP_ID].copy_from_slice(&self.ip_id.to_be_bytes());
        f[IP_FLAGS_FRAG].copy_from_slice(&flags_off.to_be_bytes());
        f[IP_TTL.start] = t.ttl;
        f[IP_PROTOCOL.start] = IPPROTO_UDP;
        // P7 3.4.1.4.1: spare bits 0, 5-bit partition
        f[IP_SRC].copy_from_slice(&[10, uid_hi, uid_lo, partition]);
        f[IP_DST].copy_from_slice(&to.unwrap_or([224, 224, vl_hi, vl_lo]));
        let sum = ipv4_checksum(&f[ETH_HDR..]);
        f[IP_CHECKSUM].copy_from_slice(&sum.to_be_bytes());
        let first = places.start == 0;
        if first {
            let udp_len = u16::try_from(UDP_HDR + usize::from(self.len)).unwrap_or(u16::MAX);
            f.resize(ETH_HDR + IP_HDR + UDP_HDR, 0);
            f[UDP_SRC].copy_from_slice(&src_udp.to_be_bytes());
            f[UDP_DST].copy_from_slice(&dst_udp.to_be_bytes());
            f[UDP_LENGTH].copy_from_slice(&udp_len.to_be_bytes());
            f[UDP_CHECKSUM].fill(0);
        }
        let bytes = places.start.saturating_sub(UDP_HDR)..places.end - UDP_HDR;
        match self.data {
            Data::Offsets => {
                let from = if first { UDP_HDR } else { 0 };
                f.extend(bytes.map(|i| (from + i) as u8));
            }
            Data::Numbered => f.extend(self.numbered(vl_id, dst_udp, bytes)),
        }
        // the SN sits just before the FCS (P7 3.2.6.1), so zero padding goes before it
        f.resize(f.len().max(MIN_FRAME_LEN - SN_LEN), 0);
        f.push(self.sn);
        f
    }

    /// The bytes `range` of the message by [`Data::Numbered`].
    fn numbered(&self, vl_id: u16, dst_udp: u16, range: Range<usize>) -> Vec<u8> {
        let n = self.message.n.to_be_bytes();
        let len = usize::from(self.len);
        if len < n.len() {
            return n[n.len() - len..][range].to_vec();
        }
        let begin = range.start / RECORD_LEN * RECORD_LEN;
        let mut out = Vec::with_capacity(range.end - begin + RECORD_LEN);
        for offset in (begin..range.end).step_by(RECORD_LEN) {
            out.extend(n);
            // a message has at most 65,535 bytes
            out.extend((offset as u16).to_be_bytes());
            out.extend(self.len.to_be_bytes());
            out.extend(vl_id.to_be_bytes());
            out.extend(dst_udp.to_be_bytes());
        }
        out.truncate(range.end - begin);
        out.drain(..range.start - begin);
        out
    }
}

/// Next sequence number after `sn`, as ARINC 664 P7 3.2.6.1 counts them: 0 only after a reset,
/// then 1 to 255, and 255 wraps to 1.
#[must_use]
pub(crate) fn next_sn(sn: u8) -> u8 {
    if sn == 255 { 1 } else { sn + 1 }
}

/// A transmit port and its next message.
#[derive(Debug, Clone)]
struct TxPort {
    /// Its index in the table; `None` for the stand-in of a VL without one.
    index: Option<usize>,
    /// Bytes of each of its messages.
    max_msg: u16,
    /// Number of its next message, or of the one being sent.
    n: u32,
}

/// Sending state of one sub-VL.
#[derive(Debug, Clone, Default)]
struct SubVl {
    /// Its ports, in table order.
    ports: Vec<TxPort>,
    /// Index in `ports` of the one whose message is sent.
    turn: usize,
    /// Where the next frame begins in the IP payload; 0 opens a new message.
    at: usize,
    /// IPv4 identification of the message being sent.
    ip_id: u16,
}

/// Sending state of one VL.
#[derive(Debug, Clone)]
pub(crate) struct VlFrames {
    /// Index of the VL record.
    vl: usize,
    /// The sub-VLs its transmit ports name, rising; never empty.
    sub_vls: Vec<SubVl>,
    /// Index in `sub_vls` of the one that sends the next frame.
    turn: usize,
    /// IPv4 identification of the next message begun.
    ip_id: u16,
    /// SN of the next frame.
    sn: u8,
    /// What the messages hold.
    data: Data,
}

impl VlFrames {
    /// The frames of the VL at index `vl` of `t`, from a new message with IPv4 identification 0
    /// and SN `sn`, the messages of every port numbered from 1. A VL without a transmit port sends
    /// messages of 64 bytes from and to UDP port 0 of partition 0.
    pub(crate) fn new(t: &Table, vl: usize, sn: u8, data: Data) -> Self {
        let mut sub_vls: BTreeMap<u8, SubVl> = BTreeMap::new();
        for (i, p) in t.ports.iter().enumerate() {
            if usize::from(p.vl) == vl && p.dir == DIR_TX {
                sub_vls.entry(p.sub_vl).or_default().ports.push(TxPort {
                    index: Some(i),
                    max_msg: p.max_msg,
                    n: 1,
                });
            }
        }
        if sub_vls.is_empty() {
            sub_vls.entry(0).or_default().ports.push(TxPort {
                index: None,
                max_msg: NO_PORT_MESSAGE,
                n: 1,
            });
        }
        Self {
            vl,
            sub_vls: sub_vls.into_values().collect(),
            turn: 0,
            ip_id: 0,
            sn,
            data,
        }
    }

    /// The same frames from a message with IPv4 identification `ip_id`.
    #[must_use]
    pub(crate) fn with_ip_id(mut self, ip_id: u16) -> Self {
        self.ip_id = ip_id;
        self
    }

    /// The same frames with the messages of each port numbered from `first_n` at its index in the
    /// table.
    ///
    /// # Panics
    /// When `first_n` is shorter than the ports of the table.
    #[must_use]
    pub(crate) fn with_first_n(mut self, first_n: &[u32]) -> Self {
        for p in self.sub_vls.iter_mut().flat_map(|s| &mut s.ports) {
            if let Some(i) = p.index {
                p.n = first_n[i];
            }
        }
        self
    }

    /// The next frame of this VL ([`Part::frame`]) and the message it carries a part of; `t` is the
    /// table given to [`Self::new`].
    pub(crate) fn next_frame(&mut self, t: &Table) -> (Vec<u8>, Message) {
        let sub_vls = self.sub_vls.len();
        let sub_vl = &mut self.sub_vls[self.turn];
        self.turn = (self.turn + 1) % sub_vls;
        if sub_vl.at == 0 {
            sub_vl.ip_id = self.ip_id;
            self.ip_id = self.ip_id.wrapping_add(1);
        }
        let ports = sub_vl.ports.len();
        let port = &mut sub_vl.ports[sub_vl.turn];
        let part = Part {
            vl: self.vl,
            message: Message {
                port: port.index,
                n: port.n,
                at: sub_vl.at,
            },
            len: port.max_msg,
            ip_id: sub_vl.ip_id,
            sn: self.sn,
            data: self.data,
        };
        self.sn = next_sn(self.sn);
        let (places, more) = part.carries(t);
        if more {
            sub_vl.at = places.end;
        } else {
            sub_vl.at = 0;
            port.n = port.n.wrapping_add(1);
            sub_vl.turn = (sub_vl.turn + 1) % ports;
        }
        (part.frame(t), part.message)
    }
}

#[cfg(test)]
mod tests;
