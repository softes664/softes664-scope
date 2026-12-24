// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! Markers M1 and M2: where a key or a drag puts them (on a frame's start or FCS end, or
//! snapped to a slot), how the arrows step them over frame edges, and the texts of the marker
//! bar.

use scope_core::model::{Channel, Run, Slot};
use scope_core::text;
use scope_core::view::ViewWindow;
use scope_core::wire;

use super::axis;
use super::timeline::{MIN_BOX_PX, RowIndex, RowKind, TimelineIndex, box_geom};

/// A marker snaps to a frame box or slot this close, px.
pub const SNAP_PX: f32 = 6.0;

/// Shown for a marker that is not set, and for the difference without both.
pub const UNSET: &str = "—";

/// One of the two markers.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Which {
    #[default]
    M1,
    M2,
}

/// The two markers, times on the run's axis, ns, each with its own row (the row the arrows
/// step it in; `None` for a marker from the command line before its first step) and the
/// active one (set, dragged or switched to last).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Markers {
    /// Time of M1, ns; `None` while it is not set.
    pub m1: Option<i64>,
    /// Time of M2, ns; `None` while it is not set.
    pub m2: Option<i64>,
    /// The row M1's arrows step in.
    pub m1_row: Option<RowKind>,
    /// The row M2's arrows step in.
    pub m2_row: Option<RowKind>,
    /// The marker the arrows move and a drag prefers.
    pub active: Which,
}

impl Markers {
    /// Puts `which` at `t_ns` with `row` as its row, and makes it the active marker.
    pub fn set(&mut self, which: Which, t_ns: i64, row: Option<RowKind>) {
        self.set_placed(
            which,
            Placed {
                t_ns,
                frame_row: None,
            },
            row,
        );
    }

    /// Puts `which` where [`place`] put it, placed in `row`, and makes it the active marker.
    /// Its row becomes the VL row of the frame it landed on, else `row`; the other marker's
    /// row stays.
    pub fn set_placed(&mut self, which: Which, p: Placed, row: Option<RowKind>) {
        let v = (Some(p.t_ns), p.frame_row.or(row));
        match which {
            Which::M1 => (self.m1, self.m1_row) = v,
            Which::M2 => (self.m2, self.m2_row) = v,
        }
        self.active = which;
    }

    /// Moves the active marker alone to the previous or next frame edge of its own row and
    /// gives its new time; `None` when it is not set or has no edge that way. A marker with no
    /// row first takes `selected` (the VL row of the selected frame) and keeps it; with neither
    /// it steps over all channels.
    pub fn step_active(
        &mut self,
        run: &Run,
        index: &TimelineIndex,
        selected: Option<RowKind>,
        forward: bool,
    ) -> Option<i64> {
        let which = self.active;
        let (t, row) = self.get(which);
        let t = t?;
        let row = row.or(selected);
        self.set(which, t, row);
        let e = step(run, index, row, t, forward)?;
        self.set(which, e, row);
        Some(e)
    }

    /// The time of `which` and its row.
    #[must_use]
    pub fn get(&self, which: Which) -> (Option<i64>, Option<RowKind>) {
        match which {
            Which::M1 => (self.m1, self.m1_row),
            Which::M2 => (self.m2, self.m2_row),
        }
    }

    /// Makes the other marker the active one.
    pub fn toggle_active(&mut self) {
        self.active = other(self.active);
    }

    /// Removes both markers; M1 becomes active.
    pub fn clear(&mut self) {
        *self = Self::default();
    }

    /// Neither marker is set.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.m1.is_none() && self.m2.is_none()
    }

    /// M2 − M1: positive when M2 is right of M1; i128, so markers at the ends of the i64 range
    /// give the true difference.
    #[must_use]
    pub fn diff(&self) -> Option<i128> {
        Some(i128::from(self.m2?) - i128::from(self.m1?))
    }
}

/// The marker a drag that starts `x_px` from the timeline's left edge grabs: a marker in the
/// view whose line is at most `reach_px` away, the nearer one, the active one of two equally
/// near. `None` when no marker is that close.
#[must_use]
pub fn grab(
    m: &Markers,
    view: ViewWindow,
    width_px: f32,
    x_px: f32,
    reach_px: f32,
) -> Option<Which> {
    let end = view.v0_ns.saturating_add(view.span_ns);
    [m.active, other(m.active)]
        .into_iter()
        .filter_map(|w| {
            let t = m.get(w).0.filter(|t| (view.v0_ns..=end).contains(t))?;
            let d = (view.x_of(t, width_px) - x_px).abs();
            (d <= reach_px).then_some((d, w))
        })
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, w)| w)
}

/// The marker that is not `w`.
fn other(w: Which) -> Which {
    match w {
        Which::M1 => Which::M2,
        Which::M2 => Which::M1,
    }
}

/// [`SNAP_PX`] as time at a view of `span_ns` over `width_px`, ns.
#[must_use]
pub fn snap_tolerance_ns(span_ns: i64, width_px: f32) -> i64 {
    if width_px <= 0.0 {
        return 0;
    }
    (f64::from(SNAP_PX) * span_ns as f64 / f64::from(width_px)).round() as i64
}

/// Edges of a frame box: its start, the end of the FCS and the end of the IFG (the wire time
/// split in proportion to the bytes, as the box is drawn); all three the start when the wire
/// time is unknown.
#[must_use]
pub fn frame_edges(t_ns: i64, wire_ns: Option<i64>, captured: u16) -> [i64; 3] {
    let Some(wire) = wire_ns.filter(|&w| w > 0) else {
        return [t_ns; 3];
    };
    let all = wire::wire_bytes(captured);
    let to_fcs = all - wire::IFG_BYTES;
    let fcs_end = (i128::from(wire) * i128::from(to_fcs) + i128::from(all) / 2) / i128::from(all);
    [t_ns, t_ns + fcs_end as i64, t_ns + wire]
}

/// Where [`place`] puts a marker: the time and, when it is on a frame, that frame's VL row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Placed {
    pub t_ns: i64,
    pub frame_row: Option<RowKind>,
}

/// The VL row of frame `frame` of channel `c`; `None` for a frame in no VL row.
#[must_use]
pub fn vl_row_of(index: &TimelineIndex, c: usize, frame: u32) -> Option<RowKind> {
    let v = index
        .channels
        .get(c)?
        .vls
        .iter()
        .position(|r| r.frames.binary_search(&frame).is_ok())?;
    Some(RowKind::Vl(c, v))
}

/// The frames of one drawn row and the slots it draws.
struct Drawn<'a> {
    c: usize,
    ch: &'a Channel,
    frames: &'a RowIndex,
    slots: &'a [Slot],
}

/// The channel and frame index of a row; `None` for a row the run does not have.
fn frame_row<'a>(
    run: &'a Run,
    index: &'a TimelineIndex,
    row: RowKind,
) -> Option<(&'a Channel, &'a RowIndex)> {
    match row {
        RowKind::Channel(c) => Some((run.channels.get(c)?, &index.channels.get(c)?.all)),
        RowKind::Vl(c, v) => Some((run.channels.get(c)?, index.channels.get(c)?.vls.get(v)?)),
    }
}

/// The rows `place` looks at: `row` alone, or with `None` every channel row and the VL rows of
/// the open channels (the rows on screen). Slots are drawn in VL rows only.
fn drawn_rows<'a>(
    run: &'a Run,
    index: &'a TimelineIndex,
    row: Option<RowKind>,
    open: &[bool],
) -> Vec<Drawn<'a>> {
    let vl_row = |c: usize, v: usize| {
        let (ch, frames) = frame_row(run, index, RowKind::Vl(c, v))?;
        Some(Drawn {
            c,
            ch,
            frames,
            slots: &ch.vls[v].slots,
        })
    };
    let channel_row = |c: usize| {
        let (ch, frames) = frame_row(run, index, RowKind::Channel(c))?;
        Some(Drawn {
            c,
            ch,
            frames,
            slots: &[],
        })
    };
    match row {
        Some(RowKind::Channel(c)) => channel_row(c).into_iter().collect(),
        Some(RowKind::Vl(c, v)) => vl_row(c, v).into_iter().collect(),
        None => {
            let mut out = Vec::new();
            for (c, ch) in run.channels.iter().enumerate() {
                out.extend(channel_row(c));
                if open.get(c).copied().unwrap_or(false) {
                    out.extend((0..ch.vls.len()).filter_map(|v| vl_row(c, v)));
                }
            }
            out
        }
    }
}

/// The frame of `r` whose drawn box is nearest to `x_px`, within [`SNAP_PX`]: its distance in
/// px (0 over the box; of equal ones the later frame, drawn on top) and where a marker goes on
/// it: the start left of the box's middle, else the end of the FCS (the start when the wire
/// time is unknown), and the frame's index.
fn nearest_box(r: &Drawn, view: ViewWindow, width_px: f32, x_px: f32) -> Option<(f32, i64, u32)> {
    let px_per_ns = width_px / view.span_ns as f32;
    let reach = r
        .frames
        .max_wire
        .max(view.t_of(MIN_BOX_PX, width_px) - view.v0_ns)
        .saturating_add(1);
    let lo_t = view.t_of(x_px - SNAP_PX, width_px).saturating_sub(reach);
    let hi_t = view.t_of(x_px + SNAP_PX, width_px).saturating_add(1);
    let lo = r.frames.starts.partition_point(|&s| s < lo_t);
    let hi = r.frames.starts.partition_point(|&s| s <= hi_t);
    let mut best: Option<(f32, i64, u32)> = None;
    for &i in &r.frames.frames[lo..hi] {
        let f = &r.ch.frames[i as usize];
        let g = box_geom(
            view.x_of(f.t_ns, width_px),
            px_per_ns,
            f.wire_ns,
            f.captured,
        );
        let (x0, x1) = (g.pre.0, g.end());
        let gap = (x0 - x_px).max(x_px - x1).max(0.0);
        if gap > SNAP_PX || best.is_some_and(|(b, _, _)| gap > b) {
            continue;
        }
        let [start, fcs_end, _] = frame_edges(f.t_ns, f.wire_ns, f.captured);
        let edge = if x_px < f32::midpoint(x0, x1) {
            start
        } else {
            fcs_end
        };
        best = Some((gap, edge, i));
    }
    best
}

/// The drawn slot of `slots` nearest to `t_ns` within `tol_ns`; of two equally near, the first.
fn nearest_slot(slots: &[Slot], t_ns: i64, tol_ns: i64) -> Option<i64> {
    let lo = slots.partition_point(|s| s.t_ns < t_ns.saturating_sub(tol_ns));
    let hi = slots.partition_point(|s| s.t_ns <= t_ns.saturating_add(tol_ns));
    slots[lo..hi]
        .iter()
        .filter(|s| !s.outside)
        .map(|s| s.t_ns)
        .min_by_key(|s| s.abs_diff(t_ns))
}

/// Where key 1/2 or a drag with the pointer at `pointer_ns` puts a marker, in `row` (`None`:
/// every row on screen, `open` telling which channels show their VL rows). Over a frame box,
/// or within [`SNAP_PX`] of one, the frame's start (pointer left of the box's middle) or the
/// end of its FCS; a drawn slot of the row strictly nearer than any box; else `pointer_ns`.
/// Also gives the VL row of the frame the marker goes on (`None` on a slot or the raw pointer
/// time), for [`Markers::set_placed`].
#[must_use]
pub fn place(
    run: &Run,
    index: &TimelineIndex,
    row: Option<RowKind>,
    open: &[bool],
    view: ViewWindow,
    width_px: f32,
    pointer_ns: i64,
) -> Placed {
    let raw = Placed {
        t_ns: pointer_ns,
        frame_row: None,
    };
    if width_px.is_nan() || width_px <= 0.0 || view.span_ns <= 0 {
        return raw;
    }
    let x = view.x_of(pointer_ns, width_px);
    let tol = snap_tolerance_ns(view.span_ns, width_px);
    let mut best: Option<(f32, Placed)> = None;
    for r in drawn_rows(run, index, row, open) {
        let near_box = nearest_box(&r, view, width_px, x).map(|(d, t_ns, f)| {
            let frame_row = vl_row_of(index, r.c, f);
            (d, Placed { t_ns, frame_row })
        });
        let near_slot = nearest_slot(r.slots, pointer_ns, tol).map(|t_ns| {
            let d = (view.x_of(t_ns, width_px) - x).abs();
            (
                d,
                Placed {
                    t_ns,
                    frame_row: None,
                },
            )
        });
        for (d, p) in near_box.into_iter().chain(near_slot) {
            if best.is_none_or(|(b, _)| d < b) {
                best = Some((d, p));
            }
        }
    }
    best.map_or(raw, |(_, p)| p)
}

/// The edge of `row` next to `t_ns`: forward the first start or FCS end after it, else the last
/// one before it. Only frames that can hold such an edge are looked at (binary search).
fn step_row(ch: &Channel, row: &RowIndex, t_ns: i64, forward: bool) -> Option<i64> {
    let edges = |k: usize| {
        let f = &ch.frames[row.frames[k] as usize];
        frame_edges(f.t_ns, f.wire_ns, f.captured)
            .into_iter()
            .take(2)
    };
    if forward {
        let next = row.starts.partition_point(|&s| s <= t_ns);
        let lo = row
            .starts
            .partition_point(|&s| s < t_ns.saturating_sub(row.max_wire));
        let hi = (next + 1).min(row.starts.len());
        (lo..hi).flat_map(edges).filter(|&e| e > t_ns).min()
    } else {
        let before = row.starts.partition_point(|&s| s < t_ns);
        let last = row.starts[before.checked_sub(1)?];
        let lo = row
            .starts
            .partition_point(|&s| s < last.saturating_sub(row.max_wire));
        (lo..before).flat_map(edges).filter(|&e| e < t_ns).max()
    }
}

/// The previous (`forward` false) or next frame edge (frame start or FCS end) from `t_ns`, in
/// `row` or, with `None`, over all channels; `None` past the last edge.
#[must_use]
pub fn step(
    run: &Run,
    index: &TimelineIndex,
    row: Option<RowKind>,
    t_ns: i64,
    forward: bool,
) -> Option<i64> {
    let rows: Vec<RowKind> = match row {
        Some(r) => vec![r],
        None => (0..run.channels.len()).map(RowKind::Channel).collect(),
    };
    let found = rows
        .into_iter()
        .filter_map(|r| frame_row(run, index, r))
        .filter_map(|(ch, ri)| step_row(ch, ri, t_ns, forward));
    if forward { found.min() } else { found.max() }
}

/// The edge of a frame a marker is on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Edge {
    /// The frame's start.
    Start,
    /// The end of the frame's FCS.
    End,
}

/// The edge of a frame of `row` that `t_ns` is exactly on, of the edges the arrows step to: a
/// frame start, else the end of a frame's FCS; `None` on neither, or for a row the run does not
/// have.
#[must_use]
pub fn edge_at(run: &Run, index: &TimelineIndex, row: RowKind, t_ns: i64) -> Option<Edge> {
    let (ch, ri) = frame_row(run, index, row)?;
    if ri.starts.binary_search(&t_ns).is_ok() {
        return Some(Edge::Start);
    }
    let lo = ri
        .starts
        .partition_point(|&s| s < t_ns.saturating_sub(ri.max_wire));
    let hi = ri.starts.partition_point(|&s| s <= t_ns);
    ri.frames[lo..hi]
        .iter()
        .map(|&i| &ch.frames[i as usize])
        .any(|f| frame_edges(f.t_ns, f.wire_ns, f.captured)[1] == t_ns)
        .then_some(Edge::End)
}

/// A marker's place on the axis: `12.402 000 ms`, or [`UNSET`].
#[must_use]
pub fn fmt_marker(t_ns: Option<i64>) -> String {
    t_ns.map_or_else(|| UNSET.to_owned(), axis::fmt_ms_grouped)
}

/// A signed difference, exact to the ns: `640 ns`, `−12.345 us`, `4.000 120 ms`, `0 ns`. Only
/// a negative value carries a sign.
#[must_use]
pub fn fmt_diff(d_ns: i64) -> String {
    fmt_diff_wide(i128::from(d_ns))
}

/// [`fmt_diff`] of an i128, for the difference of two markers anywhere on the i64 axis.
#[must_use]
pub fn fmt_diff_wide(d_ns: i128) -> String {
    let sign = text::sign(d_ns < 0);
    let a = d_ns.unsigned_abs();
    if a < 1_000 {
        format!("{sign}{a} ns")
    } else if a < 1_000_000 {
        format!("{sign}{}.{:03} us", a / 1_000, a % 1_000)
    } else {
        let frac = a % 1_000_000;
        format!(
            "{sign}{}.{:03} {:03} ms",
            a / 1_000_000,
            frac / 1_000,
            frac % 1_000
        )
    }
}

/// The difference text of the marker bar.
#[must_use]
pub fn fmt_markers_diff(m: &Markers) -> String {
    m.diff().map_or_else(|| UNSET.to_owned(), fmt_diff_wide)
}

#[cfg(test)]
mod tests;
