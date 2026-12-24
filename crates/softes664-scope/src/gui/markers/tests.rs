// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
use super::*;
use crate::gui::timeline::tests::came_back::{came_back, slots_on_the_way_back};
use scope_core::model::{Channel, CopySkew, Fit, Frame, FrameKind, Meta, Net, Slot, VlRow};

#[test]
fn snap_tolerance_is_six_px() {
    // 20 ms over 1200 px: 16 667 ns per px
    assert_eq!(snap_tolerance_ns(20_000_000, 1_200.0), 100_000);
    assert_eq!(snap_tolerance_ns(2_000, 1_200.0), 10);
    assert_eq!(snap_tolerance_ns(2_000, 0.0), 0);
}

#[test]
fn frame_edges_split_like_the_box() {
    // 60 captured bytes at 100 Mb/s: 84 bytes on the wire, 80 ns per byte
    assert_eq!(
        frame_edges(1_000, Some(6_720), 60),
        [1_000, 1_000 + 72 * 80, 1_000 + 6_720]
    );
    assert_eq!(frame_edges(1_000, None, 60), [1_000; 3]);
    assert_eq!(frame_edges(1_000, Some(0), 60), [1_000; 3]);
}

#[test]
fn markers_difference_sign() {
    let mut m = Markers::default();
    assert!(m.is_empty());
    assert_eq!(m.diff(), None);
    m.set(Which::M1, 1_000, None);
    assert_eq!(m.diff(), None, "M2 not set");
    m.set(Which::M2, 3_500, None);
    assert_eq!(m.diff(), Some(2_500), "M2 right of M1: positive");
    m.set(Which::M1, 5_000, None);
    assert_eq!(m.diff(), Some(-1_500), "M2 left of M1: negative");
    assert_eq!(fmt_markers_diff(&m), "−1.500 us");
    m.clear();
    assert!(m.is_empty());
    assert_eq!(fmt_markers_diff(&m), UNSET);
}

#[test]
fn set_makes_the_marker_active_and_keeps_its_row() {
    let mut m = Markers::default();
    assert_eq!(m.active, Which::M1);
    m.set(Which::M2, 5, Some(RowKind::Vl(0, 1)));
    assert_eq!(
        (m.m2, m.m2_row, m.active),
        (Some(5), Some(RowKind::Vl(0, 1)), Which::M2)
    );
    assert_eq!((m.m1, m.m1_row), (None, None));
    m.set(Which::M1, 7, Some(RowKind::Channel(1)));
    assert_eq!(
        (m.m1, m.m1_row, m.active),
        (Some(7), Some(RowKind::Channel(1)), Which::M1)
    );
    // a marker from the command line has no row
    m.set(Which::M1, 9, None);
    assert_eq!((m.m1, m.m1_row), (Some(9), None));
}

#[test]
fn toggle_active_and_clear() {
    let mut m = Markers::default();
    m.toggle_active();
    assert_eq!(m.active, Which::M2);
    m.toggle_active();
    assert_eq!(m.active, Which::M1);
    m.set(Which::M2, 5, Some(RowKind::Channel(0)));
    m.set(Which::M1, 3, None);
    m.toggle_active();
    m.clear();
    assert_eq!(m, Markers::default());
    assert!(m.is_empty());
}

#[test]
fn diff_at_the_ends_of_the_range_does_not_overflow() {
    let mut m = Markers::default();
    m.set(Which::M1, i64::MIN, None);
    m.set(Which::M2, i64::MAX, None);
    assert_eq!(m.diff(), Some(i128::from(u64::MAX)));
    assert_eq!(fmt_markers_diff(&m), "18446744073709.551 615 ms");
    m.set(Which::M1, i64::MAX, None);
    m.set(Which::M2, i64::MIN, None);
    assert_eq!(m.diff(), Some(-i128::from(u64::MAX)));
    assert_eq!(fmt_markers_diff(&m), "−18446744073709.551 615 ms");
}

#[test]
fn diff_formatting_ns_us_ms() {
    assert_eq!(fmt_diff(0), "0 ns");
    assert_eq!(fmt_diff(640), "640 ns");
    assert_eq!(fmt_diff(-999), "−999 ns");
    assert_eq!(fmt_diff(1_000), "1.000 us");
    assert_eq!(fmt_diff(-12_345), "−12.345 us");
    assert_eq!(fmt_diff(999_999), "999.999 us");
    assert_eq!(fmt_diff(1_000_000), "1.000 000 ms");
    assert_eq!(fmt_diff(4_000_120), "4.000 120 ms");
    assert_eq!(fmt_diff(-5_123_456_789), "−5123.456 789 ms");
}

#[test]
fn marker_text() {
    assert_eq!(fmt_marker(None), UNSET);
    assert_eq!(fmt_marker(Some(12_402_000)), "12.402 000 ms");
}

// ---------------------------------------------------------------- hand-built runs

/// A VL frame of 60 captured bytes, 6.72 us on the wire (FCS end 5.76 us after the start).
fn frame(t_ns: i64, vl: u16, wire_ns: Option<i64>) -> Frame {
    Frame {
        t_ns,
        wire_ns,
        captured: 60,
        bytes: 0..0,
        kind: FrameKind::Data,
        net: Some(Net::A),
        net_from_iface: false,
        vl,
        sn: 0,
        ip_id: 0,
        frag_off: 0,
        more_frags: false,
        frag_k: 1,
        frag_n: 1,
        udp: None,
        slot: None,
        late_ns: Some(0),
        twin: None,
        copy_skew_ns: None,
        from_host: false,
    }
}

const WIRE: Option<i64> = Some(6_720);
const TO_FCS: i64 = 5_760;

fn slot(t_ns: i64) -> Slot {
    Slot {
        t_ns,
        period: 0,
        entry: 0,
        frame: None,
        outside: false,
    }
}

/// A channel with VL rows `(vl, frame indices, slot times)`.
fn channel(net: Net, frames: Vec<Frame>, vls: &[(u16, Vec<u32>, Vec<i64>)]) -> Channel {
    Channel {
        net,
        iface: format!("if{net:?}"),
        fit: Some(Fit {
            offset_ns: 0,
            drift_ppm: 0.0,
            spread_ns: 0,
            entry: 0,
        }),
        frames,
        vls: vls
            .iter()
            .map(|(vl, fr, slots)| VlRow {
                vl_id: *vl,
                bag_ns: 1_000_000,
                lmax: 128,
                slots: slots.iter().map(|&t| slot(t)).collect(),
                frames: fr.clone(),
            })
            .collect(),
        data: Vec::new(),
        twins: None,
        ends: scope_core::model::Ends::default(),
    }
}

fn run(channels: Vec<Channel>) -> Run {
    Run {
        meta: Meta::default(),
        table: None,
        channels,
        warnings: Vec::new(),
        stats: None,
        table_file: None,
        origin_channel: None,
        copy_skew: CopySkew::NotApplicable,
        periods_used: false,
    }
}

/// Channel 0 (A): VL 17 frames at 1 us and 30 us (the second of unknown wire time) with slots at
/// 0 and 29 us; VL 18 frame at 12 us with a slot at 11.5 us. Channel 1 (B): VL 17 frame at
/// 20 us, slot at 19 us.
fn two_channels() -> (Run, TimelineIndex) {
    let a = channel(
        Net::A,
        vec![
            frame(1_000, 17, WIRE),
            frame(12_000, 18, WIRE),
            frame(30_000, 17, None),
        ],
        &[
            (17, vec![0, 2], vec![0, 29_000]),
            (18, vec![1], vec![11_500]),
        ],
    );
    let b = channel(
        Net::B,
        vec![frame(20_000, 17, WIRE)],
        &[(17, vec![0], vec![19_000])],
    );
    let r = run(vec![a, b]);
    let ix = TimelineIndex::new(&r);
    (r, ix)
}

/// 40 us over 1000 px: 40 ns per px, the snap tolerance 240 ns.
const VIEW: ViewWindow = ViewWindow {
    v0_ns: 0,
    span_ns: 40_000,
};
const W: f32 = 1_000.0;

// ---------------------------------------------------------------- place

/// The time [`super::place`] gives.
fn place(
    run: &Run,
    index: &TimelineIndex,
    row: Option<RowKind>,
    open: &[bool],
    view: ViewWindow,
    width_px: f32,
    pointer_ns: i64,
) -> i64 {
    super::place(run, index, row, open, view, width_px, pointer_ns).t_ns
}

#[test]
fn place_left_half_gives_the_start_right_half_the_fcs_end() {
    let (r, ix) = two_channels();
    let row = Some(RowKind::Channel(0));
    let at = |t| place(&r, &ix, row, &[true, true], VIEW, W, t);
    // the box of the frame at 1 us: x 25..193, its middle at 4.36 us
    assert_eq!(at(2_000), 1_000);
    assert_eq!(at(4_300), 1_000);
    assert_eq!(at(4_400), 1_000 + TO_FCS);
    assert_eq!(at(7_000), 1_000 + TO_FCS, "in the IFG part");
    // the same in its VL row
    assert_eq!(
        place(
            &r,
            &ix,
            Some(RowKind::Vl(0, 0)),
            &[true, true],
            VIEW,
            W,
            6_000
        ),
        1_000 + TO_FCS
    );
}

#[test]
fn place_takes_the_nearest_box_within_the_snap_tolerance() {
    let (r, ix) = two_channels();
    let row = Some(RowKind::Channel(0));
    let at = |t| place(&r, &ix, row, &[true, true], VIEW, W, t);
    // 4.5 px right of the box (its end at 7.72 us): the end of the FCS
    assert_eq!(at(7_900), 1_000 + TO_FCS);
    // 7.5 px right of it: nothing near, the raw time
    assert_eq!(at(8_020), 8_020);
    // 5 px left of the box at 12 us: its start
    assert_eq!(at(11_800), 12_000);
}

#[test]
fn place_between_frames_snaps_to_the_row_slots_only() {
    let (r, ix) = two_channels();
    let open = [true, true];
    // 1.25 px from the VL 18 slot, 13.75 px from the frame box
    assert_eq!(
        place(&r, &ix, Some(RowKind::Vl(0, 1)), &open, VIEW, W, 11_450),
        11_500
    );
    // a channel row draws no slots; the VL 17 row does not hold that slot
    assert_eq!(
        place(&r, &ix, Some(RowKind::Channel(0)), &open, VIEW, W, 11_450),
        11_450
    );
    assert_eq!(
        place(&r, &ix, Some(RowKind::Vl(0, 0)), &open, VIEW, W, 11_450),
        11_450
    );
    // a slot out of tolerance (7.5 px), the box 5 px away: the box wins
    assert_eq!(
        place(&r, &ix, Some(RowKind::Vl(0, 1)), &open, VIEW, W, 11_800),
        12_000
    );
}

#[test]
fn place_with_an_unknown_wire_time_gives_the_start() {
    let (r, ix) = two_channels();
    // the frame at 30 us is a 2 px box at x 750..752; its right half
    for t in [30_000, 30_040, 30_070] {
        assert_eq!(
            place(&r, &ix, Some(RowKind::Vl(0, 0)), &[true, true], VIEW, W, t),
            30_000,
            "{t}"
        );
    }
}

#[test]
fn place_without_a_row_uses_all_open_channels() {
    let (r, ix) = two_channels();
    // the B frame at 20 us, left half
    assert_eq!(
        place(&r, &ix, None, &[false, false], VIEW, W, 20_100),
        20_000
    );
    assert_eq!(
        place(
            &r,
            &ix,
            Some(RowKind::Channel(0)),
            &[true, true],
            VIEW,
            W,
            20_100
        ),
        20_100
    );
    // the B slot at 19 us is drawn only when channel B is open
    assert_eq!(
        place(&r, &ix, None, &[false, false], VIEW, W, 19_050),
        19_050
    );
    assert_eq!(
        place(&r, &ix, None, &[false, true], VIEW, W, 19_050),
        19_000
    );
    // the A frame at 1 us, right half
    assert_eq!(
        place(&r, &ix, None, &[false, false], VIEW, W, 6_000),
        1_000 + TO_FCS
    );
}

#[test]
fn place_hits_minimum_width_boxes_where_they_are_drawn() {
    // 2 s over 1000 px: frames at 0 and 1 ms are 2 px boxes at x 0..2 and 0.5..2.5
    let a = channel(
        Net::A,
        vec![frame(0, 17, WIRE), frame(1_000_000, 17, WIRE)],
        &[(17, vec![0, 1], Vec::new())],
    );
    let r = run(vec![a]);
    let ix = TimelineIndex::new(&r);
    let v = ViewWindow {
        v0_ns: 0,
        span_ns: 2_000_000_000,
    };
    let row = Some(RowKind::Vl(0, 0));
    let at = |x: f32| place(&r, &ix, row, &[true], v, W, v.t_of(x, W));
    // only the first box: its left half
    assert_eq!(at(0.2), 0);
    // both boxes: the later one, drawn on top; left of its middle (1.5)
    assert_eq!(at(1.0), 1_000_000);
    // the later box only, its right half
    assert_eq!(at(2.4), 1_000_000 + TO_FCS);
    // one frame: its box covers x 0..2, far beyond its 6.72 us on the wire
    let one = run(vec![channel(
        Net::A,
        vec![frame(0, 17, WIRE)],
        &[(17, vec![0], Vec::new())],
    )]);
    let ix1 = TimelineIndex::new(&one);
    assert_eq!(
        place(&one, &ix1, row, &[true], v, W, v.t_of(1.9, W)),
        TO_FCS
    );
}

// ---------------------------------------------------------------- step

#[test]
fn step_moves_over_start_and_fcs_end_edges_of_the_row() {
    let (r, ix) = two_channels();
    let row = Some(RowKind::Vl(0, 0));
    let fwd = |t| step(&r, &ix, row, t, true);
    let back = |t| step(&r, &ix, row, t, false);
    // VL 17 row of A: 1 us, its FCS end, 30 us (unknown wire time: the start only)
    assert_eq!(fwd(0), Some(1_000));
    assert_eq!(fwd(1_000), Some(1_000 + TO_FCS));
    assert_eq!(fwd(1_000 + TO_FCS), Some(30_000));
    assert_eq!(back(30_000), Some(1_000 + TO_FCS));
    assert_eq!(back(1_000 + TO_FCS), Some(1_000));
    assert_eq!(back(5_000), Some(1_000));
    // the channel row holds the VL 18 frame too
    assert_eq!(
        step(&r, &ix, Some(RowKind::Channel(0)), 1_000 + TO_FCS, true),
        Some(12_000)
    );
    assert_eq!(
        step(&r, &ix, Some(RowKind::Channel(0)), 30_000, false),
        Some(12_000 + TO_FCS)
    );
}

#[test]
fn step_gives_none_at_the_ends_of_the_row() {
    let (r, ix) = two_channels();
    let row = Some(RowKind::Vl(0, 0));
    assert_eq!(step(&r, &ix, row, 30_000, true), None);
    assert_eq!(step(&r, &ix, row, 1_000, false), None);
    assert_eq!(step(&r, &ix, row, -5, false), None);
    assert_eq!(
        step(&r, &ix, Some(RowKind::Vl(1, 0)), 20_000 + TO_FCS, true),
        None
    );
}

#[test]
fn step_without_a_row_uses_all_channels() {
    let (r, ix) = two_channels();
    assert_eq!(step(&r, &ix, None, 12_000 + TO_FCS, true), Some(20_000));
    assert_eq!(step(&r, &ix, None, 20_000, true), Some(20_000 + TO_FCS));
    assert_eq!(step(&r, &ix, None, 30_000, false), Some(20_000 + TO_FCS));
    assert_eq!(step(&r, &ix, None, 30_000, true), None);
}

#[test]
fn step_finds_an_fcs_end_behind_a_later_start() {
    // a long frame (100 us) and a short one starting inside it: the long one's FCS end comes
    // after the short one's edges
    let long = Frame {
        captured: 1_000,
        ..frame(0, 17, Some(100_000))
    };
    let a = channel(
        Net::A,
        vec![long, frame(10_000, 18, WIRE)],
        &[(17, vec![0], Vec::new()), (18, vec![1], Vec::new())],
    );
    let r = run(vec![a]);
    let ix = TimelineIndex::new(&r);
    let fcs = frame_edges(0, Some(100_000), 1_000)[1];
    let row = Some(RowKind::Channel(0));
    assert_eq!(step(&r, &ix, row, 10_000 + TO_FCS, true), Some(fcs));
    assert_eq!(step(&r, &ix, row, fcs + 1, false), Some(fcs));
    assert_eq!(step(&r, &ix, row, fcs, false), Some(10_000 + TO_FCS));
}

// ---------------------------------------------------------------- edge sign

#[test]
fn edge_at_names_the_start_or_fcs_end_a_marker_is_on() {
    let (r, ix) = two_channels();
    let vl17 = RowKind::Vl(0, 0);
    let at = |row, t| edge_at(&r, &ix, row, t);
    assert_eq!(at(vl17, 1_000), Some(Edge::Start));
    assert_eq!(at(vl17, 1_000 + TO_FCS), Some(Edge::End));
    // the end of the IFG is no edge the arrows step to
    assert_eq!(at(vl17, 1_000 + WIRE.unwrap()), None);
    // inside the frame, between frames, before the first
    assert_eq!(at(vl17, 1_001), None);
    assert_eq!(at(vl17, 5_000), None);
    assert_eq!(at(vl17, -1), None);
    // unknown wire time: the start is the only edge
    assert_eq!(at(vl17, 30_000), Some(Edge::Start));
    // the VL 18 frame is in the channel row, not in the VL 17 row
    assert_eq!(at(RowKind::Channel(0), 12_000 + TO_FCS), Some(Edge::End));
    assert_eq!(at(vl17, 12_000 + TO_FCS), None);
    // a row the run does not have
    assert_eq!(at(RowKind::Vl(0, 9), 1_000), None);
}

#[test]
fn edge_at_finds_an_fcs_end_behind_a_later_start() {
    let long = Frame {
        captured: 1_000,
        ..frame(0, 17, Some(100_000))
    };
    let a = channel(
        Net::A,
        vec![long, frame(10_000, 18, WIRE)],
        &[(17, vec![0], Vec::new()), (18, vec![1], Vec::new())],
    );
    let r = run(vec![a]);
    let ix = TimelineIndex::new(&r);
    let fcs = frame_edges(0, Some(100_000), 1_000)[1];
    assert_eq!(edge_at(&r, &ix, RowKind::Channel(0), fcs), Some(Edge::End));
}

/// Channel A with VL 17 frames at 1 us and 30 us and a VL 18 frame at 12 us between them.
fn vl_17_and_18() -> (Run, TimelineIndex) {
    let a = channel(
        Net::A,
        vec![
            frame(1_000, 17, WIRE),
            frame(12_000, 18, WIRE),
            frame(30_000, 17, WIRE),
        ],
        &[(17, vec![0, 2], Vec::new()), (18, vec![1], Vec::new())],
    );
    let r = run(vec![a]);
    let ix = TimelineIndex::new(&r);
    (r, ix)
}

#[test]
fn arrows_step_in_the_vl_row_of_the_marker_frame_else_the_row_it_was_placed_in() {
    let (r, ix) = vl_17_and_18();
    let ch = Some(RowKind::Channel(0));
    let vl17 = Some(RowKind::Vl(0, 0));
    let vl18 = Some(RowKind::Vl(0, 1));
    // key 1 over the VL 17 frame at 1 us in the channel row: on that frame, its VL row kept
    let p = super::place(&r, &ix, ch, &[false], VIEW, W, 4_400);
    assert_eq!(
        p,
        Placed {
            t_ns: 1_000 + TO_FCS,
            frame_row: vl17
        }
    );
    let mut m = Markers::default();
    m.set_placed(Which::M1, p, ch);
    // the selection does not override the marker's row; the VL 18 frame is skipped
    assert_eq!(m.step_active(&r, &ix, vl18, true), Some(30_000));
    assert_eq!(step(&r, &ix, ch, p.t_ns, true), Some(12_000), "channel row");
    // between frames in the channel row (no frame behind it): the channel row, even with a
    // frame selected
    let p = super::place(&r, &ix, ch, &[false], VIEW, W, 20_000);
    assert_eq!(p.frame_row, None);
    m.set_placed(Which::M2, p, ch);
    assert_eq!(m.step_active(&r, &ix, vl18, false), Some(12_000 + TO_FCS));
    assert_eq!(m.get(Which::M2).1, ch);
}

#[test]
fn each_marker_keeps_its_own_vl_row() {
    let (r, ix) = vl_17_and_18();
    let ch = Some(RowKind::Channel(0));
    let vl17 = Some(RowKind::Vl(0, 0));
    let vl18 = Some(RowKind::Vl(0, 1));
    let mut m = Markers::default();
    // key 1 over the VL 17 frame at 1 us, key 2 over the VL 18 frame at 12 us, both in the
    // channel row
    m.set_placed(
        Which::M1,
        super::place(&r, &ix, ch, &[false], VIEW, W, 4_400),
        ch,
    );
    m.set_placed(
        Which::M2,
        super::place(&r, &ix, ch, &[false], VIEW, W, 12_100),
        ch,
    );
    assert_eq!(m.get(Which::M1), (Some(1_000 + TO_FCS), vl17));
    assert_eq!(m.get(Which::M2), (Some(12_000), vl18));
    // M2 is active: only M2 moves, over the VL 18 edges
    assert_eq!(m.step_active(&r, &ix, None, true), Some(12_000 + TO_FCS));
    assert_eq!(
        m.step_active(&r, &ix, None, true),
        None,
        "no VL 18 edge after"
    );
    assert_eq!(m.get(Which::M2), (Some(12_000 + TO_FCS), vl18));
    assert_eq!(m.get(Which::M1), (Some(1_000 + TO_FCS), vl17));
    // Tab: only M1 moves, over the VL 17 edges, skipping the VL 18 frame
    m.toggle_active();
    assert_eq!(m.step_active(&r, &ix, vl18, true), Some(30_000));
    assert_eq!(m.get(Which::M1), (Some(30_000), vl17));
    assert_eq!(m.get(Which::M2), (Some(12_000 + TO_FCS), vl18));
    // a drag of M1 onto the VL 18 frame changes only M1's row
    m.set_placed(
        Which::M1,
        super::place(&r, &ix, ch, &[false], VIEW, W, 12_100),
        ch,
    );
    assert_eq!(m.get(Which::M1), (Some(12_000), vl18));
    assert_eq!(m.get(Which::M2), (Some(12_000 + TO_FCS), vl18));
}

#[test]
fn a_marker_with_no_row_binds_to_the_selection_at_its_first_step() {
    let (r, ix) = vl_17_and_18();
    let vl17 = Some(RowKind::Vl(0, 0));
    let vl18 = Some(RowKind::Vl(0, 1));
    let mut m = Markers::default();
    // from the command line: no row; the VL 18 frame selected
    m.set(Which::M1, 0, None);
    assert_eq!(m.step_active(&r, &ix, vl18, true), Some(12_000));
    assert_eq!(m.get(Which::M1), (Some(12_000), vl18));
    // a later selection does not rebind it
    assert_eq!(m.step_active(&r, &ix, vl17, true), Some(12_000 + TO_FCS));
    assert_eq!(m.get(Which::M1), (Some(12_000 + TO_FCS), vl18));
    // no row and no selection: all channels, still unbound
    m.set(Which::M2, 0, None);
    assert_eq!(m.step_active(&r, &ix, None, true), Some(1_000));
    assert_eq!(m.get(Which::M2), (Some(1_000), None));
}

#[test]
fn vl_row_of_finds_the_frame_row() {
    let (_, ix) = vl_17_and_18();
    assert_eq!(vl_row_of(&ix, 0, 1), Some(RowKind::Vl(0, 1)));
    assert_eq!(vl_row_of(&ix, 0, 2), Some(RowKind::Vl(0, 0)));
    assert_eq!(vl_row_of(&ix, 0, 9), None);
    assert_eq!(vl_row_of(&ix, 3, 0), None);
}

// ---------------------------------------------------------------- tx_100

#[test]
fn tx100_place_snaps_to_slot_and_frame_end() {
    let path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/data/tx_100.pcap");
    let run = scope_file::open::open(&path).expect("tx_100 opens");
    let ix = TimelineIndex::new(&run);
    let ch = &run.channels[0];
    let row = Some(RowKind::Vl(0, 0));
    let open = [true];
    let slot = ch.vls[0].slots[3].t_ns;
    let f = &ch.frames[ch.vls[0].frames[3] as usize];
    // 2 us over 1000 px around the slot: 2 ns per px, tolerance 12 ns
    let v = ViewWindow {
        v0_ns: slot - 1_000,
        span_ns: 2_000,
    };
    assert!(f.t_ns - slot > 100, "the frame starts well after its slot");
    assert_eq!(place(&run, &ix, row, &open, v, W, slot + 7), slot);
    assert_eq!(place(&run, &ix, row, &open, v, W, slot - 7), slot);
    // just right of the frame's box, at a 20 us view: the end of the FCS
    let v = ViewWindow {
        v0_ns: f.t_ns - 10_000,
        span_ns: 20_000,
    };
    let wire = f.wire_ns.expect("speed known");
    let fcs = frame_edges(f.t_ns, f.wire_ns, f.captured)[1];
    assert_eq!(place(&run, &ix, row, &open, v, W, f.t_ns + wire + 3), fcs);
    // far from everything (before the run): raw time kept
    let v = ViewWindow {
        v0_ns: -20_000_000,
        span_ns: 2_000,
    };
    assert_eq!(place(&run, &ix, row, &open, v, W, -19_999_000), -19_999_000);
}

#[test]
fn grab_takes_the_nearer_marker_in_reach() {
    // 1 000 ns over 1 000 px: 1 px per ns
    let view = ViewWindow {
        v0_ns: 0,
        span_ns: 1_000,
    };
    let mut m = Markers::default();
    assert_eq!(grab(&m, view, 1_000.0, 100.0, 4.0), None, "no markers");
    m.set(Which::M1, 100, None);
    m.set(Which::M2, 108, None);
    assert_eq!(grab(&m, view, 1_000.0, 103.0, 4.0), Some(Which::M1));
    assert_eq!(grab(&m, view, 1_000.0, 105.0, 4.0), Some(Which::M2));
    assert_eq!(grab(&m, view, 1_000.0, 120.0, 4.0), None, "out of reach");
    assert_eq!(grab(&m, view, 1_000.0, 94.0, 6.0), Some(Which::M1));
}

#[test]
fn grab_prefers_the_active_marker_and_skips_markers_out_of_view() {
    let view = ViewWindow {
        v0_ns: 0,
        span_ns: 1_000,
    };
    let mut m = Markers::default();
    m.set(Which::M2, 200, None);
    m.set(Which::M1, 200, None);
    assert_eq!(grab(&m, view, 1_000.0, 200.0, 4.0), Some(Which::M1));
    m.toggle_active();
    assert_eq!(grab(&m, view, 1_000.0, 200.0, 4.0), Some(Which::M2));
    m.set(Which::M1, -2, None);
    m.set(Which::M2, 1_002, None);
    assert_eq!(
        grab(&m, view, 1_000.0, 0.0, 4.0),
        None,
        "M1 left of the view"
    );
    assert_eq!(
        grab(&m, view, 1_000.0, 1_000.0, 4.0),
        None,
        "M2 right of it"
    );
}

#[test]
fn get_returns_time_and_row() {
    let mut m = Markers::default();
    assert_eq!(m.get(Which::M1), (None, None));
    m.set(Which::M2, 7, Some(RowKind::Vl(0, 1)));
    assert_eq!(m.get(Which::M2), (Some(7), Some(RowKind::Vl(0, 1))));
    assert_eq!(m.get(Which::M1), (None, None));
}

#[test]
fn a_marker_finds_every_slot_when_the_channel_came_back_to_its_time() {
    let r = came_back();
    let mut found = 0;
    for row in &r.channels[0].vls {
        for s in slots_on_the_way_back(row) {
            for by in [-900, 0, 900] {
                let at = nearest_slot(&row.slots, s.t_ns + by, 1_000);
                assert_eq!(at, Some(s.t_ns), "VL {} {by} ns beside", row.vl_id);
            }
            found += 1;
        }
    }
    assert!(found > 30, "{found}");
}
