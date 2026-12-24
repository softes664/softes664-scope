// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The timeline: channel rows (network A, B) with their VL rows, frame boxes in four parts,
//! slot markers with the window of the allowed jitter, and the axis above them.
//!
//! The pure parts (row layout, box geometry, label choice, frame look, the per-row index) are
//! functions with tests; `paint_*` only turn their results into shapes.

use std::ops::Range;

use scope_core::model::{Channel, Frame, FrameKind, Net, Run, Slot, WarningKind, idx32};
use scope_core::view::{self, ViewWindow};
use scope_core::wire::{FCS_BYTES, IFG_BYTES, PREAMBLE_BYTES};

use super::palette as pal;
use super::summary::{ChipTone, chip_tone};

mod ends;
mod paint;

pub use ends::{Area, Borders, Shown};
pub use paint::{
    Canvas, HANDLE_HIT_PX, dashed_border, paint_area_borders, paint_areas, paint_axis, paint_caret,
    paint_edge_sn, paint_frames, paint_hatched, paint_marker, paint_marker_edge,
    paint_marker_handle, paint_match_frames, paint_match_slot, paint_scrollbar, paint_slots,
};

/// Width of the label column left of the timeline, px.
pub const LABEL_COL_PX: f32 = 150.0;
/// Height of the axis above the rows, px.
pub const AXIS_H: f32 = 28.0;
/// Height of a channel row, px.
pub const CHANNEL_ROW_H: f32 = 56.0;
/// Height of a VL row, px.
pub const VL_ROW_H: f32 = 70.0;
/// Height of a frame box, px.
pub const BOX_H: f32 = 28.0;
/// Top of the boxes in a channel row, px from the row top.
pub const CHANNEL_BOX_TOP: f32 = 14.0;
/// Top of the boxes in a VL row, px from the row top.
pub const VL_BOX_TOP: f32 = 24.0;
/// Smallest box: a frame shorter than this on screen (or of unknown speed) is drawn this wide.
pub const MIN_BOX_PX: f32 = 2.0;
/// The IFG outline is drawn from this width on.
pub const MIN_IFG_PX: f32 = 3.0;
/// Room left and right of a label inside the captured part, px.
pub const LABEL_PAD_PX: f32 = 3.0;
/// Rows with more visible frames than `width / DENSE_PX_PER_FRAME` draw one bar per pixel
/// column instead of boxes.
pub const DENSE_PX_PER_FRAME: f32 = 2.0;

const PRE_B: f32 = PREAMBLE_BYTES as f32;
const FCS_B: f32 = FCS_BYTES as f32;
const IFG_B: f32 = IFG_BYTES as f32;

// ---------------------------------------------------------------- rows

/// What a row shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RowKind {
    /// All frames of channel `c`.
    Channel(usize),
    /// VL row `r` of channel `c`.
    Vl(usize, usize),
}

/// A row with its place in the scrolled content.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RowLayout {
    pub kind: RowKind,
    /// Top, px from the top of the rows.
    pub top: f32,
    pub height: f32,
}

/// Rows from top to bottom: each channel, then its VL rows when it is open.
#[must_use]
pub fn layout_rows(vl_counts: &[usize], open: &[bool]) -> Vec<RowLayout> {
    let mut rows = Vec::new();
    let mut top = 0.0;
    for (c, &n) in vl_counts.iter().enumerate() {
        rows.push(RowLayout {
            kind: RowKind::Channel(c),
            top,
            height: CHANNEL_ROW_H,
        });
        top += CHANNEL_ROW_H;
        if open.get(c).copied().unwrap_or(false) {
            for r in 0..n {
                rows.push(RowLayout {
                    kind: RowKind::Vl(c, r),
                    top,
                    height: VL_ROW_H,
                });
                top += VL_ROW_H;
            }
        }
    }
    rows
}

/// Height of all rows, px.
#[must_use]
pub fn content_height(rows: &[RowLayout]) -> f32 {
    rows.last().map_or(0.0, |r| r.top + r.height)
}

/// The row at `y` px from the top of the rows.
#[must_use]
pub fn row_at(rows: &[RowLayout], y: f32) -> Option<RowKind> {
    rows.iter()
        .find(|r| y >= r.top && y < r.top + r.height)
        .map(|r| r.kind)
}

// ---------------------------------------------------------------- scrollbar

/// Smallest scrollbar thumb, px, so it stays grabbable on a long run.
const THUMB_MIN_H: f32 = 24.0;

/// Thumb height for `content_h` px of rows in a `view_h` px view (at most the view).
fn thumb_height(content_h: f32, view_h: f32) -> f32 {
    (view_h * view_h / content_h).max(THUMB_MIN_H).min(view_h)
}

/// Thumb (top, height) in px from the top of the track, for a scroll offset `scroll_y`.
/// None when the rows fit the view (no bar).
#[must_use]
pub fn thumb(scroll_y: f32, content_h: f32, view_h: f32) -> Option<(f32, f32)> {
    if view_h <= 0.0 || content_h <= view_h {
        return None;
    }
    let h = thumb_height(content_h, view_h);
    let travel = view_h - h;
    let max = content_h - view_h;
    let frac = (scroll_y / max).clamp(0.0, 1.0);
    Some((travel * frac, h))
}

/// Where a click on the track of the scrollbar lands: above the thumb (one view up), on it (no
/// paging), below it (one view down).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrackClick {
    Above,
    OnThumb,
    Below,
}

/// The paging decision of a click at `y` px from the track top, for the thumb `(top, height)`
/// ([`thumb`]); the thumb's edges count as on it.
#[must_use]
pub fn track_click(y: f32, (top, height): (f32, f32)) -> TrackClick {
    if y < top {
        TrackClick::Above
    } else if y > top + height {
        TrackClick::Below
    } else {
        TrackClick::OnThumb
    }
}

/// Scroll offset for a thumb whose top is `thumb_top` px from the top of the track: the
/// inverse of `thumb`, clamped to the rows. 0 when the rows fit the view.
#[must_use]
pub fn scroll_for_drag(thumb_top: f32, content_h: f32, view_h: f32) -> f32 {
    if view_h <= 0.0 || content_h <= view_h {
        return 0.0;
    }
    let travel = view_h - thumb_height(content_h, view_h);
    if travel <= 0.0 {
        return 0.0;
    }
    (thumb_top / travel).clamp(0.0, 1.0) * (content_h - view_h)
}

// ---------------------------------------------------------------- frame look

/// How a frame is coloured. The variants are in order of precedence: of two looks a frame has,
/// the later one shows (`max`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Look {
    Normal,
    /// Pale blue with a dashed border: no fault, but its copy or a part of its message lies beyond
    /// an end of the capture ([`ends`]).
    AtEnd,
    /// Orange: late (above the allowed jitter of its network), its copy on the other network is
    /// missing, or a warning with an orange chip names it.
    Alert,
    /// Pink: too far from its copy on the other network, late or not, or with another SN than
    /// its copy: both copies look the same.
    Apart,
    /// Red: an SN out of sequence, a field a frame check found wrong, or a frame of the other
    /// network on its port.
    Red,
    /// Grey: not parsed as VL, either unparsed or other traffic (ARP, other IPv4, TFTP), which
    /// is labelled by its protocol, or sent by the capturing host.
    Grey,
}

impl Look {
    /// (light parts, captured part, text) colours.
    #[must_use]
    pub fn colours(self) -> (egui::Color32, egui::Color32, egui::Color32) {
        match self {
            Self::Normal => (pal::FRAME_LIGHT, pal::FRAME_DARK, pal::FRAME_TEXT),
            Self::AtEnd => (pal::AT_END_LIGHT, pal::AT_END_DARK, pal::AT_END_TEXT),
            Self::Alert => (pal::ALERT_LIGHT, pal::ALERT_DARK, pal::ALERT_TEXT),
            Self::Apart => (pal::APART_LIGHT, pal::APART_DARK, pal::APART_TEXT),
            Self::Red => (pal::RED_LIGHT, pal::RED_DARK, pal::RED_TEXT),
            Self::Grey => (pal::UNPARSED_LIGHT, pal::UNPARSED_DARK, pal::UNPARSED_TEXT),
        }
    }
}

/// The look of the frames a warning names, from the tone of its chip: a warning and its frames
/// have one colour, and the chip is drawn as such a frame (`ChipTone::colours`).
#[must_use]
pub fn tone_look(tone: ChipTone) -> Look {
    match tone {
        ChipTone::Orange => Look::Alert,
        ChipTone::Red => Look::Red,
        ChipTone::Pink => Look::Apart,
        ChipTone::Grey => Look::Grey,
    }
}

/// Look of a frame: grey for unparsed, other traffic and the capturing host's frames, then the
/// strongest of `warned` (from the warnings that name it, [`warned_looks`]), too far from its
/// copy (as the model's `CopySkew` warning) and late (above `allowed_ns`, as its `Late` warning).
#[must_use]
pub fn frame_look(f: &Frame, allowed_ns: Option<i64>, warned: Look) -> Look {
    let own = if !matches!(f.kind, FrameKind::Data) || f.from_host {
        Look::Grey
    } else if f.is_apart() {
        Look::Apart
    } else if f.is_late(allowed_ns) {
        Look::Alert
    } else {
        Look::Normal
    };
    own.max(warned)
}

/// Outline of a frame's box, if any: unparsed frames (red-orange, label `?`) win over the host
/// mark (`from_host`, the capturing host's own frames).
#[must_use]
pub fn outline_of(f: &Frame) -> Option<egui::Color32> {
    if matches!(f.kind, FrameKind::Unparsed(_)) {
        Some(pal::TEXT_ERROR)
    } else if f.from_host {
        Some(pal::HOST_MARK)
    } else {
        None
    }
}

// ---------------------------------------------------------------- box geometry

/// Horizontal extent of the four parts of a frame box, px (`start`, `end`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BoxGeom {
    /// Preamble + SFD (computed, light).
    pub pre: (f32, f32),
    /// Captured bytes (dark, carries the label).
    pub data: (f32, f32),
    /// FCS (computed, light).
    pub fcs: (f32, f32),
    /// IFG (computed, light dashed outline); `None` when narrower than [`MIN_IFG_PX`].
    pub ifg: Option<(f32, f32)>,
}

impl BoxGeom {
    /// Right end of the box (IFG included when drawn).
    #[must_use]
    pub fn end(&self) -> f32 {
        self.ifg.map_or(self.fcs.1, |g| g.1)
    }
}

/// Parts of a box that starts at `x0` px; `wire_ns` is the whole time on the wire (preamble,
/// captured bytes, FCS, IFG), split in proportion to the bytes. Unknown speed, or a box
/// narrower than [`MIN_BOX_PX`], gives a [`MIN_BOX_PX`] wide captured part only.
#[must_use]
pub fn box_geom(x0: f32, px_per_ns: f32, wire_ns: Option<i64>, captured: u16) -> BoxGeom {
    let total = wire_ns.map_or(0.0, |w| w as f32 * px_per_ns);
    if total.is_nan() || total < MIN_BOX_PX {
        return BoxGeom {
            pre: (x0, x0),
            data: (x0, x0 + MIN_BOX_PX),
            fcs: (x0 + MIN_BOX_PX, x0 + MIN_BOX_PX),
            ifg: None,
        };
    }
    let bytes = PRE_B + f32::from(captured) + FCS_B + IFG_B;
    let per_b = total / bytes;
    let pre = (x0, x0 + PRE_B * per_b);
    let data = (pre.1, pre.1 + f32::from(captured) * per_b);
    let fcs = (data.1, data.1 + FCS_B * per_b);
    let ifg_w = IFG_B * per_b;
    BoxGeom {
        pre,
        data,
        fcs,
        ifg: (ifg_w >= MIN_IFG_PX).then_some((fcs.1, fcs.1 + ifg_w)),
    }
}

// ---------------------------------------------------------------- labels

/// Label candidates of a frame, longest first: `VL:SN` then `SN` in a channel row (several VLs
/// share it), `SN<n>` then `<n>` in a VL row. Other traffic is labelled by its protocol; an
/// unparsed frame by `?`.
#[must_use]
pub fn frame_labels(f: &Frame, channel_row: bool) -> [Option<String>; 2] {
    match f.kind {
        FrameKind::Unparsed(_) => return [Some("?".to_owned()), None],
        FrameKind::Other(p) => return [Some(p.name()), None],
        FrameKind::Data => {}
    }
    let first = if channel_row {
        format!("{}:{}", f.vl, f.sn)
    } else {
        format!("SN{}", f.sn)
    };
    [Some(first), Some(f.sn.to_string())]
}

/// The first candidate that fits into `width_px` with [`LABEL_PAD_PX`] on both sides, for a
/// monospace font `char_px` wide per character.
#[must_use]
pub fn pick_label(candidates: &[Option<String>], width_px: f32, char_px: f32) -> Option<&str> {
    candidates
        .iter()
        .flatten()
        .find(|c| c.chars().count() as f32 * char_px + 2.0 * LABEL_PAD_PX <= width_px)
        .map(String::as_str)
}

/// Label at the left edge of a VL row: the SN of the last frame before the view.
#[must_use]
pub fn edge_label(sn: u8) -> String {
    format!("SN {sn}")
}

/// BAG in ms without trailing zeros (`8 ms`, `0.5 ms`).
#[must_use]
pub fn fmt_bag(bag_ns: i64) -> String {
    let s = super::axis::fixed_ms(bag_ns, 3);
    let s = s.trim_end_matches('0').trim_end_matches('.');
    format!("{s} ms")
}

/// Subtitle of a VL row.
#[must_use]
pub fn vl_subtitle(bag_ns: i64, lmax: u16) -> String {
    if bag_ns <= 0 {
        "not in the table".to_owned()
    } else {
        format!("BAG {} · Lmax {lmax}", fmt_bag(bag_ns))
    }
}

// ---------------------------------------------------------------- index

/// Frames of one row for the binary searches of [`scope_core::view`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RowIndex {
    /// Indices into the channel's frames, by start time.
    pub frames: Vec<u32>,
    pub starts: Vec<i64>,
    /// Start + time on the wire (+1 ns when unknown, so the frame has an extent).
    pub ends: Vec<i64>,
    pub max_wire: i64,
    at_end: LookCount,
    alert: LookCount,
    apart: LookCount,
    red: LookCount,
    grey: LookCount,
}

/// How many frames of a row have one look: `0[k]` is the number of them before frame `k`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct LookCount(Vec<u32>);

impl LookCount {
    fn new(looks: &[Look], look: Look) -> Self {
        let mut n = 0;
        let counts = looks.iter().map(|&l| {
            n += u32::from(l == look);
            n
        });
        Self(std::iter::once(0).chain(counts).collect())
    }

    /// Number of them among the frames `k`.
    fn of(&self, k: &Range<usize>) -> u32 {
        self.0[k.end] - self.0[k.start]
    }
}

impl RowIndex {
    fn new(frames: impl Iterator<Item = u32>, ch: &Channel, looks: &[Look]) -> Self {
        let mut ix = Self::default();
        let mut row_looks = Vec::new();
        for i in frames {
            let f = &ch.frames[i as usize];
            let wire = f.wire_ns.unwrap_or(0).max(1);
            ix.frames.push(i);
            ix.starts.push(f.t_ns);
            ix.ends.push(f.t_ns + wire);
            ix.max_wire = ix.max_wire.max(wire);
            row_looks.push(looks[i as usize]);
        }
        ix.at_end = LookCount::new(&row_looks, Look::AtEnd);
        ix.alert = LookCount::new(&row_looks, Look::Alert);
        ix.apart = LookCount::new(&row_looks, Look::Apart);
        ix.red = LookCount::new(&row_looks, Look::Red);
        ix.grey = LookCount::new(&row_looks, Look::Grey);
        ix
    }

    /// Look of a bar standing for the frames `k` of this row: red when any is, else apart when
    /// any is, else alert when any is, grey when all are grey, at an end when the others are, else
    /// normal.
    #[must_use]
    pub fn look_of(&self, k: Range<usize>) -> Look {
        if k.is_empty() {
            return Look::Normal;
        }
        let n = u32::try_from(k.len()).unwrap_or(u32::MAX);
        if self.red.of(&k) > 0 {
            Look::Red
        } else if self.apart.of(&k) > 0 {
            Look::Apart
        } else if self.alert.of(&k) > 0 {
            Look::Alert
        } else if self.grey.of(&k) == n {
            Look::Grey
        } else if self.grey.of(&k) + self.at_end.of(&k) == n {
            Look::AtEnd
        } else {
            Look::Normal
        }
    }
}

/// Per channel: the look of each frame, the channel row and the VL rows.
#[derive(Debug, Clone, PartialEq)]
pub struct ChannelIndex {
    pub looks: Vec<Look>,
    pub all: RowIndex,
    pub vls: Vec<RowIndex>,
    /// The allowed jitter of its network ([`Run::allowed_jitter_ns`]).
    pub allowed_ns: Option<i64>,
    /// Where its rows have an area without frames.
    pub borders: Borders,
}

/// Everything the timeline needs beyond the run, computed once at load.
#[derive(Debug, Clone, PartialEq)]
pub struct TimelineIndex {
    pub channels: Vec<ChannelIndex>,
    /// First and last time of the run (frames, their wire time, slots and their windows), ns.
    pub bounds: (i64, i64),
    /// First and last time of the VL traffic (VL frames and the slots shown), ns: what
    /// "Fit all" and the first window show; the run's `bounds` when there is none.
    pub traffic: (i64, i64),
    /// What of the ends of the capture is drawn, for the legend.
    pub ends: Shown,
}

impl TimelineIndex {
    #[must_use]
    pub fn new(run: &Run) -> Self {
        let mut warned = warned_looks(run);
        ends::mark_at_end(run, &mut warned);
        let bounds = run_bounds(run);
        let borders = ends::borders(run, bounds);
        let channels: Vec<ChannelIndex> = run
            .channels
            .iter()
            .enumerate()
            .map(|(c, ch)| {
                let allowed = run.allowed_jitter_ns(ch.net);
                let looks: Vec<Look> = ch
                    .frames
                    .iter()
                    .enumerate()
                    .map(|(i, f)| frame_look(f, allowed, warned[c][i]))
                    .collect();
                let all = RowIndex::new(0..idx32(ch.frames.len()), ch, &looks);
                let vls = ch
                    .vls
                    .iter()
                    .map(|v| RowIndex::new(v.frames.iter().copied(), ch, &looks))
                    .collect();
                ChannelIndex {
                    looks,
                    all,
                    vls,
                    allowed_ns: allowed,
                    borders: borders[c],
                }
            })
            .collect();
        let at_end = |c: &ChannelIndex| c.looks.contains(&Look::AtEnd);
        let ends = Shown {
            areas: borders.iter().any(|&b| b != Borders::default()),
            frames: channels.iter().any(at_end),
        };
        Self {
            channels,
            bounds,
            traffic: traffic_bounds(run).unwrap_or(bounds),
            ends,
        }
    }
}

/// What time 0 of the axis is, for the axis base label: the reference channel's first slot
/// ([`Run::origin_channel`]), else the first frame.
#[must_use]
pub fn origin_label(run: &Run) -> &'static str {
    if run.origin_channel.is_some() {
        "from first slot"
    } else {
        "from first frame"
    }
}

/// Per channel and frame, the strongest look the warnings that name the frame give it
/// ([`tone_look`] of their chip): the frame a warning names, its `other` (the other copy, or the
/// frame whose copy is missing), and the frames a warning once per port or run stands for
/// ([`stands_for`]).
#[must_use]
pub fn warned_looks(run: &Run) -> Vec<Vec<Look>> {
    let mut looks: Vec<Vec<Look>> = run
        .channels
        .iter()
        .map(|ch| vec![Look::Normal; ch.frames.len()])
        .collect();
    for w in run.warnings.iter().filter(|w| w.kind.names_target()) {
        let look = tone_look(chip_tone(w.kind));
        for (c, i) in w.channel.zip(w.frame).into_iter().chain(w.other) {
            if let Some(l) = looks.get_mut(c).and_then(|ch| ch.get_mut(i as usize)) {
                *l = (*l).max(look);
            }
        }
        let Some((pick, ports)) = stands_for(w.kind) else {
            continue;
        };
        for (c, ch) in run.channels.iter().enumerate() {
            if ports == Ports::Own && w.channel != Some(c) {
                continue;
            }
            for (l, f) in looks[c].iter_mut().zip(&ch.frames) {
                if pick(f, ch.net) {
                    *l = (*l).max(look);
                }
            }
        }
    }
    looks
}

/// Whether a frame on a port of the given network is one a warning stands for.
type FramePick = fn(&Frame, Net) -> bool;

/// The ports whose frames a warning stands for.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Ports {
    /// The port of the warning.
    Own,
    /// Every port: a warning once per run.
    Every,
}

/// Which frames a warning of `kind` stands for beyond the one it names, as the model counts
/// them, and on which ports: the frames of the other network on the port, the host's frames,
/// those whose network came from the interface.
fn stands_for(kind: WarningKind) -> Option<(FramePick, Ports)> {
    match kind {
        WarningKind::NetworksMixed { .. } => Some((Frame::names_other_net, Ports::Own)),
        WarningKind::HostFrame => Some((|f, _| f.from_host, Ports::Own)),
        WarningKind::NetworkFromInterface => Some((|f, _| f.net_from_iface, Ports::Every)),
        _ => None,
    }
}

/// Frames from the end looked at for the run's end: the last frame by stamp may end before
/// an earlier, longer one.
const LAST_FRAMES_FOR_END: usize = 64;

/// First and last time of the run, ns; `(0, 2 us)` for a run without frames or slots.
#[must_use]
pub fn run_bounds(run: &Run) -> (i64, i64) {
    let mut lo = i64::MAX;
    let mut hi = i64::MIN;
    for ch in &run.channels {
        let allowed = run.allowed_jitter_ns(ch.net).unwrap_or(0);
        if let (Some(first), Some(last)) = (ch.frames.first(), ch.frames.last()) {
            lo = lo.min(first.t_ns);
            let end = ch
                .frames
                .iter()
                .rev()
                .take(LAST_FRAMES_FOR_END)
                .map(|f| f.t_ns.saturating_add(f.wire_ns.unwrap_or(1)))
                .max()
                .unwrap_or(last.t_ns);
            hi = hi.max(end);
        }
        slot_span(ch, allowed, &mut lo, &mut hi);
    }
    if lo > hi {
        (0, view::MIN_SPAN_NS)
    } else {
        (lo, hi)
    }
}

/// Widens `lo..hi` by the channel's shown slots (not `outside`) and the window of `allowed`
/// ns after them.
fn slot_span(ch: &Channel, allowed: i64, lo: &mut i64, hi: &mut i64) {
    for v in &ch.vls {
        let shown = |s: &&Slot| !s.outside;
        if let (Some(first), Some(last)) =
            (v.slots.iter().find(shown), v.slots.iter().rev().find(shown))
        {
            *lo = (*lo).min(first.t_ns);
            *hi = (*hi).max(last.t_ns.saturating_add(allowed));
        }
    }
}

/// First and last time of the VL traffic: VL frames (with their wire time) and the shown
/// slots with their windows; `None` without a VL frame. Other traffic and unparsed frames before or
/// after it (a table load by TFTP, the next case) are left out.
#[must_use]
pub fn traffic_bounds(run: &Run) -> Option<(i64, i64)> {
    let mut lo = i64::MAX;
    let mut hi = i64::MIN;
    for ch in &run.channels {
        let mut vl = ch.frames.iter().filter(|f| f.kind == FrameKind::Data);
        let Some(first) = vl.next() else { continue };
        lo = lo.min(first.t_ns);
        hi = hi.max(first.t_ns.saturating_add(first.wire_ns.unwrap_or(1)));
        for f in vl {
            hi = hi.max(f.t_ns.saturating_add(f.wire_ns.unwrap_or(1)));
        }
        let allowed = run.allowed_jitter_ns(ch.net).unwrap_or(0);
        slot_span(ch, allowed, &mut lo, &mut hi);
    }
    (lo <= hi).then_some((lo, hi))
}

/// The "Fit all" window: the VL traffic with 2 % of its span on each side, within the run.
#[must_use]
pub fn fit_window(traffic: (i64, i64), bounds: (i64, i64)) -> ViewWindow {
    let span = traffic.1.saturating_sub(traffic.0).max(view::MIN_SPAN_NS);
    let pad = span / 50;
    ViewWindow {
        v0_ns: traffic.0.saturating_sub(pad),
        span_ns: span.saturating_add(2 * pad),
    }
    .clamped(bounds)
}

/// Span of the window shown first, ns.
pub const INITIAL_SPAN_NS: i64 = 20_000_000;

/// The window shown first: 20 ms from the start of the VL traffic `start` (all of a shorter
/// run).
#[must_use]
pub fn initial_window(start: i64, bounds: (i64, i64)) -> ViewWindow {
    ViewWindow {
        v0_ns: start,
        span_ns: INITIAL_SPAN_NS,
    }
    .clamped(bounds)
}

// ---------------------------------------------------------------- clicks

/// What a click in the timeline area does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Click {
    /// Opens or closes the VL rows of channel `c` (a click on its label).
    Toggle(usize),
    /// Selects frame `f` of channel `c` and opens the details panel (a click on its box).
    Select(usize, u32),
    /// Nothing: a click beside the boxes, or in the label column outside a channel label.
    Nothing,
}

/// The frame of `row` whose drawn box (see [`box_geom`]) covers `x_px` (from the timeline's
/// left edge); of overlapping boxes the last one, which is drawn on top.
#[must_use]
pub fn hit_frame(
    ch: &Channel,
    row: &RowIndex,
    view: ViewWindow,
    width_px: f32,
    x_px: f32,
) -> Option<u32> {
    if width_px.is_nan() || width_px <= 0.0 || !x_px.is_finite() || view.span_ns <= 0 {
        return None;
    }
    let px_per_ns = width_px / view.span_ns as f32;
    // a box reaches at most max_wire (or MIN_BOX_PX) right of its start
    let reach = row
        .max_wire
        .max(view.t_of(MIN_BOX_PX, width_px) - view.v0_ns)
        + 1;
    let t = view.t_of(x_px, width_px);
    let lo = row.starts.partition_point(|&s| s < t - reach);
    let hi = row.starts.partition_point(|&s| s <= t + 1);
    (lo..hi).rev().map(|k| row.frames[k]).find(|&i| {
        let f = &ch.frames[i as usize];
        let g = box_geom(
            view.x_of(f.t_ns, width_px),
            px_per_ns,
            f.wire_ns,
            f.captured,
        );
        x_px >= g.pre.0 && x_px <= g.end()
    })
}

/// What a click at (`x_px`, `y_px`) does: `x_px` from the timeline's left edge (negative in
/// the label column), `y_px` from the top of the (scrolled) rows. A click on a frame box
/// selects the frame; a click on a channel label opens or closes its VL rows; any other click
/// does nothing. A click never sets a marker.
#[must_use]
pub fn click_target(
    run: &Run,
    index: &TimelineIndex,
    rows: &[RowLayout],
    view: ViewWindow,
    width_px: f32,
    x_px: f32,
    y_px: f32,
) -> Click {
    let row = row_at(rows, y_px);
    if x_px < 0.0 {
        return match row {
            Some(RowKind::Channel(c)) => Click::Toggle(c),
            _ => Click::Nothing,
        };
    }
    let hit = row.and_then(|kind| {
        let top = rows.iter().find(|r| r.kind == kind)?.top;
        let (c, ri, box_top) = match kind {
            RowKind::Channel(c) => (c, index.channels.get(c).map(|ci| &ci.all), CHANNEL_BOX_TOP),
            RowKind::Vl(c, v) => (
                c,
                index.channels.get(c).and_then(|ci| ci.vls.get(v)),
                VL_BOX_TOP,
            ),
        };
        let y = y_px - top;
        if !(box_top..=box_top + BOX_H).contains(&y) {
            return None;
        }
        let f = hit_frame(run.channels.get(c)?, ri?, view, width_px, x_px)?;
        Some((c, f))
    });
    match hit {
        Some((c, f)) => Click::Select(c, f),
        None => Click::Nothing,
    }
}

// ---------------------------------------------------------------- minimap

/// Where the view sits on the minimap of the whole run: (left, width) as fractions of it,
/// clamped to [0, 1].
#[must_use]
pub fn minimap_window(bounds: (i64, i64), view: ViewWindow) -> (f32, f32) {
    let len = (bounds.1 - bounds.0).max(1) as f64;
    let l = ((view.v0_ns - bounds.0) as f64 / len).clamp(0.0, 1.0);
    let w = (view.span_ns as f64 / len).clamp(0.0, 1.0 - l);
    (l as f32, w as f32)
}

/// The view after a click or drag at `frac` (0..1) of the minimap: the same span centred there,
/// kept within the run.
#[must_use]
pub fn minimap_seek(frac: f32, bounds: (i64, i64), view: ViewWindow) -> ViewWindow {
    let len = (bounds.1 - bounds.0) as f64;
    let centre = bounds.0 + (f64::from(frac.clamp(0.0, 1.0)) * len).round() as i64;
    ViewWindow {
        v0_ns: centre - view.span_ns / 2,
        span_ns: view.span_ns,
    }
    .clamped(bounds)
}

/// A 1 ms window centred on `t_ns`, kept within the run (a warning chip's jump).
#[must_use]
pub fn jump_window(t_ns: i64, bounds: (i64, i64)) -> ViewWindow {
    const SPAN: i64 = 1_000_000;
    ViewWindow {
        v0_ns: t_ns - SPAN / 2,
        span_ns: SPAN,
    }
    .clamped(bounds)
}

#[cfg(test)]
pub(super) mod tests;
