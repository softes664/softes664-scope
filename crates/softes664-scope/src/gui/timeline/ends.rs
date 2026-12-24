// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The ends of a capture on the timeline: where the rows of a channel are hatched because it has
//! no frames there, the words in that area, and the frames without a copy or with a part of
//! their message cut off for that reason ([`Look::AtEnd`]).

use std::ops::Range;

use scope_core::model::{Channel, End, Frame, Net, Run, Span};
use scope_core::view::ViewWindow;

use super::{Look, MIN_BOX_PX};

/// Width of the line at the border of an area, px.
pub const BORDER_PX: f32 = 1.5;
/// Room left and right of the words in an area, px.
pub const WORDS_PAD_PX: f32 = 10.0;

/// Length of a dash of a frame's border and of the gap after it, px.
const DASH_PX: f32 = 3.0;
const DASH_GAP_PX: f32 = 2.0;

/// The areas of a channel without frames: before its first frame and after its last one.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Borders {
    /// Start of the first frame, ns; `None` without an area before it.
    pub first_ns: Option<i64>,
    /// Start and end of the last frame on the wire, ns; `None` without an area after it.
    pub last_ns: Option<(i64, i64)>,
}

/// An area in the view, px from the timeline's left edge.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Area {
    /// The end of the channel it lies beyond.
    pub end: End,
    /// The part in view, its border line included.
    pub left: f32,
    pub right: f32,
    /// Left edge of the border line; `None` when the border is out of the view.
    pub line: Option<f32>,
}

/// What the legend explains beyond its usual entries.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Shown {
    /// A channel has an area without frames.
    pub areas: bool,
    /// A frame is drawn as [`Look::AtEnd`].
    pub frames: bool,
}

/// Whether frame `f` starts after the last frame of `span` has ended, or ends before the first one
/// starts.
fn wholly_beyond(f: &Frame, end: End, span: Span) -> bool {
    match end {
        End::First => f.t_ns.saturating_add(f.wire_ns.unwrap_or(0)) < span.first_ns,
        End::Last => f.t_ns > span.end_ns,
    }
}

/// Whether the channels of `run` do not begin (`End::First`) or stop together: a frame is left out
/// there ([`mark_at_end`]), or a channel received one without a copy beyond that end of another.
fn apart_at(run: &Run, end: End) -> bool {
    let channels = || run.channels.iter().enumerate();
    let listed = |ch: &Channel| {
        let mut all = ch.ends.no_copy.iter().chain(&ch.ends.cut);
        all.any(|&(_, e)| e == end)
    };
    let goes_on = |ch: &Channel, span: Span| {
        let alone = |f: &&Frame| !f.from_host && f.twin.is_none() && f.copy_skew_ns.is_none();
        ch.frames
            .iter()
            .filter(alone)
            .any(|f| wholly_beyond(f, end, span))
    };
    run.channels.iter().any(listed)
        || channels().any(|(c, ch)| {
            let others = channels().filter(|&(o, _)| o != c);
            let span = ch.ends.span;
            span.is_some_and(|span| others.into_iter().any(|(_, o)| goes_on(o, span)))
        })
}

/// The areas of each channel of `run`, whose timeline covers `bounds`. An end has them when the
/// channels do not begin or stop together there, or a message is cut: where they do, the little
/// that the timeline shows beyond the last frame is no finding, and the file is drawn plain. With
/// the number of periods in use there is none, as what is missing is reported up to the ends.
#[must_use]
pub fn borders(run: &Run, bounds: (i64, i64)) -> Vec<Borders> {
    let [first, last] = if run.periods_used {
        [false; 2]
    } else {
        [End::First, End::Last].map(|end| apart_at(run, end))
    };
    let of_channel = |ch: &Channel| {
        let span = ch.ends.span;
        Borders {
            first_ns: span
                .filter(|s| first && s.first_ns > bounds.0)
                .map(|s| s.first_ns),
            last_ns: span
                .filter(|s| last && s.end_ns < bounds.1)
                .map(|s| (s.last_ns, s.end_ns)),
        }
    };
    run.channels.iter().map(of_channel).collect()
}

/// Gives the frames whose copy or rest of the message lies beyond an end of the capture the look
/// [`Look::AtEnd`] in `looks` (per channel and frame), unless they have a stronger one.
pub fn mark_at_end(run: &Run, looks: &mut [Vec<Look>]) {
    for (ch, looks) in run.channels.iter().zip(looks) {
        for &(i, _) in ch.ends.no_copy.iter().chain(&ch.ends.cut) {
            if let Some(l) = looks.get_mut(i as usize) {
                *l = (*l).max(Look::AtEnd);
            }
        }
    }
}

impl Borders {
    /// The areas in `view` drawn `width_px` wide, the first one first; one narrower than a pixel
    /// is left out.
    pub fn areas(self, view: ViewWindow, width_px: f32) -> impl Iterator<Item = Area> {
        let first = self.first_ns.map(|t| {
            let x = view.x_of(t, width_px);
            Area {
                end: End::First,
                left: 0.0,
                right: x.min(width_px),
                line: (x <= width_px).then_some(x - BORDER_PX),
            }
        });
        let last = self.last_ns.map(|(start, end)| {
            // clear of the last frame's box, which may be drawn wider than it is
            let x = view
                .x_of(end, width_px)
                .max(view.x_of(start, width_px) + MIN_BOX_PX);
            Area {
                end: End::Last,
                left: x.max(0.0),
                right: width_px,
                line: (x >= 0.0).then_some(x),
            }
        });
        let seen = |a: &Area| a.right - a.left >= 1.0;
        first.into_iter().chain(last).filter(seen)
    }
}

/// The part of a view `width_px` wide between the `areas`, px; empty when they cover it.
#[must_use]
pub fn clear_of(areas: &[Area], width_px: f32) -> Range<f32> {
    areas.iter().fold(0.0..width_px, |r, a| match a.end {
        End::First => a.right..r.end,
        End::Last => r.start..a.left,
    })
}

/// The words in the area beyond `end` of a channel of network `net`.
#[must_use]
pub fn words(net: Net, end: End) -> String {
    let side = match end {
        End::First => "before",
        End::Last => "after",
    };
    format!("network {net:?}: no frames {side} this")
}

impl Area {
    /// Left edge of words `words_px` wide: beside the border line, or at the edge of the view
    /// nearest to it when it is out of view; `None` when they do not fit.
    #[must_use]
    pub fn words_x(&self, words_px: f32) -> Option<f32> {
        let line = if self.line.is_some() { BORDER_PX } else { 0.0 };
        let room = self.right - self.left - line - 2.0 * WORDS_PAD_PX;
        (words_px <= room).then_some(match self.end {
            End::First => self.right - line - WORDS_PAD_PX - words_px,
            End::Last => self.left + line + WORDS_PAD_PX,
        })
    }
}

/// Beginning and end of each dash of a `side` of a frame's border, counted from its beginning;
/// only those that touch the part `seen`, since far zoomed in a frame is much wider than the
/// screen.
pub fn dashes(side: (f32, f32), seen: (f32, f32)) -> impl Iterator<Item = (f32, f32)> {
    let step = DASH_PX + DASH_GAP_PX;
    let first = ((seen.0 - side.0) / step).floor().max(0.0);
    let last = side.1.min(seen.1);
    (0u16..)
        .map(move |k| side.0 + (first + f32::from(k)) * step)
        .take_while(move |&a| a < last)
        .map(move |a| (a, (a + DASH_PX).min(side.1)))
}
