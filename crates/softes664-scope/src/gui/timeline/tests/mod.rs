// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
use super::paint::slot_marks;
use super::silhouettes::Silhouette;
use super::*;
use scope_core::model::{Meta, Net, VlRow};

mod losses;
pub(in crate::gui) mod schedule;
mod scroll;
mod silhouettes;

use schedule::due;

fn frame(t_ns: i64, vl: u16, sn: u8) -> Frame {
    Frame {
        t_ns,
        wire_ns: Some(6_720),
        captured: 60,
        bytes: 0..0,
        kind: FrameKind::Data,
        net: Some(Net::A),
        net_from_iface: false,
        vl,
        sn,
        ip_id: 0,
        frag_off: 0,
        more_frags: false,
        frag_k: 1,
        frag_n: 1,
        udp: None,
        from_host: false,
        record: 0,
    }
}

fn channel(net: Net, frames: Vec<Frame>) -> Channel {
    let n = idx32(frames.len());
    Channel {
        net: Some(net),
        iface: format!("if{net:?}"),
        frames,
        vls: vec![VlRow {
            vl_id: 0x11,
            bag_ns: Some(1_000_000),
            lmax: Some(128),
            frames: (0..n).collect(),
        }],
        data: Vec::new(),
        link_losses: Vec::new(),
        file: None,
    }
}

#[test]
fn slot_markers_are_thinned_per_pixel_column() {
    // 2 million slots over 1000 px: one marker per column
    let slots: Vec<Due> = (0..2_000_000).map(|t| due(t, Some(0), false)).collect();
    let view = |v0_ns, span_ns| ViewWindow { v0_ns, span_ns };
    let marks: Vec<f32> = slot_marks(&slots, view(0, 2_000_000), 1_000.0).collect();
    assert!((1_000..=1_005).contains(&marks.len()), "{}", marks.len());
    // far enough apart each has its own
    let marks: Vec<f32> = slot_marks(&slots[..3], view(0, 10), 100.0).collect();
    assert_eq!(marks, [0.0, 10.0, 20.0]);
    // one a little beside the view shows a part of its marker, one farther away does not
    let marks: Vec<f32> = slot_marks(&slots[..3], view(1, 1_000), 1_000.0).collect();
    assert_eq!(marks, [-1.0, 0.0, 1.0]);
    let away = slot_marks(&slots[..3], view(50, 1_000), 1_000.0);
    assert_eq!(away.count(), 0);
}

// rows

#[test]
fn layout_rows_closed_and_open() {
    let rows = layout_rows(&[3, 2], &[true, false]);
    let kinds: Vec<RowKind> = rows.iter().map(|r| r.kind).collect();
    assert_eq!(
        kinds,
        vec![
            RowKind::Channel(0),
            RowKind::Vl(0, 0),
            RowKind::Vl(0, 1),
            RowKind::Vl(0, 2),
            RowKind::Channel(1),
        ]
    );
    assert_eq!(rows[1].top, CHANNEL_ROW_H);
    assert_eq!(rows[4].top, CHANNEL_ROW_H + 3.0 * VL_ROW_H);
    assert_eq!(content_height(&rows), 2.0 * CHANNEL_ROW_H + 3.0 * VL_ROW_H);
    assert_eq!(row_at(&rows, 0.0), Some(RowKind::Channel(0)));
    assert_eq!(row_at(&rows, CHANNEL_ROW_H + 1.0), Some(RowKind::Vl(0, 0)));
    assert_eq!(row_at(&rows, 1e6), None);
    assert_eq!(row_at(&rows, -1.0), None);
}

#[test]
fn layout_rows_empty_and_missing_flags() {
    let rows = layout_rows(&[], &[]);
    assert!(rows.is_empty(), "{rows:?}");
    assert_eq!(content_height(&[]), 0.0);
    // no open flag for a channel = closed
    assert_eq!(layout_rows(&[4], &[]).len(), 1);
}

// look

#[test]
fn only_a_frame_of_the_capture_host_has_an_outline() {
    let mut f = frame(0, 0x11, 1);
    assert_eq!(outline_of(&f), None);
    f.from_host = true;
    assert_eq!(outline_of(&f), Some(pal::HOST_MARK));
    f.kind = FrameKind::Unparsed(scope_core::frame::Unparsed::Short);
    assert_eq!(outline_of(&f), Some(pal::HOST_MARK));
    f.from_host = false;
    assert_eq!(outline_of(&f), None);
}

// geometry

#[test]
fn box_geom_parts_in_proportion_to_bytes() {
    // 60 B captured: 8 + 60 + 4 + 12 = 84 B, 1 px per byte
    let g = box_geom(100.0, 1.0 / 80.0, Some(6_720), 60);
    assert_eq!(g.pre, (100.0, 108.0));
    assert_eq!(g.data, (108.0, 168.0));
    assert_eq!(g.fcs, (168.0, 172.0));
    assert_eq!(g.ifg, Some((172.0, 184.0)));
    assert_eq!(g.end(), 184.0);
}

#[test]
fn box_geom_hides_narrow_ifg() {
    // 0.1 px per byte: IFG 1.2 px
    let g = box_geom(0.0, 1.0 / 800.0, Some(6_720), 60);
    assert!(g.ifg.is_none());
    assert!((g.fcs.1 - 7.2).abs() < 1e-4);
}

#[test]
fn box_geom_minimum_width() {
    let unknown = box_geom(5.0, 1.0, None, 60);
    assert_eq!(unknown.data, (5.0, 7.0));
    assert_eq!(unknown.pre, (5.0, 5.0));
    assert!(unknown.ifg.is_none());
    let tiny = box_geom(5.0, 1e-6, Some(6_720), 60);
    assert_eq!(tiny.data, (5.0, 5.0 + MIN_BOX_PX));
    assert_eq!(tiny.end(), 5.0 + MIN_BOX_PX);
}

// labels

#[test]
fn labels_by_row_kind() {
    let f = frame(0, 0x13, 42);
    assert_eq!(
        frame_labels(&f, true),
        [Some("19:42".to_owned()), Some("42".to_owned())]
    );
    assert_eq!(
        frame_labels(&f, false),
        [Some("SN42".to_owned()), Some("42".to_owned())]
    );
    let wide = frame(0, 0x1234, 7);
    assert_eq!(frame_labels(&wide, true)[0].as_deref(), Some("4660:7"));
    let mut bad = f.clone();
    bad.kind = FrameKind::Unparsed(scope_core::model::Unparsed::NotUdp);
    assert_eq!(
        frame_labels(&bad, true),
        [Some("not parsed".to_owned()), None]
    );
    let mut arp = f.clone();
    arp.kind = FrameKind::Other(scope_core::model::Proto::Arp);
    assert_eq!(frame_labels(&arp, true), [Some("ARP".to_owned()), None]);
    assert_eq!(frame_labels(&arp, false), [Some("ARP".to_owned()), None]);
}

#[test]
fn pick_label_longest_that_fits() {
    let c = [Some("13:42".to_owned()), Some("42".to_owned())];
    // 7 px per char, 3 px pad each side
    assert_eq!(pick_label(&c, 41.0, 7.0), Some("13:42"));
    assert_eq!(pick_label(&c, 40.9, 7.0), Some("42"));
    assert_eq!(pick_label(&c, 20.0, 7.0), Some("42"));
    assert_eq!(pick_label(&c, 19.9, 7.0), None);
    assert_eq!(pick_label(&[None, None], 1e6, 7.0), None);
}

#[test]
fn bag_and_subtitle_text() {
    assert_eq!(fmt_bag(8_000_000), "8 ms");
    assert_eq!(fmt_bag(500_000), "0.5 ms");
    assert_eq!(fmt_bag(128_000_000), "128 ms");
    let subtitle = |bag_ns, lmax| {
        let vl = VlRow {
            vl_id: 17,
            bag_ns,
            lmax,
            frames: Vec::new(),
        };
        vl_subtitle(&vl)
    };
    let said = subtitle(Some(4_000_000), Some(1518));
    assert_eq!(said.as_deref(), Some("BAG 4 ms · Lmax 1518"));
    // without a table, or not in it
    assert_eq!(subtitle(None, None), None);
    assert_eq!(edge_label(17), "SN 17");
}

// index

fn run(channels: Vec<Channel>) -> Run {
    Run {
        meta: Meta::default(),
        table: None,
        channels,
        facts: Vec::new(),
        aligned: None,
        stats: None,
        table_file: None,
        table_sha256: None,
    }
}

#[test]
fn a_bar_is_red_with_a_red_frame_and_grey_when_all_are() {
    let mut frames = [0, 10_000, 20_000, 30_000].map(|t| frame(t, 0x11, 1));
    frames[2].wire_ns = None;
    let ch = channel(Net::A, frames.to_vec());
    let looks = [Look::Normal, Look::Red, Look::Grey, Look::Grey];
    let all = RowIndex::new(0..4, &ch, &looks);
    assert_eq!(all.starts, vec![0, 10_000, 20_000, 30_000]);
    assert_eq!(all.ends, vec![6_720, 16_720, 20_001, 36_720]);
    assert_eq!(all.max_wire, 6_720);
    for (bar, look) in [
        (0..1, Look::Normal),
        (0..4, Look::Red),
        (1..3, Look::Red),
        (2..4, Look::Grey),
        (0..0, Look::Normal),
    ] {
        assert_eq!(all.look_of(bar.clone()), look, "{bar:?}");
    }
    let mixed = RowIndex::new([0, 2].into_iter(), &ch, &looks);
    assert_eq!(mixed.look_of(0..2), Look::Normal);
}

#[test]
fn without_a_result_only_what_is_no_vl_frame_is_grey() {
    let mut frames = [0, 1, 2, 3].map(|k| frame(k * 10_000, 0x11, 1));
    frames[1].kind = FrameKind::Unparsed(scope_core::model::Unparsed::Short);
    frames[2].kind = FrameKind::Other(scope_core::model::Proto::Arp);
    frames[3].from_host = true;
    let r = run(vec![channel(Net::A, frames.to_vec())]);
    let ix = TimelineIndex::new(&r, &Results::default());
    let grey = Look::Grey;
    assert_eq!(ix.channels[0].looks, [Look::Normal, grey, grey, grey]);
}

#[test]
fn bounds_cover_the_frames() {
    let a = channel(
        Net::A,
        vec![frame(-3_000, 0x11, 1), frame(1_000_000, 0x11, 2)],
    );
    let r = run(vec![a]);
    assert_eq!(run_bounds(&r), (-3_000, 1_006_720));
    assert_eq!(run_bounds(&run(Vec::new())), (0, view::MIN_SPAN_NS));
}

#[test]
fn bounds_saturate_at_the_last_frame() {
    // a run built elsewhere (the model leaves such stamps out): no overflow
    let a = channel(Net::A, vec![frame(i64::MAX - 5, 0x11, 1)]);
    let r = run(vec![a]);
    let b = run_bounds(&r);
    assert_eq!(b, (i64::MAX - 5, i64::MAX));
    let all = ViewWindow {
        v0_ns: b.0,
        span_ns: b.1.saturating_sub(b.0),
    }
    .clamped(b);
    assert!(all.span_ns > 0);
    let wide = ViewWindow {
        v0_ns: i64::MIN,
        span_ns: i64::MAX,
    }
    .clamped((i64::MIN, i64::MAX));
    assert_eq!(wide.v0_ns, i64::MIN);
}

#[test]
fn initial_window_starts_at_the_traffic() {
    // other traffic 4 s before the VL traffic: the first window starts at the VL traffic
    assert_eq!(initial_window(0, (-4_000_000_000, 36_000_000_000)).v0_ns, 0);
}

#[test]
fn traffic_bounds_leave_out_other_traffic() {
    let mut tftp = frame(-4_000_000_000, 0, 0);
    tftp.kind = FrameKind::Other(scope_core::frame::Proto::Tftp);
    let mut late_tftp = frame(32_000_000_000, 0, 0);
    late_tftp.kind = FrameKind::Other(scope_core::frame::Proto::Tftp);
    let a = channel(
        Net::A,
        vec![
            tftp,
            frame(0, 0x11, 1),
            frame(5_000_000, 0x11, 2),
            late_tftp,
        ],
    );
    let r = run(vec![a]);
    assert_eq!(traffic_bounds(&r), Some((0, 5_006_720)));
    // the run's bounds still hold the other traffic
    assert_eq!(run_bounds(&r).0, -4_000_000_000);
    // no VL frame: none
    let mut arp = frame(0, 0, 0);
    arp.kind = FrameKind::Other(scope_core::frame::Proto::Arp);
    let only_other = run(vec![channel(Net::A, vec![arp])]);
    assert_eq!(traffic_bounds(&only_other), None);
}

#[test]
fn fit_window_pads_the_traffic_within_the_run() {
    let w = fit_window((0, 5_000_000_000), (-4_000_000_000, 36_000_000_000));
    assert_eq!(w.v0_ns, -100_000_000);
    assert_eq!(w.span_ns, 5_200_000_000);
    // clamped at the run's start
    let w = fit_window((0, 5_000_000_000), (0, 36_000_000_000));
    assert_eq!(w.v0_ns, 0);
}

#[test]
fn initial_window_first_20_ms() {
    assert_eq!(
        initial_window(-5, (-5, 5_000_000_000)),
        ViewWindow {
            v0_ns: -5,
            span_ns: 20_000_000
        }
    );
    assert_eq!(
        initial_window(0, (0, 1_000_000)),
        ViewWindow {
            v0_ns: 0,
            span_ns: 1_000_000
        }
    );
}

#[test]
fn tx100_index() {
    let path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/data/tx_100.pcap");
    let r = scope_file::open(&path).expect("tx_100 opens");
    let ix = TimelineIndex::new(&r, &Results::default());
    assert_eq!(ix.channels.len(), 1);
    let ci = &ix.channels[0];
    assert_eq!(ci.all.frames.len(), 2240);
    assert_eq!(
        ci.vls.iter().map(|v| v.frames.len()).collect::<Vec<_>>(),
        vec![640, 320, 1280]
    );
    assert!(ci.looks.iter().all(|&l| l == Look::Normal));
    assert_eq!(ix.bounds.0, 0);
    assert!(ix.bounds.1 > 5_000_000_000 && ix.bounds.1 < 5_200_000_000);
    assert!(ci.all.starts.windows(2).all(|w| w[0] <= w[1]));
}

// clicks

fn click_run() -> (Run, TimelineIndex, Vec<RowLayout>) {
    let a = channel(Net::A, vec![frame(0, 0x11, 1), frame(1_000_000, 0x11, 2)]);
    let r = run(vec![a]);
    let ix = TimelineIndex::new(&r, &Results::default());
    let rows = layout_rows(&[1], &[true]);
    (r, ix, rows)
}

#[test]
fn click_on_a_frame_selects_it() {
    let (r, ix, rows) = click_run();
    // 20 us over 1000 px: frame 0 (6.72 us on the wire) covers x 0..336
    let v = ViewWindow {
        v0_ns: 0,
        span_ns: 20_000,
    };
    let at = |x, y| click_target(&r, &ix, &rows, v, 1000.0, x, y);
    let ch_box = CHANNEL_BOX_TOP + 5.0;
    let vl_box = CHANNEL_ROW_H + VL_BOX_TOP + 5.0;
    assert_eq!(at(100.0, ch_box), Click::Select(0, 0));
    assert_eq!(at(100.0, vl_box), Click::Select(0, 0));
    // box edges count
    assert_eq!(at(0.0, ch_box), Click::Select(0, 0));
    assert_eq!(at(336.0, ch_box), Click::Select(0, 0));
}

#[test]
fn click_elsewhere_does_nothing() {
    let (r, ix, rows) = click_run();
    let v = ViewWindow {
        v0_ns: 0,
        span_ns: 20_000,
    };
    let at = |x, y| click_target(&r, &ix, &rows, v, 1000.0, x, y);
    let ch_box = CHANNEL_BOX_TOP + 5.0;
    // right of the box, same height
    assert_eq!(at(500.0, ch_box), Click::Nothing);
    // above the boxes of the row, and below all rows
    assert_eq!(at(100.0, 2.0), Click::Nothing);
    assert_eq!(at(100.0, 1_000.0), Click::Nothing);
    // a VL row's slot area above its boxes
    assert_eq!(at(100.0, CHANNEL_ROW_H + 10.0), Click::Nothing);
}

#[test]
fn click_in_the_label_column() {
    let (r, ix, rows) = click_run();
    let v = ViewWindow {
        v0_ns: 0,
        span_ns: 20_000,
    };
    let at = |x, y| click_target(&r, &ix, &rows, v, 1000.0, x, y);
    assert_eq!(at(-10.0, 10.0), Click::Toggle(0));
    assert_eq!(at(-10.0, CHANNEL_ROW_H + 10.0), Click::Nothing);
    assert_eq!(at(-10.0, 1_000.0), Click::Nothing);
}

#[test]
fn hit_frame_on_narrow_boxes_takes_the_top_one() {
    let (r, ix, _) = click_run();
    // 2 s over 1000 px: both frames are 2 px boxes, at x 0 and 0.5
    let v = ViewWindow {
        v0_ns: 0,
        span_ns: 2_000_000_000,
    };
    let ch = &r.channels[0];
    let row = &ix.channels[0].all;
    assert_eq!(hit_frame(ch, row, v, 1000.0, 0.2), Some(0));
    assert_eq!(hit_frame(ch, row, v, 1000.0, 1.0), Some(1));
    assert_eq!(hit_frame(ch, row, v, 1000.0, 2.4), Some(1));
    assert_eq!(hit_frame(ch, row, v, 1000.0, 3.0), None);
    assert_eq!(hit_frame(ch, row, v, 0.0, 1.0), None);
    assert_eq!(hit_frame(ch, &RowIndex::default(), v, 1000.0, 1.0), None);
}

// minimap

#[test]
fn minimap_window_and_seek() {
    let b = (0, 1_000_000);
    let v = ViewWindow {
        v0_ns: 250_000,
        span_ns: 100_000,
    };
    let (l, w) = minimap_window(b, v);
    assert!((l - 0.25).abs() < 1e-6 && (w - 0.1).abs() < 1e-6);
    // centred where clicked, same span
    assert_eq!(
        minimap_seek(0.5, b, v),
        ViewWindow {
            v0_ns: 450_000,
            span_ns: 100_000
        }
    );
    // kept within the run at both ends
    assert_eq!(minimap_seek(0.0, b, v).v0_ns, 0);
    assert_eq!(minimap_seek(1.0, b, v).v0_ns, 900_000);
    assert_eq!(minimap_seek(-3.0, b, v).v0_ns, 0);
    // whole run in view
    let all = ViewWindow {
        v0_ns: 0,
        span_ns: 1_000_000,
    };
    assert_eq!(minimap_window(b, all), (0.0, 1.0));
}

#[test]
fn jump_window_is_1_ms_centred_within_the_run() {
    let b = (0, 10_000_000);
    assert_eq!(
        jump_window(5_000_000, b),
        ViewWindow {
            v0_ns: 4_500_000,
            span_ns: 1_000_000
        }
    );
    assert_eq!(jump_window(100, b).v0_ns, 0);
    assert_eq!(jump_window(9_999_000, b).v0_ns, 9_000_000);
}
