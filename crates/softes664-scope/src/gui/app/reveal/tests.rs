// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! Tests of the reveal: the row choice, the window, the scroll and the tween.

use std::path::Path;

use egui::{Event, Pos2, Rect, Vec2};
use scope_core::model::FrameKind;

use super::*;
use crate::gui::app::Doc;

fn sabre() -> (std::path::PathBuf, Run) {
    let path =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/data/sabre_tx100.scope.pcapng");
    let run = scope_file::open(&path).expect("sabre capture");
    (path, run)
}

fn frame_target(run: &Run, channel: usize, frame: u32) -> Target {
    Target::Frame {
        channel,
        frame,
        t_ns: run.channels[channel].frames[frame as usize].t_ns,
    }
}

fn first(run: &Run, want: fn(&scope_core::model::Frame) -> bool) -> u32 {
    let i = run.channels[0].frames.iter().position(want).expect("frame");
    u32::try_from(i).unwrap()
}

#[test]
fn a_vl_frame_shows_in_its_vl_row_and_other_traffic_in_the_channel_row() {
    let (_, run) = sabre();
    let index = TimelineIndex::new(&run);
    let vl = first(&run, |f| matches!(f.kind, FrameKind::Data));
    let row = target_row(&index, &frame_target(&run, 0, vl));
    let RowKind::Vl(0, r) = row else {
        panic!("VL frame in {row:?}")
    };
    assert_eq!(
        run.channels[0].vls[r].vl_id,
        run.channels[0].frames[vl as usize].vl
    );
    let arp = first(&run, |f| matches!(f.kind, FrameKind::Other(_)));
    assert_eq!(
        target_row(&index, &frame_target(&run, 0, arp)),
        RowKind::Channel(0)
    );
    let slot = Target::Slot {
        channel: 0,
        vl_row: 2,
        slot: 5,
        t_ns: 0,
    };
    assert_eq!(target_row(&index, &slot), RowKind::Vl(0, 2));
}

#[test]
fn a_slot_target_below_the_view_scrolls_its_vl_row_into_view() {
    let (path, run) = sabre();
    let slots = &run.channels[0].vls[2].slots;
    let slot = u32::try_from(slots.len() / 2).unwrap();
    let t_ns = slots[slot as usize].t_ns;
    let mut app = App::blank();
    app.show(Doc::new(&path, run));
    app.open[0] = false;
    app.rows_h = Some(100.0);
    app.reveal(
        Target::Slot {
            channel: 0,
            vl_row: 2,
            slot,
            t_ns,
        },
        Reveal::Centre,
    );
    assert!(app.open[0], "the channel opens");
    let rows = app.row_layout();
    let row = rows.iter().find(|r| r.kind == RowKind::Vl(0, 2)).unwrap();
    assert!(row.top >= 100.0, "the row starts below the view");
    assert!(
        app.scroll_y <= row.top && row.top + row.height <= app.scroll_y + 100.0,
        "row {row:?} outside the scroll {}",
        app.scroll_y
    );
    let tw = app.tween.expect("an animated move");
    assert_eq!(tw.to_v0 + app.view.span_ns / 2, t_ns);
}

#[test]
fn follow_keeps_a_visible_frame_and_centres_one_outside() {
    let bounds = (0, 1_000_000_000);
    let view = ViewWindow {
        v0_ns: 10_000_000,
        span_ns: 2_000_000,
    };
    let inside = (10_500_000, 10_600_000);
    assert_eq!(goal_view(view, inside, Reveal::Follow, bounds), view);
    let centred = goal_view(view, inside, Reveal::Centre, bounds);
    assert_eq!(centred.span_ns, view.span_ns);
    assert_eq!(centred.v0_ns, 10_550_000 - 1_000_000);
    // crossing the right edge is not fully visible
    let crossing = (11_950_000, 12_050_000);
    let moved = goal_view(view, crossing, Reveal::Follow, bounds);
    assert_eq!(moved.span_ns, view.span_ns);
    assert_eq!(moved.v0_ns, 12_000_000 - 1_000_000);
    let start = goal_view(view, inside, Reveal::Start, bounds);
    assert_eq!(start, tl::jump_window(10_500_000, bounds));
}

#[test]
fn follow_scrolls_only_when_the_row_is_out_of_view() {
    let row = RowLayout {
        kind: RowKind::Vl(0, 3),
        top: 266.0,
        height: 70.0,
    };
    assert!((scroll_to_row(&row, 200.0, 200.0, 1000.0, false) - 200.0).abs() < 1e-3);
    assert!((scroll_to_row(&row, 0.0, 200.0, 1000.0, false) - 136.0).abs() < 1e-3);
    assert!((scroll_to_row(&row, 500.0, 200.0, 1000.0, false) - 266.0).abs() < 1e-3);
    assert!((scroll_to_row(&row, 0.0, 200.0, 1000.0, true) - 201.0).abs() < 1e-3);
    // never past the content
    assert!((scroll_to_row(&row, 0.0, 200.0, 300.0, true) - 100.0).abs() < 1e-3);
}

#[test]
fn zoom_gives_the_frame_a_third_of_the_window() {
    let bounds = (0, 1_000_000_000);
    let w = zoom_view((10_000_000, 10_010_000), bounds);
    assert_eq!(w.span_ns, 30_000);
    assert_eq!(w.v0_ns, 10_005_000 - 15_000);
    assert_eq!(zoom_view((5_000, 5_001), bounds).span_ns, view::MIN_SPAN_NS);
}

#[test]
fn the_tween_runs_a_smoothstep_over_two_tenths_of_a_second() {
    let tw = Tween {
        from_v0: 1_000_000,
        to_v0: 3_000_000,
        start: 10.0,
    };
    assert_eq!(tw.at(10.0), (1_000_000, false));
    let (mid, done) = tw.at(10.1);
    assert!(!done);
    assert!((mid - 2_000_000).abs() <= 1, "{mid}");
    assert_eq!(tw.at(10.2), (3_000_000, true));
    assert_eq!(tw.at(11.0), (3_000_000, true));
    // far from 0 the step keeps ns resolution
    let long = Tween {
        from_v0: 600_000_000_000,
        to_v0: 600_000_000_100,
        start: 0.0,
    };
    assert_eq!(long.at(0.1).0, 600_000_000_050);
}

#[test]
fn advance_moves_the_view_and_ends_the_tween() {
    let (path, run) = sabre();
    let mut app = App::blank();
    app.show(Doc::new(&path, run));
    app.view.v0_ns = 0;
    app.tween = Some(Tween {
        from_v0: 0,
        to_v0: 4_000_000,
        start: 1.0,
    });
    assert!(app.advance_tween(1.1));
    assert!((app.view.v0_ns - 2_000_000).abs() <= 1);
    assert!(!app.advance_tween(1.2));
    assert_eq!(app.view.v0_ns, 4_000_000);
    assert_eq!(app.tween, None);
}

#[test]
fn a_stepped_marker_out_of_view_pans_the_view_and_keeps_its_zoom() {
    let (path, run) = sabre();
    let mut app = App::blank();
    app.show(Doc::new(&path, run));
    let view = ViewWindow {
        v0_ns: 10_000_000,
        span_ns: 2_000_000,
    };
    app.view = view;
    app.now = 5.0;
    app.pan_to_time(11_000_000);
    assert_eq!(app.view, view, "a visible marker moves nothing");
    assert_eq!(app.tween, None);
    app.pan_to_time(20_000_000);
    assert_eq!(app.view.span_ns, view.span_ns, "the zoom stays");
    assert_eq!(
        app.tween,
        Some(Tween {
            from_v0: 10_000_000,
            to_v0: 19_000_000,
            start: 5.0,
        })
    );
}

/// A pinch over the timeline while a tween runs cancels it: the user's zoom wins.
#[test]
fn a_zoom_over_the_timeline_cancels_the_tween() {
    let (path, run) = sabre();
    let mut app = App::blank();
    app.show(Doc::new(&path, run));
    let ctx = egui::Context::default();
    let input = |events: Vec<Event>| egui::RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1440.0, 900.0))),
        events,
        ..Default::default()
    };
    let pass = |app: &mut App, events| {
        let mut out = ctx.run_ui(input(events), |ui| {
            egui::CentralPanel::default().show(ui, |ui| app.timeline(ui));
        });
        out.textures_delta.clear();
    };
    pass(&mut app, vec![]);
    let to = app.view.v0_ns + app.view.span_ns;
    app.tween = Some(Tween {
        from_v0: app.view.v0_ns,
        to_v0: to,
        start: 1e9,
    });
    let over = Pos2::new(700.0, 300.0);
    pass(&mut app, vec![Event::PointerMoved(over)]);
    assert!(app.tween.is_some(), "a pointer move alone keeps the tween");
    pass(&mut app, vec![Event::PointerMoved(over), Event::Zoom(2.0)]);
    assert_eq!(app.tween, None);
}

/// A marker stepped out of view and straight back: the second step, already visible, stops the
/// pan toward the first.
#[test]
fn a_step_back_into_view_stops_the_earlier_pan() {
    let (path, run) = sabre();
    let mut app = App::blank();
    app.show(Doc::new(&path, run));
    app.view = ViewWindow {
        v0_ns: 10_000_000,
        span_ns: 2_000_000,
    };
    app.now = 5.0;
    app.pan_to_time(20_000_000);
    assert!(app.tween.is_some());
    app.pan_to_time(11_900_000);
    app.advance_tween(6.0);
    let v = app.view;
    assert!(
        v.v0_ns <= 11_900_000 && 11_900_000 <= v.v0_ns + v.span_ns,
        "the marker outside {v:?}"
    );
}
