// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! Configuration tables of format version 6 for tests, made of their records. Tests include this
//! file by its path; it needs `scope-decode` alone.

use scope_decode::table::{
    ACT_RX, ACT_TX, CRC_START, DIR_RX, DIR_TX, DST_MULTICAST, DST_UNICAST, Entry, HEADER_LEN,
    MAGIC, MODE_QUEUING, MODE_SAMPLING, NAME_LEN, NETWORK_A, NETWORK_B, NO_VL, PERIOD_US, PORT_LEN,
    PortDef, VERSION, VL_LEN, VlDef, table_crc,
};

/// `mac_const` of every table made here.
pub const MAC_CONST: [u8; 4] = [0x03, 0x00, 0x00, 0x00];
/// `user_id` of every table made here.
pub const USER_ID: u16 = 0x0203;
/// `ip_ttl` of every table made here.
pub const TTL: u8 = 3;
/// `ip_tos` of every table made here.
pub const TOS: u8 = 0x10;

/// The records of a table.
#[derive(Debug, Clone, Default)]
pub struct Records {
    /// VL records.
    pub vls: Vec<VlDef>,
    /// Port records.
    pub ports: Vec<PortDef>,
    /// Schedule entries.
    pub entries: Vec<Entry>,
}

impl Records {
    /// The table of these records at `speed_mbps`, with its sizes and its CRC-32.
    pub fn table(&self, speed_mbps: u32) -> Vec<u8> {
        let port_off = HEADER_LEN + VL_LEN * self.vls.len();
        let mut b = Vec::new();
        b.extend(MAGIC.to_be_bytes());
        b.extend(VERSION.to_be_bytes());
        b.extend((HEADER_LEN as u16).to_be_bytes());
        // total size and CRC, written at the end
        b.extend([0; 8]);
        assert_eq!(b.len(), CRC_START);
        // config_id, bsp_id
        b.extend([0, 0, 0, 1, 0, 0, 0, 1]);
        // late_reaction, late_m, accident_limit, reserved
        b.extend([1, 3, 3, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        b.extend(speed_mbps.to_be_bytes());
        b.extend(MAC_CONST);
        b.extend(USER_ID.to_be_bytes());
        b.extend([TTL, TOS]);
        b.extend((self.vls.len() as u16).to_be_bytes());
        b.extend((self.ports.len() as u16).to_be_bytes());
        b.extend((self.entries.len() as u32).to_be_bytes());
        b.extend((HEADER_LEN as u32).to_be_bytes());
        b.extend((port_off as u32).to_be_bytes());
        assert_eq!(b.len(), HEADER_LEN);
        self.vls.iter().for_each(|v| push_vl(&mut b, v));
        assert_eq!(b.len(), port_off);
        self.ports.iter().for_each(|p| push_port(&mut b, p));
        assert_eq!(b.len(), port_off + PORT_LEN * self.ports.len());
        for e in &self.entries {
            b.extend(e.time_us.to_be_bytes());
            b.extend(e.vl.to_be_bytes());
            b.extend([e.action, 0]);
        }
        let total = b.len() as u32;
        b[8..12].copy_from_slice(&total.to_be_bytes());
        let crc = table_crc(&b);
        b[12..16].copy_from_slice(&crc.to_be_bytes());
        b
    }

    /// Adds the TX entries of the VL record `vl`: the first at `first_us`, then one each BAG.
    pub fn send(&mut self, vl: u16, first_us: u32) {
        let bag_us = usize::from(self.vls[usize::from(vl)].bag_ms) * 1000;
        let times = (first_us..PERIOD_US).step_by(bag_us);
        self.entries.extend(times.map(|time_us| Entry {
            time_us,
            vl,
            action: ACT_TX,
        }));
        self.entries.sort_by_key(|e| e.time_us);
    }
}

fn push_vl(b: &mut Vec<u8>, v: &VlDef) {
    b.extend(v.vl_id.to_be_bytes());
    b.extend(v.lmax.to_be_bytes());
    b.extend(v.skew_max_ms.to_be_bytes());
    b.extend([v.dir, v.bag_ms, v.networks, v.sub_vl_count]);
    b.extend([v.src_partition, v.rx_slots, v.integrity, v.redundancy]);
    b.extend([0; 2]);
}

fn push_port(b: &mut Vec<u8>, p: &PortDef) {
    for field in [
        p.max_msg,
        p.depth,
        p.vl,
        p.src_udp,
        p.dst_udp,
        p.dst_user_id,
    ] {
        b.extend(field.to_be_bytes());
    }
    b.extend([p.mode, p.dir, p.rx_network, p.partition]);
    b.extend([p.sub_vl, p.dst_kind, p.dst_partition]);
    b.extend([0; 5]);
    b.extend(p.name);
}

/// A transmit VL of one sub-VL on both networks, BAG 8 ms, partition 5.
pub fn tx_vl(vl_id: u16, lmax: u16) -> VlDef {
    VlDef {
        vl_id,
        lmax,
        dir: DIR_TX,
        bag_ms: 8,
        networks: NETWORK_A | NETWORK_B,
        sub_vl_count: 1,
        src_partition: 5,
        rx_slots: 0,
        skew_max_ms: 0,
        integrity: 0,
        redundancy: 0,
    }
}

/// A multicast queuing port called `name` that sends messages of `max_msg` bytes from UDP port
/// `udp` to `udp` + 1000, on sub-VL 0 of the VL record `vl`, partition 5.
pub fn tx_port(name: &str, vl: u16, udp: u16, max_msg: u16) -> PortDef {
    PortDef {
        max_msg,
        depth: 4,
        vl,
        src_udp: udp,
        dst_udp: udp + 1000,
        dst_user_id: 0,
        mode: MODE_QUEUING,
        dir: DIR_TX,
        partition: 5,
        sub_vl: 0,
        dst_kind: DST_MULTICAST,
        dst_partition: 0,
        rx_network: 0,
        name: port_name(name),
    }
}

/// `name` as a port record holds it.
fn port_name(name: &str) -> [u8; NAME_LEN] {
    let mut out = [0; NAME_LEN];
    out[..name.len()].copy_from_slice(name.as_bytes());
    out
}

/// Three transmit VLs that send every kind of port; no two frames overlap at 10 Mb/s or more.
///
/// | VL record | Networks | Ports |
/// |---|---|---|
/// | 0: VL 33, Lmax 128, every 8 ms from 0 | A and B | sub-VL 1: `SAMPLING` (20 bytes), `UNICAST` (100, two frames); sub-VL 0: `LONG` (200, three frames), `SHORT` (81, the most of one frame) |
/// | 1: VL 34, Lmax 64, every 16 ms from 2 ms | A | `ONLY_A`, sampling, 17 bytes |
/// | 2: VL 291, Lmax 1518, every 32 ms from 4 ms | B | `ONLY_B`, 8192 bytes, six frames |
pub fn mixed() -> Records {
    let mut r = Records {
        vls: vec![
            VlDef {
                sub_vl_count: 2,
                ..tx_vl(33, 128)
            },
            VlDef {
                bag_ms: 16,
                networks: NETWORK_A,
                src_partition: 6,
                ..tx_vl(34, 64)
            },
            VlDef {
                bag_ms: 32,
                networks: NETWORK_B,
                src_partition: 7,
                ..tx_vl(291, 1518)
            },
        ],
        // the ports of sub-VL 1 first: the order of the table is not that of the sub-VLs
        ports: vec![
            PortDef {
                mode: MODE_SAMPLING,
                depth: 0,
                sub_vl: 1,
                ..tx_port("SAMPLING", 0, 3001, 20)
            },
            PortDef {
                sub_vl: 1,
                dst_kind: DST_UNICAST,
                dst_user_id: 0x0405,
                dst_partition: 9,
                ..tx_port("UNICAST", 0, 3002, 100)
            },
            tx_port("LONG", 0, 3003, 200),
            tx_port("SHORT", 0, 3004, 81),
            PortDef {
                mode: MODE_SAMPLING,
                depth: 0,
                partition: 6,
                ..tx_port("ONLY_A", 1, 3005, 17)
            },
            PortDef {
                partition: 7,
                ..tx_port("ONLY_B", 2, 3006, 8192)
            },
        ],
        entries: Vec::new(),
    };
    r.send(0, 0);
    r.send(1, 2000);
    r.send(2, 4000);
    r
}

/// A row of `count` of the shortest frames: VL 201 and up with a BAG of 128 ms, each with one frame of 64
/// bytes a period on both networks, `apart_us` from start to start: a frame takes 6.72 us of the wire at 100 Mb/s
/// and 67.2 us at 10 Mb/s.
pub fn row(count: u16, apart_us: u32) -> Records {
    let mut r = Records::default();
    for n in 0..count {
        r.vls.push(VlDef {
            bag_ms: 128,
            ..tx_vl(201 + n, 64)
        });
        r.ports.push(PortDef {
            mode: MODE_SAMPLING,
            depth: 0,
            dst_udp: 2101 + n,
            ..tx_port(&format!("ROW_{n}"), n, 2101 + n, 17)
        });
        r.send(n, 100 + apart_us * u32::from(n));
    }
    r
}

/// [`mixed`] with a receive VL before its VLs and one behind them, redundancy management on for the
/// first and off for the second, a port of each before the transmit ports, and an RX entry. So
/// every index of a transmit VL is one higher than in [`mixed`], and that of a transmit port two.
pub fn mixed_with_receive_vls() -> Records {
    let mut r = mixed();
    let managed = VlDef {
        dir: DIR_RX,
        sub_vl_count: 0,
        src_partition: 0,
        rx_slots: 2,
        skew_max_ms: 5,
        integrity: 1,
        redundancy: 1,
        ..tx_vl(40, 256)
    };
    let not_managed = VlDef {
        vl_id: 41,
        rx_slots: 1,
        skew_max_ms: 0,
        integrity: 2,
        redundancy: 2,
        ..managed
    };
    r.vls.insert(0, managed);
    r.vls.push(not_managed);
    r.ports.iter_mut().for_each(|p| p.vl += 1);
    r.entries.iter_mut().for_each(|e| e.vl += 1);
    let of_both = PortDef {
        dir: DIR_RX,
        src_udp: 0,
        ..tx_port("RX_BOTH", 0, 3007, 100)
    };
    let of_b = PortDef {
        src_udp: 0,
        dir: DIR_RX,
        rx_network: NETWORK_B,
        dst_kind: DST_UNICAST,
        dst_user_id: USER_ID,
        dst_partition: 5,
        ..tx_port("RX_B", 4, 3008, 100)
    };
    r.ports.splice(0..0, [of_both, of_b]);
    r.entries.push(Entry {
        time_us: 1000,
        vl: NO_VL,
        action: ACT_RX,
    });
    r.entries.sort_by_key(|e| e.time_us);
    r
}
