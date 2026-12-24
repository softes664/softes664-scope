// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! Sequence number checks of each channel, as the receiving End System's integrity checking
//! makes them (ARINC 664 P7-1, 3.2.6.1 and 3.2.6.2.1): [`WarningKind::SnRejected`] and
//! [`WarningKind::SnRestart`].

use std::collections::HashMap;

use super::{Channel, FrameKind, Net, Warning, WarningKind, idx32};

/// The SN after `s`: one more, 255 wrapping to 1 (0 is sent only after a restart).
pub(super) fn sn_next(s: u8) -> u8 {
    if s == 255 { 1 } else { s + 1 }
}

/// Whether integrity checking accepts SN `rsn` after `psn` by the window: one or two after it,
/// across the wrap. SN 0, which it also accepts, is not in the window.
pub(super) fn in_window(psn: u8, rsn: u8) -> bool {
    let one = sn_next(psn);
    rsn == one || rsn == sn_next(one)
}

/// The SN warnings of `channels`, each channel on its own: the VL data frames not sent by the
/// host, in time order, each against the previous one of its network and VL on the channel (its
/// PSN, taken whether that frame was accepted or not, as 3.2.6.2.1 counts it). A frame's network
/// is the one its source MAC names, else the channel's, so a port that carries both networks
/// checks each on its own. A VL's first frame of a network on a channel is never warned.
pub(super) fn warnings(channels: &[Channel]) -> Vec<Warning> {
    let mut out = Vec::new();
    for (c, ch) in channels.iter().enumerate() {
        let mut psn: HashMap<(Net, u16), u8> = HashMap::new();
        let checked = ch
            .frames
            .iter()
            .enumerate()
            .filter(|(_, f)| f.kind == FrameKind::Data && !f.from_host);
        for (i, f) in checked {
            // insert returns the PSN
            let kind = psn
                .insert((f.net.unwrap_or(ch.net), f.vl), f.sn)
                .and_then(|p| {
                    if f.sn == 0 {
                        Some(WarningKind::SnRestart)
                    } else {
                        (!in_window(p, f.sn)).then_some(WarningKind::SnRejected { psn: p })
                    }
                });
            if let Some(kind) = kind {
                out.push(Warning::at(kind, ch.net, c, f.t_ns, Some(idx32(i))));
            }
        }
    }
    out
}
