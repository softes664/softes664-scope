// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
use super::super::walk::Place;
use super::*;

const MS: i64 = 1_000_000;

/// A frame of VL row `row` in its slot at `e_ns`, `off` ns from it.
fn seat(row: u16, e_ns: i64, off: f64) -> Seat {
    let place = Place {
        e_ns,
        entry: row,
        period: 0,
    };
    Seat { place, row, off }
}

/// The groups of the VLs of `frames` and one frame without a slot, the allowed jitter 100 us.
fn groups(frames: &[Seat]) -> Vec<Lsq> {
    let frames: Vec<Option<Seat>> = frames.iter().copied().map(Some).chain([None]).collect();
    of_vls(&frames, 100_000.0)
}

/// The slope of the offsets of `frames` in their [`groups`], ppm.
fn ppm(frames: &[Seat]) -> Option<f64> {
    common_slope(&groups(frames)).map(|b| b * 1e6)
}

/// The line of the points of `l`, with slope 1 when all `x` are equal.
fn line_of(l: &Lsq) -> Option<Line> {
    l.with_slope(common_slope(&[*l]).unwrap_or(1.0))
}

#[test]
fn slope_of_one_group_is_the_least_squares_line() {
    let mut l = Lsq::default();
    l.extend([0.0, 1e9, 2e9, 3e9].map(|x| (x, 5.0 + x * (1.0 + 2e-6))));
    let line = line_of(&l).unwrap();
    assert!((line.a - 5.0).abs() < 1e-3, "{line:?}");
    assert!(((line.b - 1.0) * 1e6 - 2.0).abs() < 1e-9, "{line:?}");
}

#[test]
fn slope_of_points_at_one_time_is_one() {
    let mut l = Lsq::default();
    assert_eq!(line_of(&l), None);
    l.extend([(3.0, 10.0), (3.0, 12.0)]);
    assert_eq!(line_of(&l), Some(Line { a: 8.0, b: 1.0 }));
    assert_eq!(common_slope(&[l]), None);
    assert_eq!(common_slope(&[]), None);
}

#[test]
fn slope_is_not_tilted_by_a_step() {
    // 50 ppm, and 2 ms later from 200 ms on
    let off = |t: i64| t as f64 * 50e-6 + if t < 200 * MS { 0.0 } else { 2e6 };
    let frames: Vec<_> = (0..100)
        .map(|k| seat(0, 4 * k * MS, off(4 * k * MS)))
        .collect();
    assert_eq!(groups(&frames).len(), 2);
    let b = ppm(&frames).unwrap();
    assert!((b - 50.0).abs() < 1e-6, "{b}");
}

#[test]
fn slope_is_not_tilted_by_a_late_frame_nor_by_a_vl_always_late() {
    let off = |t: i64| t as f64 * -100e-6;
    let mut frames: Vec<_> = (0..20)
        .map(|k| seat(0, 4 * k * MS, off(4 * k * MS)))
        .collect();
    frames.extend((0..10).map(|k| seat(1, (8 * k + 1) * MS, off((8 * k + 1) * MS) + 300_000.0)));
    frames[19].off += 1_900_000.0;
    let b = ppm(&frames).unwrap();
    assert!((b + 100.0).abs() < 1e-6, "{b}");
}

#[test]
fn slope_groups_follow_the_order_of_the_table() {
    // the late frame comes after the next one of its VL
    let frames = [
        seat(0, 0, 0.0),
        seat(0, 8 * MS, 0.0),
        seat(0, 4 * MS, 6e6),
        seat(0, 12 * MS, 0.0),
    ];
    assert_eq!(groups(&frames).len(), 3);
    assert_eq!(ppm(&frames), Some(0.0));
}
