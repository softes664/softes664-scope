// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
use scope_decode::frame::{ipv4_checksum, ipv4_checksum_field};

use super::*;
use crate::frame::{SRC_NET_A, SRC_NET_B};
use crate::table::{ACT_TX, DIR_TX, Entry, VlDef};

mod checks;
mod clock;
mod copy_sn;
mod ends;
mod first_frames;
mod long;
mod matching;
mod pairing;
mod reference;
mod restart;
mod skew;
mod sn;
mod stray;
mod table_checks;
mod warnings;

const MS: i64 = 1_000_000;
const PERIOD: i64 = 128 * MS;

/// A 60-byte VL frame: destination `03:00:00:00:vl`, source MAC last byte `src`, IPv4/UDP
/// with right lengths and header checksum, one fragment, SN as the last byte; its IPv4
/// identification is the SN.
fn frame(vl: u16, src: u8, sn: u8) -> Vec<u8> {
    frame_id(vl, src, sn, u16::from(sn))
}

/// [`frame`] with IPv4 identification `id`.
fn frame_id(vl: u16, src: u8, sn: u8, id: u16) -> Vec<u8> {
    let mut f = vec![0x03, 0, 0, 0];
    f.extend_from_slice(&vl.to_be_bytes());
    f.extend_from_slice(&[0x02, 0, 0, 0x01, 0x02, src, 0x08, 0x00]);
    let mut ip = [0u8; 20];
    ip[0] = 0x45;
    ip[2..4].copy_from_slice(&45u16.to_be_bytes());
    ip[4..6].copy_from_slice(&id.to_be_bytes());
    ip[8] = 1;
    ip[9] = 17;
    f.extend_from_slice(&ip);
    f.extend_from_slice(&[0x04, 0x4c, 0x08, 0x34, 0, 25, 0, 0]);
    f.resize(60, 0xAA);
    f[59] = sn;
    set_ip_checksum(&mut f);
    f
}

/// Sets the IPv4 header checksum of `frame`, whose IPv4 header is `len` bytes long, again after
/// an edit of its header.
fn set_ip_checksum_of(frame: &mut [u8], len: usize) {
    let sum = ipv4_checksum_field(&frame[14..14 + len]);
    frame[24..26].copy_from_slice(&sum.to_be_bytes());
}

/// Sets the IPv4 header checksum of `frame` (no options) again, after an edit of its header.
fn set_ip_checksum(frame: &mut [u8]) {
    set_ip_checksum_of(frame, 20);
}

/// Where the IPv4 identification of frame `i` of `raw` starts.
fn id_offset(raw: &RawChannel, i: usize) -> usize {
    // the IPv4 header starts at byte 14, its identification 4 bytes in
    raw.ranges[i].start + 14 + 4
}

/// Sets the IPv4 identification of frame `i` of `raw`, and its header checksum again.
fn set_id(raw: &mut RawChannel, i: usize, id: u16) {
    let at = id_offset(raw, i);
    raw.data[at..at + 2].copy_from_slice(&id.to_be_bytes());
    set_ip_checksum(&mut raw.data[raw.ranges[i].clone()]);
}

/// The IPv4 identification of frame `i` of `raw`.
fn id_at(raw: &RawChannel, i: usize) -> u16 {
    let at = id_offset(raw, i);
    u16::from_be_bytes([raw.data[at], raw.data[at + 1]])
}

/// Gives each odd frame of VL `vl` (below 256) in `raw` the IPv4 identification of the frame of
/// the VL before it, as the board does: frames 2m and 2m + 1 of a VL carry one identification.
fn share_ids(raw: &mut RawChannel, vl: u8) {
    let of_vl: Vec<usize> = (0..raw.ranges.len())
        .filter(|&i| raw.data[raw.ranges[i].start + 5] == vl)
        .collect();
    for &[even, odd] in of_vl.as_chunks::<2>().0 {
        let id = id_at(raw, even);
        set_id(raw, odd, id);
    }
}

/// An ARP frame of network A's board.
fn arp_record() -> Vec<u8> {
    let mut f = vec![0xff; 6];
    f.extend_from_slice(&[0x02, 0, 0, 0x01, 0x02, SRC_NET_A, 0x08, 0x06]);
    f.resize(60, 0);
    f
}

/// Whether a warning of `kind` is about the SN of its frame.
fn is_sn_warning(kind: WarningKind) -> bool {
    matches!(
        kind,
        WarningKind::SnRejected { .. } | WarningKind::SnRestart
    )
}

/// A table: VLs `(id, bag ms, networks)`, TX entries `(t_us, VL index)`.
fn table(vls: &[(u16, u8, u8)], entries: &[(u32, u16)]) -> Table {
    Table {
        // header fields the model does not read
        header_size: 64,
        total_size: 0,
        crc32: 0,
        config_id: 0,
        bsp_id: 0,
        late_reaction: 1,
        late_m: 1,
        accident_limit: 1,
        speed_mbps: 100,
        mac_const: [0x03, 0, 0, 0],
        user_id: 0,
        ttl: 1,
        tos: 0,
        vl_off: 64,
        port_off: 0,
        vls: vls
            .iter()
            .map(|&(vl_id, bag_ms, networks)| VlDef {
                vl_id,
                lmax: 64,
                dir: DIR_TX,
                bag_ms,
                networks,
                sub_vl_count: 1,
                src_partition: 0,
                rx_slots: 0,
            })
            .collect(),
        ports: vec![],
        entries: entries
            .iter()
            .map(|&(time_us, vl)| Entry {
                time_us,
                vl,
                action: ACT_TX,
            })
            .collect(),
    }
}

/// VL 16 BAG 4 ms (32 slots per period), VL 32 BAG 8 ms at 1 ms + 8k ms (16 slots).
fn two_vls(networks: u8) -> Table {
    let mut e: Vec<(u32, u16)> = (0..32).map(|k| (k * 4000, 0)).collect();
    e.extend((0..16).map(|k| (1000 + k * 8000, 1)));
    e.sort_unstable();
    table(&[(0x10, 4, networks), (0x20, 8, networks)], &e)
}

/// Frames of `periods` periods of `t`, one per TX entry, stamped
/// `t0 + E * (1 + ppm 1e-6)`, SN per VL from `sn0` (255 wraps to 1); `keep(period, k)`
/// drops frames (the SN still counts).
fn frames_of(
    t: &Table,
    periods: u32,
    src: u8,
    t0: i64,
    ppm: f64,
    sn0: u8,
    keep: impl Fn(u32, usize) -> bool,
) -> RawChannel {
    let mut raw = RawChannel::new(if src == SRC_NET_B { "eth1" } else { "eth0" }, None);
    let mut sn = vec![sn0; t.vls.len()];
    for p in 0..periods {
        for (k, (_, e)) in t.tx_entries().enumerate() {
            let v = usize::from(e.vl);
            let s = sn[v];
            sn[v] = if s == 255 { 1 } else { s + 1 };
            if !keep(p, k) {
                continue;
            }
            let x = i64::from(p) * PERIOD + i64::from(e.time_us) * 1000;
            #[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss)]
            let stamp = t0 + x + (x as f64 * ppm * 1e-6).round() as i64;
            raw.push(stamp, &frame(t.vls[v].vl_id, src, s));
        }
    }
    raw
}

/// Stamps the frames of VL `vl` `by` ns later.
fn delay_vl(raw: &mut RawChannel, vl: u8, by: i64) {
    for (s, r) in raw.stamps.iter_mut().zip(&raw.ranges) {
        if raw.data[r.start + 5] == vl {
            *s += by;
        }
    }
}

fn all(_: u32, _: usize) -> bool {
    true
}

fn meta() -> Meta {
    Meta {
        lb_a_ns: Some(195_000),
        lb_b_ns: Some(195_000),
        ..Meta::default()
    }
}

fn slot(ch: &Channel, f: u32) -> Slot {
    let (row, s) = ch.frames[f as usize].slot.expect("matched");
    ch.vls[usize::from(row)].slots[s as usize]
}

/// Asserts that two fits are the same, the drift but for rounding: a frame out of time is left out
/// of the line.
fn assert_same_fit(got: &Channel, want: &Channel, what: &str) {
    let [got, want] = [got, want].map(|ch| ch.fit.expect("a fit"));
    let off = (got.drift_ppm - want.drift_ppm).abs();
    assert!(off < 1e-6, "{what}: {} ppm", got.drift_ppm);
    let drift_ppm = want.drift_ppm;
    assert_eq!(Fit { drift_ppm, ..got }, want, "{what}");
}

fn empty_slots(ch: &Channel) -> Vec<Slot> {
    ch.vls
        .iter()
        .flat_map(|r| r.slots.iter().copied())
        .filter(|s| s.frame.is_none())
        .collect()
}

fn assert_invariant(run: &Run) {
    for ch in &run.channels {
        for (i, f) in ch.frames.iter().enumerate() {
            if f.slot.is_some() {
                let s = slot(ch, u32::try_from(i).unwrap());
                assert_eq!(f.t_ns - s.t_ns, f.late_ns.unwrap(), "frame {i}");
                assert!(f.late_ns.unwrap() >= 0, "frame {i}");
            }
        }
    }
}

#[test]
fn test_frames_have_a_valid_ipv4_header() {
    let valid = |f: &[u8]| {
        assert_eq!(ipv4_checksum(&f[14..34]), 0);
        // from the IPv4 header up to the SN, and from the UDP header up to it
        let be16 = |at: usize| usize::from(u16::from_be_bytes([f[at], f[at + 1]]));
        assert_eq!(be16(16), f.len() - 14 - 1);
        assert_eq!(be16(38), f.len() - 34 - 1);
    };
    let f = frame_id(0x10, SRC_NET_A, 3, 7);
    valid(&f);
    assert_eq!(f[24..26], [0xB9, 0xBA], "by hand: !(4500 + 2D + 7 + 111)");
    let mut raw = RawChannel::new("eth0", None);
    raw.push(0, &f);
    raw.push(1, &f);
    set_id(&mut raw, 1, 0xFFF0);
    assert_eq!((id_at(&raw, 0), id_at(&raw, 1)), (7, 0xFFF0));
    for r in &raw.ranges {
        valid(&raw.data[r.clone()]);
    }
}
