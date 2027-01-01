// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The checks of the bytes of each board frame by themselves: its Ethernet header (031), its
//! length (032), its IPv4 header (033) and its padding (039).
//!
//! Each judges the bytes the capture holds; only 039 needs one, the IP total length, that a frame
//! may end before: 032 fails there and blocks it. The IPv4 fields are read at their places
//! whatever the `EtherType` (031 alone judges that), and a frame without a VL is judged by all
//! four, only the Lmax part of 032 needing its VL.

use scope_decode::bytes::{be16, be32};
use scope_decode::frame::{
    self, DST_CONSTANT, DST_VL_ID, ETH_DST, ETH_HDR, ETH_TYPE, ETHERTYPE_IPV4, IP_DST, IP_IHL,
    IP_VERSION, IPPROTO_UDP, Ipv4, MIN_IP_TOTAL, SN_LEN, ip_total_at,
};
use scope_decode::table::{DIR_TX, Table, VlDef};

use super::super::{Inputs, Outcome};
use super::{Found, Mac, UID_031, UID_032, UID_033, UID_039, each_frame, per_frame};
use crate::result::codes::Code;
use crate::result::reasons::Value;

/// Largest IPv4 total length of a board frame.
const MAX_IP_TOTAL: u16 = 1499;

/// 031: fails at each board frame whose destination is not the table's constant and the `vl_id`
/// of a transmit VL of the network, or whose `EtherType` is not IPv4 or not held.
///
/// Implements: TOR-TXCAP-031
pub(in crate::checks) fn check_031(inputs: &Inputs<'_>) -> Outcome {
    let net = inputs.options.net.name();
    per_frame(inputs, UID_031, |f, found| {
        let data = f.record.data;
        if inputs.board.destination_vl(data).is_none() {
            let dst = data.get(ETH_DST).and_then(|d| <[u8; 6]>::try_from(d).ok());
            let dst = dst.map_or_else(String::new, |d| format!(" {}", Mac(d)));
            found.texts.push(format!(
                "destination{dst} is not the table's constant and the vl_id of a transmit VL \
                 of network {net}"
            ));
            destination(inputs, data, found);
        }
        match be16(data, ETH_TYPE.start) {
            None => found.fails(
                Code::Eth002,
                &[Value::count(data.len())],
                format!("captured length {} holds no EtherType", data.len()),
            ),
            Some(t) if t != ETHERTYPE_IPV4 => {
                let text = format!("EtherType {t:#06x} is not 0x0800");
                found.fails(Code::Eth006, &[t.into()], text);
            }
            Some(_) => {}
        }
    })
}

/// The reasons why the destination of frame `data` is that of no transmit VL of the network: its
/// constant, and its `vl_id` by itself.
fn destination(inputs: &Inputs<'_>, data: &[u8], found: &mut Found<'_>) {
    let mac_const = u32::from_be_bytes(inputs.table.mac_const);
    if let Some(constant) = be32(data, DST_CONSTANT.start).filter(|c| *c != mac_const) {
        found.reason(Code::Eth003, &[constant.into(), mac_const.into()]);
    }
    let Some(vl_id) = be16(data, DST_VL_ID.start).filter(|_| found.reasons.wanted()) else {
        return;
    };
    let mut vls = inputs.table.vls.iter();
    match vls.find(|v| v.dir == DIR_TX && v.vl_id == vl_id) {
        None => found.reason(Code::Eth004, &[vl_id.into()]),
        Some(vl) if !vl.transmits_on(inputs.options.net.bit()) => {
            found.reason(Code::Eth005, &[vl_id.into()]);
        }
        Some(_) => {}
    }
}

/// 032: fails at each board frame whose captured length is not 14 + max(46, IP total length +
/// 1), or whose length with the FCS is above the Lmax of its VL.
///
/// Implements: TOR-TXCAP-032
pub(in crate::checks) fn check_032(inputs: &Inputs<'_>) -> Outcome {
    let vls = &inputs.table.vls;
    per_frame(inputs, UID_032, |f, found| {
        length(f.record.data, found);
        if let Some(vl) = f.vl.and_then(|i| vls.get(i)) {
            above_lmax(f.record.data.len(), vl, found);
        }
    })
}

/// What is wrong with the captured length of frame `data` by its IP total length.
fn length(data: &[u8], found: &mut Found<'_>) {
    let len = data.len();
    let Some(total) = ip_total_at(data) else {
        let text = format!("captured length {len} holds no IP total length");
        found.fails(Code::Eth007, &[Value::count(len)], text);
        return;
    };
    let want = frame::captured_len(total);
    if len != want {
        let text = format!(
            "captured length {len} is not 14 + max(46, IP total length {total} + 1) = {want}"
        );
        let values = [Value::count(len), Value::count(want)];
        found.fails(Code::Eth008, &values, text);
    }
}

/// What is wrong with a frame of `len` captured bytes, with its FCS, against the Lmax of `vl`.
fn above_lmax(len: usize, vl: &VlDef, found: &mut Found<'_>) {
    // A record has fewer than 2^32 bytes: always a length.
    let wire = frame::with_fcs(len).unwrap_or(usize::MAX);
    if wire > usize::from(vl.lmax) {
        let text = format!(
            "frame length {len} + 4 FCS bytes is above Lmax {} of VL {}",
            vl.lmax, vl.vl_id
        );
        found.fails(Code::Eth009, &[Value::count(wire), vl.lmax.into()], text);
    }
}

/// 033: fails at each board frame that does not hold the 20 bytes of an IPv4 header, or whose
/// header fields are not those of the End System and the table or whose checksum is not right.
///
/// Implements: TOR-TXCAP-033
pub(in crate::checks) fn check_033(inputs: &Inputs<'_>) -> Outcome {
    let table = &inputs.table;
    per_frame(inputs, UID_033, |f, found| {
        let data = f.record.data;
        match (frame::ipv4_at(data), data.get(ETH_HDR..IP_DST.end)) {
            (Some(ip), Some(header)) => ip_fields(&ip, header, table, found),
            _ => found.fails(
                Code::Ipv4001,
                &[Value::count(data.len())],
                format!(
                    "captured length {} holds not the 20 bytes of the IPv4 header",
                    data.len()
                ),
            ),
        }
    })
}

/// What is wrong with the fields of IPv4 header `ip`, read from the 20 bytes `header`, for table
/// `t`; the checksum is right when the ones' complement sum of the header's words is 0xFFFF, which
/// the fields 0x0000 and 0xFFFF both give where the other words have that sum.
fn ip_fields(ip: &Ipv4, header: &[u8], t: &Table, found: &mut Found<'_>) {
    if ip.version != IP_VERSION {
        let text = format!("version {} is not 4", ip.version);
        found.fails(Code::Ipv4002, &[ip.version.into()], text);
    }
    if ip.ihl != IP_IHL {
        let text = format!("header length {} words is not 5", ip.ihl);
        found.fails(Code::Ipv4003, &[ip.ihl.into()], text);
    }
    if ip.tos != t.tos {
        let text = format!("TOS {:#04x} is not the table's {:#04x}", ip.tos, t.tos);
        found.fails(Code::Ipv4004, &[ip.tos.into(), t.tos.into()], text);
    }
    if ip.ttl != t.ttl {
        let text = format!("TTL {} is not the table's {}", ip.ttl, t.ttl);
        found.fails(Code::Ipv4005, &[ip.ttl.into(), t.ttl.into()], text);
    }
    if ip.protocol != IPPROTO_UDP {
        let text = format!("protocol {} is not 17", ip.protocol);
        found.fails(Code::Ipv4006, &[ip.protocol.into()], text);
    }
    if ip.reserved_flag {
        found.fails(Code::Ipv4007, &[], "reserved flag set".to_owned());
    }
    if ip.df {
        found.fails(Code::Ipv4008, &[], "DF flag set".to_owned());
    }
    if !(MIN_IP_TOTAL..=MAX_IP_TOTAL).contains(&ip.total_len) {
        let text = format!("total length {} is not from 21 to 1499", ip.total_len);
        found.fails(Code::Ipv4009, &[ip.total_len.into()], text);
    }
    // The complement of the sum: 0 when it is 0xFFFF.
    if frame::ipv4_checksum(header) != 0 {
        let want = frame::ipv4_checksum_field(header);
        let text = format!("header checksum {:#06x} is not {want:#06x}", ip.checksum);
        found.fails(Code::Ipv4010, &[ip.checksum.into(), want.into()], text);
    }
}

/// 039: fails at each board frame with a byte other than 0 between the end of its IP packet (by
/// its total length) and its SN, the last byte of the frame. Of a frame whose length breaks 032,
/// the bytes between the two places are judged. A frame that ends before the end of its total
/// length field (byte 18) blocks 039 by 032, which fails at it.
///
/// Implements: TOR-TXCAP-039
pub(in crate::checks) fn check_039(inputs: &Inputs<'_>) -> Outcome {
    each_frame(inputs, UID_039, |_, f, found| {
        let data = f.record.data;
        let Some(total) = ip_total_at(data) else {
            found.reason(Code::Eth011, &[]);
            return Err(UID_032);
        };
        let start = ETH_HDR.saturating_add(usize::from(total));
        let end = data.len().saturating_sub(SN_LEN);
        let padding = data.get(start..end).unwrap_or_default();
        if let Some((k, &b)) = padding.iter().enumerate().find(|&(_, &b)| b != 0) {
            let at = start.saturating_add(k);
            found.fails(
                Code::Eth010,
                &[Value::count(at), b.into()],
                format!("byte {at} of the padding from byte {start} is {b:#04x}, not 0"),
            );
        }
        Ok(())
    })
}
