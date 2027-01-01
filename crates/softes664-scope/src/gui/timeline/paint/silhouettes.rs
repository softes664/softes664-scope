// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The painting of the entries without a frame: the dashed outline of the frame that is not there.

use egui::{Color32, Mesh, Painter, Rect, Shape};

use super::super::BOX_H;
use super::super::silhouettes::Silhouette;
use super::Canvas;
use crate::gui::palette as pal;

/// Length of a dash of an outline and of the gap after it, px.
const DASH_PX: f32 = 3.0;
const DASH_GAP_PX: f32 = 2.0;
/// An outline narrower than this has no room inside: its dashes go across all of it.
const MIN_BORDER_PX: f32 = 5.0;

/// Outlines those of `silhouettes` that are `missed`, or the others; `box_top` is the top of the frame
/// boxes of the row.
pub fn paint_silhouettes(p: &Canvas<'_>, silhouettes: &[Silhouette], missed: bool, box_top: f32) {
    let colour = if missed {
        pal::MISSED
    } else {
        pal::NOT_RECORDED
    };
    let left = p.tl.left();
    for s in silhouettes.iter().filter(|s| s.missed == missed) {
        let x = left + s.x.0..=left + s.x.1;
        let r = Rect::from_x_y_ranges(x, box_top..=box_top + BOX_H);
        dashed_border(p.painter, r, colour);
    }
}

/// A dashed border 1 px wide inside `r`. Only the dashes in view are made: far zoomed in, a frame is
/// much wider than the screen.
pub fn dashed_border(painter: &Painter, r: Rect, colour: Color32) {
    let seen = painter.clip_rect();
    let mut mesh = Mesh::default();
    let mut add = |x, y| mesh.add_colored_rect(Rect::from_x_y_ranges(x, y), colour);
    let narrow = r.width() < MIN_BORDER_PX;
    // opposite sides alike, each from its own corner
    for (y0, y1) in dashes((r.top(), r.bottom()), (seen.top(), seen.bottom())) {
        if narrow {
            add(r.left()..=r.right(), y0..=y1);
            continue;
        }
        add(r.left()..=r.left() + 1.0, y0..=y1);
        add(r.right() - 1.0..=r.right(), y0..=y1);
    }
    let sides = if narrow {
        (0.0, 0.0)
    } else {
        (r.left(), r.right())
    };
    for (x0, x1) in dashes(sides, (seen.left(), seen.right())) {
        add(x0..=x1, r.top()..=r.top() + 1.0);
        add(x0..=x1, r.bottom() - 1.0..=r.bottom());
    }
    painter.add(Shape::mesh(mesh));
}

/// Beginning and end of each dash of a `side`; only those that touch the part `seen`.
fn dashes(side: (f32, f32), seen: (f32, f32)) -> impl Iterator<Item = (f32, f32)> {
    let step = DASH_PX + DASH_GAP_PX;
    let first = ((seen.0 - side.0) / step).floor().max(0.0);
    let last = side.1.min(seen.1);
    (0u16..)
        .map(move |k| side.0 + (first + f32::from(k)) * step)
        .take_while(move |&a| a < last)
        .map(move |a| (a, (a + DASH_PX).min(side.1)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dashes_are_made_only_where_they_are_seen() {
        let all = |side, seen| dashes(side, seen).collect::<Vec<_>>();
        // the last one ends with the side
        assert_eq!(
            all((10.0, 22.0), (0.0, 100.0)),
            [(10.0, 13.0), (15.0, 18.0), (20.0, 22.0)]
        );
        // a side far wider than the view: as many as the view holds, in their places
        let seen = all((-10_000.0, 10_000.0), (1.0, 12.0));
        assert_eq!(seen, [(0.0, 3.0), (5.0, 8.0), (10.0, 13.0)]);
        // out of view on either side: none
        let none: [(f32, f32); 0] = [];
        assert_eq!(all((10.0, 22.0), (30.0, 40.0)), none);
        assert_eq!(all((10.0, 22.0), (0.0, 9.0)), none);
    }
}
