// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! Synthetic long runs for the performance check: `tx_100`'s schedule sent on networks A and B
//! for many minutes, written as our pcapng.

use std::io;
use std::path::Path;

use scope_core::fit::PERIOD_NS;
use scope_core::frame::{SRC_NET_A, SRC_NET_AT, SRC_NET_B};
use scope_core::model::{LbSource, Meta, Net};
use scope_core::table::{self, Table};
use scope_decode::bytes::{be16, be32};
use scope_decode::frame::{
    DST_CONSTANT, DST_VL_ID, ETH_HDR, ETH_SRC, ETH_TYPE, ETHERTYPE_IPV4, FCS_BYTES, IP_CHECKSUM,
    IP_DST, IP_FLAGS_FRAG, IP_HDR, IP_ID, IP_MF, IP_PROTOCOL, IP_SRC, IP_TOS, IP_TOTAL_LEN, IP_TTL,
    IP_VERSION_IHL, IPPROTO_UDP, MIN_WIRE_FRAME, SN_LEN, UDP_CHECKSUM, UDP_DST, UDP_HDR,
    UDP_LENGTH, UDP_SRC, ipv4_checksum,
};
use scope_decode::table::{
    H_CRC, H_SPEED, H_VL_COUNT, H_VL_OFF, NETWORK_A, NETWORK_B, V_NETWORKS, VL_LEN, table_crc,
};

use crate::blocks::{ClockOffsets, Stats};
use crate::pcapng::Writer;

/// `tx_100`'s table, its VLs switched to both networks.
const TX_100_TABLE: &[u8] = include_bytes!("../../../tests/data/tx_100.table.bin");

/// Timer rate of `tx_100` (ticks per ms).
const TPM: u32 = 3000;
/// Clock drift of both capture ports: −0.16 ppm, as `tx_100` (in units of 1e-8).
const DRIFT_E8: i128 = -16;
/// Largest jitter added to a frame's slot time (`tx_100`'s spread), ns.
pub const JITTER_NS: u64 = 1570;
/// Offset of the first slot from the start of the capture, ns.
const LEAD_NS: i64 = 1_000_000;
/// Network B frames leave this much after their copy on A (plus the jitter of both), ns.
pub const SKEW_B_NS: i64 = 3_500;
/// Port clock of B minus A's, ns.
const CLOCK_AHEAD_B_NS: i64 = 2_000_000;
/// Error of the reading of the port clocks, ns.
pub(crate) const CLOCK_ERROR_NS: u64 = 200;
/// UTC start of every synthetic run (2026-01-01T00:00:00Z), ns.
pub(crate) const START_UTC_NS: i64 = 1_767_225_600_000_000_000;
/// Shortest frame without its FCS: a switch discards a frame under 64 bytes, FCS included
/// (ARINC 664 P7-1, 4.1.1.2 and 4.2.1).
const MIN_FRAME_LEN: usize = MIN_WIRE_FRAME - FCS_BYTES;

/// Periods of a run of `minutes` (whole periods only).
#[must_use]
pub fn periods(minutes: u32) -> u32 {
    u32::try_from(i64::from(minutes) * 60_000_000_000 / PERIOD_NS).unwrap_or(u32::MAX)
}

/// `tx_100`'s table bytes with every VL on networks A and B.
///
/// # Panics
/// Never: the compiled-in table holds its header and its VL records.
#[must_use]
pub fn table_bytes() -> Vec<u8> {
    let mut b = TX_100_TABLE.to_vec();
    let n_vl = usize::from(be16(&b, H_VL_COUNT).expect("a table header"));
    for i in 0..n_vl {
        set_vl_networks(&mut b, i, NETWORK_A | NETWORK_B);
    }
    b
}

/// Sets the networks byte ([`NETWORK_A`], [`NETWORK_B`]) of VL record `i` in the table bytes
/// `b`, which `table::parse` reads, and writes the table's CRC-32 again ([`table_crc`]), so the
/// table stays whole.
///
/// # Panics
/// When `b` is shorter than its header or holds no VL record `i`.
pub(crate) fn set_vl_networks(b: &mut [u8], i: usize, networks: u8) {
    let vl_off = be32(b, H_VL_OFF).expect("a table header") as usize;
    b[vl_off + VL_LEN * i + V_NETWORKS] = networks;
    renew_crc(b);
}

/// Sets the link speed in the table bytes `b`, which `table::parse` reads, and writes the table's
/// CRC-32 again.
///
/// # Panics
/// When `b` is shorter than its header.
pub(crate) fn set_speed(b: &mut [u8], mbps: u32) {
    b[H_SPEED..H_SPEED + 4].copy_from_slice(&mbps.to_be_bytes());
    renew_crc(b);
}

/// Writes the CRC-32 of the table bytes `b` into their header ([`table_crc`]).
fn renew_crc(b: &mut [u8]) {
    let crc = table_crc(b);
    b[H_CRC..H_CRC + 4].copy_from_slice(&crc.to_be_bytes());
}

/// Next sequence number after `sn`, as ARINC 664 P7 3.2.6.1 counts them: 0 only after a reset,
/// then 1 to 255, and 255 wraps to 1.
#[must_use]
pub(crate) fn next_sn(sn: u8) -> u8 {
    if sn == 255 { 1 } else { sn + 1 }
}

/// Sending state of one VL: the message being fragmented and the counters.
#[derive(Debug, Clone)]
pub(crate) struct VlFrames {
    /// Constant field of the destination MAC (the table's).
    mac_const: [u8; 4],
    /// Source MAC `02:00:00:<user ID>:0x20` (the last byte names network A).
    src_mac: [u8; 6],
    tos: u8,
    ttl: u8,
    vl_id: u16,
    /// IPv4 source `10.<user ID>.<partition>` (P7 3.4.1.4.1: spare bits 0, 5-bit partition).
    ip_src: [u8; 4],
    /// UDP ports and message length of the VL's first port.
    ports: (u16, u16),
    max_msg: u16,
    /// Largest fragment payload (multiple of 8).
    frag_max: usize,
    /// IPv4 identification of the current message.
    ip_id: u16,
    /// Bytes of the current datagram already sent; 0 = next frame opens a new message.
    sent: usize,
    /// SN of the next frame.
    sn: u8,
}

impl VlFrames {
    /// The frames of the VL at index `vl` of `t` (its first port's UDP ports, message length and
    /// partition), from a new message with IPv4 identification 0 and SN `sn`.
    pub(crate) fn new(t: &Table, vl: usize, sn: u8) -> Self {
        let v = &t.vls[vl];
        let port = t.ports.iter().find(|p| usize::from(p.vl) == vl);
        // lmax counts the FCS; one byte of the frame is the SN
        let room = usize::from(v.lmax).saturating_sub(FCS_BYTES + ETH_HDR + IP_HDR + SN_LEN);
        let [uid_hi, uid_lo] = t.user_id.to_be_bytes();
        let partition = port.map_or(0, |p| p.partition & 0x1F);
        Self {
            mac_const: t.mac_const,
            src_mac: [0x02, 0x00, 0x00, uid_hi, uid_lo, SRC_NET_A],
            tos: t.tos,
            ttl: t.ttl,
            vl_id: v.vl_id,
            ip_src: [10, uid_hi, uid_lo, partition],
            ports: port.map_or((0, 0), |p| (p.src_udp, p.dst_udp)),
            max_msg: port.map_or(64, |p| p.max_msg),
            frag_max: (room / 8 * 8).max(8),
            ip_id: 0,
            sent: 0,
            sn,
        }
    }

    /// The same frames from a message with IPv4 identification `ip_id`.
    #[must_use]
    pub(crate) fn with_ip_id(mut self, ip_id: u16) -> Self {
        self.ip_id = ip_id;
        self
    }

    /// Whether the next frame opens a new message.
    pub(crate) fn starts_message(&self) -> bool {
        self.sent == 0
    }

    /// The next frame of this VL, its source MAC naming network A; a short one is padded with
    /// zeros before its SN to the shortest frame.
    pub(crate) fn next_frame(&mut self) -> Vec<u8> {
        let datagram = UDP_HDR + usize::from(self.max_msg);
        let off = self.sent;
        let len = (datagram - off).min(self.frag_max);
        let more = off + len < datagram;
        let total = u16::try_from(IP_HDR + len).unwrap_or(u16::MAX);
        let flags_off = u16::try_from(off / 8).unwrap_or(0) | if more { IP_MF } else { 0 };
        let mut f = vec![0u8; ETH_HDR + IP_HDR];
        f.reserve(len + 1);
        f[DST_CONSTANT].copy_from_slice(&self.mac_const);
        f[DST_VL_ID].copy_from_slice(&self.vl_id.to_be_bytes());
        f[ETH_SRC].copy_from_slice(&self.src_mac);
        f[ETH_TYPE].copy_from_slice(&ETHERTYPE_IPV4.to_be_bytes());
        f[IP_VERSION_IHL.start] = 0x45;
        f[IP_TOS.start] = self.tos;
        f[IP_TOTAL_LEN].copy_from_slice(&total.to_be_bytes());
        f[IP_ID].copy_from_slice(&self.ip_id.to_be_bytes());
        f[IP_FLAGS_FRAG].copy_from_slice(&flags_off.to_be_bytes());
        f[IP_TTL.start] = self.ttl;
        f[IP_PROTOCOL.start] = IPPROTO_UDP;
        f[IP_SRC].copy_from_slice(&self.ip_src);
        let [vl_hi, vl_lo] = self.vl_id.to_be_bytes();
        f[IP_DST].copy_from_slice(&[224, 224, vl_hi, vl_lo]);
        let sum = ipv4_checksum(&f[ETH_HDR..]);
        f[IP_CHECKSUM].copy_from_slice(&sum.to_be_bytes());
        let mut sent = 0;
        if off == 0 {
            let udp_len = u16::try_from(datagram).unwrap_or(u16::MAX);
            f.resize(ETH_HDR + IP_HDR + UDP_HDR, 0);
            f[UDP_SRC].copy_from_slice(&self.ports.0.to_be_bytes());
            f[UDP_DST].copy_from_slice(&self.ports.1.to_be_bytes());
            f[UDP_LENGTH].copy_from_slice(&udp_len.to_be_bytes());
            f[UDP_CHECKSUM].fill(0);
            sent = UDP_HDR;
        }
        let data_at = off.saturating_sub(UDP_HDR);
        while sent < len {
            f.push((data_at + sent) as u8);
            sent += 1;
        }
        // the SN sits just before the FCS (P7 3.2.6.1), so zero padding goes before it
        f.resize(f.len().max(MIN_FRAME_LEN - 1), 0);
        f.push(self.sn);
        self.sn = next_sn(self.sn);
        if more {
            self.sent += len;
        } else {
            self.sent = 0;
            self.ip_id = self.ip_id.wrapping_add(1);
        }
        f
    }
}

/// Capture stamp of slot time `e_ns` (ns from the first slot) on a clock drifting by
/// [`DRIFT_E8`], plus `extra_ns`.
fn stamp(e_ns: i64, extra_ns: i64) -> i64 {
    let drift = i128::from(e_ns) * DRIFT_E8 / 100_000_000;
    START_UTC_NS + LEAD_NS + e_ns + drift as i64 + extra_ns
}

/// Writes a synthetic run of `minutes` to `path` (our pcapng): every TX slot of `tx_100`'s
/// schedule filled on A and on B (B `SKEW_B_NS` later), both clocks −0.16 ppm, each frame a
/// pseudo-random 0..=`JITTER_NS` ns late; B's port clock is 2 ms ahead of A's, with the offsets in
/// the `stats` block; `tx_100`'s Lb and `late_max` from its console log.
///
/// Ten minutes are 4687 periods × 56 frames × 2 networks = 524,944 frames.
///
/// Returns the number of frames written.
///
/// # Errors
/// I/O errors of creating or writing `path`.
///
/// # Panics
/// Never: the embedded table is `tx_100`'s.
pub fn write_long(path: &Path, minutes: u32) -> io::Result<u64> {
    let bytes = table_bytes();
    let t: Table = table::parse(&bytes).expect("tx_100 table");
    let periods = periods(minutes);
    let meta = Meta {
        start_utc_ns: Some(START_UTC_NS),
        board: Some("synthetic tx_100".into()),
        note: Some(format!("{minutes} min, scope_file::synth::write_long")),
        tpm: Some(TPM),
        // tx_100.console.log: lb 0x249 / 0x72 ticks, late_max 0x1d / 0 ticks at 3000 ticks/ms
        lb_a_ns: Some(195_000),
        lb_b_ns: Some(38_000),
        lb_source: Some(LbSource::Console),
        late_max_a_ns: Some(9_666),
        late_max_b_ns: Some(0),
        periods: Some(periods),
        speed_mbps: Some(t.speed_mbps),
        from_trio: false,
    };
    // SN from 1, as the board after its first frame
    let mut vls: Vec<VlFrames> = (0..t.vls.len()).map(|i| VlFrames::new(&t, i, 1)).collect();
    let tx: Vec<(i64, usize)> = t
        .tx_entries()
        .map(|(_, e)| (i64::from(e.time_us) * 1000, usize::from(e.vl)))
        .collect();

    let mut w = Writer::create(path, &meta, &[Some(Net::A), Some(Net::B)], Some(&bytes))?;
    w.add_interface("synth-a")?;
    w.add_interface("synth-b")?;
    let mut rng: u64 = 0x9E37_79B9_7F4A_7C15;
    let mut jitter = || {
        // xorshift64
        rng ^= rng << 13;
        rng ^= rng >> 7;
        rng ^= rng << 17;
        (rng % (JITTER_NS + 1)).cast_signed()
    };
    for p in 0..i64::from(periods) {
        for &(t_ns, vl) in &tx {
            let e = p * PERIOD_NS + t_ns;
            let mut f = vls[vl].next_frame();
            w.write_frame(0, stamp(e, jitter()), &f)?;
            f[SRC_NET_AT] = SRC_NET_B;
            let late = SKEW_B_NS + jitter();
            w.write_frame(1, stamp(e, late) + CLOCK_AHEAD_B_NS, &f)?;
        }
    }
    let stats = Stats {
        frames: w.frames().to_vec(),
        clocks: Some(ClockOffsets {
            start: vec![0, CLOCK_AHEAD_B_NS],
            stop: vec![0, CLOCK_AHEAD_B_NS],
            error_ns: CLOCK_ERROR_NS,
        }),
        ..Stats::default()
    };
    let n = stats.frames.iter().sum();
    w.finish(&stats)?;
    Ok(n)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ten_minutes_are_4687_periods() {
        assert_eq!(periods(10), 4687);
        assert_eq!(periods(1), 468);
    }

    #[test]
    fn table_has_both_networks() {
        let t = table::parse(&table_bytes()).unwrap();
        assert_eq!(t.vls.len(), 3);
        assert!(t.vls.iter().all(|v| v.networks == NETWORK_A | NETWORK_B));
    }

    #[test]
    fn frames_have_tx_100_sizes() {
        let t = table::parse(&table_bytes()).unwrap();
        let mut s = VlFrames::new(&t, 2, 1);
        let a = s.next_frame();
        let b = s.next_frame();
        // tx_100's VL 19: a 2000-byte message in fragments of 1507 and 571 bytes
        assert_eq!((a.len(), b.len()), (1507, 571));
        assert_eq!((a[a.len() - 1], b[b.len() - 1]), (1, 2));
        assert_eq!(ipv4_checksum(&a[ETH_HDR..ETH_HDR + IP_HDR]), 0);
    }

    #[test]
    fn a_short_message_is_padded_before_its_sn() {
        let mut t = table::parse(&table_bytes()).unwrap();
        let port = t.ports.iter_mut().find(|p| p.vl == 0).unwrap();
        port.max_msg = 1;
        let mut s = VlFrames::new(&t, 0, 7);
        let f = s.next_frame();
        assert_eq!(f.len(), MIN_FRAME_LEN);
        assert_eq!(f[f.len() - 1], 7);
        // the IPv4 total length still counts the UDP header and the one byte of message only
        let total = be16(&f, IP_TOTAL_LEN.start).unwrap();
        assert_eq!(usize::from(total), IP_HDR + UDP_HDR + 1);
        let end = ETH_HDR + IP_HDR + UDP_HDR + 1;
        assert!(f[end..f.len() - 1].iter().all(|&b| b == 0));
    }

    #[test]
    fn sn_wraps_from_255_to_1() {
        assert_eq!(next_sn(0), 1);
        assert_eq!(next_sn(254), 255);
        assert_eq!(next_sn(255), 1);
    }
}
