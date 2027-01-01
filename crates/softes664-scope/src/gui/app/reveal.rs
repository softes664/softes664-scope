// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! Bringing a frame or a slot into view: the time window, its row opened and scrolled to, and
//! the animation of the window's move.

use scope_core::model::Run;
use scope_core::query::Target;
use scope_core::view::{self, ViewWindow};

use super::App;
use crate::gui::markers;
use crate::gui::timeline::{self as tl, RowKind, RowLayout, TimelineIndex};

/// Length of the animated move, s.
const TWEEN_S: f64 = 0.2;

/// How [`App::reveal`] moves the view.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Reveal {
    /// A click in Frame details: moves only when the target is not fully visible, keeps the
    /// zoom, animated.
    Follow,
    /// The search and the list of the faults: always centres the target, keeps the zoom, animated.
    Centre,
    /// The start from the command line: the 1 ms window around the target, at once.
    Start,
}

/// An animated move of the view's left edge, from `from_v0` to `to_v0`, begun at `start` (s,
/// egui's input time).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Tween {
    pub(super) from_v0: i64,
    pub(super) to_v0: i64,
    pub(super) start: f64,
}

impl Tween {
    /// The left edge at time `now` (s) and whether the move is over: smoothstep over
    /// [`TWEEN_S`], in i64 so that a long run keeps ns resolution.
    pub(super) fn at(&self, now: f64) -> (i64, bool) {
        // a microsecond of slack: 10.2 − 10.0 is a little under 0.2 in f64
        let elapsed = now - self.start;
        if elapsed >= TWEEN_S - 1e-6 {
            return (self.to_v0, true);
        }
        let x = (elapsed / TWEEN_S).clamp(0.0, 1.0);
        let s = x * x * (3.0 - 2.0 * x);
        let d = (i128::from(self.to_v0) - i128::from(self.from_v0)) as f64 * s;
        let v0 = i128::from(self.from_v0) + d.round() as i128;
        (i64::try_from(v0).unwrap_or(self.to_v0), false)
    }
}

/// The row a target is shown in: a frame's VL row when it is a VL frame, else its channel row;
/// a slot's VL row (only there its triangle is painted).
pub(super) fn target_row(index: &TimelineIndex, target: &Target) -> RowKind {
    match *target {
        Target::Frame { channel, frame, .. } => {
            markers::vl_row_of(index, channel, frame).unwrap_or(RowKind::Channel(channel))
        }
        Target::Slot {
            channel, vl_row, ..
        } => RowKind::Vl(channel, usize::from(vl_row)),
    }
}

/// Time extent of a target, ns: a frame's start to the end of its wire time (1 ns when it is
/// unknown); a slot's time.
pub(super) fn extent(run: &Run, target: &Target) -> (i64, i64) {
    match *target {
        Target::Frame { channel, frame, .. } => {
            let f = &run.channels[channel].frames[frame as usize];
            (f.t_ns, f.t_ns + f.wire_ns.unwrap_or(0).max(1))
        }
        Target::Slot { t_ns, .. } => (t_ns, t_ns),
    }
}

/// The window that shows `(t0, t1)` for `mode`: `Follow` keeps `view` when the extent is inside
/// it and centres it otherwise, `Centre` always centres it (both keep the span), `Start` is the
/// 1 ms window around `t0`. Kept within `bounds`.
pub(super) fn goal_view(
    view: ViewWindow,
    (t0, t1): (i64, i64),
    mode: Reveal,
    bounds: (i64, i64),
) -> ViewWindow {
    let inside = t0 >= view.v0_ns && t1 <= view.v0_ns.saturating_add(view.span_ns);
    match mode {
        Reveal::Start => tl::jump_window(t0, bounds),
        Reveal::Follow if inside => view,
        Reveal::Follow | Reveal::Centre => ViewWindow {
            v0_ns: (t0 + (t1 - t0) / 2).saturating_sub(view.span_ns / 2),
            span_ns: view.span_ns,
        }
        .clamped(bounds),
    }
}

/// The window that zooms on `(t0, t1)`: three times its length (at least the smallest span),
/// centred on it, within `bounds`.
pub(super) fn zoom_view((t0, t1): (i64, i64), bounds: (i64, i64)) -> ViewWindow {
    let span = (t1 - t0).saturating_mul(3).max(view::MIN_SPAN_NS);
    ViewWindow {
        v0_ns: (t0 + (t1 - t0) / 2).saturating_sub(span / 2),
        span_ns: span,
    }
    .clamped(bounds)
}

/// The scroll that shows `row` in a `view_h` px viewport over `content` px of rows: centred
/// when `centre`, else moved just enough (unchanged when the row is already in view).
pub(super) fn scroll_to_row(
    row: &RowLayout,
    scroll_y: f32,
    view_h: f32,
    content: f32,
    centre: bool,
) -> f32 {
    let bottom = row.top + row.height;
    let y = if centre {
        row.top + row.height / 2.0 - view_h / 2.0
    } else if row.top < scroll_y {
        row.top
    } else if bottom > scroll_y + view_h {
        bottom - view_h
    } else {
        scroll_y
    };
    y.clamp(0.0, (content - view_h).max(0.0))
}

impl App {
    /// Brings `target` into view as `mode` says: opens its channel, moves the time window and
    /// scrolls its row into view. Before the timeline's height is known (the first pass) the
    /// reveal waits in `pending_reveal` for [`Self::timeline`].
    pub(super) fn reveal(&mut self, target: Target, mode: Reveal) {
        if let Some(o) = self.open.get_mut(target.channel()) {
            *o = true;
        }
        match self.rows_h {
            Some(h) => self.apply_reveal(target, mode, h),
            None => self.pending_reveal = Some((target, mode)),
        }
    }

    /// Opens the channel of the VL row `row` of `channel` and centres the row; the time window stays.
    pub(super) fn show_vl(&mut self, channel: usize, row: usize) {
        if let Some(o) = self.open.get_mut(channel) {
            *o = true;
        }
        self.reveal_row = Some((RowKind::Vl(channel, row), true));
    }

    /// Zooms so that frame `f` of `channel` takes about a third of the timeline and centres
    /// it, at once, with its row in view.
    pub(super) fn zoom_on(&mut self, (channel, f): (usize, u32)) {
        let Some(doc) = &self.doc else { return };
        let Some(target) = Target::frame(&doc.run, channel, f) else {
            return;
        };
        self.set_view(zoom_view(extent(&doc.run, &target), doc.index.bounds));
        self.reveal(target, Reveal::Follow);
    }

    /// The reveal of [`Self::reveal`] in rows `view_h` px high.
    pub(super) fn apply_reveal(&mut self, target: Target, mode: Reveal, view_h: f32) {
        let Some(doc) = &self.doc else { return };
        let kind = target_row(&doc.index, &target);
        let goal = goal_view(self.view, extent(&doc.run, &target), mode, doc.index.bounds);
        if mode == Reveal::Start {
            self.set_view(goal);
        } else {
            self.tween_to(goal);
        }
        let centre = mode != Reveal::Follow;
        self.scroll_row(kind, centre, view_h);
        self.reveal_row = Some((kind, centre));
    }

    /// Scrolls the row of `kind` into rows `view_h` px high as [`scroll_to_row`] does.
    fn scroll_row(&mut self, kind: RowKind, centre: bool, view_h: f32) {
        let rows = self.row_layout();
        let content = tl::content_height(&rows);
        if let Some(row) = rows.iter().find(|r| r.kind == kind) {
            self.scroll_y = scroll_to_row(row, self.scroll_y, view_h, content, centre);
        }
    }

    /// Pans the time window, animated and with its zoom kept, so that time `t_ns` is in view
    /// (the rule of [`Reveal::Follow`]); nothing when it is already visible. Rows do not scroll.
    pub(super) fn pan_to_time(&mut self, t_ns: i64) {
        let Some(doc) = &self.doc else { return };
        let goal = goal_view(self.view, (t_ns, t_ns), Reveal::Follow, doc.index.bounds);
        self.tween_to(goal);
    }

    /// Starts the animated move to `goal`, taking its span at once; when the view is there
    /// already, stops a move toward an earlier goal.
    fn tween_to(&mut self, goal: ViewWindow) {
        if goal == self.view {
            self.tween = None;
            return;
        }
        self.view.span_ns = goal.span_ns;
        self.tween = Some(Tween {
            from_v0: self.view.v0_ns,
            to_v0: goal.v0_ns,
            start: self.now,
        });
    }

    /// Takes note of the rows' height `view_h`, applies a reveal that waited for it and scrolls
    /// the row of the last reveal again in it: the reveal ran with the height of the pass before.
    pub(super) fn take_rows_height(&mut self, view_h: f32) {
        self.rows_h = Some(view_h);
        if let Some((target, mode)) = self.pending_reveal.take() {
            self.apply_reveal(target, mode, view_h);
        }
        if let Some((kind, centre)) = self.reveal_row.take() {
            self.scroll_row(kind, centre, view_h);
        }
    }

    /// Moves the view along the running tween at time `now` (s); `true` while it goes on.
    pub(super) fn advance_tween(&mut self, now: f64) -> bool {
        let Some(tw) = self.tween else { return false };
        let (v0, done) = tw.at(now);
        self.view.v0_ns = v0;
        if done {
            self.tween = None;
        }
        !done
    }
}

#[cfg(test)]
mod tests;
