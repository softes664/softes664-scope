// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The details panel of a selected frame: its fields as texts and the hex dump of its
//! captured bytes, and where the dump's cells and selection outline lie. No painting; `app.rs`
//! lays the texts out and paints.

use std::fmt::Write as _;
use std::net::Ipv4Addr;
use std::ops::Range;

use egui::{Color32, Pos2, Rect, Vec2};
use scope_core::frame::fmt_vl;
use scope_core::layout::{self, Group};
use scope_core::model::{
    Channel, CopySkew, End, Frame, FrameKind, MAX_COPY_SKEW_NS, MIN_IP_TOTAL, MIN_WIRE_FRAME, Net,
    Run, Unparsed, Warning, WarningKind, field_bytes,
};
use scope_core::text;
use scope_core::wire::{self, FCS_BYTES, IFG_BYTES, PREAMBLE_BYTES};

use super::axis;
use super::markers::fmt_diff;
use super::palette as pal;

/// Bytes per hex dump line.
pub const HEX_PER_LINE: usize = 16;

/// How a value is coloured.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    Normal,
    /// Fine (lateness within the allowed jitter).
    Ok,
    /// Needs a look (late, no copy on the other network, no slot).
    Alert,
    /// Too far from its copy on the other network, or with another SN than its copy.
    Apart,
    /// A broken frame: an SN out of sequence (rejected by the receiver, or a restart), or a
    /// field a frame check found wrong.
    Red,
}

impl Tone {
    /// (ground, text) of a value: a red one is a filled label drawn as a red frame
    /// ([`pal::FAULT_LABEL`]), the others plain text (`None`) in their colour.
    #[must_use]
    pub fn colours(self) -> (Option<Color32>, Color32) {
        match self {
            Self::Normal => (None, pal::TEXT),
            Self::Ok => (None, pal::VALUE_OK),
            Self::Alert => (None, pal::VALUE_ALERT),
            Self::Apart => (None, pal::VALUE_APART),
            Self::Red => (Some(pal::FAULT_LABEL.0), pal::FAULT_LABEL.1),
        }
    }
}

/// One line of the details grid.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Field {
    pub key: &'static str,
    pub value: String,
    pub tone: Tone,
}

fn field(key: &'static str, value: String) -> Field {
    Field {
        key,
        value,
        tone: Tone::Normal,
    }
}

/// On-wire breakdown: `8 + 124 + 4 + 12 B = 12.800 us`; the sum only in bytes when the link
/// speed is unknown.
#[must_use]
pub fn wire_text(captured: u16, wire_ns: Option<i64>) -> String {
    let parts = format!("{PREAMBLE_BYTES} + {captured} + {FCS_BYTES} + {IFG_BYTES} B");
    match wire_ns {
        Some(w) => format!("{parts} = {}", fmt_diff(w)),
        None => format!(
            "{parts} = {} B (link speed unknown)",
            wire::wire_bytes(captured)
        ),
    }
}

/// Start of a frame on the axis; of a frame the capture host sent (`from_host`), marked
/// approximate: its stamp may come from another clock than those of the received frames.
#[must_use]
pub fn start_text(t_ns: i64, from_host: bool) -> String {
    let t = axis::fmt_ms_grouped(t_ns);
    if from_host {
        format!("{t} approx. (another clock)")
    } else {
        t
    }
}

/// Lateness against the slot and the allowed jitter of the frame's network: `1.234 us  ≤ allowed
/// jitter (196.960 us)`, or `>` (alert); without a limit only the lateness; without a slot
/// `no slot`.
#[must_use]
pub fn lateness_text(late_ns: Option<i64>, allowed_ns: Option<i64>) -> (String, Tone) {
    let Some(late) = late_ns else {
        return ("no slot".to_owned(), Tone::Normal);
    };
    let shown = fmt_diff(late);
    let Some(allowed) = allowed_ns else {
        return (format!("{shown}  (allowed jitter unknown)"), Tone::Normal);
    };
    let (sign, tone) = if late > allowed {
        (">", Tone::Alert)
    } else {
        ("≤", Tone::Ok)
    };
    let limit = fmt_diff(allowed);
    (format!("{shown}  {sign} allowed jitter ({limit})"), tone)
}

/// A measured A/B skew and its error, the error always in us: `3.500 us (B − A) ± 0.200 us`.
#[must_use]
pub fn fmt_skew(skew_ns: i64, error_ns: i64) -> String {
    format!(
        "{} (B − A) ± {}.{:03} us",
        fmt_diff(skew_ns),
        error_ns / 1_000,
        error_ns % 1_000
    )
}

/// What the other network has of a frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Twin {
    /// Its twin, at this time on the axis.
    At(i64),
    /// None, though its VL is sent on both networks: the copy is missing (alert, as the
    /// model's `CopyMissing`).
    Missing,
    /// None: the table sends its VL on this network only.
    NotScheduled,
    /// None: the copy would lie beyond this end of the other channel, whose first or last frame
    /// starts at this time on the axis; no fault ([`scope_core::model::Ends::no_copy`]).
    Beyond(End, i64),
    /// None: the other channel has no slot at this schedule position, or one outside its
    /// traffic, so the model reports no `CopyMissing`.
    OutsideOther,
    /// The frame has no slot, so no schedule position to pair it by.
    NoSlot,
    /// No twins computed: phase ambiguous, or no table.
    Unknown,
    /// The other network's channel is paired with another channel of this network (twins
    /// pair the reference channel with one channel of the other network only).
    OtherInterface,
    /// The other network was not captured.
    NotCaptured,
}

/// A/B skew of `f`, a frame of channel `c` on `net` whose copy is `twin`: the measured one, with
/// the limit and the tone [`Tone::Apart`] when it is over it; without a measured one, why the
/// twin gives none, or [`skew_text`].
fn skew_of(run: &Run, c: usize, net: Net, f: &Frame, twin: Twin) -> (String, Tone) {
    let CopySkew::Measured {
        channels, error_ns, ..
    } = run.copy_skew
    else {
        return skew_text(net, f.t_ns, twin);
    };
    match (f.copy_skew_ns, twin) {
        (Some(s), _) if f.is_apart() => (
            format!(
                "{}, limit {}",
                fmt_skew(s, error_ns),
                fmt_diff(MAX_COPY_SKEW_NS)
            ),
            Tone::Apart,
        ),
        (Some(s), _) => (fmt_skew(s, error_ns), Tone::Normal),
        // the twin shares the schedule position only; no alert, as the model has no warning
        (None, Twin::At(_)) => {
            let why = if !channels.contains(&c) {
                format!("not measured on this {net:?} interface")
            } else if f.from_host {
                "not measured: sent by the capture host".to_owned()
            } else {
                "not paired with a copy (by SN or IPv4 identification)".to_owned()
            };
            (why, Tone::Normal)
        }
        (None, _) => skew_text(net, f.t_ns, twin),
    }
}

/// A/B skew of a frame on `net` at `t_ns` against its twin on the other network, as B − A,
/// marked approximate: for a run whose port clocks have no known offset; else why there is no
/// twin, an alert only for a missing copy.
#[must_use]
pub fn skew_text(net: Net, t_ns: i64, twin: Twin) -> (String, Tone) {
    let other = match net {
        Net::A => Net::B,
        Net::B => Net::A,
    };
    let normal = |s: String| (s, Tone::Normal);
    match twin {
        Twin::At(tw) => {
            let d = match net {
                Net::A => tw - t_ns,
                Net::B => t_ns - tw,
            };
            (
                format!("{} (B − A) approx. (separate port clocks)", fmt_diff(d)),
                Tone::Normal,
            )
        }
        Twin::Missing => (format!("no copy on {other:?}"), Tone::Alert),
        Twin::NotScheduled => normal(format!("VL not on {other:?}")),
        Twin::Beyond(end, at) => normal(format!("no copy: {}", end_text(other, end, at))),
        Twin::OutsideOther => normal(format!("no slot on {other:?} here")),
        Twin::NoSlot => normal("no slot: no twin".to_owned()),
        Twin::Unknown => normal("phase unknown: no twins".to_owned()),
        Twin::OtherInterface => normal(format!("{other:?} paired with another {net:?} interface")),
        Twin::NotCaptured => normal(format!("{other:?} not captured")),
    }
}

/// `first` or `last`: which frame of a channel is at its `end`.
fn end_word(end: End) -> &'static str {
    match end {
        End::First => "first",
        End::Last => "last",
    }
}

/// The frame at the `end` of a channel of network `net`, which starts at `t_ns` on the axis:
/// `last frame of network A at 4035.500 ms`.
#[must_use]
pub fn end_text(net: Net, end: End, t_ns: i64) -> String {
    let (which, at) = (end_word(end), axis::fixed_ms(t_ns, 3));
    format!("{which} frame of network {net:?} at {at} ms")
}

/// When the frame at the `end` of `ch` starts; `None` for a channel without a VL frame.
fn end_ns(ch: &Channel, end: End) -> Option<i64> {
    let span = ch.ends.span?;
    Some(match end {
        End::First => span.first_ns,
        End::Last => span.last_ns,
    })
}

/// What the other network has of frame `i` of channel `c` (see [`Twin`]). A missing copy is
/// the model's: a `CopyMissing` warning pointing at this frame.
#[must_use]
pub fn twin_of(run: &Run, c: usize, i: u32) -> Twin {
    let Some(ch) = run.channels.get(c) else {
        return Twin::NotCaptured;
    };
    let Some(f) = ch.frames.get(i as usize) else {
        return Twin::NotCaptured;
    };
    let Some(o) = ch.twins.and_then(|o| run.channels.get(o)) else {
        let paired_here = |o: &scope_core::model::Channel| {
            o.twins
                .and_then(|t| run.channels.get(t))
                .is_some_and(|t| t.net == ch.net)
        };
        let others = run.channels.iter().filter(|o| o.net != ch.net);
        return if others.clone().any(paired_here) {
            Twin::OtherInterface
        } else if others.count() > 0 {
            Twin::Unknown
        } else {
            Twin::NotCaptured
        };
    };
    let on_both = run
        .table
        .as_ref()
        .and_then(|t| t.vl_by_id(f.vl))
        .is_some_and(scope_core::table::VlDef::on_both);
    // only for a frame without a twin: one pass over the warnings
    let copy_missing = || {
        run.warnings
            .iter()
            .any(|w| w.kind == WarningKind::CopyMissing && w.other == Some((c, i)))
    };
    let beyond = || {
        let no_copy = &ch.ends.no_copy;
        let k = no_copy.binary_search_by_key(&i, |n| n.0).ok()?;
        let end = no_copy[k].1;
        Some(Twin::Beyond(end, end_ns(o, end)?))
    };
    match f.twin.and_then(|t| o.frames.get(t as usize)) {
        Some(tw) => Twin::At(tw.t_ns),
        None if f.slot.is_none() => Twin::NoSlot,
        None if !on_both => Twin::NotScheduled,
        None if copy_missing() => Twin::Missing,
        None => beyond().unwrap_or(Twin::OutsideOther),
    }
}

/// Bytes of one hex group: a double space after every eighth byte of a line.
const HEX_GROUP: usize = 8;
/// Width of the hex column, characters: 16 cells of two digits, 15 spaces and one more
/// between the two groups of eight.
pub const HEX_WIDTH: usize = 48;
/// Column of the ASCII column, characters from the start of the hex column.
pub const ASCII_COL: usize = 50;
/// Columns before the hex column of a dump line: the offset and two spaces.
pub const DUMP_LEFT_COLS: usize = 6;

/// One line of the dump: its offset, the frame bytes it shows, the hex text (padded to
/// [`HEX_WIDTH`]) and the ASCII text (`.` for a byte outside `0x20..=0x7e`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DumpLine {
    pub offset: usize,
    pub bytes: Range<usize>,
    pub hex: String,
    pub ascii: String,
}

/// Dump lines of `bytes`, [`HEX_PER_LINE`] bytes a line; the last line holds the rest.
#[must_use]
pub fn dump_lines(bytes: &[u8]) -> Vec<DumpLine> {
    bytes
        .chunks(HEX_PER_LINE)
        .enumerate()
        .map(|(n, chunk)| {
            let offset = n * HEX_PER_LINE;
            let mut hex = String::new();
            for (k, b) in chunk.iter().enumerate() {
                if k > 0 {
                    hex.push(' ');
                    if k == HEX_GROUP {
                        hex.push(' ');
                    }
                }
                let _ = write!(hex, "{b:02x}");
            }
            DumpLine {
                offset,
                bytes: offset..offset + chunk.len(),
                hex: format!("{hex:<HEX_WIDTH$}"),
                ascii: chunk.iter().map(|&b| ascii_char(b)).collect(),
            }
        })
        .collect()
}

fn ascii_char(b: u8) -> char {
    if (0x20..=0x7e).contains(&b) {
        char::from(b)
    } else {
        '.'
    }
}

/// Column (from the start of the hex column) where byte `k` of a line starts.
#[must_use]
pub fn hex_col(k: usize) -> usize {
    3 * k + usize::from(k >= HEX_GROUP)
}

/// The cells of one dump line: where its bytes' hex and ASCII characters are painted.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LineCells {
    /// Top left of the line (its offset column), px.
    pub origin: Pos2,
    /// Width of a character of the dump's font, px.
    pub cw: f32,
    /// Height of the line, px.
    pub row_h: f32,
}

impl LineCells {
    /// Rect of the hex cell (two digits) of byte `k` of the line.
    #[must_use]
    pub fn hex(&self, k: usize) -> Rect {
        self.cell(DUMP_LEFT_COLS + hex_col(k), 2)
    }

    /// Rect of the ASCII character of byte `k` of the line.
    #[must_use]
    pub fn ascii(&self, k: usize) -> Rect {
        self.cell(DUMP_LEFT_COLS + ASCII_COL + k, 1)
    }

    fn cell(&self, col: usize, width: usize) -> Rect {
        Rect::from_min_size(
            Pos2::new(self.origin.x + col as f32 * self.cw, self.origin.y),
            Vec2::new(width as f32 * self.cw, self.row_h),
        )
    }
}

/// Gap between the hex cells of a selection and their outline, px: the space between two cells
/// (a character wide) leaves room on the sides, the space between two lines above and below.
pub const HEX_OUTLINE_GAP: Vec2 = Vec2::new(2.0, 1.0);
/// Gap between the ASCII cells of a selection and their outline, px: the characters touch, so
/// the sides lie a stroke's width inside the run, the stroke on the run's first and last pixel
/// column and off the next characters; above and below as in the hex column.
pub const ASCII_OUTLINE_GAP: Vec2 = Vec2::new(-OUTLINE_STROKE, 1.0);
/// Width of the selection outline, px; it is painted outside its rect.
pub const OUTLINE_STROKE: f32 = 1.0;

/// Outline of the bytes `selected` on the dump line holding the bytes `line`: one rect around
/// the run of their cells (`cell(k)` gives the rect of byte `k` of the line), `gap` off it on
/// every side (a negative gap lies inside it); `None` when no selected byte is on the line. A
/// selection over several lines has one outline on each.
#[must_use]
pub fn selection_outline(
    line: &Range<usize>,
    selected: &Range<usize>,
    cell: impl Fn(usize) -> Rect,
    gap: Vec2,
) -> Option<Rect> {
    let first = selected.start.max(line.start);
    let end = selected.end.min(line.end);
    (first < end).then(|| {
        cell(first - line.start)
            .union(cell(end - 1 - line.start))
            .expand2(gap)
    })
}

/// A byte of a dump line: its hex cell or its ASCII character, by index in the line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cell {
    Hex(usize),
    Ascii(usize),
}

/// What a character column (from the start of the hex column) of a dump line is; `None` on a
/// space between cells or past the line.
#[must_use]
pub fn hit(col: usize) -> Option<Cell> {
    if col >= ASCII_COL {
        let k = col - ASCII_COL;
        return (k < HEX_PER_LINE).then_some(Cell::Ascii(k));
    }
    (0..HEX_PER_LINE)
        .find(|&k| (hex_col(k)..hex_col(k) + 2).contains(&col))
        .map(Cell::Hex)
}

/// Bytes of the selected field (group, field), if it exists.
#[must_use]
pub fn selected_range(groups: &[Group], sel: Option<(usize, usize)>) -> Option<Range<usize>> {
    let (g, k) = sel?;
    groups.get(g)?.fields.get(k).map(|f| f.bytes.clone())
}

/// Groups of frame `i` of channel `c` (none when out of range).
#[must_use]
pub fn frame_layout(run: &Run, c: usize, i: u32) -> Vec<Group> {
    run.channels
        .get(c)
        .and_then(|ch| ch.frames.get(i as usize))
        .map_or_else(Vec::new, |f| layout::layout(frame_bytes(run, c, i), f.kind))
}

/// Fragment k / n and offset: `1 / 2 · offset 0`; `?` for an unnumbered fragment.
#[must_use]
pub fn fragment_text(k: u8, n: u8, off: u16) -> String {
    if n == 0 {
        format!("? · offset {off}")
    } else {
        format!("{k} / {n} · offset {off}")
    }
}

/// The `Fragment` value of frame `f`, frame `i` of channel `ch`. Of a message that an end of the
/// channel cut, the parts not known are `?`, and the frame at that end follows:
/// `1 / ? · offset 0 · message cut: last frame of network A at 4035.500 ms`.
fn fragment_value(ch: &Channel, i: u32, f: &Frame) -> String {
    let cut: Vec<(End, i64)> = (ch.ends.cut.iter())
        .filter(|c| c.0 == i)
        .filter_map(|&(_, end)| Some((end, end_ns(ch, end)?)))
        .collect();
    let off = f.frag_off;
    match *cut.as_slice() {
        [] => fragment_text(f.frag_k, f.frag_n, off),
        [(End::Last, at), ..] => {
            let why = end_text(ch.net, End::Last, at);
            format!("{} / ? · offset {off} · message cut: {why}", f.frag_k)
        }
        [(End::First, at), ref rest @ ..] => {
            let why = end_text(ch.net, End::First, at);
            let too = rest.iter().fold(String::new(), |s, &(end, at)| {
                format!("{s}, {} at {} ms", end_word(end), axis::fixed_ms(at, 3))
            });
            let known = fragment_text(0, 0, off);
            format!("{known} · message cut: {why}{too}")
        }
    }
}

/// Why a frame was not parsed.
#[must_use]
pub fn unparsed_text(u: Unparsed) -> &'static str {
    match u {
        Unparsed::Short => "too short",
        Unparsed::MacConstant => "destination MAC is not a VL address",
        Unparsed::NotIpv4 => "not IPv4",
        Unparsed::NotUdp => "not UDP",
        Unparsed::NoNetwork => "no network from the source MAC",
    }
}

/// Title of the panel: `Network A · VL 18 · SN 5`.
#[must_use]
pub fn title(ch: &Channel, i: u32) -> String {
    let Some(f) = ch.frames.get(i as usize) else {
        return String::new();
    };
    match f.kind {
        FrameKind::Data => format!("Network {:?} · {} · SN {}", ch.net, fmt_vl(f.vl), f.sn),
        FrameKind::Unparsed(_) => format!("Network {:?} · frame {i} (not parsed)", ch.net),
        FrameKind::Other(p) => format!("Network {:?} · {}", ch.net, p.name()),
    }
}

/// The `SN` field of frame `i` of channel `c`, SN `sn`: with the reason when the frame has an SN
/// warning (`21, after 19: a receiver drops it`, `0: the sender restarted`), in its red.
fn sn_field(run: &Run, c: usize, i: u32, sn: u8) -> Field {
    let on_frame = |w: &&Warning| w.channel == Some(c) && w.frame == Some(i);
    let why = run
        .warnings
        .iter()
        .filter(on_frame)
        .find_map(|w| match w.kind {
            WarningKind::SnRejected { psn } => {
                Some(format!("{sn}, after {psn}: a receiver drops it"))
            }
            WarningKind::SnRestart => Some(format!("{sn}: the sender restarted")),
            _ => None,
        });
    why.map_or_else(|| field("SN", sn.to_string()), |value| red("SN", value))
}

/// The `Copy SN` field of frame `i` of channel `c` when it is one copy of a pair whose SNs differ
/// (a `CopySnDiffers` warning on either copy): the other copy's SN and network, in its pink.
fn copy_sn_field(run: &Run, c: usize, i: u32) -> Option<Field> {
    let here = (c, i);
    let mut differs = run
        .warnings
        .iter()
        .filter(|w| w.kind == WarningKind::CopySnDiffers);
    let (oc, oi) = differs.find_map(|w| {
        let on = w.channel.zip(w.frame);
        if on == Some(here) {
            w.other
        } else if w.other == Some(here) {
            on
        } else {
            None
        }
    })?;
    let (net, sn) = net_and_sn(run, (oc, oi))?;
    Some(Field {
        key: "Copy SN",
        value: format!("{sn} on {}", net.name()),
        tone: Tone::Apart,
    })
}

/// The network of channel `c` of `run` and the SN of its frame `i`; `None` when there is no such
/// frame.
pub fn net_and_sn(run: &Run, (c, i): (usize, u32)) -> Option<(Net, u8)> {
    let ch = run.channels.get(c)?;
    Some((ch.net, ch.frames.get(i as usize)?.sn))
}

/// A field in red: a value a warning marks as wrong.
fn red(key: &'static str, value: String) -> Field {
    Field {
        key,
        value,
        tone: Tone::Red,
    }
}

/// The kinds of the warnings on frame `i` of channel `c`, in the run's order: the model gives a
/// frame's checks in the order of [`WarningKind::ALL`], so their fields keep one order.
fn warnings_on(run: &Run, c: usize, i: u32) -> Vec<WarningKind> {
    run.warnings
        .iter()
        .filter(|w| w.channel == Some(c) && w.frame == Some(i))
        .map(|w| w.kind)
        .collect()
}

/// The `Captured` field of frame `f`; with `FrameShort` or `FrameLong` among its warnings
/// `checks`, in red with its length with the FCS and the limit it breaks
/// (`50 B: 54 with FCS, under 64`).
fn captured_field(f: &Frame, checks: &[WarningKind]) -> Field {
    let plain = format!("{} B", f.captured);
    let why = checks.iter().find_map(|k| match *k {
        WarningKind::FrameShort => Some(format!("under {MIN_WIRE_FRAME}")),
        WarningKind::FrameLong { lmax } => Some(format!("over Lmax {lmax}")),
        _ => None,
    });
    match why {
        Some(why) => {
            let wire = i64::from(f.captured) + FCS_BYTES;
            red("Captured", format!("{plain}: {wire} with FCS, {why}"))
        }
        None => field("Captured", plain),
    }
}

/// The `UDP ports` field of frame `f`; with `UdpPorts` among its warnings `checks`, in red
/// (`1100 → 2999: not in the table`).
fn udp_field(f: &Frame, checks: &[WarningKind]) -> Field {
    let ports = f
        .udp
        .map_or_else(|| "—".to_owned(), |(s, d)| format!("{s} → {d}"));
    if checks.contains(&WarningKind::UdpPorts) {
        red("UDP ports", format!("{ports}: not in the table"))
    } else {
        field("UDP ports", ports)
    }
}

/// The field a frame check warning `kind` adds after `Fragment`, in red with the reason
/// (`0x1235: should be 0x1234`); `None` for a warning that adds none.
fn check_field(kind: WarningKind) -> Option<Field> {
    Some(match kind {
        WarningKind::SourceMac { mac } => red(
            "Source MAC",
            format!("{}: wrong constant field", text::fmt_mac(mac)),
        ),
        WarningKind::IpChecksum { found, expected } => red(
            "IPv4 checksum",
            format!("0x{found:04x}: should be 0x{expected:04x}"),
        ),
        WarningKind::IpLength { total, .. } if total < MIN_IP_TOTAL => {
            red("IPv4 length", format!("{total}: under {MIN_IP_TOTAL}"))
        }
        WarningKind::IpLength { total, room } => {
            red("IPv4 length", format!("{total}: the frame holds {room}"))
        }
        WarningKind::IpDestination { addr } => red(
            "IPv4 dest.",
            format!("{}: not in the table", Ipv4Addr::from(addr)),
        ),
        _ => return None,
    })
}

/// Fields of frame `i` of channel `c`, in the order the panel shows them.
#[must_use]
pub fn fields(run: &Run, c: usize, i: u32) -> Vec<Field> {
    let Some(ch) = run.channels.get(c) else {
        return Vec::new();
    };
    let Some(f) = ch.frames.get(i as usize) else {
        return Vec::new();
    };
    let mut out = vec![field("Network", format!("{:?} ({})", ch.net, ch.iface))];
    match f.kind {
        FrameKind::Data => {
            out.push(field("VL", f.vl.to_string()));
            out.push(sn_field(run, c, i, f.sn));
            out.extend(copy_sn_field(run, c, i));
        }
        FrameKind::Unparsed(u) => out.push(Field {
            key: "Parsed",
            value: format!("no: {}", unparsed_text(u)),
            tone: Tone::Alert,
        }),
        FrameKind::Other(_) => {}
    }
    out.push(field("Start", start_text(f.t_ns, f.from_host)));
    out.push(field("On wire", wire_text(f.captured, f.wire_ns)));
    let checks = warnings_on(run, c, i);
    out.push(captured_field(f, &checks));
    if f.from_host {
        out.push(field("Sent by", "capture host".to_owned()));
    }
    if let FrameKind::Other(p) = f.kind {
        // not VL traffic: no VL, slot or lateness; the protocol is all there is
        out.push(field("Protocol", p.name()));
        return out;
    }
    if f.kind == FrameKind::Data {
        out.push(udp_field(f, &checks));
        out.push(field("IPv4 id", f.ip_id.to_string()));
        out.push(field("Fragment", fragment_value(ch, i, f)));
        out.extend(checks.iter().filter_map(|&k| check_field(k)));
    }
    let slot = f
        .slot
        .and_then(|(r, k)| ch.vls.get(usize::from(r))?.slots.get(k as usize));
    out.push(match slot {
        Some(s) => field(
            "Slot",
            format!(
                "{} · period {} entry {}",
                axis::fmt_ms_grouped(s.t_ns),
                s.period,
                s.entry
            ),
        ),
        None => Field {
            key: "Slot",
            value: "none".to_owned(),
            tone: if run.table.is_some() && f.kind == FrameKind::Data {
                Tone::Alert
            } else {
                Tone::Normal
            },
        },
    });
    let (late, tone) = lateness_text(f.late_ns, run.allowed_jitter_ns(ch.net));
    out.push(Field {
        key: "Lateness",
        value: late,
        tone,
    });
    let (skew, tone) = skew_of(run, c, ch.net, f, twin_of(run, c, i));
    out.push(Field {
        key: "A/B skew",
        value: skew,
        tone,
    });
    out
}

/// Adds to `out` the bytes of a frame of `n` bytes that a warning of `kind` on it marks as
/// wrong: the SN byte, or the fields a frame check holds wrong ([`field_bytes`]).
fn wrong_of(kind: WarningKind, n: usize, out: &mut Vec<Range<usize>>) {
    match kind {
        WarningKind::SnRejected { .. } | WarningKind::SnRestart => out.push(n.saturating_sub(1)..n),
        kind => out.extend(field_bytes(kind)),
    }
}

/// Bytes of frame `i` of channel `c` that its warnings mark as wrong (see [`wrong_of`]), for the
/// field tree and the dump to show in the frame's red; none on a frame without such a warning.
#[must_use]
pub fn wrong_bytes(run: &Run, c: usize, i: u32) -> Vec<Range<usize>> {
    let n = frame_bytes(run, c, i).len();
    let mut out = Vec::new();
    for k in warnings_on(run, c, i) {
        wrong_of(k, n, &mut out);
    }
    out
}

/// Whether a field over `bytes` holds one of the `wrong` bytes.
#[must_use]
pub fn is_wrong(bytes: &Range<usize>, wrong: &[Range<usize>]) -> bool {
    wrong
        .iter()
        .any(|w| w.start < bytes.end && bytes.start < w.end)
}

/// Captured bytes of frame `i` of channel `c` (no FCS).
#[must_use]
pub fn frame_bytes(run: &Run, c: usize, i: u32) -> &[u8] {
    run.channels
        .get(c)
        .and_then(|ch| {
            let f = ch.frames.get(i as usize)?;
            ch.data.get(f.bytes.clone())
        })
        .unwrap_or(&[])
}

#[cfg(test)]
mod tests;
