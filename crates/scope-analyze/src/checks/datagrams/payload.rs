// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The IP payload of a complete datagram, put together from its fragments, and the UDP checksum
//! over it (TOR-TXCAP-035).

use scope_decode::frame::{Addresses, ETH_HDR, IP_HDR, IPPROTO_UDP, ones_add, ones_sum};

use super::Part;

/// The IP payload of the complete datagram of `fragments`, the part and the captured bytes of each
/// in file order. It ends with the last of them; a byte several of them hold is that of the later
/// one (RFC 791, section 3.2).
pub(in crate::checks) fn payload(fragments: &[(Part, &[u8])]) -> Vec<u8> {
    let end = fragments.last().map_or(0, |(part, _)| part.end);
    let mut bytes = vec![0; end];
    for (part, frame) in fragments {
        let held = frame.iter().skip(ETH_HDR).skip(IP_HDR).take(part.len());
        // After a step back a fragment may lie beyond the end, in whole or in part.
        let room = bytes.iter_mut().skip(part.start);
        for (to, from) in room.zip(held) {
            *to = *from;
        }
    }
    bytes
}

/// The word of the checksum in the UDP header.
const CHECKSUM_WORD: usize = 3;

/// The checksum of the UDP datagram `payload` of UDP length `length` between `addresses`, whatever
/// its own field holds: the complement of the ones' complement sum over the pseudo header (the
/// addresses, the protocol and that length) and `payload`, odd bytes padded with a zero byte;
/// 0xFFFF where that is 0 (RFC 768). It is the one value above 0 that is correct.
pub(in crate::checks) fn checksum((src, dst): Addresses, length: u16, payload: &[u8]) -> u16 {
    let pseudo = [ones_sum(&src, None), ones_sum(&dst, None), length];
    let pseudo = pseudo.into_iter().fold(u16::from(IPPROTO_UDP), ones_add);
    match ones_add(pseudo, ones_sum(payload, Some(CHECKSUM_WORD))) {
        u16::MAX => u16::MAX,
        sum => !sum,
    }
}
