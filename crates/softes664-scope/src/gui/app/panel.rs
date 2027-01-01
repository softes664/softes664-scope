// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The details panel of the selected frame: its fields, its field tree and its hex dump.

use std::ops::Range;

use egui::collapsing_header::CollapsingState;
use egui::{Align, Align2, Color32, FontId, Layout, Margin, RichText, Sense, Stroke, Vec2};
use scope_core::layout::{self, field_at};
use scope_core::query::Target;

use super::reveal::Reveal;
use super::{App, FieldReveal, LABEL_RADIUS, MINIMAP_PANEL_H, PANEL_LINE_H, filled, legend};
use crate::gui::details;
use crate::gui::palette as pal;
use crate::gui::timeline as tl;

/// Height of the details panel when it is first opened, px.
pub(super) const FIRST_H: f32 = 240.0;
/// Least height of the details panel, px, except in a window too low for it ([`most_height`]).
pub(super) const LEAST_H: f32 = 120.0;
/// Space above and below the contents of the details panel, px.
pub(super) const PAD_Y: i8 = 8;
/// Width of the details panel's outline, px.
pub(super) const OUTLINE: f32 = 1.0;
/// Height of the details panel with its title row alone, px.
const TITLE_H: f32 = CLOSE_PX + 2.0 * (PAD_Y as f32 + OUTLINE) + PANEL_LINE_H;
/// Width of the field list beside the frame details, px.
const FIELDS_PANEL_W: f32 = 400.0;
/// Narrowest field tree, px: below it the dump gives way and scrolls sideways.
const TREE_MIN_W: f32 = 200.0;
/// Side of a panel's × button, px.
pub(super) const CLOSE_PX: f32 = 28.0;
/// Longest time that the columns of a frame scroll to its red field, s.
const SCROLL_S: f64 = 1.0;
/// Gap between the three columns of the details panel, px.
const DETAILS_GAP: f32 = 24.0;

/// Greatest height of the details panel in the height `room` that the bars above leave, px: the
/// legend, the overview, the time axis and one channel row keep theirs. In less room the timeline
/// gives way first, down to [`LEAST_H`] of the panel, then the panel, down to its title row.
pub(super) fn most_height(room: f32) -> f32 {
    let beside_timeline = room - legend::PANEL_H - MINIMAP_PANEL_H;
    let most = beside_timeline - tl::AXIS_H - tl::CHANNEL_ROW_H;
    most.max(LEAST_H.min(beside_timeline)).max(TITLE_H)
}

impl App {
    /// Fields of the selected frame, its field tree and its dump; × closes the panel. A click
    /// anywhere in the panel but on × brings the frame into view ([`Reveal::Follow`]); a double
    /// click on the title zooms on it.
    pub(super) fn details_panel(&mut self, ui: &mut egui::Ui) {
        let panel_rect = ui.max_rect();
        let Some((close, title)) = self.details_contents(ui) else {
            return;
        };
        if close.clicked() {
            self.details_open = false;
            return;
        }
        let Some(sel) = self.selected else { return };
        let clicked = ui.input(|i| i.pointer.primary_clicked());
        if clicked && ui.rect_contains_pointer(panel_rect) && !close.hovered() {
            self.follow(sel);
        }
        if title.double_clicked() {
            self.zoom_on(sel);
        }
    }

    /// Reveals frame `f` of `channel` with [`Reveal::Follow`].
    fn follow(&mut self, (channel, f): (usize, u32)) {
        let Some(doc) = &self.doc else { return };
        if let Some(target) = Target::frame(&doc.run, channel, f) {
            self.reveal(target, Reveal::Follow);
        }
    }

    /// Draws the panel; returns the responses of × and of the title, `None` with no run open.
    fn details_contents(&mut self, ui: &mut egui::Ui) -> Option<(egui::Response, egui::Response)> {
        let doc = self.doc.as_ref()?;
        let sel = self.selected.filter(|&(c, f)| {
            doc.run
                .channels
                .get(c)
                .is_some_and(|ch| (f as usize) < ch.frames.len())
        });
        let (close, title) = header(
            ui,
            sel.map(|(c, f)| details::title(&doc.run.channels[c], f)),
        );
        // egui moves a panel whose contents are higher than it: the height of what is under the
        // title row is not reported, so in a very low panel it is cut and the row stays
        let rest = ui.available_rect_before_wrap();
        let panel = ui;
        let ui = &mut panel.new_child(egui::UiBuilder::new().max_rect(rest));
        ui.separator();
        let Some((c, f)) = sel else {
            ui.label(RichText::new("Click a frame box to see its fields.").color(pal::TEXT_DIM));
            // a frame selected again is newly shown: its columns scroll to its red field
            self.fields_shown = None;
            return Some((close, title));
        };
        let fields = details::fields(&doc.run, &doc.results, c, f);
        let wrong = details::wrong_bytes(&doc.run, &doc.results, c, f);
        let newly_shown = self.fields_shown != Some((c, f));
        let groups = details::frame_layout(&doc.run, c, f);
        let bytes = details::frame_bytes(&doc.run, c, f);
        let marks = Marks {
            groups: &groups,
            wrong: &wrong,
            to_red: newly_shown,
        };
        let mut field_sel = self.field_sel;
        let mut reveal = self.field_reveal.take();
        let mut settled = true;
        // the columns scroll in any height, and the dump's title is never wrapped
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = DETAILS_GAP;
            // solid bars take their own strip instead of floating over the last row
            ui.spacing_mut().scroll = egui::style::ScrollStyle::solid();
            settled &= fields_column(ui, &fields, newly_shown);
            // the dump keeps its full width; the tree takes what is left
            let tree_w = (ui.available_width() - dump_width(ui) - DETAILS_GAP).max(TREE_MIN_W);
            ui.allocate_ui_with_layout(
                Vec2::new(tree_w, ui.available_height()),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    ui.label(RichText::new("Fields").color(pal::TEXT_DIM));
                    egui::ScrollArea::vertical()
                        .id_salt("details-tree")
                        .scroll_bar_visibility(
                            egui::scroll_area::ScrollBarVisibility::AlwaysVisible,
                        )
                        .auto_shrink([false, false])
                        .min_scrolled_height(0.0)
                        .show(ui, |ui| {
                            settled &= field_tree(ui, &marks, &mut field_sel, &mut reveal);
                        });
                },
            );
            ui.vertical(|ui| {
                let title = RichText::new("Bytes (no FCS)").color(pal::TEXT_DIM);
                ui.add(egui::Label::new(title).extend());
                egui::Frame::new()
                    .fill(pal::BG)
                    .stroke(Stroke::new(1.0, pal::BORDER))
                    .corner_radius(4)
                    .inner_margin(Margin::same(8))
                    .show(ui, |ui| {
                        egui::ScrollArea::both()
                            .scroll_bar_visibility(
                                egui::scroll_area::ScrollBarVisibility::AlwaysVisible,
                            )
                            .auto_shrink([false, false])
                            .min_scrolled_height(0.0)
                            .show(ui, |ui| {
                                settled &= dump(ui, bytes, &marks, &mut field_sel, &mut reveal);
                            });
                    });
            });
        });
        // in a narrow window the columns reach past its right edge, and the panel with them
        panel.expand_to_include_x(ui.min_rect().right());
        panel.expand_to_include_y(panel.max_rect().bottom());
        self.columns_drawn((c, f), settled);
        self.field_sel = field_sel;
        if reveal.is_some() {
            // the tree is drawn before the dump: a dump click scrolls the tree next frame
            ui.ctx().request_repaint();
        }
        self.field_reveal = reveal;
        Some((close, title))
    }

    /// Notes that the columns of `frame` were drawn, `settled` when its red field is in view. One that
    /// does not come into view is given up after [`SCROLL_S`]: each try draws the window again.
    fn columns_drawn(&mut self, frame: (usize, u32), settled: bool) {
        let since = match self.fields_scroll {
            Some((of, since)) if of == frame => since,
            _ => self.now,
        };
        if settled || self.now - since > SCROLL_S {
            self.fields_shown = Some(frame);
            self.fields_scroll = None;
        } else {
            self.fields_scroll = Some((frame, since));
        }
    }
}

/// The panel's title row: `title` names the selected frame; returns the responses of × and of
/// the title's labels (they sense clicks).
fn header(ui: &mut egui::Ui, title: Option<String>) -> (egui::Response, egui::Response) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 12.0;
        let mut label =
            ui.add(egui::Label::new(RichText::new("Frame details").strong()).sense(Sense::click()));
        if let Some(title) = title {
            let t = egui::Label::new(RichText::new(title).monospace().color(pal::TEXT_DIM))
                .sense(Sense::click());
            label = label.union(ui.add(t));
        }
        let close = ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            close_button(ui, "Close frame details")
        });
        (close.inner, label)
    })
    .inner
}

/// The × that closes a panel, `hover` its hint.
pub(super) fn close_button(ui: &mut egui::Ui, hover: &str) -> egui::Response {
    let b = ui
        .add(egui::Button::new("").min_size(Vec2::splat(CLOSE_PX)))
        .on_hover_text(hover);
    let c = b.rect.center();
    for d in [Vec2::new(5.0, 5.0), Vec2::new(5.0, -5.0)] {
        ui.painter()
            .line_segment([c - d, c + d], Stroke::new(1.6, pal::CLOSE));
    }
    b
}

/// The column of the selected frame's `fields`, keys beside their values. `to_red` scrolls it to
/// the first red field (a wrong field), so a frame just selected shows what is wrong with it;
/// returns whether that field is in view (or there is none), so the caller stops asking
/// ([`into_view`]).
fn fields_column(ui: &mut egui::Ui, fields: &[details::Field], mut to_red: bool) -> bool {
    let mut settled = true;
    ui.allocate_ui_with_layout(
        Vec2::new(FIELDS_PANEL_W, ui.available_height()),
        egui::Layout::top_down(egui::Align::Min),
        |ui| {
            egui::ScrollArea::vertical()
                .id_salt("details-fields-scroll")
                .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysVisible)
                .auto_shrink([false, false])
                .min_scrolled_height(0.0)
                .show(ui, |ui| {
                    // a filled first value is drawn a little over its row
                    ui.add_space(4.0);
                    egui::Grid::new("details-fields")
                        .num_columns(2)
                        .spacing(Vec2::new(12.0, 5.0))
                        .min_col_width(70.0)
                        .show(ui, |ui| {
                            for d in fields {
                                ui.label(RichText::new(d.key).color(pal::TEXT_DIM));
                                let (ground, colour) = d.tone.colours();
                                let value =
                                    RichText::new(&d.value).monospace().size(12.0).color(colour);
                                let value = egui::Label::new(value).wrap();
                                let shown = match ground {
                                    Some(g) => filled(ui, g, |ui| ui.add(value)),
                                    None => ui.add(value),
                                };
                                if to_red && d.tone == details::Tone::Red {
                                    to_red = false;
                                    settled = into_view(ui, &shown);
                                }
                                ui.end_row();
                            }
                        });
                });
        },
    );
    settled
}

/// Scrolls `shown`, the first wrong field or byte of a frame just selected, into view unless it
/// is; returns whether it is in view, so the caller stops asking. A new layout's first pass is laid
/// out before it knows its widths and is discarded: the field is judged on the next.
fn into_view(ui: &egui::Ui, shown: &egui::Response) -> bool {
    let (clip, r) = (ui.clip_rect(), shown.rect);
    // the last line of a column that is scrolled to its end stands out by a part of a pixel
    let clip = clip.expand(1.0);
    let in_view = clip.top() <= r.top() && r.bottom() <= clip.bottom();
    if ui.ctx().will_discard() {
        return false;
    }
    if !in_view && r.height() <= clip.height() {
        shown.scroll_to_me(Some(Align::Center));
        ui.ctx().request_repaint();
        return false;
    }
    true
}

/// The selected frame's field groups, the bytes its faults name
/// ([`details::wrong_bytes`]), and whether it was just selected (`to_red`: the tree and the dump
/// scroll to their first wrong field, [`into_view`]).
struct Marks<'a> {
    groups: &'a [layout::Group],
    wrong: &'a [Range<usize>],
    to_red: bool,
}

/// The field tree: one collapsible group per layout group (open at first), a swatch in its
/// colour and one row per field, in the frame's red when it holds a wrong byte. A click selects
/// a field and asks the dump to show it; a selection made in the dump (`reveal` is `Tree`) opens
/// its group and scrolls its row into view; so does `marks.to_red` for the first wrong field.
/// Returns whether that field is in view (always, unless `marks.to_red`).
fn field_tree(
    ui: &mut egui::Ui,
    marks: &Marks<'_>,
    field_sel: &mut Option<(usize, usize)>,
    reveal: &mut Option<FieldReveal>,
) -> bool {
    let groups = marks.groups;
    let mut to_red = marks.to_red;
    let mut settled = true;
    let wanted = (*reveal == Some(FieldReveal::Tree))
        .then_some(*field_sel)
        .flatten();
    if wanted.is_some() {
        *reveal = None;
    }
    // the first wrong field's group is opened, as the user may have closed it
    let red_group = to_red
        .then(|| {
            let wrong = |fld: &layout::FieldSpan| details::is_wrong(&fld.bytes, marks.wrong);
            groups.iter().position(|grp| grp.fields.iter().any(wrong))
        })
        .flatten();
    for (g, grp) in groups.iter().enumerate() {
        let id = ui.make_persistent_id(("field-group", g));
        let mut state = CollapsingState::load_with_default_open(ui.ctx(), id, true);
        if wanted.is_some_and(|(wg, _)| wg == g) || red_group == Some(g) {
            state.set_open(true);
        }
        state
            .show_header(ui, |ui| {
                swatch(ui, pal::tint_colour(grp.tint));
                ui.label(RichText::new(grp.name).strong());
            })
            .body(|ui| {
                for (k, fld) in grp.fields.iter().enumerate() {
                    ui.horizontal(|ui| {
                        swatch(ui, pal::tint_colour(grp.tint));
                        let text = RichText::new(format!("{}  {}", fld.name, fld.value));
                        let is_wrong = details::is_wrong(&fld.bytes, marks.wrong);
                        let selected = *field_sel == Some((g, k));
                        let resp = if is_wrong {
                            ui.add(fault_row(text, selected))
                        } else {
                            ui.selectable_label(selected, text)
                        };
                        if resp.clicked() {
                            *field_sel = Some((g, k));
                            *reveal = Some(FieldReveal::Dump);
                        }
                        if wanted == Some((g, k)) {
                            resp.scroll_to_me(Some(egui::Align::Center));
                        }
                        if to_red && is_wrong {
                            to_red = false;
                            settled = into_view(ui, &resp);
                        }
                    });
                }
            });
    }
    if to_red && red_group.is_some() {
        // its group still opening, the wrong field was not drawn yet
        ui.ctx().request_repaint();
        return false;
    }
    settled
}

/// A tree row holding a wrong byte: a filled label drawn as a red frame ([`pal::FAULT_LABEL`]),
/// edged in its ground, in white when selected, as its bytes in the dump.
fn fault_row(text: RichText, selected: bool) -> egui::Button<'static> {
    let (ground, colour) = pal::FAULT_LABEL;
    let edge = if selected { pal::SELECTED } else { ground };
    egui::Button::selectable(selected, text.color(colour))
        .frame_when_inactive(true)
        .fill(ground)
        .stroke(Stroke::new(1.0, edge))
        .corner_radius(LABEL_RADIUS)
}

/// A small square in a field group's colour.
fn swatch(ui: &mut egui::Ui, colour: Color32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(10.0), Sense::hover());
    ui.painter().rect_filled(rect, 2.0, colour);
}

/// Dump text size, px.
const DUMP_SIZE: f32 = 11.5;

/// Width of the dump column with its frame and vertical scrollbar, px: offset, hex and ASCII.
fn dump_width(ui: &mut egui::Ui) -> f32 {
    let font = FontId::monospace(DUMP_SIZE);
    let cw = ui.fonts_mut(|f| f.glyph_width(&font, '0'));
    let text = (details::DUMP_LEFT_COLS + details::ASCII_COL + details::HEX_PER_LINE) as f32 * cw;
    let scroll = ui.spacing().scroll;
    // frame margin and stroke on both sides, plus the solid bar beside the text
    text + 2.0 * 9.0 + scroll.bar_inner_margin + scroll.bar_width + scroll.bar_outer_margin
}

/// Hex dump with the ASCII column. Each byte sits on its field's tint; the selected field takes
/// the full colour; a wrong byte looks as a red frame ([`pal::byte_colours`]), and a selected
/// field with wrong bytes is outlined around its cells ([`outline_selection`]). A click on a
/// byte selects the field holding it and asks the tree to show it; a selection made in the tree
/// (`reveal` is `Dump`) scrolls its first byte into view.
/// Returns whether the line of the first wrong byte is in view (always, unless `marks.to_red`).
fn dump(
    ui: &mut egui::Ui,
    bytes: &[u8],
    marks: &Marks<'_>,
    field_sel: &mut Option<(usize, usize)>,
    reveal: &mut Option<FieldReveal>,
) -> bool {
    let (groups, wrong) = (marks.groups, marks.wrong);
    let first_wrong = wrong.iter().map(|r| r.start).min().filter(|_| marks.to_red);
    let mut settled = true;
    let font = FontId::monospace(DUMP_SIZE);
    let (cw, row_h) = ui.fonts_mut(|f| (f.glyph_width(&font, '0'), f.row_height(&font)));
    let owner: Vec<Option<(usize, usize)>> =
        (0..bytes.len()).map(|i| field_at(groups, i)).collect();
    let selected = details::selected_range(groups, *field_sel);
    let scroll_to = if *reveal == Some(FieldReveal::Dump) {
        *reveal = None;
        selected.as_ref().map(|r| r.start)
    } else {
        None
    };
    for line in details::dump_lines(bytes) {
        let width =
            (details::DUMP_LEFT_COLS + details::ASCII_COL + details::HEX_PER_LINE) as f32 * cw;
        let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, row_h), Sense::click());
        if scroll_to.is_some_and(|at| line.bytes.contains(&at)) {
            ui.scroll_to_rect(rect, Some(egui::Align::Center));
        }
        if first_wrong.is_some_and(|at| line.bytes.contains(&at)) {
            settled = into_view(ui, &resp);
        }
        let painter = ui.painter_at(rect);
        painter.text(
            rect.min,
            Align2::LEFT_TOP,
            format!("{:04x}", line.offset),
            font.clone(),
            pal::TEXT_DIM,
        );
        let cells = details::LineCells {
            origin: rect.min,
            cw,
            row_h,
        };
        for k in 0..line.bytes.len() {
            let at = line.bytes.start + k;
            let hex_at = details::hex_col(k);
            let is_sel = selected.as_ref().is_some_and(|r| r.contains(&at));
            let tint = owner[at].and_then(|(g, _)| groups.get(g)).map(|g| g.tint);
            let wrong_byte = details::is_wrong(&(at..at + 1), wrong);
            let (fill, text) = pal::byte_colours(tint, is_sel, wrong_byte);
            let (hex_cell, ascii_cell) = (cells.hex(k), cells.ascii(k));
            if let Some(fill) = fill {
                painter.rect_filled(hex_cell, 0.0, fill);
                painter.rect_filled(ascii_cell, 0.0, fill);
            }
            painter.text(
                hex_cell.min,
                Align2::LEFT_TOP,
                &line.hex[hex_at..hex_at + 2],
                font.clone(),
                text,
            );
            let ch = line.ascii.chars().nth(k).unwrap_or(' ');
            painter.text(ascii_cell.min, Align2::LEFT_TOP, ch, font.clone(), text);
        }
        if let Some(sel) = selected.as_ref().filter(|r| details::is_wrong(r, wrong)) {
            outline_selection(ui, &cells, &line.bytes, sel);
        }
        if let Some(p) = resp.interact_pointer_pos().filter(|_| resp.clicked()) {
            let col = ((p.x - rect.min.x) / cw).floor();
            // columns left of the hex column are the offset
            let col = usize::try_from(col as i64)
                .ok()
                .and_then(|c| c.checked_sub(details::DUMP_LEFT_COLS));
            let byte = col.and_then(details::hit).map(|cell| match cell {
                details::Cell::Hex(k) | details::Cell::Ascii(k) => k,
            });
            if let Some(f) = byte
                .filter(|&k| k < line.bytes.len())
                .and_then(|k| field_at(groups, line.bytes.start + k))
            {
                *field_sel = Some(f);
                *reveal = Some(FieldReveal::Tree);
            }
        }
    }
    settled
}

/// Outlines the bytes `sel` on the dump line of the bytes `line`: one white outline around their
/// run in the hex column and one in the ASCII column ([`details::selection_outline`]), its
/// stroke outside the hex cells and on the edge of the touching ASCII run, so it covers no digit
/// and no other character. Painted with the scroll area's clip, which reaches past the line into
/// the space between lines.
fn outline_selection(
    ui: &egui::Ui,
    cells: &details::LineCells,
    line: &Range<usize>,
    sel: &Range<usize>,
) {
    let stroke = Stroke::new(details::OUTLINE_STROKE, pal::SELECTED);
    let hex = details::selection_outline(line, sel, |k| cells.hex(k), details::HEX_OUTLINE_GAP);
    let ascii =
        details::selection_outline(line, sel, |k| cells.ascii(k), details::ASCII_OUTLINE_GAP);
    for outline in hex.into_iter().chain(ascii) {
        ui.painter()
            .rect_stroke(outline, 0.0, stroke, egui::StrokeKind::Outside);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_greatest_height_leaves_the_parts_above_theirs() {
        // legend 41, overview 33, time axis 28 and channel row 56 px; the panel's title row 47 px
        for (room, most) in [
            (767.0, 609.0),
            (279.0, 121.0),
            (278.0, 120.0),
            (194.0, 120.0),
            (131.0, 57.0),
            (121.0, 47.0),
            (0.0, 47.0),
        ] {
            assert!((most_height(room) - most).abs() < 0.01, "in {room} px");
        }
    }
}
