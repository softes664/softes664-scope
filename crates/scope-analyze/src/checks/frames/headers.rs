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

use scope_decode::bytes::be16;
use scope_decode::frame::{
    self, ETH_DST, ETH_HDR, ETH_TYPE, ETHERTYPE_IPV4, IP_DST, IP_IHL, IP_VERSION, IPPROTO_UDP,
    Ipv4, MIN_IP_TOTAL, SN_LEN, ip_total_at,
};
use scope_decode::table::{Table, VlDef};

use super::super::{Inputs, Outcome};
use super::{Mac, UID_031, UID_032, UID_033, UID_039, each_frame, per_frame};

/// Largest IPv4 total length of a board frame.
const MAX_IP_TOTAL: u16 = 1499;

/// 031: fails at each board frame whose destination is not the table's constant and the `vl_id`
/// of a transmit VL of the network, or whose `EtherType` is not IPv4 or not held.
///
/// Implements: TOR-TXCAP-031
pub(in crate::checks) fn check_031(inputs: &Inputs<'_>) -> Outcome {
    let net = inputs.options.net.name();
    per_frame(inputs, UID_031, |f| {
        let data = f.record.data;
        let mut texts = Vec::new();
        if inputs.board.destination_vl(data).is_none() {
            let dst = data.get(ETH_DST).and_then(|d| <[u8; 6]>::try_from(d).ok());
            let dst = dst.map_or_else(String::new, |d| format!(" {}", Mac(d)));
            texts.push(format!(
                "destination{dst} is not the table's constant and the vl_id of a transmit VL \
                 of network {net}"
            ));
        }
        match be16(data, ETH_TYPE.start) {
            None => texts.push(format!("captured length {} holds no EtherType", data.len())),
            Some(t) if t != ETHERTYPE_IPV4 => {
                texts.push(format!("EtherType {t:#06x} is not 0x0800"));
            }
            Some(_) => {}
        }
        texts
    })
}

/// 032: fails at each board frame whose captured length is not 14 + max(46, IP total length +
/// 1), or whose length with the FCS is above the Lmax of its VL.
///
/// Implements: TOR-TXCAP-032
pub(in crate::checks) fn check_032(inputs: &Inputs<'_>) -> Outcome {
    let vls = &inputs.table.vls;
    per_frame(inputs, UID_032, |f| {
        let mut texts = Vec::new();
        texts.extend(length(f.record.data));
        if let Some(vl) = f.vl.and_then(|i| vls.get(i)) {
            texts.extend(above_lmax(f.record.data.len(), vl));
        }
        texts
    })
}

/// What is wrong with the captured length of frame `data` by its IP total length.
fn length(data: &[u8]) -> Option<String> {
    let len = data.len();
    let Some(total) = ip_total_at(data) else {
        return Some(format!("captured length {len} holds no IP total length"));
    };
    let want = frame::captured_len(total);
    (len != want).then(|| {
        format!("captured length {len} is not 14 + max(46, IP total length {total} + 1) = {want}")
    })
}

/// What is wrong with a frame of `len` captured bytes, with its FCS, against the Lmax of `vl`.
fn above_lmax(len: usize, vl: &VlDef) -> Option<String> {
    let wire = frame::with_fcs(len);
    wire.is_none_or(|w| w > usize::from(vl.lmax)).then(|| {
        format!(
            "frame length {len} + 4 FCS bytes is above Lmax {} of VL {}",
            vl.lmax, vl.vl_id
        )
    })
}

/// 033: fails at each board frame that does not hold the 20 bytes of an IPv4 header, or whose
/// header fields are not those of the End System and the table or whose checksum is not right.
///
/// Implements: TOR-TXCAP-033
pub(in crate::checks) fn check_033(inputs: &Inputs<'_>) -> Outcome {
    let table = &inputs.table;
    per_frame(inputs, UID_033, |f| {
        let data = f.record.data;
        match (frame::ipv4_at(data), data.get(ETH_HDR..IP_DST.end)) {
            (Some(ip), Some(header)) => ip_fields(&ip, header, table),
            _ => vec![format!(
                "captured length {} holds not the 20 bytes of the IPv4 header",
                data.len()
            )],
        }
    })
}

/// What is wrong with the fields of IPv4 header `ip`, read from the 20 bytes `header`, for table
/// `t`; the checksum is right when the ones' complement sum of the header's words is 0xFFFF, which
/// the fields 0x0000 and 0xFFFF both give where the other words have that sum.
fn ip_fields(ip: &Ipv4, header: &[u8], t: &Table) -> Vec<String> {
    let mut texts = Vec::new();
    if ip.version != IP_VERSION {
        texts.push(format!("version {} is not 4", ip.version));
    }
    if ip.ihl != IP_IHL {
        texts.push(format!("header length {} words is not 5", ip.ihl));
    }
    if ip.tos != t.tos {
        texts.push(format!(
            "TOS {:#04x} is not the table's {:#04x}",
            ip.tos, t.tos
        ));
    }
    if ip.ttl != t.ttl {
        texts.push(format!("TTL {} is not the table's {}", ip.ttl, t.ttl));
    }
    if ip.protocol != IPPROTO_UDP {
        texts.push(format!("protocol {} is not 17", ip.protocol));
    }
    if ip.reserved_flag {
        texts.push("reserved flag set".to_owned());
    }
    if ip.df {
        texts.push("DF flag set".to_owned());
    }
    if !(MIN_IP_TOTAL..=MAX_IP_TOTAL).contains(&ip.total_len) {
        texts.push(format!(
            "total length {} is not from 21 to 1499",
            ip.total_len
        ));
    }
    // The complement of the sum: 0 when it is 0xFFFF.
    if frame::ipv4_checksum(header) != 0 {
        texts.push(format!(
            "header checksum {:#06x} is not {:#06x}",
            ip.checksum,
            frame::ipv4_checksum_field(header)
        ));
    }
    texts
}

/// 039: fails at each board frame with a byte other than 0 between the end of its IP packet (by
/// its total length) and its SN, the last byte of the frame. Of a frame whose length breaks 032,
/// the bytes between the two places are judged. A frame that ends before the end of its total
/// length field (byte 18) blocks 039 by 032, which fails at it.
///
/// Implements: TOR-TXCAP-039
pub(in crate::checks) fn check_039(inputs: &Inputs<'_>) -> Outcome {
    each_frame(&inputs.board, UID_039, |_, f| {
        let data = f.record.data;
        let Some(total) = ip_total_at(data) else {
            return Err(UID_032);
        };
        let start = ETH_HDR.saturating_add(usize::from(total));
        let end = data.len().saturating_sub(SN_LEN);
        let padding = data.get(start..end).unwrap_or_default();
        let wrong = padding.iter().enumerate().find(|&(_, &b)| b != 0);
        let text = wrong.map(|(k, b)| {
            format!(
                "byte {} of the padding from byte {start} is {b:#04x}, not 0",
                start.saturating_add(k)
            )
        });
        Ok(text.into_iter().collect())
    })
}
