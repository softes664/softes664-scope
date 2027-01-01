// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! What the capture dialog shows in each [`Phase`], from top to bottom: the capture machine, the
//! End System with its channels, its configuration table, More options, and the button that starts
//! or stops the capture. A part appears when the one before it is settled.

use egui::{Align2, Color32, Rect, Ui, pos2, vec2};

use super::commands;
use super::machine::{Channel, Line, Tone};
use super::steady::Steady;
use super::widgets::{self as w, Side, ink, strong};
use super::{ADDRESS_HINT, Machine, Phase, fmt_elapsed, fmt_frames, fmt_size, progress, words};
use crate::gui::palette as pal;
use crate::remote::proto::Network;

/// Between two sections.
const SECTION: f32 = 22.0;
/// From a heading to what it is about, and between a field and the line under it.
const NEAR: f32 = 8.0;
/// Between the boxes of two channels.
const BOXES: f32 = 6.0;
/// Between two fields of More options.
const OPTIONS: f32 = 14.0;
/// Width of the label column of More options, and from there to the fields.
const LABELS: f32 = 150.0 + 14.0;
/// Between a drop-down and its list, and around what is brought into view.
const LIST_GAP: f32 = 4.0;

/// What a click asks for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    Connect,
    Disconnect,
    /// Give up connecting, or copying the file.
    Cancel,
    EndSystem(String),
    Toggle(Network),
    /// Choose a table file of this computer.
    TableHere,
    Start,
    Stop,
}

/// Something that appears below what the user does and is brought into view in a low window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum News {
    Taken,
    TableError,
    Recording,
    Copying,
    StaysOpen,
}

/// What is unfolded.
#[derive(Debug, Clone, Default)]
pub struct Unfolded {
    /// The list of the End Systems.
    pub list: bool,
    pub more: bool,
    /// Bring what was just unfolded into view.
    reveal: bool,
    /// The news that the last pass showed.
    news: Vec<News>,
}

impl Unfolded {
    /// Opens or closes the list of the End Systems.
    pub fn turn_list(&mut self, open: bool) {
        self.reveal = open;
        self.list = open;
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
    /// The moment of this pass.
    now: Steady,
    /// The news of this pass.
    news: Vec<News>,
    /// The click of this pass.
    pub action: Option<Action>,
}

/// The button for the phase of `m`; `None` while there is nothing to start or stop yet.
pub fn end_button(m: &Machine) -> Option<EndButton> {
    let (text, colour, enabled, action) = match &m.phase {
        Phase::Idle | Phase::Connecting => return None,
        Phase::Ready => {
            if !m.has_table() {
                return None;
            }
            let on = m.can_start();
            ("Start capture", pal::CAPTURE_START, on, Action::Start)
        }
        Phase::Starting => ("Starting…", pal::CAPTURE_START, false, Action::Start),
        Phase::Running { .. } => ("Stop capture", pal::CAPTURE_STOP, true, Action::Stop),
        Phase::Stopping { .. } => ("Stopping…", pal::CAPTURE_STOP, false, Action::Stop),
        Phase::Fetching { .. } => ("Cancel", pal::DIALOG_BUTTON, true, Action::Cancel),
    };
    // a button that cannot be pressed has no colour, whatever it says
    let ground = if enabled { colour } else { pal::DIALOG_BUTTON };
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
    pub fn new(m: &'a mut Machine, open: &'a mut Unfolded, copied: u64, now: Steady) -> Self {
        Self {
            m,
            open,
            copied,
            now,
            news: Vec::new(),
            action: None,
        }
    }

    /// Draws the form.
    pub fn show(&mut self, ui: &mut Ui) {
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
            Phase::Starting => self.recording(ui, "starting…", None),
            Phase::Running { elapsed } | Phase::Stopping { elapsed } => {
                let size = size_text(self.m);
                self.recording(ui, &fmt_elapsed(elapsed), Some(&size));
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
                let text = match size {
                    0 => String::new(),
                    _ => format!("{} of {}", fmt_size(self.copied), fmt_size(size)),
                };
                let bar = w::progress_bar(ui, progress(self.copied, size), &text);
                self.tell(ui, News::Copying, bar.with_min_y(top));
            }
            _ => {
                ui.add_space(SECTION);
                self.table(ui);
                if self.m.has_table() {
                    ui.add_space(SECTION);
                    self.more_options(ui);
                }
            }
        }
    }

    /// The row of the capture under way: how long it has run, or that it starts, and its size once it runs.
    fn recording(&mut self, ui: &mut Ui, time: &str, size: Option<&str>) {
        const NAME: &str = "Recording";
        ui.add_space(SECTION);
        let rect = w::space(ui, w::ROW_HEIGHT);
        w::panel(ui, rect, pal::BOX, pal::BOX_BORDER);
        let mut inner = rect.shrink2(vec2(w::PAD, 0.0));
        let plain = ink(w::TEXT, pal::DIALOG_PORT);
        let mut whole = format!("{NAME}, {time}");
        if let Some(size) = size {
            whole = format!("{whole}, {size}");
            w::text_in(ui, inner, Side::Right, size, plain);
        }
        w::named(ui, rect, &whole);
        let name = strong(w::TEXT, pal::DIALOG_TEXT);
        w::text_in(ui, inner, Side::Left, NAME, name);
        inner.min.x += w::NAME_WIDTH + w::PAD;
        w::text_in(ui, inner, Side::Left, time, plain);
        self.tell(ui, News::Recording, rect);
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
        }
        if self.m.address_locked() {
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
        if self.m.stays_open {
            error_line(ui, words::STAYS_OPEN);
            let under = row.with_max_y(ui.min_rect().bottom());
            self.tell(ui, News::StaysOpen, under);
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
        let choosing = self.m.phase == Phase::Ready;
        let name = self.m.end_system.clone();
        if choosing {
            let choice = w::Choice {
                name: "End System",
                chosen: name.as_deref(),
                open: self.open.list,
            };
            let all = self.m.end_systems();
            let items: Vec<(String, String)> = all
                .iter()
                .map(|es| (es.name.clone(), channels_text(&es.channels)))
                .collect();
            let chosen = all.iter().position(|es| Some(&es.name) == name.as_ref());
            if let Some(i) = self.drop_down(ui, field, &choice, &items, chosen) {
                self.action = Some(Action::EndSystem(all[i].name.clone()));
            }
            self.taken(ui, field);
        } else {
            w::locked_field(ui, field, name.as_deref().unwrap_or_default());
        }
        for (i, c) in self.m.channels().iter().enumerate() {
            if choosing || c.ticked {
                ui.add_space(match (i, self.open.list) {
                    (0, true) => SECTION,
                    (0, false) => NEAR,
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
        if !self.open.list {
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
            tick: choosing.then_some(c.ticked),
        };
        if w::channel_row(ui, &row) {
            self.action = Some(Action::Toggle(c.network));
        }
    }

    /// The configuration table, a file of this computer.
    fn table(&mut self, ui: &mut Ui) {
        const CHOOSE: &str = "Choose file…";
        let name = self.m.end_system.as_deref().unwrap_or_default();
        heading(ui, &format!("Configuration table of {name}"));
        // the explanation belongs to the heading: it stands closer to it
        ui.add_space(-4.0);
        let why =
            "The table this End System is running. The analyzer checks the capture against it.";
        w::paragraph(ui, why, ink(w::SMALL, pal::DIALOG_WEAK));
        ui.add_space(NEAR);
        let mut row = w::space(ui, w::FIELD_HEIGHT);
        let width = w::button_width(ui, CHOOSE);
        let button = w::cut_right(&mut row, width);
        if w::button(ui, button, CHOOSE, true) {
            self.action = Some(Action::TableHere);
        }
        let mut text = self.m.table_text();
        let about = w::FieldText {
            name: "Configuration table",
            hint: "Full path of the file",
        };
        let wrong = !self.m.table_lines().is_empty();
        let field = w::path_field(ui, row, &about, &mut text, wrong);
        if field.changed() {
            self.m.type_table(text);
        }
        // Enter, or a click elsewhere; or the field was away while it had the keyboard
        if field.lost_focus() || (self.m.table_unread() && !field.has_focus()) {
            self.m.read_table();
        }
        let why = self.m.table_lines();
        if !why.is_empty() {
            for l in &why {
                line(ui, l);
            }
            let under = Rect::from_x_y_ranges(row.x_range(), row.top()..=ui.min_rect().bottom());
            self.tell(ui, News::TableError, under);
        }
    }

    /// The drop-down of the End Systems at `field` and, when it is open, the list of `items` under
    /// it, of which `chosen` is the chosen one. Gives the item picked.
    fn drop_down(
        &mut self,
        ui: &mut Ui,
        field: Rect,
        choice: &w::Choice,
        items: &[(String, String)],
        chosen: Option<usize>,
    ) -> Option<usize> {
        let pressed = w::drop_down(ui, field, choice).clicked();
        let mut picked = None;
        let mut elsewhere = false;
        if choice.open {
            ui.add_space(LIST_GAP);
            let (rect, item) = w::list(ui, choice.name, items, chosen);
            picked = item;
            elsewhere = ui.input(|i| {
                i.pointer.any_click() && !i.pointer.interact_pos().is_some_and(|p| rect.contains(p))
            });
            self.reveal(ui, rect);
        }
        if pressed {
            self.open.turn_list(!choice.open);
        } else if choice.open && (picked.is_some() || elsewhere) {
            self.open.turn_list(false);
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
            self.folded_commands(ui);
            return;
        }
        ui.add_space(12.0);
        let ground = ui.painter().add(egui::Shape::Noop);
        let outer = ui.available_rect_before_wrap();
        let inner = egui::Frame::new().inner_margin(16.0).show(ui, |ui| {
            let help = "Your comment, saved in the file.";
            option(ui, "Note", "empty", &mut self.m.note, (help, false));
            ui.add_space(OPTIONS);
            let help = "The capture stops by itself at this size.";
            let hint = size_hint(self.m);
            option(
                ui,
                "Maximum size, MB",
                &hint,
                &mut self.m.max_size,
                (help, false),
            );
            self.m.tidy_max_size();
            ui.add_space(OPTIONS);
            let help = "The capture starts when the script has ended.";
            let help = command_help(&self.m.before, help);
            option(ui, "Run before capture", "none", &mut self.m.before, help);
            ui.add_space(OPTIONS);
            let help = "Runs when the recording has ended, also after a failure.";
            let help = command_help(&self.m.after, help);
            option(ui, "Run after capture", "none", &mut self.m.after, help);
        });
        let rect = outer.with_max_y(inner.response.rect.bottom());
        let border = egui::Stroke::new(1.0, pal::BOX_BORDER);
        let shape = egui::epaint::RectShape::stroke(rect, 8.0, border, egui::StrokeKind::Inside);
        ui.painter().set(ground, shape);
        self.reveal(ui, rect);
    }

    /// With More options folded: what will run, on one row, or why no Start is possible with it.
    fn folded_commands(&self, ui: &mut Ui) {
        let (before, after) = (&self.m.before, &self.m.after);
        if commands::is_relative(before) || commands::is_relative(after) {
            error_line(ui, words::FULL_PATH);
        } else if let Some(text) = words::will_run(before, after) {
            ui.add_space(NEAR);
            let look = look(Tone::Note);
            let galley = w::layout(ui, &text, look, ui.available_width(), 1);
            let rect = w::space(ui, galley.size().y);
            w::named(ui, rect, &text);
            w::draw(ui, rect.min, &galley, look);
        }
    }
}

/// What stands under the field of the command `line`: `help`, or what is wrong with it.
fn command_help<'a>(line: &str, help: &'a str) -> (&'a str, bool) {
    if commands::is_relative(line) {
        (words::FULL_PATH, true)
    } else {
        (help, false)
    }
}

/// A field of More options with its label, and `help` under it, which says what is `wrong` if it is.
fn option(ui: &mut Ui, name: &str, hint: &str, text: &mut String, (help, wrong): (&str, bool)) {
    let mut row = w::space(ui, w::FIELD_HEIGHT);
    let label = Align2::LEFT_CENTER.align_size_within_rect(vec2(LABELS, row.height()), row);
    w::text_in(ui, label, Side::Left, name, ink(w::TEXT, pal::DIALOG_TEXT));
    row.min.x += LABELS;
    w::field(ui, row, &w::FieldText { name, hint }, text, wrong);

    let colour = if wrong {
        pal::TEXT_ERROR
    } else {
        pal::DIALOG_WEAK
    };
    let look = ink(12.5, colour);
    ui.add_space(4.0);
    let galley = w::layout(ui, help, look, ui.available_width() - LABELS, usize::MAX);
    let rect = w::space(ui, galley.size().y);
    w::named(ui, rect, help);
    w::draw(ui, rect.min + vec2(LABELS, 0.0), &galley, look);
}

/// What stands in the empty field of the maximum size: `2000, set by the capture machine`, without the
/// number while it is not known.
pub fn size_hint(m: &Machine) -> String {
    const SET: &str = "set by the capture machine";
    m.default_max_mb
        .map_or_else(|| SET.to_owned(), |mb| format!("{mb}, {SET}"))
}

/// The size of the running capture and, once it is known, its maximum: `1.2 GB of 2.0 GB`.
pub fn size_text(m: &Machine) -> String {
    let size = fmt_size(m.size);
    match m.max_mb {
        Some(mb) => format!("{size} of {}", fmt_size(u64::from(mb) * 1_000_000)),
        None => size,
    }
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
