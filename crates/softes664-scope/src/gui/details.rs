// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The details panel of a selected frame: what the analyzer says of it, its fields as texts, the hex
//! dump of its captured bytes, and where the dump's cells and selection outline lie. No painting;
//! `app/panel.rs` lays the texts out and paints.

use std::fmt::Write as _;
use std::ops::Range;

use egui::{Color32, Pos2, Rect, Vec2};
use scope_core::frame::{fmt_vl, net_name};
use scope_core::judgement::{Dictionary, Kind};
use scope_core::layout::{self, Group};
use scope_core::model::{Channel, FrameKind, Run, Unparsed};
use scope_core::text::fmt_diff;
use scope_core::wire::{self, FCS_BYTES, IFG_BYTES, PREAMBLE_BYTES};
use scope_file::results::Results;

use super::axis;
use super::palette as pal;
use super::reasons::{Said, of_frame};

/// The key of a fault that the analyzer found, and of a check that it did not make.
const FAULT: &str = "Fault";
const NOT_CHECKED: &str = "Not checked";
/// What the names of the fields of the UDP header begin with.
const UDP: &str = "udp.";

/// Bytes per hex dump line.
pub const HEX_PER_LINE: usize = 16;

/// How a value is coloured.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    Normal,
    /// A fault that the analyzer found.
    Red,
    /// A check that the analyzer did not make.
    NotJudged,
}

impl Tone {
    /// (ground, text) of a value: a red one is a filled label drawn as a red frame
    /// ([`pal::FAULT_LABEL`]), the others plain text (`None`) in their colour.
    #[must_use]
    pub fn colours(self) -> (Option<Color32>, Color32) {
        match self {
            Self::Normal => (None, pal::TEXT),
            Self::Red => (Some(pal::FAULT_LABEL.0), pal::FAULT_LABEL.1),
            Self::NotJudged => (Some(pal::UNPARSED_DARK), pal::UNPARSED_TEXT),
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

/// The time from the copy on A to that on B, between `low_ns` and `high_ns`: the middle of the two and
/// how far it may be wrong, always in us: `3.500 us (B − A) ± 0.200 us`.
#[must_use]
pub fn skew_text((low_ns, high_ns): (i64, i64)) -> String {
    let error_ns = low_ns.abs_diff(high_ns).div_ceil(2);
    format!(
        "{} (B − A) ± {}.{:03} us",
        fmt_diff(i64::midpoint(low_ns, high_ns)),
        error_ns / 1_000,
        error_ns % 1_000
    )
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

/// Why a frame was not parsed.
#[must_use]
pub fn unparsed_text(u: Unparsed) -> &'static str {
    match u {
        Unparsed::Short => "too short",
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
    let net = net_name(ch.net);
    match f.kind {
        FrameKind::Data => format!("Network {net} · {} · SN {}", fmt_vl(f.vl), f.sn),
        FrameKind::Unparsed(_) => format!("Network {net} · frame {i} (not parsed)"),
        FrameKind::Other(p) => format!("Network {net} · {}", p.name()),
    }
}

/// The entry of the schedule that `results` give frame `i` of channel `c`, and how late the frame came,
/// where they tell it.
fn slot(results: &Results, c: usize, i: u32) -> Vec<Field> {
    let entry = |period, entry| field("Slot", format!("period {period}, entry {entry}"));
    if let Some((due, late_ns)) = results.layer(c).and_then(|layer| layer.place(i)) {
        let slot = entry(due.period, due.entry);
        return vec![slot, field("Lateness", fmt_diff(late_ns))];
    }
    if let Some((period, index)) = results.untimed_place(c, i) {
        return vec![entry(period, index)];
    }
    let unplaced = results.is_unplaced(c, i);
    let not_determined = unplaced.then(|| field("Slot", "not determined".to_owned()));
    not_determined.into_iter().collect()
}

/// Fields of frame `i` of channel `c`: its reasons, its place in the schedule, then what it holds.
#[must_use]
pub fn fields(run: &Run, results: &Results, c: usize, i: u32) -> Vec<Field> {
    let Some(ch) = run.channels.get(c) else {
        return Vec::new();
    };
    let Some(f) = ch.frames.get(i as usize) else {
        return Vec::new();
    };
    let reason = |said: Said<'_>| {
        let (key, tone) = match said.reason.kind {
            Kind::Failure => (FAULT, Tone::Red),
            Kind::NotJudged | Kind::InputError => (NOT_CHECKED, Tone::NotJudged),
        };
        let value = said.text(run, results);
        Field { key, value, tone }
    };
    let mut out: Vec<Field> = of_frame(run, results, (c, i)).map(reason).collect();
    out.extend(slot(results, c, i));
    out.push(field(
        "Network",
        format!("{} ({})", net_name(ch.net), ch.iface),
    ));
    match f.kind {
        FrameKind::Data => {
            out.push(field("VL", f.vl.to_string()));
            out.push(field("SN", f.sn.to_string()));
        }
        FrameKind::Unparsed(u) => {
            out.push(field("Parsed", format!("no: {}", unparsed_text(u))));
        }
        FrameKind::Other(_) => {}
    }
    out.push(field("Start", axis::fmt_ms_grouped(f.t_ns)));
    out.push(field("On wire", wire_text(f.captured, f.wire_ns)));
    out.push(field("Captured", format!("{} B", f.captured)));
    if f.from_host {
        out.push(field("Sent by", "capture host".to_owned()));
    }
    if let FrameKind::Other(p) = f.kind {
        out.push(field("Protocol", p.name()));
        return out;
    }
    if f.kind == FrameKind::Data {
        let ports = f.udp.map(|(from, to)| format!("{from} → {to}"));
        out.push(field("UDP ports", ports.unwrap_or_else(|| "—".to_owned())));
        out.push(field("IPv4 id", f.ip_id.to_string()));
        let fragment = fragment_text(f.frag_k, f.frag_n, f.frag_off);
        out.push(field("Fragment", fragment));
    }
    if let Some(limits) = results.skew(c, i) {
        out.push(field("A/B skew", skew_text(limits)));
    }
    out
}

/// Bytes of frame `i` of channel `c` that a fault names: its header fields and the byte at its value
/// `offset`. A check not made names none, as nothing was found wrong there.
#[must_use]
pub fn wrong_bytes(run: &Run, results: &Results, c: usize, i: u32) -> Vec<Range<usize>> {
    let len = frame_bytes(run, c, i).len();
    let frame = run.channels.get(c).and_then(|ch| ch.frames.get(i as usize));
    let first = frame.is_some_and(|f| f.frag_off == 0);
    let dictionary = Dictionary::embedded();
    let mut out = Vec::new();
    for said in of_frame(run, results, (c, i)) {
        if said.reason.kind != Kind::Failure {
            continue;
        }
        let Some(entry) = dictionary.code(said.code()) else {
            continue;
        };
        // a later fragment has data where the first one has the UDP header
        let in_frame = |name: &&String| first || !name.starts_with(UDP);
        let fields = entry.fields.iter().filter(in_frame);
        out.extend(fields.filter_map(|name| dictionary.field_range(name, len)));
        let offset = said.reasons.value(said.reason, "offset");
        let at = offset.and_then(|v| v.parse::<usize>().ok());
        out.extend(at.filter(|at| *at < len).map(|at| at..at + 1));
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
