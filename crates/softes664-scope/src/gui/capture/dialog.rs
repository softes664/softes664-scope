// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! [`Dialog`], the capture window over the main view: its place, its title and its end button, the
//! worker's reports and the jobs its clicks give.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::TryRecvError;
use std::time::{Duration, Instant};

use egui::{Align2, Rect, Stroke, Ui, pos2, vec2};

use super::commands::{Commands, Look};
use super::form::{self, Action, Form, Unfolded};
use super::machine::Tone;
use super::popup;
use super::steady::Steady;
use super::widgets::{self as w, Side, strong};
use super::worker::{connector, copied_len};
use super::{Job, Machine, Phase, Worker};
use crate::gui::chooser::{Chooser, What};
use crate::gui::palette as pal;
use crate::remote::client;

/// Repaint interval while something runs (elapsed time, progress of the copy).
const TICK: Duration = Duration::from_millis(250);

/// Repaint interval while the links are shown.
const LINKS_TICK: Duration = Duration::from_secs(1);

/// When the viewer quits, how long the agent has to answer a start, a stop or a delete that is
/// under way, before the connection is closed.
const QUIT_WAIT: Duration = Duration::from_secs(2);

/// Width of the window without its border.
pub(super) const WIDTH: f32 = 598.0;
/// Height of the title with the line under it.
const TITLE: f32 = 50.0;
/// From the border of the window to what it shows.
pub(super) const SIDE: f32 = 22.0;
/// The least distance from the window to the edge of the screen.
pub(super) const MARGIN: f32 = 12.0;
/// From the top of the screen to the window where it opens, as a part of the height.
const FROM_TOP: f32 = 0.1;
/// Above the end button.
const ABOVE_END: f32 = 16.0;
/// The rows that each line on a refused start or stop may take under the button; several causes share
/// them.
const REFUSAL_ROWS: usize = 4;

/// The capture dialog: a window over the main view. Its state, its session and its capture are kept
/// while it is hidden.
pub struct Dialog {
    pub open: bool,
    pub(super) m: Machine,
    pub(super) unfolded: Unfolded,
    pub(super) worker: Option<Worker>,
    /// The sessions let go of, until their threads have ended.
    pub(super) leaving: Vec<Worker>,
    pub(super) cancel: Arc<AtomicBool>,
    /// The user's own commands of the last capture.
    pub commands: Arc<Commands>,
    /// How they stand, renewed by [`Self::renew`].
    pub(super) look: Look,
    /// What [`Self::commands`] would show, for a test without a process.
    #[cfg(test)]
    pub(super) made_up: Option<Look>,
    /// The time that the line on a capture without a connection counts by.
    pub(super) clock: Box<dyn Fn() -> Steady>,
    /// [`QUIT_WAIT`]; the tests wait longer.
    pub(super) quit_wait: Duration,
}

impl Dialog {
    /// An empty dialog, hidden.
    pub fn new() -> Self {
        Self {
            open: false,
            m: Machine::new(client::out_dir(client::home().as_deref())),
            unfolded: Unfolded::default(),
            worker: None,
            leaving: Vec::new(),
            cancel: Arc::new(AtomicBool::new(false)),
            commands: Arc::new(Commands::new()),
            look: Look::default(),
            #[cfg(test)]
            made_up: None,
            clock: Box::new(Steady::now),
            quit_wait: QUIT_WAIT,
        }
    }

    pub fn show_window(&mut self) {
        self.open = true;
    }

    /// Label of the button that shows the dialog.
    pub fn button_label(&self) -> &'static str {
        match self.m.phase {
            Phase::Running { .. } => "Capture (running)…",
            _ => "Capture…",
        }
    }

    /// Applies the worker's reports and draws the window; returns a copied recording to open in the
    /// main view (the window then closes, unless it has something to say). When the
    /// connection of a capture is lost, or a capture has ended with something to say, a hidden window
    /// opens by itself, once each time. "Choose file…" asks `chooser`, whose answer
    /// [`Self::table_chosen`] takes. The popup of a command stands in front, also of a hidden window.
    pub fn ui(&mut self, ctx: &egui::Context, chooser: &mut Chooser) -> Option<PathBuf> {
        self.leaving.retain(|w| !w.ended());
        self.renew(ctx);
        // a drag or a click in the main view ends first; the keyboard stays where it is
        if self.m.untold && !ctx.input(|i| i.pointer.any_down()) {
            self.open = true;
        }
        if self.m.busy() {
            ctx.request_repaint_after(TICK);
        }
        if self.open {
            if let Some(job) = self.m.links_due(Instant::now()) {
                self.send(job);
            }
            if self.m.connected() {
                ctx.request_repaint_after(LINKS_TICK);
            }
            self.window(ctx, chooser);
            // told, unless the click that closes the window came first
            self.m.untold &= !self.open;
            // after the window: its Disconnect begins to count
            if let Some(wait) = self.m.next_count((self.clock)()) {
                ctx.request_repaint_after(wait);
            }
        }
        if !self.open {
            self.unfolded.turn_list(false);
            self.m.forget_table_here();
        }
        let opened = self.m.take_opened();
        if opened.is_some() && self.m.address_lines.is_empty() {
            self.open = false;
        }
        if let Some(p) = &self.look.popup
            && popup::show(ctx, p, self.m.stays_open)
        {
            match p.lasts {
                Some(_) => self.commands.cancel(p.which),
                None => self.commands.close(),
            }
            ctx.request_repaint();
        }
        opened
    }

    /// Takes the news of the session and of the commands, also for a window that is not painted; `true`
    /// while a command is still to run or to end.
    pub fn renew(&mut self, ctx: &egui::Context) -> bool {
        self.drain();
        let look = self.commands.look();
        #[cfg(test)]
        let look = self.made_up.clone().unwrap_or(look);
        self.m.renew(look.at_work);
        // it was said in the popup that closes now
        self.m.stays_open &= look.popup.is_some() || self.look.popup.is_none();
        self.look = look;
        if self.m.at_work() {
            ctx.request_repaint_after(TICK);
        }
        self.m.at_work()
    }

    /// The viewer was to be closed while a command is at work: its popup says why it is not, or the window
    /// while the capture goes on.
    pub fn refuse_close(&mut self) {
        self.open |= self.look.popup.is_none();
        self.m.stays_open = true;
    }

    fn drain(&mut self) {
        let Some(w) = &self.worker else { return };
        loop {
            match w.try_recv() {
                Ok(r) => self.m.on(r),
                Err(TryRecvError::Empty) => return,
                Err(TryRecvError::Disconnected) => {
                    self.worker = None;
                    self.m.worker_gone();
                    return;
                }
            }
        }
    }

    fn send(&mut self, job: Job) {
        if let Some(w) = &self.worker {
            w.send(job);
        }
    }

    /// Sends a job with the cancel flag cleared: a Cancel from before does not count for it.
    fn begin(&mut self, job: Option<Job>) {
        if let Some(job) = job {
            self.cancel.store(false, Ordering::SeqCst);
            self.send(job);
        }
    }

    /// Lets go of the session, whose thread closes it at once and by itself. Not while a start or a
    /// stop waits for its answer.
    fn end_session(&mut self) {
        if let Some(w) = self.worker.take() {
            w.leave();
            self.leaving.push(w);
        }
    }

    pub(super) fn act(&mut self, ctx: &egui::Context, chooser: &mut Chooser, action: Action) {
        match action {
            Action::Connect => {
                let Some(address) = self.m.connect() else {
                    return;
                };
                self.cancel.store(false, Ordering::SeqCst);
                let ctx = ctx.clone();
                self.worker = Some(Worker::spawn(
                    connector(address),
                    self.m.back(),
                    Arc::clone(&self.cancel),
                    Box::new(move || ctx.request_repaint()),
                    Arc::clone(&self.commands),
                ));
            }
            Action::Disconnect => {
                if self.m.disconnect() {
                    self.end_session();
                }
            }
            Action::Cancel => {
                self.cancel.store(true, Ordering::SeqCst);
            }
            Action::EndSystem(name) => self.m.choose_end_system(&name),
            Action::Toggle(network) => self.m.toggle(network),
            Action::TableHere => {
                if chooser.ask(What::Table) {
                    self.m.ask_table_here();
                }
            }
            Action::Start => {
                let job = self.m.start();
                self.begin(job);
            }
            Action::Stop => {
                let job = self.m.stop();
                self.begin(job);
            }
        }
    }

    /// The file chooser's answer to "Choose file…", `None` for a cancel. A table nobody
    /// waits for any more is dropped.
    pub fn table_chosen(&mut self, file: Option<&Path>) {
        self.m.table_here(file);
    }

    /// Draws the window and does what its click asks for.
    fn window(&mut self, ctx: &egui::Context, chooser: &mut Chooser) {
        let screen = ctx.content_rect();
        let top = screen.top() + (screen.height() * FROM_TOP).round();
        let area = egui::Area::new(w::window_id())
            .kind(egui::UiKind::Window)
            .pivot(Align2::CENTER_TOP)
            .default_pos(pos2(screen.center().x, top))
            .constrain_to(screen.shrink(MARGIN))
            .fade_in(false);
        let height = screen.height() - 2.0 * MARGIN;
        let action = area
            .show(ctx, |ui| {
                w::window_frame()
                    .show(ui, |ui| {
                        ui.set_width(WIDTH);
                        // else the form is held to the height it had in the last pass
                        ui.set_max_height(height);
                        ui.spacing_mut().item_spacing = egui::Vec2::ZERO;
                        self.title(ui);
                        self.content(ui, height - TITLE - 2.0)
                    })
                    .inner
            })
            .inner;
        if let Some(action) = action {
            self.act(ctx, chooser, action);
        }
    }

    fn title(&mut self, ui: &mut Ui) {
        let rect = w::space(ui, TITLE);
        let text = rect
            .shrink2(vec2(SIDE, 0.0))
            .with_max_y(rect.bottom() - 1.0);
        let look = strong(w::TEXT, pal::DIALOG_TEXT);
        w::text_in(ui, text, Side::Left, "Capture", look);
        let line = Stroke::new(1.0, pal::DIALOG_LINE);
        ui.painter()
            .hline(rect.x_range(), rect.bottom() - 0.5, line);
        // the arms of the x end at the edge of the fields
        if w::close_button(ui, pos2(text.right() - 5.0, text.center().y)) {
            self.open = false;
        }
    }

    /// The form, which scrolls when the window is too low for it, and the end button, which
    /// always shows; all of it in at most `height`.
    fn content(&mut self, ui: &mut Ui, height: f32) -> Option<Action> {
        let end = form::end_button(&self.m);
        let width = WIDTH - 2.0 * SIDE;
        let refusal = self.m.under_button();
        let causes = refusal.iter().filter(|l| l.tone == Tone::Note).count();
        let rows = REFUSAL_ROWS / causes.max(1);
        let refusal: Vec<_> = refusal
            .into_iter()
            .map(|l| {
                let look = form::look(l.tone);
                let galley = w::layout(ui, &l.text, look, width, rows);
                (l, look, galley)
            })
            .collect();
        let refusal_height: f32 = refusal.iter().map(|(_, _, g)| g.size().y + 8.0).sum();
        let end_height = end
            .as_ref()
            .map_or(0.0, |_| ABOVE_END + w::WIDE_HEIGHT + refusal_height + SIDE);

        let copied = match &self.m.phase {
            Phase::Fetching { files, .. } => files.iter().map(|f| copied_len(f)).sum(),
            _ => 0,
        };
        let form_height = height - end_height;
        let mut form = Form::new(&mut self.m, &mut self.unfolded, copied, (self.clock)());
        let below = if end.is_some() { 8.0 } else { SIDE };
        // a thin bar in the side margin, always visible when there is more to see
        ui.spacing_mut().scroll.dormant_handle_opacity = 0.5;
        ui.spacing_mut().scroll.bar_outer_margin = 4.0;
        let scrolled = egui::ScrollArea::vertical()
            .max_height(form_height)
            .min_scrolled_height(0.0)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                egui::Frame::new()
                    .inner_margin(vec2(SIDE, 0.0))
                    .show(ui, |ui| {
                        ui.add_space(20.0);
                        form.show(ui);
                        ui.add_space(below);
                    });
            });
        let mut action = form.action;
        let Some(end) = end else { return action };

        let rect = w::space(ui, end_height);
        if scrolled.content_size.y > scrolled.inner_rect.height() + 0.5 {
            let line = Stroke::new(1.0, pal::DIALOG_LINE);
            ui.painter().hline(rect.x_range(), rect.top() + 0.5, line);
        }
        let button = Rect::from_min_size(
            rect.min + vec2(SIDE, ABOVE_END),
            vec2(width, w::WIDE_HEIGHT),
        );
        if w::wide_button(ui, button, end.text, end.ground, end.enabled) {
            action = Some(end.action);
        }
        let mut pos = button.left_bottom();
        for (line, look, galley) in &refusal {
            pos.y += 8.0;
            w::named(ui, Rect::from_min_size(pos, galley.size()), &line.text);
            w::draw(ui, pos, galley, *look);
            pos.y += galley.size().y;
        }
        action
    }
}

impl Drop for Dialog {
    /// Closes every session with its ssh before the process ends, whatever it waits for; a running
    /// capture goes on for a minute, and a copy is given up (the agent keeps its files).
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::SeqCst);
        if self.m.can_disconnect() {
            self.end_session();
        }
        for w in self.leaving.drain(..).chain(self.worker.take()) {
            w.finish(self.quit_wait);
        }
    }
}
