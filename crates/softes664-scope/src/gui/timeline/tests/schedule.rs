// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! A schedule over a hand-built channel, as a result would tell it.

use scope_core::layer::{Line, Missed};
use scope_core::table::{ACT_TX, DIR_TX, Entry, NETWORK_A, NETWORK_B, Table, VlDef};

use super::*;

/// An entry of a schedule: its time in us, its VL, and its frame in the channel with how late it came.
pub(in crate::gui) type Planned = (u32, u16, Option<(u32, i64)>);

/// A table at 100 Mb/s that sends the VLs of `ch` at the times of `entries` (in order).
fn table(ch: &Channel, entries: &[Planned]) -> Table {
    let vls = ch.vls.iter().map(|v| VlDef {
        vl_id: v.vl_id,
        lmax: v.lmax.unwrap(),
        dir: DIR_TX,
        bag_ms: 1,
        networks: NETWORK_A | NETWORK_B,
        sub_vl_count: 1,
        src_partition: 0,
        rx_slots: 0,
        skew_max_ms: 0,
        integrity: 0,
        redundancy: 0,
    });
    let row = |vl| ch.vls.iter().position(|v| v.vl_id == vl).unwrap();
    let entries = entries.iter().map(|&(time_us, vl, _)| Entry {
        time_us,
        vl: u16::try_from(row(vl)).unwrap(),
        action: ACT_TX,
    });
    Table {
        header_size: 64,
        total_size: 0,
        crc32: 0,
        config_id: 0,
        bsp_id: 0,
        late_reaction: 1,
        late_m: 1,
        accident_limit: 1,
        speed_mbps: 100,
        mac_const: [3, 0, 0, 0],
        user_id: 0,
        ttl: 1,
        tos: 0,
        vl_off: 64,
        port_off: 0,
        vls: vls.collect(),
        ports: Vec::new(),
        entries: entries.collect(),
    }
}

/// The schedule `entries` in one period over `ch`; each entry of `missed` without its frame is a fault.
pub(in crate::gui) fn layer(ch: &Channel, entries: &[Planned], missed: &[u32]) -> Arc<Layer> {
    let lines = (0..).zip(entries).filter_map(|(entry, &(.., frame))| {
        let (frame, delay_ns) = frame?;
        Some(Line {
            frame,
            period: 0,
            entry,
            delay_ns: Some(delay_ns),
            in_range: true,
        })
    });
    let lines: Vec<_> = lines.collect();
    let missed = missed.iter().map(|&entry| Missed {
        period: 0,
        entry,
        count: 1,
    });
    let missed: Vec<_> = missed.collect();
    let layer = Layer::of(ch, &table(ch, entries), ch.net.unwrap(), &lines, &missed);
    Arc::new(layer.expect("a layer"))
}

/// An entry of the schedule at `t_ns` with a frame, or without one as a fault or not.
pub(super) fn due(t_ns: i64, frame: Option<u32>, fault: bool) -> Due {
    Due {
        t_ns,
        period: 0,
        entry: 0,
        frame,
        fault,
    }
}
