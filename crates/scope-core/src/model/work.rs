// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! A channel while the run is built ([`Work`]).

use std::collections::{HashMap, HashSet};

use super::{
    Channel, Frame, FrameKind, LinkLoss, Net, RawChannel, RecordingFile, VlRow, idx16, idx32,
};
use crate::frame as fr;
use crate::table::{Table, VlDef};
use crate::wire;

/// A channel while the run is built: frames still on the capture clock (interface 0's when the
/// offsets of all port clocks are used, else the port's own).
pub(super) struct Work {
    pub(super) net: Option<Net>,
    iface: String,
    /// `t_ns` is the capture stamp until [`Work::into_channel`].
    pub(super) frames: Vec<Frame>,
    data: Vec<u8>,
    /// [`RawChannel::losses`].
    losses: Vec<(Option<i64>, u64)>,
    file: Option<RecordingFile>,
    vls: Vec<VlRow>,
}

impl Work {
    /// Parses the frames of `raw` and makes the VL rows.
    pub(super) fn parse(raw: RawChannel, speed: Option<u32>, table: Option<&Table>) -> Self {
        let mut order: Vec<usize> = (0..raw.stamps.len()).collect();
        order.sort_by_key(|&i| raw.stamps[i]);
        let mut frames: Vec<Frame> = order
            .into_iter()
            .map(|i| {
                let range = raw.ranges[i].clone();
                let bytes = raw.data.get(range.clone()).unwrap_or(&[]);
                let mut f = fr::parse(bytes, raw.stamps[i], raw.net);
                f.bytes = range;
                f.wire_ns = wire::wire_ns(f.captured, speed);
                f.record = raw.records.get(i).copied().unwrap_or(0);
                f
            })
            .collect();
        fr::number_fragments(&mut frames);
        fr::mark_tftp(&mut frames, &raw.data);
        if let Some(host) = raw.mac {
            fr::mark_host(&mut frames, &raw.data, host);
        }
        Self {
            net: raw.net,
            iface: raw.iface,
            vls: rows(&frames, raw.net, table),
            frames,
            data: raw.data,
            losses: raw.losses,
            file: raw.file,
        }
    }

    /// The link losses between the frames they lie between, on the axis that begins at `origin`; needs
    /// the frames on it.
    fn link_losses(&self, origin: i64) -> Vec<LinkLoss> {
        let loss = |&(at, n): &(Option<i64>, u64)| {
            let to_ns = at.map(|at| at.saturating_sub(origin));
            let earlier = to_ns.map_or(self.frames.len(), |t| {
                self.frames.partition_point(|f| f.t_ns < t)
            });
            LinkLoss {
                from_ns: self.frames[..earlier].last().map(|f| f.t_ns),
                to_ns,
                n,
            }
        };
        self.losses.iter().map(loss).collect()
    }

    /// The channel, on the axis that begins at `origin`.
    pub(super) fn into_channel(mut self, origin: i64) -> Channel {
        for f in &mut self.frames {
            f.t_ns = f.t_ns.saturating_sub(origin);
        }
        Channel {
            link_losses: self.link_losses(origin),
            net: self.net,
            iface: self.iface,
            frames: self.frames,
            vls: self.vls,
            data: self.data,
            file: self.file,
        }
    }
}

/// The VL rows of a channel on `net`: the VLs `table` sends there in its order, then the other VLs of
/// `frames`. A row has the values of its VL in the table, on whatever network the table sends it.
fn rows(frames: &[Frame], net: Option<Net>, table: Option<&Table>) -> Vec<VlRow> {
    let mut of_id: HashMap<u16, &VlDef> = HashMap::new();
    for v in table.iter().flat_map(|t| &t.vls) {
        of_id.entry(v.vl_id).or_insert(v);
    }
    let row = |vl_id: u16| {
        let of_table = of_id.get(&vl_id).copied();
        VlRow {
            vl_id,
            bag_ns: of_table.map(VlDef::bag_ns),
            lmax: of_table.map(|v| v.lmax),
            frames: Vec::new(),
        }
    };
    let mut vls: Vec<VlRow> = Vec::new();
    if let (Some(t), Some(net)) = (table, net) {
        let with_tx: HashSet<u16> = t.tx_entries().map(|(_, e)| e.vl).collect();
        for (i, v) in t.vls.iter().enumerate() {
            if with_tx.contains(&idx16(i)) && v.transmits_on(net.bit()) {
                vls.push(row(v.vl_id));
            }
        }
    }
    let sent: HashSet<u16> = vls.iter().map(|r| r.vl_id).collect();
    let mut extra: Vec<u16> = frames
        .iter()
        .filter(|f| f.kind == FrameKind::Data && !sent.contains(&f.vl))
        .map(|f| f.vl)
        .collect();
    extra.sort_unstable();
    extra.dedup();
    vls.extend(extra.into_iter().map(row));
    let row_of: HashMap<u16, usize> = vls.iter().enumerate().map(|(r, v)| (v.vl_id, r)).collect();
    for (i, f) in frames.iter().enumerate() {
        if f.kind == FrameKind::Data
            && let Some(&r) = row_of.get(&f.vl)
        {
            vls[r].frames.push(idx32(i));
        }
    }
    vls
}
