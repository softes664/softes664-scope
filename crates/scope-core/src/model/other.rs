// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! Other traffic (not VL frames) of a run, counted per protocol.

use std::collections::BTreeMap;

use super::{FrameKind, Net, Proto, Run};

/// Other traffic of network `net` over all its channels: frames per protocol, in protocol
/// order. The chips and `info` both count with this.
#[must_use]
pub fn other_counts(run: &Run, net: Net) -> Vec<(Proto, usize)> {
    let mut counts: BTreeMap<Proto, usize> = BTreeMap::new();
    for ch in run.channels.iter().filter(|c| c.net == net) {
        for f in &ch.frames {
            if let FrameKind::Other(p) = f.kind {
                *counts.entry(p).or_default() += 1;
            }
        }
    }
    counts.into_iter().collect()
}

/// [`other_counts`] of `net` as text: `ARP 6, TFTP 73`.
#[must_use]
pub fn other_list(run: &Run, net: Net) -> String {
    other_counts(run, net)
        .iter()
        .map(|(p, n)| format!("{} {n}", p.name()))
        .collect::<Vec<_>>()
        .join(", ")
}
