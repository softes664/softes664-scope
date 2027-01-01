// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
use super::*;
use crate::frame::{SRC_NET_A, SRC_NET_B};
use crate::table::{ACT_TX, DIR_TX, Entry, VlDef};
use crate::test_util::MS;

mod clock;
mod facts;
mod frames;
mod losses;

const PERIOD: i64 = PERIOD_NS;

/// A 60-byte VL frame: destination `03:00:00:00:vl`, source MAC last byte `src`, IPv4/UDP, one
/// fragment, SN as the last byte.
fn frame(vl: u16, src: u8, sn: u8) -> Vec<u8> {
    let mut f = vec![0x03, 0, 0, 0];
    f.extend_from_slice(&vl.to_be_bytes());
    f.extend_from_slice(&[0x02, 0, 0, 0x01, 0x02, src, 0x08, 0x00]);
    let mut ip = [0u8; 20];
    ip[0] = 0x45;
    ip[2..4].copy_from_slice(&45u16.to_be_bytes());
    ip[8] = 1;
    ip[9] = 17;
    f.extend_from_slice(&ip);
    f.extend_from_slice(&[0x04, 0x4c, 0x08, 0x34, 0, 25, 0, 0]);
    f.resize(60, 0xAA);
    f[59] = sn;
    f
}

/// An ARP frame from `src`.
fn arp(src: [u8; 6]) -> Vec<u8> {
    let mut f = vec![0xff; 6];
    f.extend_from_slice(&src);
    f.extend_from_slice(&[0x08, 0x06]);
    f.resize(60, 0);
    f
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
                skew_max_ms: 0,
                integrity: 0,
                redundancy: 0,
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

/// Frames of `periods` periods of `t`, one per TX entry, the first one at `t0`, SN per VL from 1;
/// `keep(period, k)` drops frames (the SN still counts).
fn frames_of(
    t: &Table,
    periods: u32,
    src: u8,
    t0: i64,
    keep: impl Fn(u32, usize) -> bool,
) -> RawChannel {
    let mut raw = RawChannel::new(if src == SRC_NET_B { "eth1" } else { "eth0" }, None);
    let mut sn = vec![1; t.vls.len()];
    for p in 0..periods {
        for (k, (_, e)) in t.tx_entries().enumerate() {
            let v = usize::from(e.vl);
            let s = sn[v];
            sn[v] = if s == 255 { 1 } else { s + 1 };
            if keep(p, k) {
                let x = i64::from(p) * PERIOD + i64::from(e.time_us) * 1000;
                raw.push(t0 + x, &frame(t.vls[v].vl_id, src, s));
            }
        }
    }
    raw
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
