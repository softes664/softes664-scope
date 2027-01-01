// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! Where the link of a channel was lost on the timeline: the hatched areas and their words.

use scope_core::model::{Channel, LinkLoss, Net};
use scope_core::view::ViewWindow;

use super::MIN_BOX_PX;
use crate::gui::axis::fixed_ms;

/// Width of the line at the border of an area, px.
pub const BORDER_PX: f32 = 1.5;
/// Room left and right of the words in an area, px.
pub const WORDS_PAD_PX: f32 = 10.0;
/// Narrowest area, px: its border lines.
pub const MIN_LOSS_PX: f32 = 2.0 * BORDER_PX;
/// The words in an area.
pub const LINK_LOST: &str = "link lost";

/// Losses of a channel's link between two frames that follow each other.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Loss {
    /// Start and end of the last frame before them on the wire, ns; `None` before the first frame.
    before: Option<(i64, i64)>,
    /// Start of the first frame after them, ns; `None` after the last frame.
    after: Option<i64>,
    n: u64,
}

/// The losses of the link of `ch`, in time order.
#[must_use]
pub fn losses(ch: &Channel) -> Vec<Loss> {
    let loss = |l: &LinkLoss| {
        let last = l.from_ns.and_then(|from| {
            let after = ch.frames.partition_point(|f| f.t_ns <= from);
            ch.frames[..after].last()
        });
        Loss {
            before: last.map(|f| (f.t_ns, f.t_ns.saturating_add(f.wire_ns.unwrap_or(0)))),
            after: l.to_ns,
            n: l.n,
        }
    };
    ch.link_losses.iter().map(loss).collect()
}

/// The area of lost links in the view, px from the timeline's left edge.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LossArea {
    /// The part in view, its border lines included.
    pub left: f32,
    pub right: f32,
    /// Left edge of the border line at each side; `None` when it is out of the view, or when no frame
    /// is on that side.
    pub lines: [Option<f32>; 2],
    /// What was lost there: more than one [`Loss`] when their areas are drawn over each other.
    loss: Loss,
}

impl Loss {
    /// Left and right edge in a view of the run `bounds`, not cut to it. At least [`MIN_LOSS_PX`] of
    /// it are inside the timeline when it lies beyond the first or the last frame of the run.
    fn place(self, bounds: (i64, i64), view: ViewWindow, width_px: f32) -> (f32, f32) {
        let x = |t: i64| view.x_of(t, width_px);
        // clear of the box of the frame before, which may be drawn wider than it is
        let left = self.before.map(|(t, end)| x(end).max(x(t) + MIN_BOX_PX));
        let right = self.after.map(x);
        // at an end of the run the view goes no further
        let (starts, ends) = (x(bounds.0) > -0.5, x(bounds.1) < width_px + 0.5);
        match (left, right) {
            (Some(l), Some(r)) if r - l >= MIN_LOSS_PX => (l, r),
            (Some(l), Some(r)) => {
                let mid = f32::midpoint(l, r);
                (mid - MIN_LOSS_PX / 2.0, mid + MIN_LOSS_PX / 2.0)
            }
            (Some(l), None) if ends => (l.min(width_px - MIN_LOSS_PX), width_px),
            (Some(l), None) => (l, width_px.max(l)),
            (None, Some(r)) if starts => (0.0, r.max(MIN_LOSS_PX)),
            (None, Some(r)) => (r.min(0.0), r),
            (None, None) => (0.0, width_px),
        }
    }
}

/// The areas of `losses` in a `view` of the run `bounds` drawn `width_px` wide, from left to right.
/// Areas that would lie over each other are one.
#[must_use]
pub fn loss_areas(
    losses: &[Loss],
    bounds: (i64, i64),
    view: ViewWindow,
    width_px: f32,
) -> Vec<LossArea> {
    let mut found: Vec<(f32, f32, Loss)> = Vec::new();
    for &l in losses {
        let (left, right) = l.place(bounds, view, width_px);
        if right <= 0.0 || left >= width_px {
            continue;
        }
        match found.last_mut() {
            Some((_, end, area)) if left < *end => {
                *end = end.max(right);
                area.after = l.after;
                area.n = area.n.saturating_add(l.n);
            }
            _ => found.push((left, right, l)),
        }
    }
    let area = |(left, right, loss): (f32, f32, Loss)| LossArea {
        left: left.max(0.0),
        right: right.min(width_px),
        lines: [
            (loss.before.is_some() && left >= 0.0).then_some(left),
            (loss.after.is_some() && right <= width_px).then_some(right - BORDER_PX),
        ],
        loss,
    };
    found.into_iter().map(area).collect()
}

impl LossArea {
    /// Left edge of words `words_px` wide in the middle of the part in view; `None` when they do not
    /// fit.
    #[must_use]
    pub fn words_x(&self, words_px: f32) -> Option<f32> {
        let room = self.right - self.left - 2.0 * (BORDER_PX + WORDS_PAD_PX);
        (words_px <= room).then_some(f32::midpoint(self.left, self.right) - words_px / 2.0)
    }

    /// What the pointer on it shows for a channel of network `net`, or of an unknown one.
    #[must_use]
    pub fn hover_text(&self, net: Option<Net>) -> String {
        let ms = |t: i64| format!("{} ms", fixed_ms(t, 3));
        let times = match self.loss.n {
            1 => "once".to_owned(),
            n => format!("{n} times"),
        };
        let when = match (self.loss.before, self.loss.after) {
            (Some((from, _)), Some(to)) => format!(" between {} and {}", ms(from), ms(to)),
            (Some((from, _)), None) => format!(" after {}", ms(from)),
            (None, Some(to)) => format!(" before {}", ms(to)),
            (None, None) => String::new(),
        };
        let link = net.map_or_else(
            || "Link".to_owned(),
            |n| format!("Link of network {}", n.name()),
        );
        format!("{link} lost {times}{when}")
    }
}
