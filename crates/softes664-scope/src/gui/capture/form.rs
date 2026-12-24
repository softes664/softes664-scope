// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! What the capture dialog shows in each [`Phase`], from top to bottom: the capture machine, the
//! End System with its channels, its configuration table, More options, and the button that starts
//! or stops the capture. A part appears when the one before it is settled.

use egui::{Align2, Color32, MouseWheelSource, Rect, Ui, pos2, vec2};

use super::machine::{Channel, Line, Tone};
use super::steady::Steady;
use super::table_search::Search;
use super::widgets::{self as w, Side, ink, strong};
use super::{
    ADDRESS_HINT, Machine, Phase, TableState, fmt_elapsed, fmt_frames, fmt_size, progress, table,
    words,
};
use crate::gui::palette as pal;
use crate::remote::proto::Network;

/// Between two sections.
const SECTION: f32 = 22.0;
/// From a heading to what it is about, and between a field and the line under it.
const NEAR: f32 = 8.0;
/// Between the boxes of two channels.
const BOXES: f32 = 6.0;
/// Width of the label column of More options, and from there to the fields.
const LABELS: f32 = 150.0 + 14.0;
/// Between a drop-down, the search field of its list and the list, and around them when they are
/// brought into view.
const LIST_GAP: f32 = 4.0;

/// The search field of the tables.
const SEARCH: w::FieldText = w::FieldText {
    name: "Search tables",
    hint: "Search by name or folder",
};

/// What a click asks for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    Connect,
    Disconnect,
    /// Give up connecting, or copying the file.
    Cancel,
    EndSystem(String),
    Toggle(Network),
    /// A table of the capture machine, by its path.
    Table(String),
    /// Choose a table file of this computer.
    TableHere,
    Start,
    Stop,
}

/// A drop-down of the form.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum List {
    EndSystems,
    Tables,
}

/// Something that appears below what the user does and is brought into view in a low window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum News {
    Taken,
    TableError,
    Recording,
    Copying,
}

/// What is unfolded.
#[derive(Debug, Clone, Default)]
pub struct Unfolded {
    pub list: Option<List>,
    /// The quick search in the open list of the tables.
    pub search: Search,
    /// The scroll that ran when its text changed, until it ends.
    scroll: Option<MouseWheelSource>,
    pub more: bool,
    /// Bring what was just unfolded into view.
    reveal: bool,
    /// The news that the last pass showed.
    news: Vec<News>,
}

impl Unfolded {
    /// Opens `list`, with nothing typed in its search, or closes the one that is open.
    pub fn turn(&mut self, list: Option<List>) {
        self.reveal = list.is_some();
        self.search = Search::default();
        self.scroll = None;
        self.list = list;
    }

    /// Opens or closes More options.
    pub fn turn_more(&mut self) {
        self.more = !self.more;
        self.reveal = self.more;
    }
}

/// The button that ends the dialog.
pub struct EndButton {
    pub text: &'static str,
    pub ground: Color32,
    pub enabled: bool,
    pub action: Action,
}

/// The dialog's form while it is drawn.
pub struct Form<'a> {
    m: &'a mut Machine,
    open: &'a mut Unfolded,
    /// Bytes of the file copied so far.
    copied: u64,
    /// How high the part of the form is that shows at once.
    height: f32,
    /// The moment of this pass.
    now: Steady,
    /// The news of this pass.
    news: Vec<News>,
    /// The click of this pass.
    pub action: Option<Action>,
}

/// The button for the phase of `m`; `None` while there is nothing to start or stop yet.
pub fn end_button(m: &Machine) -> Option<EndButton> {
    let (text, ground, enabled, action) = match &m.phase {
        Phase::Idle | Phase::Connecting => return None,
        Phase::Ready => {
            m.table.as_ref()?;
            // grey while somebody else uses the End System
            let ground = if m.taken().is_some() {
                pal::DIALOG_BUTTON
            } else {
                pal::CAPTURE_START
            };
            ("Start capture", ground, m.can_start(), Action::Start)
        }
        Phase::Starting => ("Starting…", pal::CAPTURE_START, false, Action::Start),
        Phase::Running { .. } => ("Stop capture", pal::CAPTURE_STOP, true, Action::Stop),
        Phase::Stopping { .. } => ("Stopping…", pal::CAPTURE_STOP, false, Action::Stop),
        Phase::Fetching { .. } => ("Cancel", pal::DIALOG_BUTTON, true, Action::Cancel),
    };
    Some(EndButton {
        text,
        ground,
        enabled,
        action,
    })
}

fn heading(ui: &mut Ui, text: &str) {
    let rect = w::space(ui, 21.0);
    w::named(ui, rect, text);
    let look = strong(w::TEXT, pal::DIALOG_TEXT);
    w::text_in(ui, rect, Side::Left, text, look);
    ui.add_space(NEAR);
}

/// How a line of this tone looks.
pub fn look(tone: Tone) -> w::Ink {
    match tone {
        Tone::Note => ink(w::SMALL, pal::DIALOG_WEAK),
        Tone::Good => ink(w::SMALL, pal::DIALOG_TEXT),
        Tone::Error => ink(w::SMALL, pal::TEXT_ERROR),
        Tone::Strong => strong(w::TEXT, pal::TEXT_ERROR),
    }
}

fn line(ui: &mut Ui, line: &Line) {
    ui.add_space(NEAR);
    w::paragraph(ui, &line.text, look(line.tone));
}

fn error_line(ui: &mut Ui, text: &str) {
    line(ui, &Line::error(text));
}

impl<'a> Form<'a> {
    pub fn new(
        m: &'a mut Machine,
        open: &'a mut Unfolded,
        copied: u64,
        height: f32,
        now: Steady,
    ) -> Self {
        Self {
            m,
            open,
            copied,
            height,
            now,
            news: Vec::new(),
            action: None,
        }
    }

    /// Draws the form.
    pub fn show(&mut self, ui: &mut Ui) {
        // the tables change only with the session, and no list stays open over that
        if self.open.list == Some(List::Tables) && self.m.phase != Phase::Ready {
            self.open.turn(None);
        }
        self.parts(ui);
        self.open.news = std::mem::take(&mut self.news);
    }

    /// `news` stands in `rect`: brought into view when the last pass did not show it.
    fn tell(&mut self, ui: &Ui, news: News, rect: Rect) {
        self.news.push(news);
        if !self.open.news.contains(&news) {
            ui.scroll_to_rect(rect.expand(NEAR), None);
        }
    }

    fn parts(&mut self, ui: &mut Ui) {
        self.capture_machine(ui);
        if !self.m.connected() {
            return;
        }
        ui.add_space(SECTION);
        self.end_system(ui);
        if self.m.end_system.is_none() {
            return;
        }
        match self.m.phase.clone() {
            Phase::Running { elapsed } | Phase::Stopping { elapsed } => {
                ui.add_space(SECTION);
                let rect = w::space(ui, w::ROW_HEIGHT);
                w::panel(ui, rect, pal::BOX, pal::BOX_BORDER);
                let mut inner = rect.shrink2(vec2(w::PAD, 0.0));
                let time = fmt_elapsed(elapsed);
                let size = fmt_size(self.m.bytes);
                w::named(ui, rect, &format!("Recording, {time}, {size}"));
                let plain = ink(w::TEXT, pal::DIALOG_PORT);
                w::text_in(ui, inner, Side::Right, &size, plain);
                let name = strong(w::TEXT, pal::DIALOG_TEXT);
                w::text_in(ui, inner, Side::Left, "Recording", name);
                inner.min.x += w::NAME_WIDTH + w::PAD;
                w::text_in(ui, inner, Side::Left, &time, plain);
                self.tell(ui, News::Recording, rect);
            }
            Phase::Fetching { size, .. } => {
                ui.add_space(SECTION);
                let top = ui.cursor().top();
                if !self.m.address_lines.is_empty() {
                    // how the capture ended, beside the copy that follows from it
                    self.lines(ui);
                    ui.add_space(2.0 * NEAR);
                }
                heading(ui, "Copying the file to this computer");
                let text = format!("{} of {}", fmt_size(self.copied), fmt_size(size));
                let bar = w::progress_bar(ui, progress(self.copied, size), &text);
                self.tell(ui, News::Copying, bar.with_min_y(top));
            }
            _ => {
                ui.add_space(SECTION);
                self.table(ui);
                if self.m.table.is_some() {
                    ui.add_space(SECTION);
                    self.more_options(ui);
                }
            }
        }
    }

    /// The address, the state of the connection and its button.
    fn capture_machine(&mut self, ui: &mut Ui) {
        heading(ui, "Capture machine");
        let mut row = w::space(ui, w::FIELD_HEIGHT);
        let (text, enabled, action) = match self.m.phase {
            Phase::Idle => ("Connect", self.m.target().is_some(), Action::Connect),
            Phase::Connecting => ("Cancel", true, Action::Cancel),
            _ => ("Disconnect", self.m.can_disconnect(), Action::Disconnect),
        };
        let width = w::button_width(ui, text);
        let button = w::cut_right(&mut row, width);
        if w::button(ui, button, text, enabled) {
            self.action = Some(action);
        }
        let state = match self.m.phase {
            Phase::Idle => None,
            Phase::Connecting => Some(("Connecting…", pal::DIALOG_WEAK, 0.0)),
            _ => Some(("Connected", pal::DIALOG_OK, 12.0)),
        };
        if let Some((text, colour, dot)) = state {
            let width = w::width_of(ui, text, ink(w::TEXT, colour)).ceil() + dot;
            let rect = w::cut_right(&mut row, width);
            w::text_in(ui, rect, Side::Right, text, ink(w::TEXT, colour));
            if dot > 0.0 {
                let centre = pos2(rect.left() + 3.5, rect.center().y);
                ui.painter().circle_filled(centre, 3.5, colour);
            }
            w::named(ui, rect, text);
            w::locked_field(ui, row, &self.m.address);
        } else {
            let wrong = self.m.address_error();
            let about = w::FieldText {
                name: "Capture machine",
                hint: ADDRESS_HINT,
            };
            w::field(ui, row, &about, &mut self.m.address, wrong.is_some());
        }
        if !matches!(self.m.phase, Phase::Fetching { .. }) {
            self.lines(ui);
        }
    }

    /// What there is to say of the connection and of a capture whose connection has ended.
    fn lines(&self, ui: &mut Ui) {
        for l in self.m.lines(self.now) {
            line(ui, &l);
        }
    }

    /// The End System and its channels.
    fn end_system(&mut self, ui: &mut Ui) {
        heading(ui, "End System");
        let field = w::space(ui, w::FIELD_HEIGHT);
        let choosing = matches!(self.m.phase, Phase::Ready | Phase::Starting);
        let name = self.m.end_system.clone();
        if choosing {
            let choice = w::Choice {
                name: "End System",
                chosen: name.as_deref().map(|name| w::Chosen {
                    name,
                    folder: "",
                    origin: "",
                }),
                wrong: false,
                open: self.open.list == Some(List::EndSystems),
            };
            let all = self.m.end_systems();
            let items: Vec<(String, String)> = all
                .iter()
                .map(|es| (es.name.clone(), channels_text(&es.channels)))
                .collect();
            let chosen = all.iter().position(|es| Some(&es.name) == name.as_ref());
            let enabled = self.m.phase == Phase::Ready;
            let list = |_: &mut Self, ui: &mut Ui| w::list(ui, choice.name, &items, chosen);
            let picked = self.drop_down(ui, field, List::EndSystems, &choice, enabled, list);
            if let Some(i) = picked {
                self.action = Some(Action::EndSystem(all[i].name.clone()));
            }
            self.taken(ui, field);
        } else {
            w::locked_field(ui, field, name.as_deref().unwrap_or_default());
        }
        for (i, c) in self.m.channels().iter().enumerate() {
            if choosing || c.ticked {
                ui.add_space(match (i, self.open.list) {
                    (0, Some(List::EndSystems)) => SECTION,
                    (0, _) => NEAR,
                    _ => BOXES,
                });
                self.channel(ui, c, choosing);
            }
        }
        for l in &self.m.channel_lines {
            line(ui, l);
        }
    }

    /// Under the End System in `field`: who else uses it. An open list is not scrolled away for it.
    fn taken(&mut self, ui: &mut Ui, field: Rect) {
        let Some(taken) = self.m.taken() else { return };
        error_line(ui, &words::taken(taken));
        if self.open.list.is_none() {
            let under = field.with_max_y(ui.min_rect().bottom());
            self.tell(ui, News::Taken, under);
        }
    }

    fn channel(&mut self, ui: &mut Ui, c: &Channel, choosing: bool) {
        let speed = self.m.speed_mbps();
        let speed = speed.map_or_else(String::new, |mbps| format!(", {mbps} Mb/s"));
        // of a capture that ended while nobody was connected they may not be known
        let frames = self.m.frames.get(&c.port).filter(|_| !choosing);
        let state = match (c.link, frames) {
            (true, None) => "cable connected".to_owned(),
            (false, None) => "no link".to_owned(),
            (true, Some(n)) => fmt_frames(*n),
            (false, Some(n)) => format!("no link, {}", fmt_frames(*n)),
        };
        let row = w::ChannelRow {
            name: &format!("Channel {}", c.network),
            port: &format!("port {}{speed}", c.port),
            state: (&state, c.link),
            tick: choosing.then_some((c.ticked, self.m.phase == Phase::Ready)),
        };
        if w::channel_row(ui, &row) {
            self.action = Some(Action::Toggle(c.network));
        }
    }

    /// The configuration table: one of the capture machine or a file of this computer.
    fn table(&mut self, ui: &mut Ui) {
        const HERE: &str = "From this computer…";
        let name = self.m.end_system.clone().unwrap_or_default();
        heading(ui, &format!("Configuration table of {name}"));
        // the explanation belongs to the heading: it stands closer to it
        ui.add_space(-4.0);
        let why = "The table this End System is running. Frames are checked against it.";
        w::paragraph(ui, why, ink(w::SMALL, pal::DIALOG_WEAK));
        ui.add_space(NEAR);
        let enabled = self.m.phase == Phase::Ready;
        let mut row = w::space(ui, w::FIELD_HEIGHT);
        let width = w::button_width(ui, HERE);
        let here = w::cut_right(&mut row, width);
        if w::button(ui, here, HERE, enabled) {
            self.action = Some(Action::TableHere);
        }
        let labels = table::labels(&self.m.tables);
        let table = self.m.table.as_ref();
        let file = table.map(|t| (t.name.clone(), t.origin.words()));
        let listed = table.and_then(|t| match &t.origin {
            super::Origin::Here => None,
            super::Origin::Machine(path) => self.m.tables.iter().position(|t| &t.path == path),
        });
        let error = match table.map(|t| &t.state) {
            Some(TableState::Bad(why)) => Some(why.clone()),
            _ => None,
        };
        let choice = w::Choice {
            name: "Configuration table",
            chosen: file.as_ref().map(|(name, origin)| w::Chosen {
                name,
                folder: listed.map_or("", |i| labels[i].1.as_str()),
                origin,
            }),
            wrong: error.is_some(),
            open: self.open.list == Some(List::Tables),
        };
        let any = enabled && !labels.is_empty();
        let list = |form: &mut Self, ui: &mut Ui| form.table_list(ui, &labels, listed);
        let picked = self.drop_down(ui, row, List::Tables, &choice, any, list);
        if let Some(i) = picked {
            self.action = Some(Action::Table(self.m.tables[i].path.clone()));
        }
        let id = w::field_id(ui, SEARCH.name);
        if self.open.list != Some(List::Tables) {
            // the field is gone, and the keyboard with it
            ui.memory_mut(|m| m.surrender_focus(id));
        } else if self.open.reveal {
            // just opened: else Shift+Tab in the next pass starts from the drop-down
            ui.memory_mut(|m| m.request_focus(id));
        }
        if let Some(why) = error {
            for l in &why {
                line(ui, l);
            }
            let under = Rect::from_x_y_ranges(row.x_range(), row.top()..=ui.min_rect().bottom());
            self.tell(ui, News::TableError, under);
        }
    }

    /// The open list of the tables, named by `labels`, under its search field, which has the
    /// keyboard: where both stand, and the table picked.
    fn table_list(
        &mut self,
        ui: &mut Ui,
        labels: &[(String, String)],
        chosen: Option<usize>,
    ) -> (Rect, Option<usize>) {
        let opened = self.open.reveal;
        let id = w::field_id(ui, SEARCH.name);
        let elsewhere = ui.memory(|m| m.focused().is_some_and(|other| other != id));
        let keys = if opened || !elsewhere {
            w::list_keys(ui, id)
        } else {
            Vec::new()
        };

        let field = w::space(ui, w::FIELD_HEIGHT);
        let search = &mut self.open.search;
        let before = search.text.clone();
        w::field(ui, field, &SEARCH, &mut search.text, false);
        let anew = opened || search.text != before;
        let reveal = anew || !keys.is_empty();
        let rows = search.rows(&self.m.tables, labels);
        if anew {
            search.begin(&rows, chosen);
        }
        let mut picked = None;
        let mut close = false;
        for key in keys {
            match key {
                w::ListKey::Move(step) => search.step(&rows, step),
                w::ListKey::Take => picked = search.marked(&rows).map(|i| rows[i].table),
                w::ListKey::Close => close = true,
            }
            if picked.is_some() || close {
                break;
            }
        }

        ui.add_space(LIST_GAP);
        let room = self.height - w::FIELD_HEIGHT - 3.0 * LIST_GAP;
        let list = w::SearchedList {
            name: "Configuration table",
            rows: &rows,
            chosen,
            marked: search.marked(&rows),
            follow: w::pointer_marks(ui, anew, &mut self.open.scroll),
            reveal,
            height: w::rows_in(room, labels.len()),
            none: "No table has this in its name or folder.",
        };
        let (rect, pointed) = w::searched_list(ui, &list);
        if let Some(table) = pointed.reached {
            search.mark(table);
        }
        if close {
            self.open.turn(None);
        }
        (field.union(rect), picked.or(pointed.clicked))
    }

    /// A drop-down at `field` and, when it is open, the `list` under it, which gives where it
    /// stands and the item picked. Gives that item.
    fn drop_down(
        &mut self,
        ui: &mut Ui,
        field: Rect,
        which: List,
        choice: &w::Choice,
        enabled: bool,
        list: impl FnOnce(&mut Self, &mut Ui) -> (Rect, Option<usize>),
    ) -> Option<usize> {
        let pressed = w::drop_down(ui, field, choice, enabled).clicked();
        if !enabled {
            return None;
        }
        let mut picked = None;
        let mut elsewhere = false;
        if choice.open {
            ui.add_space(LIST_GAP);
            let (rect, item) = list(self, ui);
            picked = item;
            elsewhere = ui.input(|i| {
                i.pointer.any_click() && !i.pointer.interact_pos().is_some_and(|p| rect.contains(p))
            });
            self.reveal(ui, rect);
        }
        if pressed {
            self.open.turn((!choice.open).then_some(which));
        } else if choice.open && (picked.is_some() || elsewhere) {
            self.open.turn(None);
        }
        picked
    }

    fn reveal(&mut self, ui: &Ui, rect: Rect) {
        if std::mem::take(&mut self.open.reveal) {
            ui.scroll_to_rect(rect.expand(LIST_GAP), None);
        }
    }

    fn more_options(&mut self, ui: &mut Ui) {
        if w::opener(ui, "More options", self.open.more) {
            self.open.turn_more();
        }
        if !self.open.more {
            return;
        }
        ui.add_space(12.0);
        let ground = ui.painter().add(egui::Shape::Noop);
        let outer = ui.available_rect_before_wrap();
        let inner = egui::Frame::new().inner_margin(16.0).show(ui, |ui| {
            let help = "A capture filter, for example: ether src 02:00:00:00:00:20";
            option(ui, "Record only", "all frames", &mut self.m.filter, help);
            ui.add_space(12.0);
            let help = "Your comment, saved in the file.";
            option(ui, "Note", "empty", &mut self.m.note, help);
        });
        let rect = outer.with_max_y(inner.response.rect.bottom());
        let border = egui::Stroke::new(1.0, pal::BOX_BORDER);
        let shape = egui::epaint::RectShape::stroke(rect, 8.0, border, egui::StrokeKind::Inside);
        ui.painter().set(ground, shape);
        self.reveal(ui, rect);
    }
}

/// A field of More options with its label, and `help` under it.
fn option(ui: &mut Ui, name: &str, hint: &str, text: &mut String, help: &str) {
    let mut row = w::space(ui, w::FIELD_HEIGHT);
    let label = Align2::LEFT_CENTER.align_size_within_rect(vec2(LABELS, row.height()), row);
    w::text_in(ui, label, Side::Left, name, ink(w::TEXT, pal::DIALOG_TEXT));
    row.min.x += LABELS;
    w::field(ui, row, &w::FieldText { name, hint }, text, false);

    let look = ink(12.5, pal::DIALOG_WEAK);
    ui.add_space(4.0);
    let galley = w::layout(ui, help, look, ui.available_width() - LABELS, usize::MAX);
    let rect = w::space(ui, galley.size().y);
    w::named(ui, rect, help);
    w::draw(ui, rect.min + vec2(LABELS, 0.0), &galley, look);
}

/// `channels A, B` or `channel A`.
pub fn channels_text(channels: &[Network]) -> String {
    let names: Vec<String> = channels.iter().map(Network::to_string).collect();
    let word = if names.len() == 1 {
        "channel"
    } else {
        "channels"
    };
    format!("{word} {}", names.join(", "))
}
