// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The SN rules of the trace: an `sn_rejected` or `sn_restart` must be true of its frame and the
//! frame before it of its network and VL on its channel (ARINC 664 P7-1, 3.2.6.1 and 3.2.6.2.1,
//! written here apart from scope's own check), and a fault must have touched that frame or
//! removed one between the two.

use super::*;
use scope_core::frame::{SRC_NET_A, SRC_NET_AT, SRC_NET_B};
use scope_core::model::FrameKind;

/// Whether a warning of `kind` is about the SN of its frame.
pub(super) fn is_sn(kind: WarningKind) -> bool {
    matches!(
        kind,
        WarningKind::SnRejected { .. } | WarningKind::SnRestart
    )
}

/// The SN that follows `s`: one more, 255 wrapping to 1.
fn next(s: u8) -> u8 {
    if s == 255 { 1 } else { s + 1 }
}

/// The network a planned frame names in its source MAC, else `port`'s.
fn net_of(p: &Planned, port: Net) -> Net {
    match p.bytes[SRC_NET_AT] {
        SRC_NET_A => Net::A,
        SRC_NET_B => Net::B,
        _ => port,
    }
}

/// The planned frame that integrity checking takes as frame `i`'s predecessor on channel `c`:
/// the last one before it of its network and VL that scope parsed as VL traffic and the host did
/// not send (each network on its own, 3.2.6.2.1, also on a port that carries both); `None` for
/// the first frame of its network and VL on the channel.
pub(super) fn predecessor<'a>(
    run: &Run,
    planned: &[Vec<&'a Planned>],
    c: usize,
    i: u32,
) -> Option<&'a Planned> {
    let list = planned.get(c)?;
    let port = run.channels[c].net;
    let own = list.get(i as usize)?;
    let key = (net_of(own, port), vl_of(own));
    let frames = &run.channels[c].frames;
    (0..i as usize).rev().find_map(|j| {
        let f = &frames[j];
        let same = (net_of(list[j], port), vl_of(list[j])) == key;
        let counted = f.kind == FrameKind::Data && !f.from_host && same;
        counted.then_some(list[j])
    })
}

/// Whether SN `sn` is one or two after `psn`, across the wrap.
fn in_window(psn: u8, sn: u8) -> bool {
    sn == next(psn) || sn == next(next(psn))
}

/// Whether SN warning `w` on planned frame `p` is true of it and its predecessor `prev`: an
/// `sn_rejected` names `prev`'s SN as its PSN and `p`'s SN is neither 0 nor one or two after it;
/// an `sn_restart` is on SN 0. Neither is true of a VL's first frame.
pub(super) fn holds(w: &Warning, p: &Planned, prev: Option<&Planned>) -> bool {
    let Some(prev) = prev else {
        return false;
    };
    let sn = p.sn();
    match w.kind {
        WarningKind::SnRejected { psn } => psn == prev.sn() && sn != 0 && !in_window(psn, sn),
        WarningKind::SnRestart => sn == 0,
        _ => false,
    }
}

/// Whether planned frame `p`, after its predecessor `prev`, should have an SN warning of its own:
/// it has a predecessor, and its SN is 0 or outside the window after it.
pub(super) fn warned(p: &Planned, prev: Option<&Planned>) -> bool {
    prev.is_some_and(|prev| p.sn() == 0 || !in_window(prev.sn(), p.sn()))
}

/// Whether a frame of `touched` explains an SN warning on planned frame `p` after `prev`: the
/// fault set `p` itself (a frame only renumbered does not count), or removed a frame of its
/// network and VL planned between the two.
pub(super) fn explained(p: &Planned, prev: Option<&Planned>, touched: &[Touched]) -> bool {
    let Some(prev) = prev else {
        return false;
    };
    touched.iter().any(|t| {
        let own = t.change != Change::Renumbered && t.net == p.net && t.vl == p.vl;
        let itself = own && t.t_ns == p.t_ns && t.change != Change::Removed;
        let between = (prev.t_ns + 1..p.t_ns).contains(&t.t_ns);
        itself || (own && t.change == Change::Removed && between)
    })
}
