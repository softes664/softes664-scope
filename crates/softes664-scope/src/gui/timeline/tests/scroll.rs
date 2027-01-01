// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The scroll bar of the rows.

use super::*;

#[test]
fn track_click_pages_above_and_below_the_thumb() {
    // thumb 30 px tall, 100 px from the top of the track
    let thumb = (100.0, 30.0);
    assert_eq!(track_click(0.0, thumb), TrackClick::Above);
    assert_eq!(track_click(99.9, thumb), TrackClick::Above);
    assert_eq!(track_click(100.0, thumb), TrackClick::OnThumb);
    assert_eq!(track_click(115.0, thumb), TrackClick::OnThumb);
    assert_eq!(
        track_click(130.0, thumb),
        TrackClick::OnThumb,
        "bottom edge"
    );
    assert_eq!(track_click(130.1, thumb), TrackClick::Below);
    assert_eq!(track_click(400.0, thumb), TrackClick::Below);
}

#[test]
fn thumb_none_when_the_content_fits_or_no_view() {
    assert_eq!(thumb(0.0, 200.0, 200.0), None);
    assert_eq!(thumb(0.0, 150.0, 200.0), None);
    assert_eq!(thumb(0.0, 100.0, 0.0), None);
}

#[test]
fn thumb_at_start_middle_and_end() {
    // 1000 px of rows in a 200 px view: thumb 40 px, travel 160 px
    assert_eq!(thumb(0.0, 1000.0, 200.0), Some((0.0, 40.0)));
    assert_eq!(thumb(400.0, 1000.0, 200.0), Some((80.0, 40.0)));
    assert_eq!(thumb(800.0, 1000.0, 200.0), Some((160.0, 40.0)));
}

#[test]
fn thumb_has_a_minimum_height_and_clamps_the_scroll() {
    // 40 px would be too small to grab: the minimum applies, travel shrinks with it
    let (top, h) = thumb(0.0, 100_000.0, 200.0).unwrap();
    assert_eq!((top, h), (0.0, THUMB_MIN_H));
    let (end, _) = thumb(99_800.0, 100_000.0, 200.0).unwrap();
    assert_eq!(end, 200.0 - THUMB_MIN_H);
    assert_eq!(thumb(-5.0, 1000.0, 200.0).unwrap().0, 0.0);
    assert_eq!(thumb(900.0, 1000.0, 200.0).unwrap().0, 160.0);
}

#[test]
fn scroll_for_drag_is_the_inverse_of_thumb() {
    for scroll in [0.0_f32, 400.0, 800.0] {
        let (top, _) = thumb(scroll, 1000.0, 200.0).unwrap();
        let back = scroll_for_drag(top, 1000.0, 200.0);
        assert!((back - scroll).abs() < 1e-3, "{scroll} -> {back}");
    }
}

#[test]
fn scroll_for_drag_clamps_to_the_rows() {
    assert_eq!(scroll_for_drag(-10.0, 1000.0, 200.0), 0.0);
    assert_eq!(scroll_for_drag(500.0, 1000.0, 200.0), 800.0);
    assert_eq!(scroll_for_drag(80.0, 200.0, 200.0), 0.0);
}
