// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The ends of a capture: the areas without frames, the frames beside them and the words.

use std::ops::RangeInclusive;

use super::look::scenario_source;
use super::*;
use crate::gui::timeline::ends::{BORDER_PX, WORDS_PAD_PX, clear_of, dashes, words};
use scope_core::model::{End, RawChannel, Span};

const MS: i64 = 1_000_000;
/// All of a capture.
const WHOLE: (i64, i64) = (0, i64::MAX);

/// Scenario `id` without its number of periods, each channel only with its frames that start in
/// its range `[from, to)`, ns from the first slot, and without those that `lost` (channel, time,
/// VL) takes.
pub(in crate::gui) fn cut_scenario(
    id: &str,
    ranges: [(i64, i64); 2],
    lost: impl Fn(usize, i64, u8) -> bool,
) -> Run {
    let mut src = scenario_source(id);
    src.meta.periods = None;
    let start = src.channels[0].stamps[0];
    for (c, ch) in src.channels.iter_mut().enumerate() {
        let mut kept = RawChannel {
            stamps: Vec::new(),
            ranges: Vec::new(),
            data: Vec::new(),
            ..ch.clone()
        };
        for (&t, r) in ch.stamps.iter().zip(&ch.ranges) {
            let (at, bytes) = (t - start, &ch.data[r.clone()]);
            if (ranges[c].0..ranges[c].1).contains(&at) && !lost(c, at, bytes[5]) {
                kept.push(t, bytes);
            }
        }
        *ch = kept;
    }
    src.into_run()
}

fn none_lost(_: usize, _: i64, _: u8) -> bool {
    false
}

/// The good scenario with each channel in its range.
fn good(ranges: [(i64, i64); 2]) -> Run {
    cut_scenario("FS-01", ranges, none_lost)
}

/// The good scenario whose A stops at 300 ms and B at 310 ms.
fn a_stops_first() -> Run {
    good([(0, 300 * MS), (0, 310 * MS)])
}

fn span_of(r: &Run, c: usize) -> Span {
    r.channels[c].ends.span.expect("VL frames")
}

/// The frames of channel `c` of `r` with look `look`.
fn with_look(r: &Run, c: usize, look: Look) -> Vec<u32> {
    let ix = TimelineIndex::new(r);
    let looks = (0u32..).zip(&ix.channels[c].looks);
    looks.filter(|(_, l)| **l == look).map(|(i, _)| i).collect()
}

/// The frames that the model leaves out on channel `c`, each once.
fn left_out(r: &Run, c: usize) -> Vec<u32> {
    let e = &r.channels[c].ends;
    let mut all: Vec<u32> = e.no_copy.iter().chain(&e.cut).map(|f| f.0).collect();
    all.sort_unstable();
    all.dedup();
    all
}

// where the areas are

#[test]
fn a_network_that_stops_first_has_an_area_after_its_last_frame() {
    let r = a_stops_first();
    let ix = TimelineIndex::new(&r);
    let [a, b] = [0, 1].map(|c| ix.channels[c].borders);
    let last = span_of(&r, 0);
    assert_eq!(a.last_ns, Some((last.last_ns, last.end_ns)));
    assert!(last.end_ns > last.last_ns, "on the wire");
    // the last one to stop has one too, up to the end of the timeline
    let last = span_of(&r, 1);
    assert_eq!(b.last_ns, Some((last.last_ns, last.end_ns)));
    assert_eq!((a.first_ns, b.first_ns), (None, None), "a clean start");
}

#[test]
fn a_network_that_starts_later_has_an_area_before_its_first_frame() {
    let r = good([WHOLE, (16 * MS, i64::MAX)]);
    let ix = TimelineIndex::new(&r);
    let b = ix.channels[1].borders;
    assert_eq!(b.first_ns, Some(span_of(&r, 1).first_ns));
    assert_eq!(b.last_ns, None, "a clean end");
    assert_eq!(ix.channels[0].borders.last_ns, None);
}

#[test]
fn a_good_file_with_clean_ends_has_no_area_and_no_pale_frame() {
    for r in [scenario_source("FS-01").into_run(), good([WHOLE; 2])] {
        let ix = TimelineIndex::new(&r);
        for c in &ix.channels {
            assert_eq!(c.borders, Borders::default());
            assert!(c.looks.iter().all(|&l| l == Look::Normal));
        }
        assert_eq!(ix.ends, Shown::default());
    }
}

#[test]
fn a_known_number_of_periods_has_no_area() {
    let a_cut = |periods: Option<u32>| {
        let mut src = scenario_source("FS-01");
        src.meta.periods = periods.or(src.meta.periods);
        let a = &mut src.channels[0];
        a.stamps.truncate(100);
        a.ranges.truncate(100);
        src.into_run()
    };
    // its missing frames are reported, with orange slots to the end of the run
    let known = a_cut(None);
    assert!(known.count(WarningKind::CopyMissing) > 100);
    let ix = TimelineIndex::new(&known);
    assert!(ix.channels.iter().all(|c| c.borders == Borders::default()));
    assert_eq!(ix.ends, Shown::default());
    // a number that is too large is not used
    let dropped = a_cut(Some(1_000_000));
    let is_dropped = |k| matches!(k, WarningKind::PeriodsDropped { .. });
    assert!(dropped.warnings.iter().any(|w| is_dropped(w.kind)));
    assert!(TimelineIndex::new(&dropped).ends.areas);
}

#[test]
fn a_network_without_a_vl_frame_has_no_area() {
    let r = good([(0, 0), WHOLE]);
    assert!(r.count(WarningKind::CopyMissing) > 0, "reported");
    let ix = TimelineIndex::new(&r);
    assert!(ix.channels.iter().all(|c| c.borders == Borders::default()));
    assert!(ix.channels[1].looks.iter().all(|&l| l == Look::Alert));
    assert_eq!(ix.ends, Shown::default());
}

#[test]
fn without_a_table_a_network_that_stops_has_its_area_and_no_pale_frame() {
    // which frames lack a copy is not known then; the message is whole
    let mut src = scenario_source("FS-01");
    (src.meta.periods, src.table) = (None, None);
    let a = &mut src.channels[0];
    let n = a.stamps.len() / 2;
    a.stamps.truncate(n);
    a.ranges.truncate(n);
    let r = src.into_run();
    let ix = TimelineIndex::new(&r);
    assert!(ix.channels[0].borders.last_ns.is_some());
    assert!(ix.ends.areas);
    for c in [0, 1] {
        assert_eq!(left_out(&r, c), [0; 0], "channel {c}");
    }
    assert!(!ix.ends.frames);
}

#[test]
fn one_network_alone_has_an_area_only_beside_a_cut_message() {
    for (to, cut) in [(i64::MAX, false), (PART_LEFT, true)] {
        let mut src = scenario_source("FS-01");
        src.meta.periods = None;
        src.channels.truncate(1);
        let a = &mut src.channels[0];
        let n = a.stamps.partition_point(|&t| t - a.stamps[0] < to);
        a.stamps.truncate(n);
        a.ranges.truncate(n);
        let r = src.into_run();
        let ix = TimelineIndex::new(&r);
        assert_eq!(!r.channels[0].ends.cut.is_empty(), cut, "{to}");
        assert_eq!(ix.channels[0].borders.last_ns.is_some(), cut, "{to}");
        let want = Shown {
            areas: cut,
            frames: cut,
        };
        assert_eq!(ix.ends, want, "{to}");
    }
}

/// A time inside a message of VL 19, ns: its first fragment is sent, its last not.
const PART_LEFT: i64 = 257 * MS;

// which frames are pale

#[test]
fn the_frames_the_model_leaves_out_are_pale_in_every_row() {
    for r in [
        a_stops_first(),
        good([(0, PART_LEFT), (0, 310 * MS)]),
        good([(0, 310 * MS), (0, PART_LEFT)]),
        good([(37 * MS, i64::MAX), (20 * MS, i64::MAX)]),
    ] {
        assert_eq!(r.warnings, []);
        let ix = TimelineIndex::new(&r);
        let mut pale = 0;
        for (c, ch) in r.channels.iter().enumerate() {
            assert_eq!(with_look(&r, c, Look::AtEnd), left_out(&r, c));
            for (row, v) in ix.channels[c].vls.iter().zip(&ch.vls) {
                for (k, i) in v.frames.iter().enumerate() {
                    let look = ix.channels[c].looks[*i as usize];
                    assert_eq!(row.look_of(k..k + 1), look);
                }
            }
            pale += left_out(&r, c).len();
        }
        assert!(pale > 0);
        assert!(ix.ends.frames);
    }
}

#[test]
fn a_frame_with_a_warning_keeps_its_colour_at_the_end() {
    // the last frame of B is in the list and has a warning of each family
    let r = a_stops_first();
    let i = *left_out(&r, 1).last().expect("a frame left out");
    for (kind, want) in [
        (WarningKind::SnRestart, Look::Red),
        (WarningKind::Unmatched, Look::Alert),
        (WarningKind::HostFrame, Look::Grey),
    ] {
        let mut r = r.clone();
        r.warnings.push(Warning::at(kind, Net::B, 1, 0, Some(i)));
        assert!(!with_look(&r, 1, Look::AtEnd).contains(&i), "{kind:?}");
        assert!(with_look(&r, 1, want).contains(&i), "{kind:?}");
    }
    // late without a warning on it, as the model marks it
    let mut r = r;
    r.channels[1].frames[i as usize].late_ns = Some(1_000_000);
    assert!(with_look(&r, 1, Look::Alert).contains(&i));
}

#[test]
fn when_each_pale_frame_has_a_warning_the_legend_leaves_them_out() {
    let mut r = a_stops_first();
    for (c, net) in [(0, Net::A), (1, Net::B)] {
        for i in left_out(&r, c) {
            let w = Warning::at(WarningKind::SnRestart, net, c, 0, Some(i));
            r.warnings.push(w);
        }
    }
    let ix = TimelineIndex::new(&r);
    let want = Shown {
        areas: true,
        frames: false,
    };
    assert_eq!(ix.ends, want);
}

#[test]
fn a_bar_is_pale_when_no_other_captured_frame_is_in_it() {
    let r = a_stops_first();
    let ix = TimelineIndex::new(&r);
    let row = &ix.channels[1].all;
    let n = row.frames.len();
    let pale = left_out(&r, 1).len();
    assert!(pale > 1 && pale < n);
    assert_eq!(row.look_of(n - pale..n), Look::AtEnd);
    assert_eq!(row.look_of(n - pale - 1..n), Look::Normal);
}

// the areas in the view

const W: f32 = 1000.0;

fn view(v0_ns: i64, span_ns: i64) -> ViewWindow {
    ViewWindow { v0_ns, span_ns }
}

/// First frame at 100 us, last one from 900 to 905 us.
const BOTH: Borders = Borders {
    first_ns: Some(100_000),
    last_ns: Some((900_000, 905_000)),
};

fn areas(b: Borders, v: ViewWindow) -> Vec<Area> {
    b.areas(v, W).collect()
}

#[test]
fn the_lines_lie_at_the_first_start_and_the_last_end() {
    let got = areas(BOTH, view(0, 1_000_000));
    let want = [
        Area {
            end: End::First,
            left: 0.0,
            right: 100.0,
            line: Some(100.0 - BORDER_PX),
        },
        Area {
            end: End::Last,
            left: 905.0,
            right: W,
            line: Some(905.0),
        },
    ];
    assert_eq!(got, want);
    assert_eq!(clear_of(&got, W), 100.0..905.0);
}

#[test]
fn the_line_stays_clear_of_the_least_box_of_the_last_frame() {
    // 1 px is 100 us: the frame is drawn MIN_BOX_PX wide
    let got = areas(BOTH, view(-50_000_000, 100_000_000));
    let last = got.iter().find(|a| a.end == End::Last).expect("an area");
    assert_eq!(last.left, 500.0 + 9.0 + MIN_BOX_PX);
}

#[test]
fn a_view_between_the_ends_has_no_area_and_one_beyond_is_all_area() {
    let between = areas(BOTH, view(100_000, 800_000));
    assert_eq!(between, []);
    assert_eq!(clear_of(&between, W), 0.0..W);
    for (v0, end) in [(-900_000, End::First), (1_000_000, End::Last)] {
        let got = areas(BOTH, view(v0, 900_000));
        let all = Area {
            end,
            left: 0.0,
            right: W,
            line: None,
        };
        assert_eq!(got, [all], "{end:?}");
        assert!(clear_of(&got, W).is_empty(), "{end:?}");
    }
    assert_eq!(areas(Borders::default(), view(0, 1_000_000)), []);
}

#[test]
fn an_area_narrower_than_a_pixel_is_not_drawn() {
    assert_eq!(areas(BOTH, view(99_500, 805_000)), []);
    // a view of no width
    assert_eq!(BOTH.areas(view(0, 1_000_000), 0.0).count(), 0);
}

// the words

#[test]
fn the_words_name_the_network_and_the_side() {
    assert_eq!(words(Net::A, End::Last), "network A: no frames after this");
    assert_eq!(
        words(Net::B, End::First),
        "network B: no frames before this"
    );
}

#[test]
fn the_words_lie_beside_the_line_where_they_fit() {
    const TEXT: f32 = 170.0;
    let whole: RangeInclusive<f32> = 0.0..=W;
    for (end, left, right, want) in [
        (End::Last, 400.0, W, Some(400.0 + BORDER_PX + WORDS_PAD_PX)),
        (
            End::First,
            0.0,
            400.0,
            Some(400.0 - BORDER_PX - WORDS_PAD_PX - TEXT),
        ),
        (End::Last, 820.0, W, None),
        (End::First, 0.0, 180.0, None),
    ] {
        let line = match end {
            End::First => right - BORDER_PX,
            End::Last => left,
        };
        let a = Area {
            end,
            left,
            right,
            line: Some(line),
        };
        assert_eq!(a.words_x(TEXT), want, "{end:?} {left}..{right}");
        if let Some(x) = want {
            assert!(whole.contains(&x) && whole.contains(&(x + TEXT)));
        }
    }
    // the border is out of the view: at the edge of the view nearest to it
    for (end, want) in [
        (End::Last, WORDS_PAD_PX),
        (End::First, W - WORDS_PAD_PX - TEXT),
    ] {
        let a = Area {
            end,
            left: 0.0,
            right: W,
            line: None,
        };
        assert_eq!(a.words_x(TEXT), Some(want), "{end:?}");
    }
}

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
