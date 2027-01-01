// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! Synthetic long runs for the performance check: `tx_100`'s schedule sent on networks A and B
//! for many minutes, written as our pcapng.

use std::io;
use std::path::Path;

use scope_core::frame::{SRC_NET_AT, SRC_NET_B};
use scope_core::model::{LbSource, Meta, Net};
use scope_core::table::{self, PERIOD_NS, Table};
use scope_decode::bytes::{be16, be32};
use scope_decode::table::{
    H_CRC, H_SPEED, H_VL_COUNT, H_VL_OFF, NETWORK_A, NETWORK_B, V_NETWORKS, VL_LEN, table_crc,
};

use crate::blocks::{ClockOffsets, Stats};
use crate::pcapng::Writer;

mod frames;

pub use frames::{Data, Message};
pub(crate) use frames::{Part, VlFrames, frames_needed, message_len, next_sn};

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
const CLOCK_ERROR_NS: u64 = 200;
/// UTC start of every synthetic run (2026-01-01T00:00:00Z), ns.
const START_UTC_NS: i64 = 1_767_225_600_000_000_000;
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
    let mut vls: Vec<VlFrames> = (0..t.vls.len())
        .map(|i| VlFrames::new(&t, i, 1, Data::Offsets))
        .collect();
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
            let (mut f, _) = vls[vl].next_frame(&t);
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
}
