// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The matches of a query in a run.

use std::fmt;

use super::{Query, Time, Traffic};
use crate::frame::{Frame, FrameKind, Net, Proto};
use crate::model::{Channel, Run, Slot, VlRow, WarningKind, idx32};
use crate::pick::{write_unknown_net, write_unknown_vl};

/// A match: a frame, or an empty slot (`warn missing`, `warn copy_missing`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    /// Frame `frame` of channel `channel`, starting at `t_ns`.
    Frame {
        /// Index of the channel in [`Run::channels`].
        channel: usize,
        /// Index of the frame in its channel.
        frame: u32,
        /// Start of the frame (preamble), ns on the viewer's axis.
        t_ns: i64,
    },
    /// Slot `slot` of VL row `vl_row` of channel `channel`, at `t_ns`.
    Slot {
        /// Index of the channel in [`Run::channels`].
        channel: usize,
        /// Index of the VL row in the channel's `vls`.
        vl_row: u16,
        /// Index of the slot in its row.
        slot: u32,
        /// Time of the slot, ns on the viewer's axis.
        t_ns: i64,
    },
}

/// Why a query cannot be matched against a run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FindError {
    /// A VL of `vl` has no row in any channel of the run; `present` lists those that do.
    UnknownVl {
        /// The VL asked for.
        vl: u16,
        /// The VLs of the run, ascending.
        present: Vec<u16>,
    },
    /// No channel is on the network of `net`; `present` lists the networks of the channels.
    UnknownNet {
        /// The network asked for.
        net: Net,
        /// The networks of the run's channels, A first.
        present: Vec<Net>,
    },
}

impl fmt::Display for FindError {
    /// The wording of [`crate::pick::PickError`]: `VL 20 is not in the run; present: VL 17, VL 18`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownVl { vl, present } => write_unknown_vl(f, *vl, present),
            Self::UnknownNet { net, present } => write_unknown_net(f, *net, present),
        }
    }
}

impl std::error::Error for FindError {}

impl Target {
    /// Frame `frame` of channel `channel` of `run` as a target; `None` when the run has no such
    /// frame.
    #[must_use]
    pub fn frame(run: &Run, channel: usize, frame: u32) -> Option<Self> {
        let f = run.channels.get(channel)?.frames.get(frame as usize)?;
        Some(Self::Frame {
            channel,
            frame,
            t_ns: f.t_ns,
        })
    }

    /// Time of the target, ns on the viewer's axis: the frame's start or the slot's time.
    #[must_use]
    pub fn t_ns(&self) -> i64 {
        match *self {
            Self::Frame { t_ns, .. } | Self::Slot { t_ns, .. } => t_ns,
        }
    }

    /// Index of the target's channel in [`Run::channels`].
    #[must_use]
    pub fn channel(&self) -> usize {
        match *self {
            Self::Frame { channel, .. } | Self::Slot { channel, .. } => channel,
        }
    }

    /// The sort key: time, channel, a frame before a slot, then the frame or the slot.
    fn order(&self) -> (i64, usize, bool, u32, u32) {
        match *self {
            Self::Frame {
                channel,
                frame,
                t_ns,
            } => (t_ns, channel, false, frame, 0),
            Self::Slot {
                channel,
                vl_row,
                slot,
                t_ns,
            } => (t_ns, channel, true, u32::from(vl_row), slot),
        }
    }
}

/// The matches of `q` in `run`, sorted by time, channel, frame before slot, then index.
///
/// Without `warn`, every frame meeting the terms matches and no slot does. With `warn`, the
/// frames and empty slots its warnings name (any frame or slot warning for a bare `warn`) that
/// meet the other terms match, each once; `sn`, `len` and traffic words exclude slots.
///
/// # Errors
///
/// [`FindError::UnknownNet`] when no channel is on the query's network (checked first),
/// [`FindError::UnknownVl`] when one of its VLs has no row in any channel.
pub fn find(run: &Run, q: &Query) -> Result<Vec<Target>, FindError> {
    check(run, q)?;
    let mut out = Vec::new();
    match &q.warn {
        Some(keys) => warned(run, q, keys, &mut out),
        None => {
            for (c, ch) in run.channels.iter().enumerate() {
                for (i, f) in ch.frames.iter().enumerate() {
                    if frame_matches(q, ch, f) {
                        out.push(Target::Frame {
                            channel: c,
                            frame: idx32(i),
                            t_ns: f.t_ns,
                        });
                    }
                }
            }
        }
    }
    out.sort_by_key(Target::order);
    out.dedup();
    Ok(out)
}

/// Fails when the query names a network or a VL the run does not have.
fn check(run: &Run, q: &Query) -> Result<(), FindError> {
    if let Some(n) = q.net
        && !run.channels.iter().any(|c| c.net == n)
    {
        let mut present: Vec<Net> = run.channels.iter().map(|c| c.net).collect();
        present.sort_unstable();
        present.dedup();
        return Err(FindError::UnknownNet { net: n, present });
    }
    if let Some(vls) = &q.vl {
        let mut present: Vec<u16> = run
            .channels
            .iter()
            .flat_map(|c| c.vls.iter().map(|r| r.vl_id))
            .collect();
        present.sort_unstable();
        present.dedup();
        if let Some(&vl) = vls.iter().find(|v| present.binary_search(v).is_err()) {
            return Err(FindError::UnknownVl { vl, present });
        }
    }
    Ok(())
}

/// Pushes the frames and slots named by the warnings of `keys` (any frame or slot warning when
/// empty) that meet the other terms; duplicates are left for the caller to drop. A warning is
/// taken by its kind, whatever its payload ([`WarningKind::same_kind`]).
fn warned(run: &Run, q: &Query, keys: &[WarningKind], out: &mut Vec<Target>) {
    let wanted = |k: &WarningKind| {
        if keys.is_empty() {
            k.names_target()
        } else {
            keys.iter().any(|w| w.same_kind(*k))
        }
    };
    for w in run.warnings.iter().filter(|w| wanted(&w.kind)) {
        let Some((channel, ch)) = w.channel.and_then(|c| Some((c, run.channels.get(c)?))) else {
            continue;
        };
        if let Some((vl_row, slot)) = w.slot {
            let Some(row) = ch.vls.get(usize::from(vl_row)) else {
                continue;
            };
            if let Some(s) = row.slots.get(slot as usize)
                && slot_matches(q, ch, row, s)
            {
                out.push(Target::Slot {
                    channel,
                    vl_row,
                    slot,
                    t_ns: s.t_ns,
                });
            }
        } else if let Some(frame) = w.frame
            && let Some(f) = ch.frames.get(frame as usize)
            && frame_matches(q, ch, f)
        {
            out.push(Target::Frame {
                channel,
                frame,
                t_ns: f.t_ns,
            });
        }
    }
}

/// Whether frame `f` of channel `ch` meets every term but `warn`.
fn frame_matches(q: &Query, ch: &Channel, f: &Frame) -> bool {
    let vl_frame = f.kind == FrameKind::Data;
    q.net.is_none_or(|n| n == ch.net)
        && q.vl
            .as_ref()
            .is_none_or(|v| vl_frame && v.binary_search(&f.vl).is_ok())
        && q.sn
            .is_none_or(|(a, b)| vl_frame && (a..=b).contains(&f.sn))
        && q.t.is_none_or(|t| match t {
            Time::At(t) => match f.wire_ns {
                Some(w) => f.t_ns <= t && t < f.t_ns.saturating_add(w),
                None => f.t_ns == t,
            },
            Time::Range(a, b) => (a..=b).contains(&f.t_ns),
        })
        && q.len.is_none_or(|l| l.contains(u32::from(f.captured)))
        && (q.traffic.is_empty() || q.traffic.iter().any(|&w| traffic_matches(w, f)))
}

fn traffic_matches(word: Traffic, f: &Frame) -> bool {
    match word {
        Traffic::Arp => f.kind == FrameKind::Other(Proto::Arp),
        Traffic::Icmp => f.kind == FrameKind::Other(Proto::Icmp),
        Traffic::Tcp => f.kind == FrameKind::Other(Proto::Tcp),
        Traffic::Udp => f.kind == FrameKind::Other(Proto::Udp),
        Traffic::Tftp => f.kind == FrameKind::Other(Proto::Tftp),
        Traffic::Other => matches!(f.kind, FrameKind::Other(_)),
        Traffic::Unparsed => matches!(f.kind, FrameKind::Unparsed(_)),
        Traffic::VlFrames => f.kind == FrameKind::Data,
        Traffic::Host => f.from_host,
    }
}

/// Whether slot `s` of VL row `row` of channel `ch` meets every term but `warn`.
fn slot_matches(q: &Query, ch: &Channel, row: &VlRow, s: &Slot) -> bool {
    q.sn.is_none()
        && q.len.is_none()
        && q.traffic.is_empty()
        && q.net.is_none_or(|n| n == ch.net)
        && q.vl
            .as_ref()
            .is_none_or(|v| v.binary_search(&row.vl_id).is_ok())
        && q.t.is_none_or(|t| match t {
            Time::At(t) => s.t_ns == t,
            Time::Range(a, b) => (a..=b).contains(&s.t_ns),
        })
}

/// The index of the first of `targets` (sorted by time, as [`find`] gives them) at or after
/// `t_ns`; `None` when all are earlier.
#[must_use]
pub fn first_from(targets: &[Target], t_ns: i64) -> Option<usize> {
    let i = targets.partition_point(|t| t.t_ns() < t_ns);
    (i < targets.len()).then_some(i)
}

/// The index of the first of `targets` at or after `t_ns` as [`first_from`], wrapping round to
/// the first when all are earlier; `None` when there is none.
#[must_use]
pub fn first_from_wrapping(targets: &[Target], t_ns: i64) -> Option<usize> {
    first_from(targets, t_ns).or_else(|| (!targets.is_empty()).then_some(0))
}

/// The index after `cur` among `len` targets, or before it when `back`, wrapping round at both
/// ends; with no current one, the first (the last when `back`). `None` when `len` is 0.
///
/// A `cur` at or past `len` (a stale index into a shorter list) counts as no current one, so the
/// result is always below `len`.
#[must_use]
pub fn next(len: usize, cur: Option<usize>, back: bool) -> Option<usize> {
    if len == 0 {
        return None;
    }
    Some(match (cur, back) {
        (Some(c), false) if c + 1 < len => c + 1,
        (Some(c), true) if c > 0 && c <= len => c - 1,
        (_, false) => 0,
        (_, true) => len - 1,
    })
}
