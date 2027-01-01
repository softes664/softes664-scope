// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
use super::schedule::{due, layer};
use super::*;

/// 1 ms over 1000 px: 1 us per px.
const VIEW: ViewWindow = ViewWindow {
    v0_ns: 0,
    span_ns: 1_000_000,
};
const WIDTH: f32 = 1_000.0;

/// The entries of a VL of 128 bytes at `speed_mbps`: those that are a fault, then the others.
fn empty(missed: &[i64], others: &[i64], speed_mbps: u32) -> Empty {
    let of = |times: &[i64], fault| times.iter().map(move |&t| due(t, None, fault)).collect();
    let dues: [Vec<Due>; 2] = [of(missed, true), of(others, false)];
    Empty::new(&dues.concat(), 128, speed_mbps)
}

/// Left edge, rounded to px, and colour of each silhouette of `rows` in [`VIEW`].
fn seen(rows: &[Empty]) -> Vec<(i64, bool)> {
    let found = silhouettes(rows, VIEW, WIDTH);
    let left = |s: &Silhouette| (s.x.0.round() as i64, s.missed);
    found.iter().map(left).collect()
}

#[test]
fn a_silhouette_is_as_long_as_the_longest_frame_at_the_speed_of_the_table() {
    // 128 bytes with the FCS and 8 of preamble; the IFG is no part of it
    for (speed, us) in [(100, 136.0 * 0.08), (10, 136.0 * 0.8)] {
        let found = silhouettes(&[empty(&[100_000], &[], speed)], VIEW, WIDTH);
        let [s] = found[..] else {
            panic!("{found:?}");
        };
        assert!((s.x.0 - 100.0).abs() < 0.01, "{s:?}");
        assert!((s.x.1 - s.x.0 - us).abs() < 0.05, "{s:?}");
    }
    // far away it is as wide as the least box of a frame
    let far = ViewWindow {
        v0_ns: 0,
        span_ns: 1_000_000_000,
    };
    let found = silhouettes(&[empty(&[500_000_000], &[], 100)], far, WIDTH);
    let [s] = found[..] else {
        panic!("{found:?}");
    };
    assert!((s.x.1 - s.x.0 - MIN_BOX_PX).abs() < 0.01, "{s:?}");
}

#[test]
fn a_pixel_column_has_one_silhouette_and_a_missed_one_wins_it() {
    let row = empty(&[100_300, 500_000], &[100_100, 100_200, 300_000], 100);
    assert_eq!(seen(&[row]), [(100, true), (300, false), (500, true)]);
    // the VLs of a channel share the columns of its row
    let vls = [
        empty(&[], &[200_100, 700_000], 100),
        empty(&[200_400], &[], 100),
    ];
    assert_eq!(seen(&vls), [(200, true), (700, false)]);
    assert_eq!(seen(&vls[..1]), [(200, false), (700, false)]);
}

#[test]
fn millions_of_entries_make_no_more_silhouettes_than_columns() {
    let all: Vec<i64> = (0..1_000_000).collect();
    let rows = [empty(&all, &all, 100), empty(&[], &all, 100)];
    // those that began before the view reach into it
    let view = ViewWindow {
        v0_ns: 500_000,
        span_ns: 500_000,
    };
    let found = silhouettes(&rows, view, WIDTH);
    assert!((1_000..=1_030).contains(&found.len()), "{}", found.len());
    assert!(found.iter().all(|s| s.missed));
}

#[test]
fn only_what_the_view_shows_is_made() {
    // the first ends 1 us before the view, the second reaches into it, the last begins behind it
    let rows = [empty(&[], &[-12_000, -5_000, 999_000, 1_000_001], 100)];
    let left = seen(&rows);
    assert_eq!(left.iter().map(|s| s.0).collect::<Vec<_>>(), [-5, 999]);
    let none = ViewWindow {
        v0_ns: 0,
        span_ns: 0,
    };
    assert_eq!(silhouettes(&rows, none, WIDTH), []);
    assert_eq!(silhouettes(&rows, VIEW, 0.0), []);
}

#[test]
fn the_bounds_take_in_the_schedule() {
    let frames = vec![frame(0, 0x11, 1), frame(50_000, 0x11, 2)];
    let a = channel(Net::A, frames);
    // the first frame came 2 us after its time; that of the last entry came far too early
    let entries = [
        (0, 0x11, Some((0, 2_000))),
        (30, 0x11, None),
        (90, 0x11, Some((1, -38_000))),
    ];
    let layer = layer(&a, &entries, &[1]);
    let index = ChannelIndex {
        looks: Vec::new(),
        all: RowIndex::new(0..2, &a, &[Look::Normal; 2]),
        vls: vec![RowIndex::new(0..2, &a, &[Look::Normal; 2])],
        empty: vec![Empty::new(layer.row(0), 128, 100)],
        layer: Some(layer),
        losses: Vec::new(),
        from_host: false,
    };
    assert_eq!(index.bounds((0, 56_720)), (-2_000, 88_000));
    let times: Vec<i64> = index.slots(0).iter().map(|d| d.t_ns).collect();
    assert_eq!(times, [-2_000, 28_000, 88_000]);
    assert_eq!(index.slots(1), []);
}
