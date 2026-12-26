// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! A table of one transmit VL, sent every ms with the largest jitter allowance (J 500 000 ns), and
//! the frames an End System of it sends: the inputs of a run that ends `PASS` and of one whose step
//! is so long that a missing frame could hide in it (TOR-TXCAP-109). The bytes are written out
//! here; only the places in the table and its CRC are the crate's.

use scope_decode::crc::crc32;
use scope_decode::table::{
    ENTRY_LEN, H_CONFIG_ID, H_CRC, H_HEADER_SIZE, H_LATE_REACTION, H_MAC_CONST, H_PORT_COUNT,
    H_PORT_OFF, H_SCHED_COUNT, H_SPEED, H_TOTAL_SIZE, H_TTL, H_USER_ID, H_VERSION, H_VL_COUNT,
    H_VL_OFF, HEADER_LEN, P_DST_KIND, P_DST_UDP, P_MAX_MSG, P_MODE, P_NAME, P_PARTITION, P_SRC_UDP,
    PORT_LEN, V_BAG, V_DIR, V_ID, V_LMAX, V_NETWORKS, V_SRC_PARTITION, V_SUB_VL_COUNT, VL_LEN,
};

use super::agent_capture::Packet;

/// The number of TX entries, one per ms of the period of 128 ms.
const ENTRIES: u8 = 128;

/// The largest message of the port and the size of each message, bytes.
const MESSAGE_BYTES: u8 = 40;

/// The stamp of the first frame, ns.
const START_NS: u64 = 1_000_000_000;

/// The table: VL 17 on network A, a BAG of 1 ms and an Lmax of 1518 at 10 Mb/s, one sampling port
/// to a multicast address, an entry at each ms.
pub fn table() -> Vec<u8> {
    let port_at = HEADER_LEN + VL_LEN;
    let entries_at = port_at + PORT_LEN;
    let mut table = vec![0; entries_at + ENTRY_LEN * usize::from(ENTRIES)];
    let total = u16::try_from(table.len()).unwrap().to_be_bytes();
    let mut put = |at: usize, bytes: &[u8]| table[at..at + bytes.len()].copy_from_slice(bytes);
    put(0, b"ESCT");
    put(H_VERSION, &[0, 5]);
    put(H_HEADER_SIZE, &[0, 64]);
    put(H_TOTAL_SIZE + 2, &total);
    put(H_CONFIG_ID, &[0, 0, 0, 1, 0, 0, 0, 1]);
    // The reaction to a late frame and its two limits.
    put(H_LATE_REACTION, &[1, 3, 3]);
    put(H_SPEED + 2, &[0, 10]);
    put(H_MAC_CONST, &[3, 0, 0, 0]);
    put(H_USER_ID, &[1, 2]);
    put(H_TTL, &[1, 0]);
    put(H_VL_COUNT, &[0, 1]);
    put(H_PORT_COUNT, &[0, 1]);
    put(H_SCHED_COUNT, &[0, 0, 0, ENTRIES]);
    put(H_VL_OFF + 2, &[0, 64]);
    put(H_PORT_OFF + 2, &[0, 80]);
    put(HEADER_LEN + V_ID, &[0, 17]);
    put(HEADER_LEN + V_LMAX, &1518_u16.to_be_bytes());
    for at in [V_DIR, V_BAG, V_NETWORKS, V_SUB_VL_COUNT, V_SRC_PARTITION] {
        put(HEADER_LEN + at, &[1]);
    }
    put(port_at + P_MAX_MSG, &[0, MESSAGE_BYTES]);
    put(port_at + P_SRC_UDP, &1001_u16.to_be_bytes());
    put(port_at + P_DST_UDP, &2001_u16.to_be_bytes());
    // Sampling, transmit; partition 1; multicast.
    put(port_at + P_MODE, &[1, 1]);
    put(port_at + P_PARTITION, &[1]);
    put(port_at + P_DST_KIND, &[1]);
    put(port_at + P_NAME, b"PORT");
    for ms in 0..ENTRIES {
        let at = entries_at + ENTRY_LEN * usize::from(ms);
        put(at, &(1000 * u32::from(ms)).to_be_bytes());
        // VL record 0, TX.
        put(at + 6, &[1]);
    }
    let crc = crc32(&table[16..]);
    table[H_CRC..H_CRC + 4].copy_from_slice(&crc.to_be_bytes());
    table
}

/// `count` frames of VL 17, on consecutive entries from the first on, those from the frame `late`
/// on so many ns later than their entries.
pub fn packets(count: u16, late: u16, late_ns: u64) -> Vec<Packet> {
    let packet = |index: u16| {
        let late_ns = if index < late { 0 } else { late_ns };
        let stamp_ns = START_NS + 1_000_000 * u64::from(index) + late_ns;
        Packet::at(stamp_ns, &frame(index))
    };
    (0..count).map(packet).collect()
}

/// The frame of index `index`, a message of zeros, its identification the index and its sequence
/// number 0, 1, ..., 255, 1, ...
fn frame(index: u16) -> Vec<u8> {
    let udp_len = 8 + MESSAGE_BYTES;
    let mut ip = vec![0x45, 0, 0, 20 + udp_len, 0, 0, 0, 0, 1, 17, 0, 0];
    ip[4..6].copy_from_slice(&index.to_be_bytes());
    ip.extend([10, 1, 2, 1, 224, 224, 0, 17]);
    let words = ip.as_chunks::<2>().0.iter();
    let sum: u32 = words.map(|&word| u32::from(u16::from_be_bytes(word))).sum();
    let checksum = !u16::try_from((sum & 0xFFFF) + (sum >> 16)).unwrap();
    ip[10..12].copy_from_slice(&checksum.to_be_bytes());

    let mut frame = vec![3, 0, 0, 0, 0, 17, 2, 0, 0, 1, 2, 0x20, 8, 0];
    frame.extend(ip);
    frame.extend(1001_u16.to_be_bytes());
    frame.extend(2001_u16.to_be_bytes());
    // The UDP length, no checksum, the message.
    frame.extend([0, udp_len, 0, 0]);
    frame.extend([0; MESSAGE_BYTES as usize]);
    let number = index.checked_sub(1).map_or(0, |before| before % 255 + 1);
    frame.push(u8::try_from(number).unwrap());
    frame
}
