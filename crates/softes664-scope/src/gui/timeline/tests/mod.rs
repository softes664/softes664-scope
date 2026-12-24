// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
use std::collections::HashSet;

use super::paint::slot_marks;
use super::*;
use scope_core::frame::{SRC_NET_AT, SRC_NET_B};
use scope_core::model::{CopySkew, Fit, Meta, Net, VlRow, Warning};
use scope_core::table::{self, Table};

pub(in crate::gui) mod came_back;
pub(in crate::gui) mod ends;
mod look;

/// Frames `(channel, frame)` whose copy is missing on the other network: those the model's
/// `CopyMissing` warnings point at.
fn copy_missing_frames(run: &Run) -> HashSet<(usize, u32)> {
    run.warnings
        .iter()
        .filter(|w| w.kind == WarningKind::CopyMissing)
        .filter_map(|w| w.other)
        .collect()
}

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
        slot: None,
        late_ns: Some(0),
        twin: None,
        copy_skew_ns: None,
        from_host: false,
    }
}

fn channel(net: Net, frames: Vec<Frame>, slots: Vec<Slot>) -> Channel {
    let n = idx32(frames.len());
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
        vls: vec![VlRow {
            vl_id: 0x11,
            bag_ns: 1_000_000,
            lmax: 128,
            slots,
            frames: (0..n).collect(),
        }],
        data: Vec::new(),
        twins: None,
        ends: scope_core::model::Ends::default(),
    }
}

#[test]
fn missing_slot_markers_are_thinned_per_pixel_column() {
    // 2 million slots over 1000 px, every other one missing: at most one marker per column,
    // each column with a missing slot drawn missing
    let n: u32 = 2_000_000;
    let slots: Vec<Slot> = (0..n)
        .map(|k| slot(i64::from(k), k, (k % 2 == 1).then_some(k)))
        .collect();
    let w = 1000.0_f32;
    #[allow(clippy::cast_precision_loss)]
    let x = |t: i64| t as f32 * w / n as f32;
    let marks = slot_marks(&slots, x);
    assert!(marks.len() <= 1001, "{}", marks.len());
    assert!(marks.len() >= 999);
    assert!(marks.iter().all(|&(_, missing)| missing));
    // one missing slot among filled ones in a column still shows
    let mut one: Vec<Slot> = (0..100).map(|k| slot(k, 0, Some(0))).collect();
    one[50].frame = None;
    let marks = slot_marks(&one, |_| 3.5);
    assert_eq!(marks, vec![(3.5, true)]);
    let marks = slot_marks(&one[..10], |t| f32::from(u16::try_from(t).unwrap()));
    assert_eq!(marks.len(), 10);
    assert!(marks.iter().all(|&(_, missing)| !missing));
}

#[test]
fn outside_slots_are_not_marked() {
    // empty slots outside the traffic (no frame, flagged) draw nothing, not even as missing
    let mut outside = slot(5, 0, None);
    outside.outside = true;
    let slots = [slot(0, 0, Some(0)), outside, slot(10, 0, None)];
    let marks = slot_marks(&slots, |t| t as f32);
    assert_eq!(marks, vec![(0.0, false), (10.0, true)]);
}

fn slot(t_ns: i64, period: u32, frame: Option<u32>) -> Slot {
    Slot {
        t_ns,
        period,
        entry: 0,
        frame,
        outside: false,
    }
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
fn outline_marks_unparsed_and_host_frames() {
    let mut f = frame(0, 0x11, 1);
    assert_eq!(outline_of(&f), None);
    f.from_host = true;
    assert_eq!(outline_of(&f), Some(pal::HOST_MARK));
    f.kind = FrameKind::Unparsed(scope_core::frame::Unparsed::Short);
    assert_eq!(outline_of(&f), Some(pal::TEXT_ERROR), "unparsed wins");
    f.from_host = false;
    assert_eq!(outline_of(&f), Some(pal::TEXT_ERROR));
}

#[test]
fn frame_look_states() {
    let mut f = frame(0, 0x11, 1);
    assert_eq!(frame_look(&f, Some(1_000), Look::Normal), Look::Normal);
    f.late_ns = Some(1_000);
    assert_eq!(
        frame_look(&f, Some(1_000), Look::Normal),
        Look::Normal,
        "at the limit it is on time"
    );
    f.late_ns = Some(1_001);
    assert_eq!(frame_look(&f, Some(1_000), Look::Normal), Look::Alert);
    assert_eq!(
        frame_look(&f, None, Look::Normal),
        Look::Normal,
        "limit unknown"
    );
    f.late_ns = None;
    assert_eq!(
        frame_look(&f, Some(0), Look::Alert),
        Look::Alert,
        "copy missing"
    );
    f.copy_skew_ns = Some(600_000);
    f.kind = FrameKind::Unparsed(scope_core::model::Unparsed::Short);
    assert_eq!(frame_look(&f, Some(0), Look::Alert), Look::Grey);
    f.kind = FrameKind::Other(scope_core::model::Proto::Tftp);
    assert_eq!(frame_look(&f, Some(0), Look::Alert), Look::Grey);
}

#[test]
fn too_far_from_the_copy_wins_over_late_and_copy_missing() {
    let mut f = frame(0, 0x11, 1);
    f.copy_skew_ns = Some(-500_001);
    assert_eq!(frame_look(&f, Some(1_000), Look::Normal), Look::Apart);
    assert_eq!(
        frame_look(&f, Some(1_000), Look::Alert),
        Look::Apart,
        "copy missing too"
    );
    f.late_ns = Some(1_001);
    assert_eq!(
        frame_look(&f, Some(1_000), Look::Normal),
        Look::Apart,
        "late too"
    );
    f.copy_skew_ns = Some(-500_000);
    assert_eq!(
        frame_look(&f, Some(1_000), Look::Normal),
        Look::Alert,
        "late, its copy within the limit"
    );
}

#[test]
fn look_colours_follow_the_palette() {
    assert_eq!(Look::Normal.colours().1, pal::FRAME_DARK);
    assert_eq!(Look::Alert.colours().1, pal::ALERT_DARK);
    assert_eq!(Look::Apart.colours().1, pal::APART_DARK);
    assert_eq!(Look::Grey.colours().1, pal::UNPARSED_DARK);
    let (light, dark, _) = Look::Apart.colours();
    let alert = Look::Alert.colours();
    assert!(light != alert.0 && dark != alert.1, "a colour of its own");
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
    assert_eq!(frame_labels(&bad, true), [Some("?".to_owned()), None]);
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
    assert_eq!(vl_subtitle(4_000_000, 1518), "BAG 4 ms · Lmax 1518");
    assert_eq!(vl_subtitle(0, 0), "not in the table");
    assert_eq!(edge_label(17), "SN 17");
}

// index

/// A table that allows `[A, B]` us of jitter at 100 Mb/s, by one VL on each network.
fn jitter_table(us: [u16; 2]) -> Table {
    let bytes = include_bytes!("../../../../../../tests/data/tx_100.table.bin");
    let mut t = table::parse(bytes).expect("tx_100's table");
    for (vl, (us, net)) in t.vls.iter_mut().zip(us.into_iter().zip([Net::A, Net::B])) {
        // beyond the fixed 40 us, 80 ns for each byte and 20 more
        vl.lmax = (us - 40) * 1000 / 80 - 20;
        vl.networks = net.bit();
    }
    t.vls.truncate(2);
    t
}

/// A run that allows 50 us of jitter on each network.
fn run(channels: Vec<Channel>, warnings: Vec<Warning>) -> Run {
    Run {
        meta: Meta::default(),
        table: Some(jitter_table([50, 50])),
        channels,
        warnings,
        stats: None,
        table_file: None,
        origin_channel: None,
        copy_skew: CopySkew::NotApplicable,
        periods_used: false,
    }
}

#[test]
fn origin_label_follows_the_model() {
    // tx_100 on B only, plus one frame on A: A has no fit, B is the reference and its first
    // slot is time 0
    let path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/data/tx_100.pcap");
    let mut src = scope_file::trio::read(&path, None, None).expect("tx_100 reads");
    let a = src.channels[0].clone();
    let mut b = scope_core::model::RawChannel::new("port2", Some(Net::B));
    for (s, r) in a.stamps.iter().zip(&a.ranges) {
        let mut bytes = a.data[r.clone()].to_vec();
        bytes[SRC_NET_AT] = SRC_NET_B;
        b.push(s + 3_500, &bytes);
    }
    let mut one = scope_core::model::RawChannel::new("port1", Some(Net::A));
    let r = &a.ranges[10];
    one.push(a.stamps[10], &a.data[r.clone()]);
    for v in &mut src.table.as_mut().unwrap().vls {
        v.networks = scope_core::table::NETWORK_A | scope_core::table::NETWORK_B;
    }
    src.channels = vec![one, b];
    let r = src.into_run();
    assert!(r.channels[0].fit.is_none());
    assert!(r.channels[1].fit.is_some());
    assert_eq!(origin_label(&r), "from first slot");
    // without a fit: the first frame
    assert_eq!(
        origin_label(&run(Vec::new(), Vec::new())),
        "from first frame"
    );
}

#[test]
fn copy_missing_marks_the_frame_on_the_other_network() {
    // slot period 1 is empty on B and reported CopyMissing; A's frame there is marked
    let a = channel(
        Net::A,
        vec![frame(0, 0x11, 1), frame(1_000_000, 0x11, 2)],
        vec![slot(0, 0, Some(0)), slot(1_000_000, 1, Some(1))],
    );
    let b = channel(
        Net::B,
        vec![frame(5_000, 0x11, 1)],
        vec![slot(5_000, 0, Some(0)), slot(1_005_000, 1, None)],
    );
    let w = Warning {
        slot: Some((0, 1)),
        other: Some((0, 1)),
        ..Warning::at(WarningKind::CopyMissing, Net::B, 1, 1_005_000, None)
    };
    let r = run(vec![a, b], vec![w]);
    let set = copy_missing_frames(&r);
    assert_eq!(set, HashSet::from([(0, 1)]));
    let ix = TimelineIndex::new(&r);
    assert_eq!(ix.channels[0].looks, vec![Look::Normal, Look::Alert]);
    assert_eq!(ix.channels[1].looks, vec![Look::Normal]);
}

/// Two pairs of copies on A and B, 45 us and 600 us apart; B's copies are that late.
/// The second pair is warned on B with A's copy as the other, and `more` is added.
fn pairs_run(more: Vec<Warning>) -> Run {
    let pair = |net, skew: [i64; 2]| {
        let frames = [(0, 1, 45_000), (1_000_000, 2, 600_000)];
        let frames = frames.into_iter().zip(skew).map(|((t, sn, apart), late)| {
            let mut f = frame(t + late, 0x11, sn);
            f.late_ns = Some(late);
            f.copy_skew_ns = Some(apart);
            f
        });
        channel(net, frames.collect(), vec![slot(0, 0, Some(0))])
    };
    let mut warnings = vec![Warning {
        other: Some((0, 1)),
        ..Warning::at(WarningKind::CopySkew, Net::B, 1, 1_600_000, Some(1))
    }];
    warnings.extend(more);
    run(
        vec![pair(Net::A, [0, 0]), pair(Net::B, [45_000, 600_000])],
        warnings,
    )
}

#[test]
fn copies_too_far_apart_look_the_same_though_one_is_late() {
    let r = pairs_run(Vec::new());
    assert!(r.channels[1].frames[1].is_late(r.allowed_jitter_ns(Net::B)));
    let ix = TimelineIndex::new(&r);
    for c in [0, 1] {
        assert_eq!(
            ix.channels[c].looks,
            [Look::Normal, Look::Apart],
            "channel {c}"
        );
    }
    assert!(copy_missing_frames(&r).is_empty());
}

#[test]
fn a_late_frame_within_the_limit_of_its_copy_stays_orange() {
    let mut r = pairs_run(Vec::new());
    // B's first copy, 45 us after A's, is late where 42 us are allowed
    r.table = Some(jitter_table([50, 42]));
    let ix = TimelineIndex::new(&r);
    assert_eq!(ix.channels[0].looks, [Look::Normal, Look::Apart]);
    assert_eq!(ix.channels[1].looks, [Look::Alert, Look::Apart]);
}

#[test]
fn too_far_wins_over_a_copy_missing_mark_of_the_same_frame() {
    // an empty slot of B points at A's frame, whose copy came too late for it
    let missing = |frame| Warning {
        other: Some((0, frame)),
        ..Warning::at(WarningKind::CopyMissing, Net::B, 1, 1_000_000, None)
    };
    let r = pairs_run(vec![missing(0), missing(1)]);
    assert!(copy_missing_frames(&r).contains(&(0, 1)) && r.channels[0].frames[1].is_apart());
    let ix = TimelineIndex::new(&r);
    assert_eq!(ix.channels[0].looks, [Look::Alert, Look::Apart]);
}

#[test]
fn a_bar_with_copies_too_far_apart_shows_them_first() {
    let mut r = pairs_run(Vec::new());
    r.table = Some(jitter_table([50, 42]));
    let row = &TimelineIndex::new(&r).channels[1].all;
    assert_eq!(row.look_of(0..2), Look::Apart, "a late frame beside it");
    assert_eq!(row.look_of(0..1), Look::Alert);
    assert_eq!(row.look_of(1..2), Look::Apart);
    // also when an earlier frame of the row is too far from its copy
    r.channels[1].frames[0].copy_skew_ns = Some(600_000);
    let row = &TimelineIndex::new(&r).channels[1].all;
    assert_eq!(row.look_of(0..1), Look::Apart);
    assert_eq!(row.look_of(1..2), Look::Apart);
}

#[test]
fn no_copy_missing_without_the_warning() {
    // an empty slot reported only as Missing marks nothing
    let a = channel(
        Net::A,
        vec![frame(0, 0x11, 1)],
        vec![slot(0, 0, Some(0)), slot(1_000_000, 1, None)],
    );
    let w = Warning {
        slot: Some((0, 1)),
        ..Warning::at(WarningKind::Missing, Net::A, 0, 1_000_000, None)
    };
    assert!(copy_missing_frames(&run(vec![a], vec![w])).is_empty());
}

#[test]
fn late_against_the_allowed_jitter_of_each_network() {
    // both frames 45 us late: within what A allows, above what B does
    let mut fa = frame(0, 0x11, 1);
    fa.late_ns = Some(45_000);
    let mut fb = fa.clone();
    fb.net = Some(Net::B);
    let a = channel(Net::A, vec![fa], vec![slot(-45_000, 0, Some(0))]);
    let b = channel(Net::B, vec![fb], vec![slot(-45_000, 0, Some(0))]);
    let mut r = run(vec![a, b], Vec::new());
    r.table = Some(jitter_table([100, 42]));
    for lb in [None, Some(1_000), Some(1_000_000)] {
        // the board's own values change nothing
        (r.meta.lb_a_ns, r.meta.lb_b_ns) = (lb, lb);
        let ix = TimelineIndex::new(&r);
        assert_eq!(ix.channels[0].looks, vec![Look::Normal]);
        assert_eq!(ix.channels[1].looks, vec![Look::Alert]);
        // the bounds reach the end of A's (longer) window
        assert_eq!(run_bounds(&r).1, 55_000);
        assert_eq!(traffic_bounds(&r), Some((-45_000, 55_000)));
    }
}

/// The windows drawn after the slots of VL row 0 of channel 0 in a view of 1 us a pixel.
fn windows_drawn(r: &Run) -> Vec<egui::Rect> {
    windows_drawn_from(r, &TimelineIndex::new(r), 0, 0)
}

/// The windows drawn after the slots of VL row `vl` of channel 0 in a view of 1 us a pixel from
/// `v0_ns` on.
fn windows_drawn_from(r: &Run, ix: &TimelineIndex, vl: usize, v0_ns: i64) -> Vec<egui::Rect> {
    let tl = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1000.0, 100.0));
    let mut out = egui::Context::default().run_ui(egui::RawInput::default(), |ui| {
        let canvas = super::paint::Canvas {
            painter: &ui.painter().with_clip_rect(tl),
            tl,
            view: ViewWindow {
                v0_ns,
                span_ns: 1_000_000,
            },
            mono: egui::FontId::monospace(11.0),
            char_px: 7.0,
        };
        super::paint::paint_slots(&canvas, &r.channels[0], &ix.channels[0], &[], vl, 0.0);
    });
    out.textures_delta.clear();
    out.shapes
        .iter()
        .filter_map(|s| match &s.shape {
            egui::Shape::Rect(r) if r.fill == pal::JITTER_BAND => Some(r.rect),
            _ => None,
        })
        .collect()
}

#[test]
fn the_window_drawn_after_a_slot_is_as_wide_as_the_allowed_jitter() {
    let slots = vec![slot(100_000, 0, Some(0)), slot(600_000, 1, None)];
    let mut r = run(
        vec![channel(Net::A, vec![frame(100_000, 0x11, 1)], slots)],
        Vec::new(),
    );
    r.table = Some(jitter_table([100, 42]));
    for lb in [None, Some(5_000)] {
        r.meta.lb_a_ns = lb;
        let drawn = windows_drawn(&r);
        assert_eq!(drawn.len(), 2);
        for (rect, left) in drawn.iter().zip([100.0, 600.0]) {
            assert!((rect.left() - left).abs() < 0.01, "{rect}");
            assert!((rect.width() - 100.0).abs() < 0.01, "{rect}");
        }
    }
    r.table = None;
    assert_eq!(windows_drawn(&r), [], "no limit, no window");
}

#[test]
fn row_index_and_bar_look() {
    let mut frames = vec![
        frame(0, 0x11, 1),
        frame(10_000, 0x11, 2),
        frame(20_000, 0x11, 3),
    ];
    frames[1].late_ns = Some(50_001);
    frames[2].kind = FrameKind::Unparsed(scope_core::model::Unparsed::Short);
    frames[2].wire_ns = None;
    let r = run(
        vec![channel(Net::A, frames.clone(), Vec::new())],
        Vec::new(),
    );
    let ix = TimelineIndex::new(&r);
    let all = &ix.channels[0].all;
    assert_eq!(all.starts, vec![0, 10_000, 20_000]);
    assert_eq!(all.ends, vec![6_720, 16_720, 20_001]);
    assert_eq!(all.max_wire, 6_720);
    assert_eq!(all.look_of(0..1), Look::Normal);
    assert_eq!(all.look_of(0..2), Look::Alert);
    assert_eq!(all.look_of(2..3), Look::Grey);
    assert_eq!(all.look_of(0..0), Look::Normal);
    // other traffic bars are grey too
    frames[2].kind = FrameKind::Other(scope_core::model::Proto::Arp);
    let r = run(vec![channel(Net::A, frames, Vec::new())], Vec::new());
    let ix = TimelineIndex::new(&r);
    assert_eq!(ix.channels[0].all.look_of(1..3), Look::Alert, "alert wins");
    assert_eq!(ix.channels[0].all.look_of(2..3), Look::Grey);
}

#[test]
fn bounds_cover_frames_and_slots_with_their_windows() {
    let a = channel(
        Net::A,
        vec![frame(-3_000, 0x11, 1), frame(1_000_000, 0x11, 2)],
        vec![slot(0, 0, Some(0)), slot(2_000_000, 1, None)],
    );
    let r = run(vec![a], Vec::new());
    assert_eq!(run_bounds(&r), (-3_000, 2_050_000));
    assert_eq!(
        run_bounds(&run(Vec::new(), Vec::new())),
        (0, view::MIN_SPAN_NS)
    );
}

#[test]
fn bounds_saturate_at_the_last_slot() {
    // a run built elsewhere (the model leaves such stamps out): no overflow
    let a = channel(
        Net::A,
        vec![frame(i64::MAX - 5, 0x11, 1)],
        vec![slot(i64::MAX - 10, 0, Some(0))],
    );
    let r = run(vec![a], Vec::new());
    let b = run_bounds(&r);
    assert_eq!(b, (i64::MAX - 10, i64::MAX));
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
fn traffic_bounds_leave_out_other_traffic_and_outside_slots() {
    let mut tftp = frame(-4_000_000_000, 0, 0);
    tftp.kind = FrameKind::Other(scope_core::frame::Proto::Tftp);
    let mut late_tftp = frame(32_000_000_000, 0, 0);
    late_tftp.kind = FrameKind::Other(scope_core::frame::Proto::Tftp);
    let mut hidden = slot(9_000_000, 3, None);
    hidden.outside = true;
    let a = channel(
        Net::A,
        vec![
            tftp,
            frame(0, 0x11, 1),
            frame(5_000_000, 0x11, 2),
            late_tftp,
        ],
        vec![slot(0, 0, Some(1)), slot(5_000_000, 1, Some(2)), hidden],
    );
    let r = run(vec![a], Vec::new());
    let (lo, hi) = traffic_bounds(&r).expect("VL traffic");
    assert_eq!(lo, 0);
    assert!((5_000_000..9_000_000).contains(&hi), "{hi}");
    // the run's bounds still hold the other traffic, without the outside slot
    assert_eq!(run_bounds(&r).0, -4_000_000_000);
    // no VL frame: none
    let mut arp = frame(0, 0, 0);
    arp.kind = FrameKind::Other(scope_core::frame::Proto::Arp);
    let only_other = run(vec![channel(Net::A, vec![arp], Vec::new())], Vec::new());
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
    let r = scope_file::open::open(&path).expect("tx_100 opens");
    let ix = TimelineIndex::new(&r);
    assert_eq!(ix.channels.len(), 1);
    let ci = &ix.channels[0];
    assert_eq!(ci.all.frames.len(), 2240);
    assert_eq!(
        ci.vls.iter().map(|v| v.frames.len()).collect::<Vec<_>>(),
        vec![640, 320, 1280]
    );
    // tx_100 has no late frame and one network only
    assert!(ci.looks.iter().all(|&l| l == Look::Normal));
    assert_eq!(ix.bounds.0, 0);
    assert!(ix.bounds.1 > 5_000_000_000 && ix.bounds.1 < 5_200_000_000);
    assert!(ci.all.starts.windows(2).all(|w| w[0] <= w[1]));
}

// clicks

fn click_run() -> (Run, TimelineIndex, Vec<RowLayout>) {
    let a = channel(
        Net::A,
        vec![frame(0, 0x11, 1), frame(1_000_000, 0x11, 2)],
        vec![slot(0, 0, Some(0)), slot(1_000_000, 1, Some(1))],
    );
    let r = run(vec![a], Vec::new());
    let ix = TimelineIndex::new(&r);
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
