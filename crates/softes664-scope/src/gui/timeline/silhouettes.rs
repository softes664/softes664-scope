// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The entries of the schedule without a frame, as a result tells them: which of them a view shows, and
//! where. No painting.

use std::collections::BTreeMap;

use scope_core::layer::Due;
use scope_core::view::ViewWindow;
use scope_core::wire::{self, FCS_BYTES};

use super::{MIN_BOX_PX, box_geom};

/// The entries of a VL without a frame.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Empty {
    /// Times of those that are a fault, ns, in their order.
    missed: Vec<i64>,
    /// Times of the others.
    not_recorded: Vec<i64>,
    /// Captured bytes and time on the wire of the longest frame of the VL.
    captured: u16,
    wire_ns: Option<i64>,
}

impl Empty {
    /// Those of `dues`, the entries of a VL of this `lmax` at `speed_mbps`.
    pub(super) fn new(dues: &[Due], lmax: u16, speed_mbps: u32) -> Self {
        let times = |fault| {
            let empty = dues.iter().filter(|d| d.frame.is_none());
            empty.filter(|d| d.fault == fault).map(|d| d.t_ns).collect()
        };
        // Lmax counts the FCS, which no capture holds
        let captured = lmax.saturating_sub(u16::try_from(FCS_BYTES).unwrap_or(0));
        Self {
            missed: times(true),
            not_recorded: times(false),
            captured,
            wire_ns: wire::wire_ns(captured, Some(speed_mbps)),
        }
    }

    /// The end of the last one, ns; `None` without one.
    pub(super) fn end(&self) -> Option<i64> {
        let last = self.missed.last().max(self.not_recorded.last())?;
        Some(last.saturating_add(self.wire_ns.unwrap_or(0)))
    }

    /// Those with the fault `missed` that `view` shows, the first of each pixel column, by that column.
    fn seen(
        &self,
        missed: bool,
        view: ViewWindow,
        width_px: f32,
    ) -> impl Iterator<Item = (i64, Silhouette)> {
        let times = if missed {
            &self.missed
        } else {
            &self.not_recorded
        };
        let narrow = view.t_of(MIN_BOX_PX, width_px).saturating_sub(view.v0_ns);
        let reach = self.wire_ns.unwrap_or(0).max(narrow);
        let from = times.partition_point(|&t| t <= view.v0_ns.saturating_sub(reach));
        let to = times.partition_point(|&t| t < view.v0_ns.saturating_add(view.span_ns));
        let px_per_ns = width_px / view.span_ns as f32;
        let x = move |t: &i64| view.x_of(*t, width_px);
        firsts(&times[from..to.max(from)], x).map(move |t| {
            let g = box_geom(x(t), px_per_ns, self.wire_ns, self.captured);
            let silhouette = Silhouette {
                x: (g.pre.0, g.fcs.1),
                missed,
            };
            (x(t).floor() as i64, silhouette)
        })
    }
}

/// The place of an entry without a frame in a view.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Silhouette {
    /// Left and right edge, px from the timeline's left edge: those of the longest frame of the VL
    /// without its IFG, at least [`MIN_BOX_PX`] apart.
    pub x: (f32, f32),
    /// It is a fault.
    pub missed: bool,
}

/// The silhouettes of `rows`, one or all of a channel, in a `view` drawn `width_px` wide: at most one per
/// pixel column, a missed one before the others. From left to right.
#[must_use]
pub fn silhouettes(rows: &[Empty], view: ViewWindow, width_px: f32) -> Vec<Silhouette> {
    if width_px.is_nan() || width_px <= 0.0 || view.span_ns <= 0 {
        return Vec::new();
    }
    let mut columns = BTreeMap::new();
    for missed in [true, false] {
        for (column, s) in rows.iter().flat_map(|r| r.seen(missed, view, width_px)) {
            columns.entry(column).or_insert(s);
        }
    }
    columns.into_values().collect()
}

/// The first of `sorted` in each pixel column, by their places `x` on the screen. The others are not
/// looked at: there can be millions.
pub(super) fn firsts<T>(sorted: &[T], x: impl Fn(&T) -> f32) -> impl Iterator<Item = &T> {
    let mut rest = sorted;
    std::iter::from_fn(move || {
        let (first, after) = rest.split_first()?;
        let end = x(first).floor() + 1.0;
        rest = &after[after.partition_point(|t| x(t) < end)..];
        Some(first)
    })
}
