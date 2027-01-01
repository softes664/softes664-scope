// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The areas where the link of a channel was lost: where they lie, their words and their text.

use super::*;
use crate::gui::timeline::losses::{BORDER_PX, MIN_LOSS_PX, losses};
use scope_core::model::LinkLoss;

const MS: i64 = 1_000_000;
const WIDTH: f32 = 1000.0;
/// The run of the tests that do not name one.
const RUN: (i64, i64) = (0, 100 * MS);

/// The areas in the view from `from` to `to` ms of the run `bounds`, of a channel with frames at 10,
/// 20, 21 and 60 ms and `lost`: the times before and after a loss, ms, and its number.
fn areas(
    lost: &[(Option<i64>, Option<i64>, u64)],
    bounds: (i64, i64),
    (from, to): (i64, i64),
) -> Vec<LossArea> {
    let frames = [10, 20, 21, 60].map(|t| frame(t * MS, 0x11, 1)).to_vec();
    let mut ch = channel(Net::B, frames);
    let loss = |&(from, to, n): &(Option<i64>, Option<i64>, u64)| LinkLoss {
        from_ns: from.map(|t| t * MS),
        to_ns: to.map(|t| t * MS),
        n,
    };
    ch.link_losses = lost.iter().map(loss).collect();
    let view = ViewWindow {
        v0_ns: from * MS,
        span_ns: (to - from) * MS,
    };
    loss_areas(&losses(&ch), bounds, view, WIDTH)
}

/// Whether the edges of the one area of `found` are `edges`, to a tenth of a pixel, and its lines at
/// the sides `lines`.
#[track_caller]
fn assert_place(found: &[LossArea], edges: (f32, f32), lines: [bool; 2]) {
    let [a] = found else {
        panic!("one area: {found:?}");
    };
    let near = |a: f32, b: f32| (a - b).abs() < 0.1;
    assert!(near(a.left, edges.0) && near(a.right, edges.1), "{a:?}");
    assert_eq!(a.lines.map(|l| l.is_some()), lines, "{a:?}");
    assert!(a.lines[0].is_none_or(|x| near(x, a.left)), "{a:?}");
    let right = a.right - BORDER_PX;
    assert!(a.lines[1].is_none_or(|x| near(x, right)), "{a:?}");
}

#[test]
fn a_loss_lies_between_its_frames_at_every_scale() {
    let lost = [(Some(10), Some(20), 1)];
    // the frame before it is drawn at least 2 px wide
    assert_place(&areas(&lost, RUN, (0, 100)), (102.0, 200.0), [true; 2]);
    assert_place(&areas(&lost, RUN, (9, 14)), (202.0, 1000.0), [true, false]);
    assert_place(&areas(&lost, RUN, (12, 18)), (0.0, 1000.0), [false; 2]);
    assert_eq!(areas(&lost, RUN, (30, 40)), []);
    // where it is wider than that, from its end on the wire, 6.72 us
    let ms = 10 * MS;
    let near = ViewWindow {
        v0_ns: ms,
        span_ns: 10_000,
    };
    let mut ch = channel(Net::B, vec![frame(ms, 0x11, 1), frame(2 * ms, 0x11, 2)]);
    ch.link_losses = vec![LinkLoss {
        from_ns: Some(ms),
        to_ns: Some(2 * ms),
        n: 1,
    }];
    let found = loss_areas(&losses(&ch), RUN, near, WIDTH);
    assert_place(&found, (672.0, 1000.0), [true, false]);
    // 1 px of time is drawn as wide as its two lines
    let long = (0, 10_000 * MS);
    let narrow = areas(&lost, long, (0, 10_000));
    assert_place(&narrow, (1.0, 1.0 + MIN_LOSS_PX), [true; 2]);
}

#[test]
fn two_losses_side_by_side_are_two_areas_until_they_meet() {
    let lost = [(Some(10), Some(20), 1), (Some(20), Some(21), 2)];
    let two = areas(&lost, RUN, (0, 100));
    let texts: Vec<String> = two.iter().map(|a| a.hover_text(Some(Net::B))).collect();
    assert_eq!(
        texts,
        [
            "Link of network B lost once between 10.000 ms and 20.000 ms",
            "Link of network B lost 2 times between 20.000 ms and 21.000 ms",
        ]
    );
    assert!(two[0].right < two[1].left, "the frame between: {two:?}");
    let one = areas(&lost, (0, 10_000 * MS), (0, 10_000));
    let [one] = one.as_slice() else {
        panic!("one area: {one:?}");
    };
    assert_eq!(
        one.hover_text(Some(Net::B)),
        "Link of network B lost 3 times between 10.000 ms and 21.000 ms"
    );
}

#[test]
fn a_loss_after_the_last_frame_reaches_to_the_end_and_is_always_seen() {
    let lost = [(Some(60), None, 2)];
    let found = areas(&lost, RUN, (0, 100));
    assert_place(&found, (602.0, 1000.0), [true, false]);
    assert_eq!(
        found[0].hover_text(Some(Net::A)),
        "Link of network A lost 2 times after 60.000 ms"
    );
    assert_eq!(areas(&lost, RUN, (0, 50)), []);
    // the run ends with that frame
    let ends = areas(&lost, (0, 60 * MS + 6_720), (0, 60));
    assert_place(&ends, (WIDTH - MIN_LOSS_PX, WIDTH), [true, false]);
}

#[test]
fn a_loss_before_the_first_frame_reaches_to_the_start_and_is_always_seen() {
    let lost = [(None, Some(10), 1)];
    let found = areas(&lost, RUN, (0, 100));
    assert_place(&found, (0.0, 100.0), [false, true]);
    assert_eq!(
        found[0].hover_text(Some(Net::B)),
        "Link of network B lost once before 10.000 ms"
    );
    let starts = areas(&lost, (10 * MS, 100 * MS), (10, 100));
    assert_place(&starts, (0.0, MIN_LOSS_PX), [false, true]);
    // a recording without a frame
    let mut empty = channel(Net::B, Vec::new());
    empty.link_losses = vec![LinkLoss {
        from_ns: None,
        to_ns: None,
        n: 1,
    }];
    let view = ViewWindow {
        v0_ns: 0,
        span_ns: 2_000,
    };
    let found = loss_areas(&losses(&empty), (0, 2_000), view, WIDTH);
    assert_place(&found, (0.0, WIDTH), [false; 2]);
    assert_eq!(
        found[0].hover_text(Some(Net::B)),
        "Link of network B lost once"
    );
    assert_eq!(found[0].hover_text(None), "Link lost once");
}

#[test]
fn the_words_stand_in_the_middle_where_they_fit() {
    let lost = [(Some(10), Some(20), 1)];
    let [a] = areas(&lost, RUN, (0, 100))[..] else {
        panic!("one area");
    };
    let x = a.words_x(50.0).expect("room for 50 px in 98");
    assert!((x + 25.0 - 151.0).abs() < 0.1, "{x}");
    assert_eq!(a.words_x(90.0), None);
}
