// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! View index math: the visible time window of the timeline and its mapping to pixels.
//!
//! Time is `i64` nanoseconds, pixels are `f32`; the mapping is computed in `f64`.
//!
//! A row of the timeline is given as two parallel slices: `starts` (sorted ascending) and
//! `ends` (`ends[i] >= starts[i]`) of its frames; [`visible_range`], [`density`] and
//! [`last_before_view`] find what to draw by binary search.

use std::ops::Range;

/// Smallest visible span: 2 us.
pub const MIN_SPAN_NS: i64 = 2_000;

/// The visible time window: `[v0_ns, v0_ns + span_ns)` drawn over the timeline width.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ViewWindow {
    /// Time at the left edge, ns.
    pub v0_ns: i64,
    /// Visible span, ns.
    pub span_ns: i64,
}

impl ViewWindow {
    /// Pixel position of time `t` in a timeline `width_px` wide (0 at the left edge).
    #[must_use]
    pub fn x_of(&self, t_ns: i64, width_px: f32) -> f32 {
        if self.span_ns <= 0 {
            return 0.0;
        }
        let rel = (t_ns - self.v0_ns) as f64;
        (rel * f64::from(width_px) / self.span_ns as f64) as f32
    }

    /// Time at pixel position `x`, rounded to the nearest ns.
    #[must_use]
    pub fn t_of(&self, x_px: f32, width_px: f32) -> i64 {
        if width_px <= 0.0 || !width_px.is_finite() || !x_px.is_finite() {
            return self.v0_ns;
        }
        let rel = f64::from(x_px) * self.span_ns as f64 / f64::from(width_px);
        self.v0_ns + rel.round() as i64
    }

    /// Zooms by `factor` (> 1 zooms in, as egui's `zoom_delta`) keeping the time under `x_px`
    /// under `x_px`; the span is clamped to [2 us, run length] and the window to the run.
    ///
    /// A zero or negative width, or a factor that is not a positive finite number, returns the
    /// window unchanged.
    #[must_use]
    pub fn zoom_at(&self, x_px: f32, width_px: f32, factor: f32, run: (i64, i64)) -> Self {
        if !valid_width(width_px) || factor <= 0.0 || !factor.is_finite() || !x_px.is_finite() {
            return *self;
        }
        let pivot = self.t_of(x_px, width_px);
        let span = clamp_span((self.span_ns as f64 / f64::from(factor)).round(), run);
        let frac = f64::from(x_px) / f64::from(width_px);
        let v0 = pivot - (frac * span as f64).round() as i64;
        Self {
            v0_ns: v0,
            span_ns: span,
        }
        .clamped(run)
    }

    /// Moves the content by `dx_px` (positive moves it right, so earlier times come into view,
    /// as egui's `smooth_scroll_delta.x`), clamped to the run bounds.
    #[must_use]
    pub fn pan(&self, dx_px: f32, width_px: f32, run: (i64, i64)) -> Self {
        if !valid_width(width_px) || !dx_px.is_finite() {
            return *self;
        }
        let dt = (f64::from(dx_px) * self.span_ns as f64 / f64::from(width_px)).round() as i64;
        Self {
            // the times of a damaged capture can fill most of the range of `i64`
            v0_ns: self.v0_ns.saturating_sub(dt),
            span_ns: self.span_ns,
        }
        .clamped(run)
    }

    /// The window with its span clamped to [2 us, run length] and kept inside the run.
    #[must_use]
    pub fn clamped(&self, run: (i64, i64)) -> Self {
        let span = clamp_span(self.span_ns as f64, run);
        let (start, end) = (run.0, run.1.max(run.0));
        let max_v0 = end.saturating_sub(span).max(start);
        Self {
            v0_ns: self.v0_ns.clamp(start, max_v0),
            span_ns: span,
        }
    }
}

/// Frames of a row whose `[start, end)` intersects the window `[v0_ns, v0_ns + span_ns)`.
///
/// `starts` is sorted ascending, `ends[i] >= starts[i]`, and `max_wire` is at least every
/// `ends[i] - starts[i]` of the row. The search starts from `v0 - max_wire`, the earliest
/// start of a frame that can still reach into the window. The range begins at the first
/// intersecting frame and ends after the last one; a shorter frame inside it that ends before
/// `v0` (after a longer frame that crosses the left edge) is drawn off-screen, which is harmless.
#[must_use]
pub fn visible_range(
    starts: &[i64],
    ends: &[i64],
    max_wire: i64,
    v0_ns: i64,
    span_ns: i64,
) -> Range<usize> {
    debug_assert_eq!(starts.len(), ends.len());
    let end_t = v0_ns.saturating_add(span_ns.max(0));
    let hi = starts.partition_point(|&s| s < end_t);
    let mut lo = starts.partition_point(|&s| s < v0_ns.saturating_sub(max_wire.max(0)));
    while lo < hi && ends[lo] <= v0_ns {
        lo += 1;
    }
    lo..hi
}

/// One occupied pixel column of a row: the frames whose start falls into it (a frame that
/// starts before the window, crossing its left edge, counts in column 0).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cell {
    /// Pixel column, 0 at the left edge of the timeline.
    pub col: u32,
    /// Indices of the frames (contiguous, as `starts` is sorted).
    pub frames: Range<usize>,
}

impl Cell {
    /// Number of frames in the column.
    #[must_use]
    pub fn count(&self) -> usize {
        self.frames.len()
    }
}

/// Frames per pixel column of `range` (from [`visible_range`]) in a timeline `width_px` wide:
/// at most one [`Cell`] per column, in column order, empty columns left out.
///
/// Costs one binary search per occupied column, so a whole 10-minute run costs about as much
/// as a short window.
#[must_use]
pub fn density(starts: &[i64], range: Range<usize>, win: ViewWindow, width_px: f32) -> Vec<Cell> {
    let mut cells: Vec<Cell> = Vec::new();
    if !valid_width(width_px) || range.is_empty() || range.end > starts.len() {
        return cells;
    }
    let cols = width_px.ceil() as u32;
    let mut i = range.start;
    while i < range.end {
        let x = win.x_of(starts[i], width_px);
        let col = if x <= 0.0 {
            0
        } else {
            (x.floor() as u32).min(cols - 1)
        };
        let col_end = win.t_of((col + 1) as f32, width_px);
        let next = if col + 1 >= cols {
            range.end
        } else {
            (i + starts[i..range.end].partition_point(|&s| s < col_end)).max(i + 1)
        };
        match cells.last_mut() {
            Some(last) if last.col == col => last.frames.end = next,
            _ => cells.push(Cell {
                col,
                frames: i..next,
            }),
        }
        i = next;
    }
    cells
}

/// The last frame of a row that started before the window and ends at or before its left edge
/// (wholly off-screen): its SN is shown at the left edge of the view. `None` when no frame
/// started before `v0`, or when the last one that did crosses the edge (it is drawn).
#[must_use]
pub fn last_before_view(starts: &[i64], ends: &[i64], v0_ns: i64) -> Option<usize> {
    let i = starts.partition_point(|&s| s < v0_ns).checked_sub(1)?;
    (ends[i] <= v0_ns).then_some(i)
}

fn valid_width(width_px: f32) -> bool {
    width_px > 0.0 && width_px.is_finite()
}

/// Clamps a span to [2 us, run length]; a run shorter than 2 us still gets 2 us.
fn clamp_span(span: f64, run: (i64, i64)) -> i64 {
    let max = run.1.saturating_sub(run.0).max(MIN_SPAN_NS);
    (span as i64).clamp(MIN_SPAN_NS, max)
}

#[cfg(test)]
mod tests {
    use super::*;

    const RUN: (i64, i64) = (0, 5_000_000_000);
    const W: f32 = 1920.0;

    fn win(v0_ns: i64, span_ns: i64) -> ViewWindow {
        ViewWindow { v0_ns, span_ns }
    }

    #[test]
    fn x_of_maps_edges() {
        let w = win(1_000, 2_000);
        assert_eq!(w.x_of(1_000, W), 0.0);
        assert_eq!(w.x_of(3_000, W), W);
        assert_eq!(w.x_of(2_000, W), W / 2.0);
    }

    #[test]
    fn round_trip_within_1_ns() {
        // f32 pixels resolve 1 ns while ns per pixel stays at most ~5,000 (span up to ~10 ms).
        for &(v0, span) in &[
            (0, 2_000),
            (4_999_998_000, 2_000),
            (123_456_789, 1_000_000),
            (2_500_000_000, 10_000_000),
        ] {
            let w = win(v0, span);
            for k in 0..=1000 {
                let t = v0 + span * k / 1000;
                let back = w.t_of(w.x_of(t, W), W);
                assert!(
                    (back - t).abs() <= 1,
                    "v0={v0} span={span} t={t} back={back}"
                );
            }
        }
    }

    #[test]
    fn round_trip_full_run_within_a_pixel() {
        let w = win(0, 5_000_000_000);
        let ns_per_px = 5_000_000_000 / W as i64;
        for k in 0..=100 {
            let t = 50_000_000 * k;
            assert!((w.t_of(w.x_of(t, W), W) - t).abs() < ns_per_px);
        }
    }

    #[test]
    fn zoom_keeps_time_under_pointer() {
        let w = win(1_000_000_000, 100_000_000);
        for &x in &[0.0, 300.0, 960.0, 1500.5, W] {
            let pivot = w.t_of(x, W);
            for &f in &[1.1, 2.0, 0.5, 0.9] {
                let z = w.zoom_at(x, W, f, RUN);
                assert!((z.t_of(x, W) - pivot).abs() <= 1, "x={x} f={f}");
            }
        }
        let z = w.zoom_at(960.0, W, 2.0, RUN);
        assert_eq!(z.span_ns, 50_000_000);
    }

    #[test]
    fn zoom_clamps_at_2_us() {
        let w = win(1_000_000, 4_000);
        let z = w.zoom_at(W / 2.0, W, 100.0, RUN);
        assert_eq!(z.span_ns, MIN_SPAN_NS);
        assert!((z.t_of(W / 2.0, W) - w.t_of(W / 2.0, W)).abs() <= 1);
    }

    #[test]
    fn zoom_out_clamps_to_run() {
        let w = win(2_000_000_000, 1_000_000_000);
        let z = w.zoom_at(100.0, W, 0.01, RUN);
        assert_eq!(z, win(0, 5_000_000_000));
    }

    #[test]
    fn zoom_near_start_keeps_window_in_run() {
        let w = win(0, 1_000_000);
        let z = w.zoom_at(0.0, W, 0.5, RUN);
        assert_eq!(z, win(0, 2_000_000));
    }

    #[test]
    fn pan_moves_by_pixels() {
        let w = win(1_000_000_000, 1_920_000);
        // 1,000 ns per pixel; content right → earlier times
        assert_eq!(w.pan(10.0, W, RUN), win(999_990_000, 1_920_000));
        assert_eq!(w.pan(-10.0, W, RUN), win(1_000_010_000, 1_920_000));
    }

    #[test]
    fn pan_clamps_at_both_ends() {
        let w = win(1_000, 1_000_000);
        assert_eq!(w.pan(1e6, W, RUN).v0_ns, 0);
        assert_eq!(w.pan(-1e9, W, RUN).v0_ns, RUN.1 - 1_000_000);
    }

    #[test]
    fn pan_in_a_run_of_absurd_length_stays_in_it() {
        const FAR: i64 = 6_000_000_000_000_000_000;
        let (w, run) = (win(FAR / 2, FAR / 2), (0, FAR));
        assert_eq!(w.pan(-4.0 * W, W, run), w);
        assert_eq!(w.pan(4.0 * W, W, run), win(0, FAR / 2));
    }

    #[test]
    fn zero_width_returns_window_unchanged() {
        let w = win(500, 10_000);
        assert_eq!(w.zoom_at(10.0, 0.0, 2.0, RUN), w);
        assert_eq!(w.pan(10.0, 0.0, RUN), w);
        assert_eq!(w.zoom_at(10.0, -5.0, 2.0, RUN), w);
        assert_eq!(w.t_of(10.0, 0.0), 500);
    }

    #[test]
    fn non_positive_factor_returns_window_unchanged() {
        let w = win(500, 10_000);
        assert_eq!(w.zoom_at(10.0, W, 0.0, RUN), w);
        assert_eq!(w.zoom_at(10.0, W, -1.5, RUN), w);
        assert_eq!(w.zoom_at(10.0, W, f32::NAN, RUN), w);
        assert_eq!(w.zoom_at(10.0, W, f32::INFINITY, RUN), w);
    }

    #[test]
    fn span_larger_than_run_clamps() {
        let w = win(-7_000, 9_000_000_000);
        assert_eq!(w.clamped(RUN), win(0, 5_000_000_000));
        assert_eq!(w.pan(3.0, W, RUN), win(0, 5_000_000_000));
    }

    #[test]
    fn run_shorter_than_min_span() {
        let w = win(0, 100_000);
        assert_eq!(w.clamped((10, 1_010)), win(10, MIN_SPAN_NS));
    }

    #[test]
    fn same_pan_against_two_runs_clamps_differently() {
        let w = win(1_000_000, 1_000_000);
        let short = w.pan(-1e9, W, (0, 3_000_000));
        let long = w.pan(-1e9, W, (0, 10_000_000));
        assert_eq!(short, win(2_000_000, 1_000_000));
        assert_eq!(long, win(9_000_000, 1_000_000));
        let a = w.pan(1e9, W, (0, 3_000_000));
        let b = w.pan(1e9, W, (500_000, 3_000_000));
        assert_eq!(a.v0_ns, 0);
        assert_eq!(b.v0_ns, 500_000);
    }

    // visible_range / density / last_before_view

    /// A row of frames: (start, length) pairs.
    fn row(items: &[(i64, i64)]) -> (Vec<i64>, Vec<i64>, i64) {
        let starts = items.iter().map(|&(s, _)| s).collect();
        let ends = items.iter().map(|&(s, l)| s + l).collect();
        let max = items.iter().map(|&(_, l)| l).max().unwrap_or(0);
        (starts, ends, max)
    }

    #[test]
    fn visible_range_frame_crossing_left_edge() {
        let (s, e, m) = row(&[(0, 100), (900, 200), (1_200, 100), (5_000, 100)]);
        // window [1_000, 3_000): 900..1100 crosses the left edge
        assert_eq!(visible_range(&s, &e, m, 1_000, 2_000), 1..3);
        // a frame ending exactly at v0 is not visible
        assert_eq!(visible_range(&s, &e, m, 1_100, 2_000), 2..3);
    }

    #[test]
    fn visible_range_frame_crossing_right_edge() {
        let (s, e, m) = row(&[(0, 100), (2_950, 200), (3_000, 100)]);
        // window [1_000, 3_000): 2950 starts inside, 3000 starts at the end (excluded)
        assert_eq!(visible_range(&s, &e, m, 1_000, 2_000), 1..2);
    }

    #[test]
    fn visible_range_one_frame_spans_the_whole_window() {
        let (s, e, m) = row(&[(0, 50), (1_000, 123_040), (200_000, 50)]);
        let r = visible_range(&s, &e, m, 50_000, MIN_SPAN_NS);
        assert_eq!(r, 1..2);
    }

    #[test]
    fn visible_range_empty_row() {
        assert_eq!(visible_range(&[], &[], 0, 0, 1_000), 0..0);
        let (s, e, m) = row(&[(0, 10), (20, 10)]);
        let r = visible_range(&s, &e, m, 1_000, 1_000);
        assert!(r.is_empty());
        let r = visible_range(&s, &e, m, -5_000, 1_000);
        assert!(r.is_empty());
    }

    #[test]
    fn visible_range_all_visible() {
        let (s, e, m) = row(&[(0, 10), (20, 10), (500, 10)]);
        assert_eq!(visible_range(&s, &e, m, 0, 1_000), 0..3);
        assert_eq!(visible_range(&s, &e, m, -100, 10_000), 0..3);
    }

    #[test]
    fn visible_range_long_frame_before_short_ones() {
        // a long frame crossing v0 keeps a short earlier-ending one inside the range
        let (s, e, m) = row(&[(0, 5_000), (100, 10), (6_000, 10)]);
        let r = visible_range(&s, &e, m, 1_000, 10_000);
        assert_eq!(r, 0..3);
        assert!(e[r.start] > 1_000);
    }

    #[test]
    fn density_many_frames_in_one_pixel() {
        // 1,000 ns per pixel; 50 frames of 10 ns within the first pixel, then one per pixel
        let mut items: Vec<(i64, i64)> = (0..50).map(|k| (k * 10, 10)).collect();
        items.extend((1..10).map(|k| (k * 1_000 + 5, 10)));
        let (s, e, m) = row(&items);
        let win = ViewWindow {
            v0_ns: 0,
            span_ns: 100_000,
        };
        let r = visible_range(&s, &e, m, win.v0_ns, win.span_ns);
        let cells = density(&s, r, win, 100.0);
        assert_eq!(cells.len(), 10);
        assert_eq!(
            cells[0],
            Cell {
                col: 0,
                frames: 0..50
            }
        );
        assert_eq!(cells[0].count(), 50);
        for (k, c) in cells.iter().enumerate().skip(1) {
            assert_eq!(c.col, k as u32);
            assert_eq!(c.count(), 1);
        }
    }

    #[test]
    fn density_at_most_one_cell_per_column() {
        // 100,000 frames over 1 s drawn at 1,000 px
        let items: Vec<(i64, i64)> = (0..100_000).map(|k| (k * 10_000 + k % 7, 6_720)).collect();
        let (s, e, m) = row(&items);
        let win = ViewWindow {
            v0_ns: 0,
            span_ns: 1_000_000_000,
        };
        let r = visible_range(&s, &e, m, win.v0_ns, win.span_ns);
        let cells = density(&s, r.clone(), win, 1_000.0);
        assert_eq!(cells.len(), 1_000);
        assert!(cells.windows(2).all(|w| w[0].col < w[1].col));
        assert_eq!(cells.iter().map(Cell::count).sum::<usize>(), r.len());
    }

    #[test]
    fn density_frame_crossing_left_edge_counts_in_column_0() {
        let (s, e, m) = row(&[(-500, 1_000), (50, 10)]);
        let win = ViewWindow {
            v0_ns: 0,
            span_ns: 10_000,
        };
        let r = visible_range(&s, &e, m, win.v0_ns, win.span_ns);
        let cells = density(&s, r, win, 10.0);
        assert_eq!(
            cells,
            vec![Cell {
                col: 0,
                frames: 0..2
            }]
        );
    }

    #[test]
    fn density_empty_and_bad_width() {
        let win = ViewWindow {
            v0_ns: 0,
            span_ns: 10_000,
        };
        let cells = density(&[], 0..0, win, 100.0);
        assert!(cells.is_empty(), "{cells:?}");
        let cells = density(&[1, 2], 0..2, win, 0.0);
        assert!(cells.is_empty(), "{cells:?}");
        let cells = density(&[1, 2], 0..3, win, 100.0);
        assert!(cells.is_empty(), "{cells:?}");
    }

    #[test]
    fn last_before_view_off_screen_frame() {
        let (s, e, _) = row(&[(0, 100), (1_000, 100), (5_000, 100)]);
        assert_eq!(last_before_view(&s, &e, 2_000), Some(1));
        assert_eq!(last_before_view(&s, &e, 1_100), Some(1));
        assert_eq!(last_before_view(&s, &e, 9_000), Some(2));
    }

    #[test]
    fn last_before_view_none_when_crossing_or_nothing_before() {
        let (s, e, _) = row(&[(0, 100), (1_000, 100)]);
        // 1000..1100 crosses 1050: drawn, so no edge label
        assert_eq!(last_before_view(&s, &e, 1_050), None);
        assert_eq!(last_before_view(&s, &e, 0), None);
        assert_eq!(last_before_view(&s, &e, -10), None);
        assert_eq!(last_before_view(&[], &[], 10), None);
    }
}
