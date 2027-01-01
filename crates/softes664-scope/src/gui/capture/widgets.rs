// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The widgets of the capture dialog: every field, list and button has one height, one border and
//! one corner, and stands in the rectangle it is given, so that all of them end at the same edges.

use std::sync::Arc;

use egui::text::{CCursor, CCursorRange, LayoutJob, TextFormat, TextWrapping};
use egui::text_edit::TextEditState;
use egui::{
    Color32, FontId, Galley, Id, Pos2, Rect, Response, Sense, Stroke, StrokeKind, Ui, Vec2,
    WidgetInfo, accesskit::Role, pos2, vec2,
};

use crate::gui::palette as pal;

/// Height of a field, a button and an item of a list.
pub const FIELD_HEIGHT: f32 = 40.0;
/// Height of a box with one line.
pub const ROW_HEIGHT: f32 = 42.0;
/// Height of the button that ends the dialog.
pub const WIDE_HEIGHT: f32 = 48.0;
/// From the border of a field or a box to its text.
pub const PAD: f32 = 12.0;
/// Width of the name that a row begins with; what follows it begins after [`PAD`] more.
pub const NAME_WIDTH: f32 = 96.0;
/// Between the parts of a row.
pub const GAP: f32 = 10.0;
/// Size of the text, and of the small text.
pub const TEXT: f32 = 15.0;
pub const SMALL: f32 = 13.0;

const RADIUS: f32 = 7.0;
const WIDE_RADIUS: f32 = 8.0;
/// From the border of a button to its text.
const BUTTON_PAD: f32 = 16.0;
/// Opacity of what cannot be used now.
const OFF: f32 = 0.6;
/// Items of a list that show at once; a longer one scrolls.
const LIST_ITEMS: usize = 6;
/// The bundled font has one, light weight: strong text is drawn again this far to the right.
const STRONG: [f32; 2] = [0.4, 0.8];

/// How a text looks.
#[derive(Clone, Copy)]
pub struct Ink {
    pub size: f32,
    pub colour: Color32,
    pub strong: bool,
}

/// Plain text.
pub const fn ink(size: f32, colour: Color32) -> Ink {
    Ink {
        size,
        colour,
        strong: false,
    }
}

/// Strong text.
pub const fn strong(size: f32, colour: Color32) -> Ink {
    Ink {
        size,
        colour,
        strong: true,
    }
}

/// Where a text stands in its rectangle.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Left,
    Centre,
    Right,
}

/// `text` in at most `rows` rows of `width`; what does not fit ends in `…`.
pub fn layout(ui: &Ui, text: &str, ink: Ink, width: f32, rows: usize) -> Arc<Galley> {
    let format = TextFormat {
        font_id: FontId::proportional(ink.size),
        color: ink.colour,
        line_height: Some((ink.size * 1.4).round()),
        ..TextFormat::default()
    };
    let mut job = LayoutJob::single_section(text.to_owned(), format);
    job.wrap = TextWrapping {
        max_width: width,
        max_rows: rows,
        break_anywhere: rows == 1,
        ..TextWrapping::default()
    };
    ui.painter().layout_job(job)
}

/// Draws a laid out text at `pos`.
pub fn draw(ui: &Ui, pos: Pos2, galley: &Arc<Galley>, ink: Ink) {
    ui.painter().galley(pos, Arc::clone(galley), ink.colour);
    if ink.strong {
        for right in STRONG {
            let pos = pos + vec2(right, 0.0);
            ui.painter().galley(pos, Arc::clone(galley), ink.colour);
        }
    }
}

/// Draws `text` on one line in the middle of the height of `rect`; gives where it stands.
pub fn text_in(ui: &Ui, rect: Rect, side: Side, text: &str, ink: Ink) -> Rect {
    let galley = layout(ui, text, ink, rect.width(), 1);
    let size = galley.size();
    let x = match side {
        Side::Left => rect.left(),
        Side::Centre => rect.center().x - size.x / 2.0,
        Side::Right => rect.right() - size.x,
    };
    let pos = pos2(x, rect.center().y - size.y / 2.0);
    draw(ui, pos, &galley, ink);
    Rect::from_min_size(pos, size)
}

/// Width of `text` on one line.
pub fn width_of(ui: &Ui, text: &str, ink: Ink) -> f32 {
    layout(ui, text, ink, f32::INFINITY, 1).size().x
}

/// Takes the whole width and `height`.
pub fn space(ui: &mut Ui, height: f32) -> Rect {
    let size = vec2(ui.available_width(), height);
    ui.allocate_exact_size(size, Sense::hover()).0
}

/// Cuts `width` and a gap off the right end of `rect`.
pub fn cut_right(rect: &mut Rect, width: f32) -> Rect {
    let cut = Rect::from_min_max(pos2(rect.right() - width, rect.top()), rect.max);
    rect.max.x = cut.left() - GAP;
    cut
}

/// A text over as many lines as it needs, with the whole width of `ui`.
pub fn paragraph(ui: &mut Ui, text: &str, ink: Ink) {
    let galley = layout(ui, text, ink, ui.available_width(), usize::MAX);
    let rect = space(ui, galley.size().y);
    named(ui, rect, text);
    draw(ui, rect.min, &galley, ink);
}

/// Names a drawn text in egui's tree of the window, where the tests find it.
pub fn named(ui: &Ui, rect: Rect, text: &str) {
    let r = ui.interact(rect, ui.scope_id().with(("text", text)), Sense::hover());
    r.widget_info(|| WidgetInfo::labeled(Role::Label, true, text));
}

/// A part of the dialog that takes clicks.
fn clickable(ui: &Ui, rect: Rect, id: impl egui::AsIdSalt, info: &WidgetInfo) -> Response {
    let sense = if info.enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let r = ui.interact(rect, ui.scope_id().with(id), sense);
    r.widget_info(|| info.clone());
    if info.enabled {
        r.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        r
    }
}

/// Draws with `draw`, weaker when `enabled` is not set.
fn faded(ui: &mut Ui, enabled: bool, draw: impl FnOnce(&Ui)) {
    let before = ui.opacity();
    if !enabled {
        ui.multiply_opacity(OFF);
    }
    draw(ui);
    ui.set_opacity(before);
}

/// Ground and border of a field, a list or a box.
pub fn panel(ui: &Ui, rect: Rect, ground: Color32, border: Color32) {
    let stroke = Stroke::new(1.0, border);
    ui.painter()
        .rect(rect, RADIUS, ground, stroke, StrokeKind::Inside);
}

/// How a field is named and what it shows while it is empty.
pub struct FieldText<'a> {
    pub name: &'a str,
    pub hint: &'a str,
}

/// The id of the field `about`.
fn field_id(ui: &Ui, about: &FieldText) -> Id {
    ui.scope_id().with(("field", about.name))
}

/// A field to type in; `wrong` gives it the border of an error.
pub fn field(ui: &mut Ui, rect: Rect, about: &FieldText, text: &mut String, wrong: bool) {
    field_in(ui, rect, about, text, wrong, pal::DIALOG_TEXT);
}

/// A [`field`] for the path of a file: while nobody types there, a path too long for it shows its end, where
/// the name is.
pub fn path_field(
    ui: &mut Ui,
    rect: Rect,
    about: &FieldText,
    text: &mut String,
    wrong: bool,
) -> Response {
    let id = field_id(ui, about);
    let inner = rect.shrink2(vec2(PAD, 0.0));
    let end = tail(ui, text, inner.width());
    if end == *text || ui.memory(|m| m.has_focus(id)) {
        return field_in(ui, rect, about, text, wrong, pal::DIALOG_TEXT);
    }
    // egui shows the beginning: it is there for the pointer and the keyboard, and the end is drawn over it
    let r = field_in(ui, rect, about, text, wrong, Color32::TRANSPARENT);
    text_in(ui, inner, Side::Left, &end, ink(TEXT, pal::DIALOG_TEXT));
    if r.has_focus()
        && let Some(mut state) = TextEditState::load(ui.ctx(), id)
    {
        let end = CCursor::new(text.chars().count());
        state.cursor.set_char_range(Some(CCursorRange::one(end)));
        state.store(ui.ctx(), id);
    }
    r
}

/// `text` as a field of this `width` shows it: one that is too long begins with `…`.
pub fn tail(ui: &Ui, text: &str, width: f32) -> String {
    let fits = |text: &str| width_of(ui, text, ink(TEXT, pal::DIALOG_TEXT)) <= width;
    if fits(text) {
        return text.to_owned();
    }
    let from: Vec<&str> = text.char_indices().map(|(i, _)| &text[i..]).collect();
    let cut = from.partition_point(|end| !fits(&format!("…{end}")));
    format!("…{}", from.get(cut).unwrap_or(&""))
}

/// A field whose text has this `colour`.
fn field_in(
    ui: &mut Ui,
    rect: Rect,
    about: &FieldText,
    text: &mut String,
    wrong: bool,
    colour: Color32,
) -> Response {
    let id = field_id(ui, about);
    let border = if ui.memory(|m| m.has_focus(id)) {
        pal::FIELD_FOCUS
    } else if wrong {
        pal::TEXT_ERROR
    } else {
        pal::FIELD_BORDER
    };
    panel(ui, rect, pal::FIELD, border);
    // the margin of the field belongs to it
    let around = ui.interact(rect, id.with("around"), Sense::click());
    let inner = rect.shrink2(vec2(PAD, 0.0));
    let edit = egui::TextEdit::singleline(text)
        .id(id)
        .frame(egui::Frame::NONE)
        .margin(egui::Margin::ZERO)
        .font(FontId::proportional(TEXT))
        .text_color(colour)
        .hint_text(
            egui::RichText::new(about.hint)
                .size(TEXT)
                .color(pal::FIELD_HINT),
        )
        .align(egui::Align2::LEFT_CENTER)
        .desired_width(inner.width())
        .min_size(inner.size());
    let r = ui.put(inner, edit);
    ui.ctx()
        .accesskit_node_builder(id, |node| node.set_label(about.name));
    if around.on_hover_cursor(egui::CursorIcon::Text).clicked() {
        r.request_focus();
    }
    r
}

/// A field that cannot be changed now.
pub fn locked_field(ui: &Ui, rect: Rect, text: &str) {
    panel(ui, rect, pal::FIELD, pal::FIELD_BORDER);
    let inner = rect.shrink2(vec2(PAD, 0.0));
    text_in(ui, inner, Side::Left, text, ink(TEXT, pal::DIALOG_TEXT));
    named(ui, rect, text);
}

/// What a drop-down shows.
pub struct Choice<'a> {
    pub name: &'a str,
    pub chosen: Option<&'a str>,
    pub open: bool,
}

/// The closed part of a drop-down: the chosen item and the arrow. Its list is [`list`].
pub fn drop_down(ui: &mut Ui, rect: Rect, choice: &Choice) -> Response {
    let mut info = WidgetInfo::labeled(Role::ComboBox, true, choice.name);
    info.current_text_value = choice.chosen.map(str::to_owned);
    let r = clickable(ui, rect, ("drop-down", choice.name), &info);
    let border = if r.has_focus() {
        pal::FIELD_FOCUS
    } else if r.hovered() {
        pal::CHECK_BORDER
    } else {
        pal::FIELD_BORDER
    };
    panel(ui, rect, pal::FIELD, border);
    let mut inner = rect.shrink2(vec2(PAD, 0.0));
    let arrow = cut_right(&mut inner, 10.0);
    triangle(
        ui,
        arrow.center(),
        if choice.open { Turn::Up } else { Turn::Down },
        pal::DIALOG_WEAK,
    );
    let (text, colour) = match choice.chosen {
        Some(name) => (name, pal::DIALOG_TEXT),
        None => ("not chosen", pal::FIELD_HINT),
    };
    text_in(ui, inner, Side::Left, text, ink(TEXT, colour));
    r
}

/// `left` in the main colour and the weak `right`, on one line. When both are long each has half of
/// it.
fn two_texts(ui: &Ui, mut rect: Rect, left: &str, right: &str) {
    let main = ink(TEXT, pal::DIALOG_TEXT);
    if !right.is_empty() {
        let weak = ink(TEXT, pal::DIALOG_MORE);
        let beside = rect.width() - width_of(ui, left, main).ceil() - GAP;
        let width = width_of(ui, right, weak).min(beside.max(rect.width() / 2.0));
        let cut = cut_right(&mut rect, width);
        text_in(ui, cut, Side::Right, right, weak);
    }
    text_in(ui, rect, Side::Left, left, main);
}

/// The ground of an item, with the corners of the list's box at its `top` and `bottom`.
fn item_ground(ui: &Ui, rect: Rect, (top, bottom): (bool, bool), colour: Color32) {
    let corner = |at_box: bool| if at_box { 6 } else { 0 };
    let corners = egui::CornerRadius {
        nw: corner(top),
        ne: corner(top),
        sw: corner(bottom),
        se: corner(bottom),
    };
    ui.painter().rect_filled(rect, corners, colour);
}

/// The two texts of an item in `rect`, and the line above it unless it is the first.
fn item_texts(ui: &Ui, rect: Rect, first: bool, text: &str, detail: &str) {
    if !first {
        let line = Stroke::new(1.0, pal::LIST_LINE);
        ui.painter().hline(rect.x_range(), rect.top(), line);
    }
    // the border of the list is 1 px
    two_texts(ui, rect.shrink2(vec2(PAD - 1.0, 0.0)), text, detail);
}

/// The open list of a drop-down, `items` with what stands at their right; gives the clicked one.
pub fn list(
    ui: &mut Ui,
    name: &str,
    items: &[(String, String)],
    chosen: Option<usize>,
) -> (Rect, Option<usize>) {
    let mut clicked = None;
    // display only: a list is short
    let height = items.len().min(LIST_ITEMS) as f32 * FIELD_HEIGHT + 2.0;
    let rect = space(ui, height);
    panel(ui, rect, pal::FIELD, pal::FIELD_BORDER);
    let builder = egui::UiBuilder::new()
        .max_rect(rect.shrink(1.0))
        .id_salt(("list", name));
    let scroll = egui::ScrollArea::vertical().auto_shrink([false, false]);
    let show = |ui: &mut Ui| {
        for (i, (text, detail)) in items.iter().enumerate() {
            let item = space(ui, FIELD_HEIGHT);
            let is = chosen == Some(i);
            let info = WidgetInfo::selected(Role::ListBoxOption, true, is, text);
            let r = clickable(ui, item, ("item", i), &info);
            let ground = if is {
                Some(pal::LIST_CHOSEN)
            } else {
                (r.hovered() || r.has_focus()).then_some(pal::LIST_HOVER)
            };
            if let Some(colour) = ground {
                item_ground(ui, item, (i == 0, i + 1 == items.len()), colour);
            }
            item_texts(ui, item, i == 0, text, detail);
            if r.clicked() {
                clicked = Some(i);
            }
        }
    };
    ui.scope_builder(builder, |ui| scroll.show(ui, show));
    (rect, clicked)
}

/// Width of a button with `text`.
pub fn button_width(ui: &Ui, text: &str) -> f32 {
    width_of(ui, text, ink(TEXT, pal::DIALOG_TEXT)).ceil() + 2.0 * BUTTON_PAD
}

/// A button as high as a field; `true` when it was clicked.
pub fn button(ui: &mut Ui, rect: Rect, text: &str, enabled: bool) -> bool {
    let info = WidgetInfo::labeled(Role::Button, enabled, text);
    let r = clickable(ui, rect, ("button", text), &info);
    let ground = if enabled && r.hovered() {
        pal::DIALOG_BUTTON_HOVER
    } else {
        pal::DIALOG_BUTTON
    };
    let border = if r.has_focus() {
        pal::FIELD_FOCUS
    } else {
        pal::DIALOG_BUTTON_BORDER
    };
    faded(ui, enabled, |ui| {
        panel(ui, rect, ground, border);
        text_in(ui, rect, Side::Centre, text, ink(TEXT, pal::DIALOG_TEXT));
    });
    r.clicked()
}

/// The button that ends the dialog, over its whole width.
pub fn wide_button(ui: &mut Ui, rect: Rect, text: &str, ground: Color32, enabled: bool) -> bool {
    let info = WidgetInfo::labeled(Role::Button, enabled, text);
    let r = clickable(ui, rect, ("button", text), &info);
    let coloured = ground != pal::DIALOG_BUTTON;
    let ground = if enabled && r.hovered() {
        ground.lerp_to_gamma(Color32::WHITE, 0.08)
    } else {
        ground
    };
    faded(ui, enabled, |ui| {
        ui.painter().rect_filled(rect, WIDE_RADIUS, ground);
        if !coloured {
            let border = Stroke::new(1.0, pal::DIALOG_BUTTON_BORDER);
            ui.painter()
                .rect_stroke(rect, WIDE_RADIUS, border, StrokeKind::Inside);
        }
        if r.has_focus() {
            let focus = Stroke::new(2.0, Color32::WHITE);
            ui.painter()
                .rect_stroke(rect, WIDE_RADIUS, focus, StrokeKind::Inside);
        }
        // a grey button that is off looks like any other one
        let label = if enabled {
            strong(16.0, pal::FRAME_TEXT)
        } else {
            ink(16.0, pal::DIALOG_TEXT)
        };
        text_in(ui, rect, Side::Centre, text, label);
    });
    r.clicked()
}

/// What the row of a channel shows.
pub struct ChannelRow<'a> {
    /// `Channel A`.
    pub name: &'a str,
    /// `port eth1, 100 Mb/s`.
    pub port: &'a str,
    /// At the right end, and whether all is well.
    pub state: (&'a str, bool),
    /// With a box to tick: its state.
    pub tick: Option<bool>,
}

/// The row of a channel; `true` when its box was clicked.
pub fn channel_row(ui: &mut Ui, row: &ChannelRow) -> bool {
    const BOX: f32 = 18.0;
    let rect = space(ui, ROW_HEIGHT);
    panel(ui, rect, pal::BOX, pal::BOX_BORDER);
    let mut inner = rect.shrink2(vec2(PAD, 0.0));
    let mut clicked = false;
    let whole = format!("{}, {}, {}", row.name, row.port, row.state.0);
    if let Some(ticked) = row.tick {
        let info = WidgetInfo::selected(Role::CheckBox, true, ticked, &whole);
        let r = clickable(ui, rect, ("channel", row.name), &info);
        clicked = r.clicked();
        let centre = pos2(inner.left() + BOX / 2.0, inner.center().y);
        tick_box(
            ui,
            Rect::from_center_size(centre, Vec2::splat(BOX)),
            ticked,
            r.has_focus(),
        );
        inner.min.x += BOX + PAD;
    } else {
        named(ui, rect, &whole);
    }
    let (state, good) = row.state;
    let colour = if good {
        pal::DIALOG_OK
    } else {
        pal::DIALOG_WEAK
    };
    let state_ink = ink(TEXT, colour);
    let cut = cut_right(&mut inner, width_of(ui, state, state_ink).ceil());
    text_in(ui, cut, Side::Right, state, state_ink);
    let name = strong(TEXT, pal::DIALOG_TEXT);
    text_in(ui, inner, Side::Left, row.name, name);
    inner.min.x += NAME_WIDTH + PAD;
    text_in(ui, inner, Side::Left, row.port, ink(TEXT, pal::DIALOG_PORT));
    clicked
}

/// The box of a channel with its tick.
fn tick_box(ui: &Ui, rect: Rect, ticked: bool, focus: bool) {
    let p = ui.painter();
    if ticked {
        p.rect_filled(rect, 4.0, pal::CHECK);
        let at = |x: f32, y: f32| rect.min + vec2(x, y);
        let tick = vec![at(4.8, 9.4), at(7.8, 12.6), at(13.2, 5.6)];
        p.line(tick, Stroke::new(1.8, Color32::WHITE));
    }
    if focus {
        p.rect_stroke(
            rect,
            4.0,
            Stroke::new(1.5, pal::DIALOG_TEXT),
            StrokeKind::Outside,
        );
    } else if !ticked {
        let border = Stroke::new(1.0, pal::CHECK_BORDER);
        p.rect_stroke(rect, 4.0, border, StrokeKind::Inside);
    }
}

/// Which way a triangle points.
#[derive(Clone, Copy)]
pub enum Turn {
    Up,
    Down,
    Right,
}

/// The small triangle of a drop-down and of More options.
pub fn triangle(ui: &Ui, centre: Pos2, turn: Turn, colour: Color32) {
    const HALF: f32 = 4.5;
    const DEPTH: f32 = 2.5;
    let points = match turn {
        Turn::Down => [(-HALF, -DEPTH), (HALF, -DEPTH), (0.0, DEPTH)],
        Turn::Up => [(-HALF, DEPTH), (0.0, -DEPTH), (HALF, DEPTH)],
        Turn::Right => [(-DEPTH, -HALF), (DEPTH, 0.0), (-DEPTH, HALF)],
    };
    let points = points.map(|(x, y)| centre + vec2(x, y)).to_vec();
    let shape = egui::Shape::convex_polygon(points, colour, Stroke::NONE);
    ui.painter().add(shape);
}

/// "More options" with its triangle; `true` when it was clicked.
pub fn opener(ui: &mut Ui, text: &str, open: bool) -> bool {
    let row = space(ui, 21.0);
    let look = ink(TEXT, pal::DIALOG_MORE);
    let width = 14.0 + width_of(ui, text, look);
    let rect = Rect::from_min_size(row.min, vec2(width, row.height()));
    let info = WidgetInfo::labeled(Role::Button, true, text);
    let r = clickable(ui, rect, ("opener", text), &info);
    let colour = if r.hovered() || r.has_focus() {
        pal::DIALOG_TEXT
    } else {
        pal::DIALOG_MORE
    };
    let turn = if open { Turn::Down } else { Turn::Right };
    triangle(ui, pos2(rect.left() + 4.5, rect.center().y), turn, colour);
    let at = rect.with_min_x(rect.left() + 14.0);
    text_in(
        ui,
        at.expand2(vec2(1.0, 0.0)),
        Side::Left,
        text,
        ink(TEXT, colour),
    );
    r.clicked()
}

/// The × of the title; `true` when it was clicked.
pub fn close_button(ui: &mut Ui, centre: Pos2) -> bool {
    const ARM: f32 = 4.5;
    let rect = Rect::from_center_size(centre, Vec2::splat(28.0));
    let r = clickable(
        ui,
        rect,
        "close",
        &WidgetInfo::labeled(Role::Button, true, "Close"),
    );
    let colour = if r.hovered() || r.has_focus() {
        pal::DIALOG_TEXT
    } else {
        pal::DIALOG_WEAK
    };
    for y in [ARM, -ARM] {
        let ends = [centre - vec2(ARM, y), centre + vec2(ARM, y)];
        ui.painter().line_segment(ends, Stroke::new(1.5, colour));
    }
    r.clicked()
}

/// A bar that fills as a copy goes on, with its numbers in the middle; gives where it stands.
pub fn progress_bar(ui: &mut Ui, part: f32, text: &str) -> Rect {
    let rect = space(ui, FIELD_HEIGHT);
    panel(ui, rect, pal::FIELD, pal::FIELD_BORDER);
    let inner = rect.shrink(1.0);
    let done = inner.with_max_x(inner.left() + inner.width() * part);
    // the same corners as the border, cut where the copy has come to
    ui.painter()
        .with_clip_rect(done)
        .rect_filled(inner, RADIUS - 1.0, pal::LIST_CHOSEN);
    text_in(ui, rect, Side::Centre, text, ink(TEXT, pal::DIALOG_TEXT));
    named(ui, rect, text);
    rect
}

/// Ground, border and shadow of a window over the main view.
pub fn window_frame() -> egui::Frame {
    egui::Frame::new()
        .fill(pal::DIALOG)
        .stroke(Stroke::new(1.0, pal::DIALOG_BORDER))
        .corner_radius(12)
        .shadow(egui::Shadow {
            offset: [0, 12],
            blur: 40,
            spread: 0,
            color: pal::DIALOG_SHADOW,
        })
}

/// Id of the remembered state of the dialog's window.
pub fn window_id() -> Id {
    Id::unique("capture-dialog")
}
