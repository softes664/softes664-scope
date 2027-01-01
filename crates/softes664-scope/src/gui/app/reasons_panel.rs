// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The panel at the right with what the analyzer found, a line per kind of fault: a click on a line
//! shows its places, a click on a place goes to it.

use std::sync::Arc;

use egui::text::{LayoutJob, TextFormat, TextWrapping};
use egui::{
    Align, Color32, FontId, Galley, Layout, Margin, Pos2, Rect, Response, RichText, ScrollArea,
    Sense, Shape, Stroke, UiBuilder, Vec2, WidgetInfo,
};
use scope_core::judgement::Kind;
use scope_core::model::Run;
use scope_core::query::Target;
use scope_file::results::{Results, Slot};

use super::reveal::{Reveal, extent, goal_view};
use super::{App, Doc, panel};
use crate::gui::judge::{Tone, slot_name};
use crate::gui::palette as pal;
use crate::gui::reasons::{
    Choice, Entry, Fold, List, Opened, Order, Row, Said, Shown, first_fault,
};
use crate::verdict::not_made;

/// Width of the panel when it is first opened, px.
const FIRST_W: f32 = 460.0;
/// Least width of the panel, px.
const LEAST_W: f32 = 280.0;
/// Height of a row of one line, px.
const ROW_H: f32 = 24.0;
/// Height of the title row, px.
const TITLE_H: f32 = 28.0;
/// Size of the texts, and of a code beside its words.
const TEXT_SIZE: f32 = 13.0;
const CODE_SIZE: f32 = 10.5;
/// Space between the parts of a row, px.
const GAP: f32 = 8.0;
/// Side of a mark in the colour that the frames have, px.
const MARK: f32 = 10.0;
/// How far the places of a code stand in, px.
const PLACE_IN: f32 = 24.0;
/// Room for the triangle of a row that opens, px.
const TRIANGLE_W: f32 = 14.0;

/// The list with whether it is shown.
pub(super) struct ReasonsPanel {
    pub(super) list: List,
    pub(super) open: bool,
    /// The user has closed it: it no longer opens by itself.
    closed: bool,
    /// The edges of the rows ([`List::edges`]); empty when the list is another one since.
    edges: Vec<u32>,
    /// The width and the scale they were made for.
    edges_for: (f32, f32),
    /// The marked line, by its number in the list: from here ▲ and ▼ go on.
    here: Option<usize>,
    /// What was opened in each of [`ORDERS`].
    opened: [Opened; 3],
    /// This row is to be scrolled into view.
    scroll_to: Option<usize>,
}

impl ReasonsPanel {
    /// All reasons of `results`, shown if there is one.
    pub(super) fn new(run: &Run, results: &Results) -> Self {
        let choice = Choice {
            order: Order::Count,
            only: None,
        };
        let list = List::new(run, results, choice);
        Self {
            open: list.row_count() > 0,
            closed: false,
            list,
            edges: Vec::new(),
            edges_for: (0.0, 0.0),
            here: None,
            opened: Default::default(),
            scroll_to: None,
        }
    }

    /// The fault on the line after the marked one, or before it when `back`; `None` at the ends. Without a
    /// marked line the first is the next one.
    fn next(&self, back: bool) -> Option<usize> {
        let n = match (self.here, back) {
            (None, false) => 0,
            (None, true) => return None,
            (Some(here), _) => match (self.list.number(here), back) {
                (Some(at), false) => at + 1,
                (Some(at), true) => at.checked_sub(1)?,
                // a check not made: below all faults
                (None, false) => return None,
                (None, true) => self.list.faults().checked_sub(1)?,
            },
        };
        self.list.fault(n)
    }

    /// Marks the line of `entry`, opens what hides it and scrolls to it.
    fn mark(&mut self, results: &Results, entry: usize) {
        let rows = self.list.row_count();
        self.here = Some(entry);
        self.scroll_to = self.list.show(results, entry);
        if self.list.row_count() != rows {
            self.edges.clear();
        }
    }

    /// The slot of the marked fault, while the panel is open and the fault is at one.
    pub(super) fn marked_slot(&self, run: &Run, results: &Results) -> Option<Target> {
        let here = self.here.filter(|_| self.open)?;
        match self.list.target(run, results, here)? {
            Shown::Slot(slot) => Some(slot),
            Shown::Frame(..) | Shown::Vl(..) => None,
        }
    }

    /// Marks a line of `frame`, a channel and an index there, which was selected; the marked one stays
    /// when it is of this frame, or when none is.
    pub(super) fn frame_selected(&mut self, run: &Run, results: &Results, frame: (usize, u32)) {
        let marked = self.here.and_then(|h| self.list.target(run, results, h));
        if marked == Some(Shown::Frame(frame.0, frame.1)) {
            return;
        }
        if let Some(entry) = self.list.of_frame(run, results, frame) {
            self.mark(results, entry);
        }
    }

    /// `3 of 17`, the place of the marked fault among the lines; how many there are without one.
    fn counter(&self) -> String {
        let n = self.list.faults();
        match self.here.and_then(|here| self.list.number(here)) {
            Some(at) => format!("{} of {n}", at + 1),
            None if n == 1 => "1 fault".to_owned(),
            None => format!("{n} faults"),
        }
    }

    /// The word on the button that shows and hides the panel.
    pub(super) fn button(&self) -> &'static str {
        if self.list.has(Kind::Failure) || self.list.row_count() == 0 {
            "Faults"
        } else {
            "Why no verdict"
        }
    }

    /// Lists the reasons of `results` that `choice` takes; the marked one stays marked if it is
    /// there, and what was opened in this order is open again.
    pub(super) fn choose(&mut self, run: &Run, results: &Results, choice: Choice) {
        let marked = self.here.take().and_then(|here| self.list.reason(here));
        let before = &mut self.opened[place_of(self.list.choice().order)];
        self.list.keep(results, before);
        self.make(run, results, choice, marked);
    }

    /// Shows or hides it for the user.
    pub(super) fn show(&mut self, open: bool) {
        self.open = open;
        self.closed = !open;
    }

    /// What is to be kept while the result of `slot` in `results` changes, for [`Self::renew`]: the marked
    /// reason, unless it is of that result.
    pub(super) fn before_change(&mut self, results: &Results, slot: Slot) -> Option<Entry> {
        let at = place_of(self.list.choice().order);
        self.list.keep(results, &mut self.opened[at]);
        let marked = self.here.take().and_then(|here| self.list.reason(here));
        marked.filter(|(of, _)| *of != slot)
    }

    /// Lists the reasons of `results`, which have changed, as before; the first ones open the panel unless
    /// the user has closed it.
    pub(super) fn renew(&mut self, run: &Run, results: &Results, marked: Option<Entry>) {
        self.make(run, results, self.list.choice(), marked);
        self.open |= !self.closed && self.list.row_count() > 0;
    }

    /// The panel as [`Self::new`] makes it, closed if the user has closed it.
    pub(super) fn start_again(&mut self, run: &Run, results: &Results) {
        let closed = self.closed;
        *self = Self::new(run, results);
        self.closed = closed;
        self.open &= !closed;
    }

    fn make(&mut self, run: &Run, results: &Results, choice: Choice, marked: Option<Entry>) {
        self.list = List::new(run, results, choice);
        self.list
            .open_again(results, &self.opened[place_of(choice.order)]);
        self.edges.clear();
        if let Some(here) = marked.and_then(|reason| self.list.find(reason)) {
            self.mark(results, here);
        }
    }

    fn toggle(&mut self, results: &Results, fold: Fold) {
        self.list.toggle(results, fold);
        self.edges.clear();
    }
}

/// What a click in the panel asks for.
enum Act {
    Close,
    Choose(Choice),
    Toggle(Fold),
    /// Marks the reason of this number and goes to its place.
    Show(usize),
    /// The next fault, the one before when `back`.
    Step {
        back: bool,
    },
}

impl App {
    /// Whether the panel is on the screen.
    fn shows_reasons(&self) -> bool {
        let shows = |d: &Doc| d.has_analyzer() && d.reasons.open;
        self.doc.as_ref().is_some_and(shows)
    }

    /// The panel beside the timeline and its overview, over the details, while it is open.
    pub(super) fn reasons_beside(&mut self, ui: &mut egui::Ui) {
        if !self.shows_reasons() {
            return;
        }
        let half = ui.ctx().content_rect().width() / 2.0;
        egui::Panel::right("reasons")
            .resizable(true)
            .default_size(FIRST_W)
            .min_size(LEAST_W)
            // last: the two before it raise the greatest width to theirs
            .max_size(half)
            .frame(
                egui::Frame::new()
                    .fill(pal::PANEL)
                    .inner_margin(Margin::symmetric(12, panel::PAD_Y))
                    .stroke(Stroke::new(panel::OUTLINE, pal::BORDER_STRONG)),
            )
            .show(ui, |ui| self.reasons_panel(ui));
    }

    /// The title row and the list.
    fn reasons_panel(&mut self, ui: &mut egui::Ui) {
        let Some(doc) = &mut self.doc else { return };
        let mut act = title_row(ui, &doc.reasons.list);
        act = step_row(ui, &doc.reasons).or(act);
        ui.separator();
        ui.spacing_mut().scroll = egui::style::ScrollStyle::solid();
        ui.spacing_mut().item_spacing.y = 0.0;
        ScrollArea::vertical()
            .id_salt("reasons-list")
            .auto_shrink([false, false])
            .min_scrolled_height(0.0)
            .show_viewport(ui, |ui, view| {
                let made_for = (ui.available_width(), ui.pixels_per_point());
                let rooms = Rooms::of(ui, doc);
                if doc.reasons.edges.is_empty() || doc.reasons.edges_for != made_for {
                    let list = &doc.reasons.list;
                    let edges = list.edges(&doc.results, |row| {
                        line_of(doc, rooms, row).height(ui, made_for.0)
                    });
                    (doc.reasons.edges, doc.reasons.edges_for) = (edges, made_for);
                }
                if let Some(row) = doc.reasons.scroll_to.take() {
                    scroll_to(ui, &doc.reasons.edges, row);
                }
                act = shown_rows(ui, doc, rooms, view).or(act.take());
            });
        if let Some(act) = act {
            self.act(&act);
        }
    }

    fn act(&mut self, act: &Act) {
        let Some(doc) = &mut self.doc else { return };
        match *act {
            Act::Close => doc.reasons.show(false),
            Act::Choose(choice) => doc.reasons.choose(&doc.run, &doc.results, choice),
            Act::Toggle(fold) => doc.reasons.toggle(&doc.results, fold),
            Act::Step { back } => self.fault_step(back),
            Act::Show(entry) => self.show_reason(entry),
        }
    }

    /// Shows the next fault of the list, the one before when `back`; stays at its ends.
    pub(super) fn fault_step(&mut self, back: bool) {
        if let Some(entry) = self.doc.as_ref().and_then(|d| d.reasons.next(back)) {
            self.show_reason(entry);
        }
    }

    /// Marks the line of the reason `entry` and goes to its place: a frame, with its details, a slot or
    /// a VL.
    fn show_reason(&mut self, entry: usize) {
        let Some(doc) = &mut self.doc else { return };
        doc.reasons.mark(&doc.results, entry);
        match doc.reasons.list.target(&doc.run, &doc.results, entry) {
            Some(Shown::Frame(channel, frame)) => {
                if let Some(target) = Target::frame(&doc.run, channel, frame) {
                    self.go_to(target);
                }
            }
            Some(Shown::Slot(slot)) => self.go_to(slot),
            Some(Shown::Vl(channel, row)) => self.show_vl(channel, row),
            None => {}
        }
    }

    /// Moves the view, at once, to the first fault that the analyzer found at a frame or a slot; stays
    /// without one.
    pub(super) fn show_first_fault(&mut self) {
        let Some(doc) = &self.doc else { return };
        let Some(first) = first_fault(&doc.run, &doc.results) else {
            return;
        };
        let at = extent(&doc.run, &first);
        self.view = goal_view(self.view, at, Reveal::Centre, doc.index.bounds);
        self.reveal(first, Reveal::Follow);
    }
}

/// What the panel tells, the run it is narrowed to, and ×.
fn title_row(ui: &mut egui::Ui, list: &List) -> Option<Act> {
    let choice = list.choice();
    let mut act = None;
    let row = Vec2::new(ui.available_width(), TITLE_H);
    ui.allocate_ui_with_layout(row, Layout::right_to_left(Align::Center), |ui| {
        if panel::close_button(ui, "Close").clicked() {
            act = Some(Act::Close);
        }
        ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
            let mut title = if list.has(Kind::Failure) {
                let (r, _) = ui.allocate_exact_size(Vec2::splat(MARK), Sense::hover());
                let red = Tone::of(Kind::Failure).colours().0;
                ui.painter().rect_filled(r, 2.0, red.unwrap_or(pal::TEXT));
                "Faults found by the analyzer".to_owned()
            } else {
                "Why there is no verdict".to_owned()
            };
            if let Some(slot) = choice.only {
                title = format!("{title}: {}", slot_name(slot));
            }
            ui.add(egui::Label::new(RichText::new(title).strong()).wrap());
        });
    });
    act
}

/// The orders of the list and the words on their buttons.
const ORDERS: [(Order, &str); 3] = [
    (Order::Count, "By count"),
    (Order::Class, "By class"),
    (Order::Time, "By time"),
];

/// The place of `order` in [`ORDERS`].
fn place_of(order: Order) -> usize {
    ORDERS.iter().position(|(o, _)| *o == order).unwrap_or(0)
}

/// The width of a small button with `text`, px.
fn button_width(ui: &egui::Ui, text: &str) -> f32 {
    let font = egui::TextStyle::Button.resolve(ui.style());
    let galley = ui
        .painter()
        .layout_no_wrap(text.to_owned(), font, pal::TEXT);
    galley.size().x + 2.0 * ui.spacing().button_padding.x
}

/// The buttons of the orders, that of `choice` pressed; `from_right` in a layout that begins there.
fn order_buttons(ui: &mut egui::Ui, choice: Choice, from_right: bool) -> Option<Act> {
    let mut orders = ORDERS;
    if from_right {
        orders.reverse();
    }
    let mut act = None;
    for (order, text) in orders {
        let button = egui::Button::new(text)
            .small()
            .selected(order == choice.order);
        if ui.add(button).clicked() {
            act = Some(Act::Choose(Choice { order, ..choice }));
        }
    }
    act
}

/// ▲ and ▼ with the counter when there is a fault, and the orders at the right, or below these where
/// the panel is too narrow.
fn step_row(ui: &mut egui::Ui, reasons: &ReasonsPanel) -> Option<Act> {
    let choice = reasons.list.choice();
    let mut act = None;
    let mut below = false;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 2.0;
        if reasons.list.has(Kind::Failure) {
            let buttons = [
                ("▲", "Previous fault (Up or ⇧N)", true),
                ("▼", "Next fault (Down or N)", false),
            ];
            for (icon, hover, back) in buttons {
                let button = egui::Button::new(icon).small();
                let resp = ui.add_enabled(reasons.next(back).is_some(), button);
                if resp.on_hover_text(hover).clicked() {
                    act = Some(Act::Step { back });
                }
            }
            ui.add_space(GAP);
            ui.label(RichText::new(reasons.counter()).color(pal::TEXT_DIM));
        }
        let buttons = ORDERS.map(|(_, text)| button_width(ui, text));
        let choice_w = buttons.iter().sum::<f32>() + 2.0 * ui.spacing().item_spacing.x;
        below = ui.available_width() < choice_w + GAP;
        if !below {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                act = order_buttons(ui, choice, true).or(act.take());
            });
        }
    });
    if below {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            act = order_buttons(ui, choice, false).or(act.take());
        });
    }
    act
}

/// Scrolls the row `row` of the list into view.
#[expect(clippy::cast_precision_loss, reason = "places on the screen")]
fn scroll_to(ui: &egui::Ui, edges: &[u32], row: usize) {
    if let Some(&[top, bottom]) = edges.get(row..row + 2) {
        let area = ui.max_rect();
        let y = area.top() + top as f32..=area.top() + bottom as f32;
        ui.scroll_to_rect(Rect::from_x_y_ranges(area.x_range(), y), None);
    }
}

/// How often a fault was found.
fn count(n: usize) -> String {
    format!("{n} ×")
}

/// The room for what stands before the texts of a line, px.
#[derive(Debug, Clone, Copy)]
struct Rooms {
    counts: f32,
    times: f32,
}

impl Rooms {
    /// What the widest of the list of `doc` need.
    fn of(ui: &egui::Ui, doc: &Doc) -> Self {
        let width = |text| {
            let font = FontId::proportional(TEXT_SIZE);
            ui.painter().layout_no_wrap(text, font, pal::TEXT).size().x
        };
        let list = &doc.reasons.list;
        let ends = list.ends_in_time(&doc.results).into_iter();
        let times = ends.filter_map(|said| said.place_and_time(&doc.run, &doc.results).1);
        Self {
            counts: width(count(list.most())),
            times: times.map(width).fold(0.0, f32::max),
        }
    }
}

/// Draws the rows of the list that lie in `view`: only these are made, so a long list is as fast as a
/// short one.
#[expect(clippy::cast_precision_loss, reason = "places on the screen")]
fn shown_rows(ui: &mut egui::Ui, doc: &Doc, rooms: Rooms, view: Rect) -> Option<Act> {
    let edges = &doc.reasons.edges;
    ui.set_height(edges.last().map_or(0.0, |&e| e as f32));
    let first = edges.partition_point(|&e| e as f32 <= view.top());
    let mut act = None;
    let rows = first.saturating_sub(1)..edges.len().saturating_sub(1);
    for i in rows {
        let (top, bottom) = (edges[i] as f32, edges[i + 1] as f32);
        if top >= view.bottom() {
            break;
        }
        let Some(row) = doc.reasons.list.row(&doc.results, i) else {
            break;
        };
        let area = ui.max_rect();
        let y = area.top() + top..=area.top() + bottom;
        let place = Rect::from_x_y_ranges(area.x_range(), y);
        let (shown, cut) = ui
            .scope_builder(UiBuilder::new().id_salt(i).max_rect(place), |ui| {
                line_of(doc, rooms, &row).show(ui, bottom - top)
            })
            .inner;
        act = act.or(act_of(&row, &shown));
        hint(&row, doc, shown, cut);
    }
    act
}

/// What a click on `row`, drawn as `shown`, asks for.
fn act_of(row: &Row<'_>, shown: &Response) -> Option<Act> {
    if !shown.clicked() {
        return None;
    }
    match row {
        Row::Kind { kind, .. } => Some(Act::Toggle(Fold::Kind(*kind))),
        Row::Heading(_) => None,
        Row::Code { fold, .. } => Some(Act::Toggle(*fold)),
        Row::Reason { entry, .. } => Some(Act::Show(*entry)),
    }
}

/// The hint of `row` with the pointer on it: what its line does not show; `cut` is a line that ends in `…`.
fn hint(row: &Row<'_>, doc: &Doc, shown: Response, cut: bool) {
    match row {
        Row::Code { said, .. } => {
            shown.on_hover_text(said.hint());
        }
        Row::Reason { said, alone, .. } => {
            let text = cut.then(|| reason_text(doc, said, *alone).1);
            // no line above it tells more of its code
            let unknown = *alone && said.description().is_none();
            let hint: Vec<String> = (text.into_iter())
                .chain(unknown.then(|| said.hint()))
                .collect();
            if !hint.is_empty() {
                shown.on_hover_text(hint.join("\n"));
            }
        }
        Row::Kind { .. } | Row::Heading(_) => {}
    }
}

/// `row` as it is drawn.
fn line_of(doc: &Doc, rooms: Rooms, row: &Row<'_>) -> Line {
    let text = |t: &str, colour| (t.to_owned(), format(colour));
    match row {
        Row::Kind { kind, n, open } => {
            let what = match kind {
                Kind::NotJudged => not_made(*n),
                Kind::InputError => "a file cannot be used".to_owned(),
                Kind::Failure => format!("{n} faults"),
            };
            Line {
                open: Some(*open),
                mark: Tone::of(*kind).colours().0,
                texts: vec![text(&what, pal::TEXT_DIM)],
                clickable: true,
                ..Line::default()
            }
        }
        Row::Heading(name) => Line {
            texts: vec![text(name, pal::TEXT_DIM)],
            ..Line::default()
        },
        Row::Code {
            said, places, open, ..
        } => {
            let colour =
                if said.reason.kind == Kind::NotJudged && doc.reasons.list.has(Kind::Failure) {
                    pal::TEXT_DIM
                } else {
                    pal::TEXT
                };
            Line {
                open: Some(*open),
                count: Some((count(*places), rooms.counts)),
                texts: vec![text(said.words(), colour), code_text(said)],
                clickable: true,
                ..Line::default()
            }
        }
        Row::Reason { entry, said, alone } => reason_line(doc, rooms, (*entry, *alone), said),
    }
}

/// When it was, and the text of the reason `said`: its place and what was found there, for a line `alone`
/// with what is wrong in words.
fn reason_text(doc: &Doc, said: &Said<'_>, alone: bool) -> (Option<String>, String) {
    let values = said.values(&doc.run, &doc.results);
    let gap = |gap| if values.is_empty() { "" } else { gap };
    if alone {
        let (place, time) = said.place_and_time(&doc.run, &doc.results);
        let text = format!("{place}: {}{}{values}", said.words(), gap(", "));
        return (time, text);
    }
    let place = said.place(&doc.run, &doc.results);
    (None, format!("{place}{}{values}", gap(": ")))
}

/// The row of the reason `said`, by its number and whether it is alone; dim when there is nothing to go
/// to.
fn reason_line(doc: &Doc, rooms: Rooms, (entry, alone): (usize, bool), said: &Said<'_>) -> Line {
    let target = said.target(&doc.run, &doc.results);
    let colour = if target.is_some() {
        pal::TEXT
    } else {
        pal::TEXT_DIM
    };
    let (time, text) = reason_text(doc, said, alone);
    let mut texts = vec![(text, format(colour))];
    if alone {
        texts.push(code_text(said));
    }
    Line {
        left: if alone { 0.0 } else { PLACE_IN },
        count: time.map(|time| (time, rooms.times)),
        texts,
        chosen: doc.reasons.here == Some(entry),
        clickable: true,
        ..Line::default()
    }
}

/// The code of `said`, small behind its words.
fn code_text(said: &Said<'_>) -> (String, TextFormat) {
    let format = TextFormat::simple(FontId::monospace(CODE_SIZE), pal::TEXT_DIM);
    (said.code().to_owned(), format)
}

fn format(colour: Color32) -> TextFormat {
    TextFormat::simple(FontId::proportional(TEXT_SIZE), colour)
}

/// A row as it is drawn.
#[derive(Default)]
struct Line {
    left: f32,
    /// Whether what is below it is shown, for its triangle.
    open: Option<bool>,
    /// The colour of a mark before the texts.
    mark: Option<Color32>,
    /// How often, or when, with the room for it: it ends where that of every row ends.
    count: Option<(String, f32)>,
    /// One after the other, over as many lines as they need, under their own beginning.
    texts: Vec<(String, TextFormat)>,
    chosen: bool,
    clickable: bool,
}

impl Line {
    /// Its height at the width `width`, px.
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a height of a few lines"
    )]
    fn height(&self, ui: &egui::Ui, width: f32) -> u32 {
        let (_, texts) = self.lay_out(ui, width, f32::INFINITY);
        let one = texts.rows.first().map_or(0.0, |row| row.height());
        (ROW_H - one + texts.size().y).ceil() as u32
    }

    /// Where the texts begin, from the left edge, and the texts in a row `height` high; what does not
    /// fit ends in `…`.
    fn lay_out(&self, ui: &egui::Ui, width: f32, height: f32) -> (f32, Arc<Galley>) {
        let mut x = 4.0 + self.left;
        x += self.open.map_or(0.0, |_| TRIANGLE_W);
        x += self.mark.map_or(0.0, |_| MARK + GAP);
        x += self.count.as_ref().map_or(0.0, |(_, room)| room + GAP);
        let mut job = LayoutJob::default();
        for (i, (text, format)) in self.texts.iter().enumerate() {
            let gap = if i == 0 { 0.0 } else { GAP };
            job.append(text, gap, format.clone());
        }
        let line = ui.painter().layout_no_wrap(
            String::from("X"),
            FontId::proportional(TEXT_SIZE),
            pal::TEXT,
        );
        job.wrap = TextWrapping {
            max_width: (width - 6.0 - x).max(0.0),
            max_rows: lines(height, line.size().y),
            ..TextWrapping::default()
        };
        (x, ui.painter().layout_job(job))
    }

    /// Draws the row over the whole width, `height` high; whether its text ends in `…` comes with it.
    fn show(self, ui: &mut egui::Ui, height: f32) -> (Response, bool) {
        let sense = if self.clickable {
            Sense::click()
        } else {
            Sense::hover()
        };
        let (r, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), height), sense);
        let role = if self.clickable {
            egui::Role::Button
        } else {
            egui::Role::Label
        };
        let count = self.count.iter().map(|(count, _)| count.as_str());
        let label: Vec<&str> = count
            .chain(self.texts.iter().map(|t| t.0.as_str()))
            .collect();
        let label = label.join("  ");
        resp.widget_info(|| WidgetInfo::labeled(role, true, &label));
        let (texts_x, texts) = self.lay_out(ui, r.width(), height);
        let painter = ui.painter();
        if self.chosen {
            painter.rect_filled(r, 3.0, pal::LIST_CHOSEN);
        } else if self.clickable && resp.hovered() {
            painter.rect_filled(r, 3.0, pal::LIST_HOVER);
        }
        // the first line is that of a row of one line, whatever stands below it
        let middle = r.top() + ROW_H / 2.0;
        let mut x = r.left() + 4.0 + self.left;
        if let Some(open) = self.open {
            painter.add(triangle(Pos2::new(x + 4.0, middle), open));
            x += TRIANGLE_W;
        }
        if let Some(colour) = self.mark {
            let at = Pos2::new(x + MARK / 2.0, middle);
            let mark = Rect::from_center_size(at, Vec2::splat(MARK));
            painter.rect_filled(mark, 2.0, colour);
        }
        let one = texts.rows.first().map_or(0.0, |row| row.height());
        let top = middle - one / 2.0;
        if let Some((count, room)) = self.count {
            let count = painter.layout_no_wrap(count, format(pal::TEXT).font_id, pal::TEXT);
            let at = Pos2::new(x + room - count.size().x, top);
            painter.galley(at, count, pal::TEXT);
        }
        let cut = texts.elided;
        painter.galley(Pos2::new(r.left() + texts_x, top), texts, pal::TEXT);
        (resp, cut)
    }
}

/// How many lines `one` high a row `height` high has room for.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "a few lines, or no limit"
)]
fn lines(height: f32, one: f32) -> usize {
    (1.0 + (height - ROW_H) / one.max(1.0)).round().max(1.0) as usize
}

/// A triangle around `at` that points down when `open`, else right.
fn triangle(at: Pos2, open: bool) -> Shape {
    let corners = if open {
        [(-4.0, -2.5), (4.0, -2.5), (0.0, 3.5)]
    } else {
        [(-2.5, -4.0), (3.5, 0.0), (-2.5, 4.0)]
    };
    let points = corners.map(|(x, y)| at + Vec2::new(x, y));
    Shape::convex_polygon(points.to_vec(), pal::TEXT_DIM, Stroke::NONE)
}
