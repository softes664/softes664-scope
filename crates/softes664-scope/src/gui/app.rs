// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The viewer window: top bar, summary block, the row of verdicts, marker bar, the timeline with its
//! axis and rows, minimap, legend and the details panel of the selected frame.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use egui::{
    Align, Align2, Color32, CornerRadius, FontId, Layout, Margin, Pos2, Rect, RichText, Sense,
    Stroke, Vec2,
};
use scope_core::model::Run;
use scope_core::query::Target;
use scope_core::view::ViewWindow;
use scope_file::capture::capture_path;
use scope_file::open::OpenError;
use scope_file::results::{self, Results};

use super::capture;
use super::chooser::{Chooser, What};
use super::judge::{self, Chip, Stages};
use super::markers::{self, Markers, Which};
use super::palette as pal;
#[cfg(target_os = "macos")]
use super::quit_item::QuitItem;
use super::search::Search;
use super::start::Start;
use super::summary::{self, Item};
use super::timeline::{self as tl, RowKind, RowLayout, TimelineIndex};

mod analyzing;
mod draw;
mod judge_row;
mod keys;
mod legend;
mod panel;
mod reasons_panel;
mod reveal;
mod search_bar;
mod top_bar;

use analyzing::Analysis;
use reasons_panel::ReasonsPanel;
use reveal::{Reveal, Tween};

/// Space right of the timeline, px.
const RIGHT_MARGIN: f32 = 10.0;
/// Height of the line egui draws between two panels, px: part of the height of the inner one.
const PANEL_LINE_H: f32 = 1.0;
/// Height of the minimap bar, px.
const MINIMAP_H: f32 = 22.0;
/// Space above the minimap bar, px.
const MINIMAP_TOP: i8 = 10;
/// Height of the minimap's panel: the bar, the space above it and the panel's line, px.
const MINIMAP_PANEL_H: f32 = MINIMAP_H + MINIMAP_TOP as f32 + PANEL_LINE_H;
/// Narrowest drawn view window on the minimap, px.
const MINIMAP_MIN_PX: f32 = 3.0;
/// Space between two chips, px.
const CHIP_GAP: f32 = 8.0;
/// Space between the key and the value of a summary item, px.
const KEY_GAP: f32 = 2.0;

/// Title of the window: the program, and the path of the open run ([`capture_path`]).
#[must_use]
pub fn window_title(path: Option<&Path>) -> String {
    path.map_or_else(
        || "softes664-scope".to_owned(),
        |p| format!("softes664-scope: {}", capture_path(p).display()),
    )
}

/// An open run with what the timeline needs.
struct Doc {
    name: String,
    title: String,
    run: Run,
    /// The results of the analyzer beside it.
    results: Results,
    /// The chips of the results.
    chips: Vec<Chip>,
    /// The runs of the analyzer on it.
    analysis: Analysis,
    reasons: ReasonsPanel,
    index: TimelineIndex,
    summary: Vec<Item>,
    /// What the recording itself says of what it lacks.
    facts: Vec<String>,
}

impl Doc {
    fn new(path: &Path, run: Run) -> Self {
        let results = results::find(&run);
        let shown = capture_path(path);
        Self {
            name: shown.file_name().map_or_else(
                || shown.display().to_string(),
                |n| n.to_string_lossy().into(),
            ),
            title: window_title(Some(path)),
            reasons: ReasonsPanel::new(&run, &results),
            analysis: Analysis::new(&run),
            chips: judge::chips(&results, &Stages::default()),
            index: TimelineIndex::new(&run, &results),
            summary: summary::summary(&run),
            facts: run.shown_facts().iter().map(ToString::to_string).collect(),
            run,
            results,
        }
    }
}

#[expect(
    clippy::struct_excessive_bools,
    reason = "each is a switch of its own, not a state of one machine"
)]
pub struct App {
    doc: Option<Doc>,
    /// Why the last file could not be opened.
    error: Option<OpenError>,
    view: ViewWindow,
    scroll_y: f32,
    /// Channel rows shown open (with their VL rows).
    open: Vec<bool>,
    markers: Markers,
    /// Selected frame (channel, frame), shown in the details panel.
    selected: Option<(usize, u32)>,
    details_open: bool,
    /// The summary block is shown: the Summary button and its × change it, a file just opened
    /// hides it.
    summary_open: bool,
    /// Selected field of the selected frame, (group, field) in its layout.
    field_sel: Option<(usize, usize)>,
    /// The other side to scroll to the selected field after a click on the tree or the dump.
    field_reveal: Option<FieldReveal>,
    /// The frame whose fields the details column last showed: a newly shown frame scrolls the
    /// column to its first red field, which may lie below the panel's height.
    fields_shown: Option<(usize, u32)>,
    /// The frame whose columns still scroll to its red field, and the time of the first pass that did, s.
    fields_scroll: Option<((usize, u32), f64)>,
    /// The search bar: its text, the matches and the one shown.
    search: Search,
    /// Give the search field the keyboard on its next draw.
    focus_search: bool,
    /// Window title to set on the next frame (a run was opened).
    title: Option<String>,
    /// The capture dialog (kept while hidden: a capture goes on).
    capture: capture::Dialog,
    /// The system's file chooser, for "Open…" and for the capture dialog.
    chooser: Chooser,
    /// While a command of a capture is at work: Cmd+Q asks as the button of the window does.
    #[cfg(target_os = "macos")]
    quit_item: Option<QuitItem>,
    /// Global keys taken from the input of this pass, applied at its start.
    pending_keys: Vec<keys::GlobalKey>,
    /// A text field had the keyboard at the end of the last pass: the keys stay with egui.
    text_input_last_frame: bool,
    /// Esc is held down: its repeats do nothing.
    esc_held: bool,
    /// The timeline's regions as drawn last, for the keys that act at the pointer.
    tl_geom: Option<draw::TimelineGeom>,
    /// The marker being dragged and the row it snaps in (`None`: every row on screen).
    drag: Option<(Which, Option<RowKind>)>,
    /// Height of the timeline's rows as drawn last, px; `None` before the first pass.
    rows_h: Option<f32>,
    /// A reveal asked for before the rows' height was known, applied by the timeline.
    pending_reveal: Option<(Target, Reveal)>,
    /// The row of the last reveal and whether it is centred, scrolled again by the next timeline
    /// pass in the rows' height of that pass (a panel opened by the reveal shrinks them).
    reveal_row: Option<(RowKind, bool)>,
    /// The animated move of the view, while it runs.
    tween: Option<Tween>,
    /// egui's input time at the start of this pass, s.
    now: f64,
}

impl App {
    /// The app with the run `opened`, if any, started on `start` of it as [`Self::start_on`]
    /// does.
    #[must_use]
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        opened: Option<(PathBuf, Run)>,
        start: &Start,
    ) -> Self {
        style(&cc.egui_ctx);
        let mut app = Self::blank();
        if let Some((path, run)) = opened {
            app.show(Doc::new(&path, run));
            app.start_on(start);
        }
        app
    }

    /// From now on a signal that ends the viewer ends the commands of a capture first.
    pub fn quit_on_signals(&self) -> io::Result<()> {
        self.capture.commands.quit_on_signals()
    }

    /// Starts on `start` of the open run (from [`super::start::resolve`]): a frame target is
    /// selected with its details shown; the target is revealed with [`Reveal::Start`], the 1 ms
    /// window centred on it, at once. A query opens the search bar with its matches, the target
    /// the one shown; the markers are set with no row, M1 the active one.
    fn start_on(&mut self, start: &Start) {
        if self.doc.is_none() {
            return;
        }
        if let Some(q) = &start.query {
            self.search.set_found(q, start.matches.clone());
            self.search.open = true;
            self.search.current = start
                .target
                .and_then(|t| self.search.targets.iter().position(|&x| x == t));
        }
        if let Some(t) = start.m2 {
            self.markers.set(Which::M2, t, None);
        }
        if let Some(t) = start.m1 {
            self.markers.set(Which::M1, t, None);
        }
        let Some(target) = start.target else { return };
        if let Target::Frame { channel, frame, .. } = target {
            self.select_frame(channel, frame);
        }
        self.reveal(target, Reveal::Start);
    }

    /// Selects frame `frame` of channel `channel` and opens its details, no field selected.
    fn select_frame(&mut self, channel: usize, frame: u32) {
        self.selected = Some((channel, frame));
        self.field_sel = None;
        self.field_reveal = None;
        self.details_open = true;
        if let Some(doc) = &mut self.doc {
            let frame = (channel, frame);
            doc.reasons.frame_selected(&doc.run, &doc.results, frame);
        }
    }

    /// Sets the view window at once, stopping an animated move.
    fn set_view(&mut self, view: ViewWindow) {
        self.view = view;
        self.tween = None;
    }

    /// The timeline's rows as laid out now, with the channels open or closed; none without a
    /// run. The layout changes when a channel opens or closes, so each use takes it afresh.
    fn row_layout(&self) -> Vec<RowLayout> {
        let Some(doc) = &self.doc else {
            return Vec::new();
        };
        let vl_counts: Vec<usize> = doc.run.channels.iter().map(|c| c.vls.len()).collect();
        tl::layout_rows(&vl_counts, &self.open)
    }

    /// An app with no capture open.
    fn blank() -> Self {
        Self {
            doc: None,
            error: None,
            view: ViewWindow {
                v0_ns: 0,
                span_ns: tl::INITIAL_SPAN_NS,
            },
            scroll_y: 0.0,
            open: Vec::new(),
            markers: Markers::default(),
            selected: None,
            details_open: false,
            summary_open: false,
            field_sel: None,
            field_reveal: None,
            fields_shown: None,
            fields_scroll: None,
            search: Search::default(),
            focus_search: false,
            title: None,
            capture: capture::Dialog::new(),
            chooser: Chooser::new(),
            #[cfg(target_os = "macos")]
            quit_item: None,
            pending_keys: Vec::new(),
            text_input_last_frame: false,
            esc_held: false,
            tl_geom: None,
            drag: None,
            rows_h: None,
            pending_reveal: None,
            reveal_row: None,
            tween: None,
            now: 0.0,
        }
    }

    fn show(&mut self, doc: Doc) {
        self.view = tl::initial_window(doc.index.traffic.0, doc.index.bounds);
        self.scroll_y = 0.0;
        // the first channel opens with its VL rows, the others closed
        self.open = (0..doc.run.channels.len()).map(|c| c == 0).collect();
        self.error = None;
        self.markers.clear();
        self.drag = None;
        self.pending_reveal = None;
        self.reveal_row = None;
        self.tween = None;
        self.selected = None;
        self.details_open = false;
        self.summary_open = false;
        self.field_sel = None;
        self.field_reveal = None;
        self.fields_shown = None;
        self.search = Search::default();
        self.focus_search = false;
        self.title = Some(doc.title.clone());
        self.doc = Some(doc);
        self.show_first_fault();
    }

    /// Opens `path` (from the file chooser or a drop); an error shows in the top bar and keeps the
    /// run that was open.
    fn open_path(&mut self, path: &Path) {
        match scope_file::open(path) {
            Ok(run) => self.show(Doc::new(path, run)),
            Err(e) => self.error = Some(e),
        }
    }

    /// "Open…": asks for the file chooser; nothing while one is open.
    fn open_dialog(&mut self) {
        self.chooser.ask(What::Capture);
    }

    /// Does what the file chooser answered, then shows the one this pass asked for. A chosen
    /// capture opens whatever was opened while the chooser was up: the choice came last. The
    /// capture dialog drops a table it no longer waits for.
    fn apply_chooser(&mut self, ctx: &egui::Context, frame: &eframe::Frame) {
        if let Some((what, file)) = self.chooser.answer() {
            match (what, file) {
                (What::Capture, Some(path)) => self.open_path(&path),
                (What::Capture | What::TableOfCapture, None) => {}
                (What::Table, file) => self.capture.table_chosen(file.as_deref()),
                (What::TableOfCapture, Some(path)) => self.table_chosen(&path),
            }
            // this pass is drawn without it
            ctx.request_repaint();
        }
        self.chooser.show_asked(ctx, frame);
    }

    /// M1, M2 and M2 − M1, the active marker in bold while a marker is set; the magnifier
    /// button at the right.
    fn marker_bar(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_centered(|ui| {
            ui.spacing_mut().item_spacing.x = 24.0;
            let mono = |t: String, c: Color32| RichText::new(t).monospace().color(c);
            for (which, name, colour) in [
                (Which::M1, "▌M1 ", pal::MARKER_M1),
                (Which::M2, "▌M2 ", pal::MARKER_M2),
            ] {
                let bold = |t: RichText| {
                    if !self.markers.is_empty() && self.markers.active == which {
                        t.strong()
                    } else {
                        t
                    }
                };
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    ui.label(bold(mono(name.to_owned(), colour)));
                    let t = self.markers.get(which).0;
                    ui.label(bold(mono(markers::fmt_marker(t), pal::TEXT)));
                });
            }
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                ui.label(mono("M2 − M1 = ".to_owned(), pal::TEXT));
                ui.label(mono(markers::fmt_markers_diff(&self.markers), pal::MARKER_DIFF).strong());
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                self.magnifier(ui);
            });
        });
    }

    /// The items of [`summary::summary`], a small key over each value, and × at the right, which
    /// hides the block; an item that does not fit into the rest of the line goes on to the next.
    fn summary_bar(&mut self, ui: &mut egui::Ui) {
        let Some(doc) = &self.doc else { return };
        let closed = ui.horizontal_top(|ui| {
            let room = ui.available_width() - panel::CLOSE_PX - ui.spacing().item_spacing.x;
            ui.vertical(|ui| {
                ui.set_width(room);
                summary_items(ui, &doc.summary);
            });
            panel::close_button(ui, "Close summary").clicked()
        });
        if closed.inner {
            self.summary_open = false;
        }
    }

    /// The whole run with the visible window; a click or drag moves the view there.
    fn minimap(&mut self, ui: &mut egui::Ui) {
        let Some(doc) = &self.doc else { return };
        let bounds = doc.index.bounds;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            let (label, _) =
                ui.allocate_exact_size(Vec2::new(tl::LABEL_COL_PX, MINIMAP_H), Sense::hover());
            ui.painter().text(
                Pos2::new(label.left(), label.top() + 4.0),
                Align2::LEFT_TOP,
                "Overview",
                FontId::proportional(11.0),
                pal::TEXT_DIM,
            );
            let w = (ui.available_width() - RIGHT_MARGIN).max(1.0);
            let (r, resp) =
                ui.allocate_exact_size(Vec2::new(w, MINIMAP_H), Sense::click_and_drag());
            let p = ui.painter();
            p.rect_filled(r, 4.0, pal::MINIMAP_BG);
            p.rect_stroke(
                r,
                4.0,
                Stroke::new(1.0, pal::MINIMAP_BORDER),
                egui::StrokeKind::Inside,
            );
            let (l, fw) = tl::minimap_window(bounds, self.view);
            let x0 = r.left() + l * r.width();
            let x1 = (x0 + fw * r.width())
                .max(x0 + MINIMAP_MIN_PX)
                .min(r.right());
            let win = Rect::from_x_y_ranges(x0.min(x1 - MINIMAP_MIN_PX)..=x1, r.y_range());
            p.rect_filled(win, 0.0, pal::MINIMAP_WINDOW);
            p.rect_stroke(
                win,
                0.0,
                Stroke::new(1.0, pal::MINIMAP_WINDOW_BORDER),
                egui::StrokeKind::Inside,
            );
            if (resp.clicked() || resp.dragged())
                && let Some(pos) = resp.interact_pointer_pos()
            {
                let frac = (pos.x - r.left()) / r.width();
                self.set_view(tl::minimap_seek(frac, bounds, self.view));
            }
        });
    }

    /// Opens a file dropped on the window; while one is dragged over it, says so.
    fn drop_files(&mut self, ctx: &egui::Context) {
        let (hovering, dropped) = ctx.input(|i| {
            (
                !i.raw.hovered_files.is_empty(),
                i.raw.dropped_files.first().map(|f| f.path().to_path_buf()),
            )
        });
        if let Some(path) = dropped {
            self.open_path(&path);
        }
        if hovering {
            let screen = ctx.content_rect();
            let p = ctx.layer_painter(egui::LayerId::new(
                egui::Order::Foreground,
                egui::Id::unique("drop-overlay"),
            ));
            p.rect_filled(screen, 0.0, pal::DROP_OVERLAY);
            p.text(
                screen.center(),
                Align2::CENTER_CENTER,
                "Drop a capture to open it",
                FontId::proportional(20.0),
                pal::TEXT,
            );
        }
    }

    fn empty(&mut self, ui: &mut egui::Ui) {
        ui.vertical_centered(|ui| {
            ui.add_space(ui.available_height() / 3.0);
            ui.label(RichText::new("No capture open").size(18.0).color(pal::TEXT));
            ui.add_space(8.0);
            let how = "Open a capture file, or drop one here.";
            ui.label(RichText::new(how).color(pal::TEXT_DIM));
            ui.add_space(12.0);
            if ui.button("Open…").clicked() {
                self.open_dialog();
            }
        });
    }
}

/// Which side of the details panel scrolls to the selected field.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FieldReveal {
    Tree,
    Dump,
}

impl eframe::App for App {
    /// Takes the global keys out of the input unless a text field had the keyboard.
    fn raw_input_hook(&mut self, _ctx: &egui::Context, raw_input: &mut egui::RawInput) {
        keys::drop_held_escape(raw_input, &mut self.esc_held);
        if self.doc.is_some() && !self.text_input_last_frame {
            keys::take_keys(raw_input, &mut self.pending_keys);
        }
    }

    /// Refuses to close the window while a command of a capture is at work. Runs also while the window is
    /// not painted.
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        let at_work = self.capture.renew(ctx);
        #[cfg(target_os = "macos")]
        if !at_work {
            self.quit_item = None;
        } else if self.quit_item.is_none() {
            self.quit_item = QuitItem::closes_window();
        }
        let (closes, minimized) = ctx.input(|i| {
            let window = i.viewport();
            (window.close_requested(), window.minimized == Some(true))
        });
        if closes && at_work {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            if minimized {
                ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
            }
            self.capture.refuse_close();
        }
    }

    /// Ends the commands of a capture and the analyzer: at Cmd-Q on macOS the program ends without
    /// dropping the app.
    fn on_exit(&mut self) {
        self.capture.commands.quit();
        self.doc = None;
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.now = ctx.input(|i| i.time);
        self.apply_search_keys();
        if let Some(t) = self.title.take() {
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(t));
        }
        self.drop_files(&ctx);
        self.analyze(&ctx);
        let bar = |fill| {
            egui::Frame::new()
                .fill(fill)
                .inner_margin(Margin::symmetric(16, 0))
                .stroke(Stroke::new(1.0, pal::BORDER))
        };
        egui::Panel::top("bar")
            .exact_size(52.0)
            .frame(bar(pal::BAR))
            .show(ui, |ui| self.top_bar(ui));
        if self.doc.is_some() {
            if self.summary_open {
                egui::Panel::top("summary")
                    .frame(bar(pal::BG).inner_margin(Margin::symmetric(16, 12)))
                    .show(ui, |ui| self.summary_bar(ui));
            }
            self.judge_row(ui, bar(pal::BG).inner_margin(Margin::symmetric(16, 8)));
            egui::Panel::top("markers")
                .exact_size(36.0)
                .frame(bar(pal::BG))
                .show(ui, |ui| self.marker_bar(ui));
            if self.search.open {
                egui::Panel::top("search")
                    .frame(bar(pal::BG).inner_margin(Margin::symmetric(16, 8)))
                    .show(ui, |ui| self.search_bar(ui));
            }
            if self.details_open {
                let most = panel::most_height(ui.available_height());
                egui::Panel::bottom("details")
                    .resizable(true)
                    .default_size(panel::FIRST_H)
                    .min_size(panel::LEAST_H)
                    // last: the two before it raise the greatest height to theirs
                    .max_size(most)
                    .frame(
                        egui::Frame::new()
                            .fill(pal::PANEL)
                            .inner_margin(Margin::symmetric(16, panel::PAD_Y))
                            .stroke(Stroke::new(panel::OUTLINE, pal::BORDER_STRONG)),
                    )
                    .show(ui, |ui| self.details_panel(ui));
            }
        }
        self.reasons_beside(ui);
        let on_legend = egui::Panel::bottom("legend")
            .exact_size(legend::PANEL_H)
            .frame(
                egui::Frame::new()
                    .fill(pal::BG)
                    .inner_margin(Margin::symmetric(10, legend::LINE_PAD)),
            )
            .show(ui, |ui| self.legend_line(ui))
            .inner;
        if self.doc.is_some() {
            egui::Panel::bottom("minimap")
                .exact_size(MINIMAP_PANEL_H)
                .frame(egui::Frame::new().fill(pal::BG).inner_margin(Margin {
                    left: 10,
                    right: 10,
                    top: MINIMAP_TOP,
                    bottom: 0,
                }))
                .show(ui, |ui| self.minimap(ui));
        }
        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(pal::BG)
                    .inner_margin(Margin::symmetric(10, 0)),
            )
            .show(ui, |ui| {
                if self.doc.is_some() {
                    self.timeline(ui);
                } else {
                    self.empty(ui);
                }
            });
        if let Some(line) = on_legend {
            self.legend_list(&ui.painter().with_clip_rect(ctx.content_rect()), line);
        }
        if let Some(path) = self.capture.ui(&ctx, &mut self.chooser) {
            self.open_path(&path);
        }
        self.apply_chooser(&ctx, frame);
        self.apply_marker_keys(&ctx);
        self.text_input_last_frame = ctx.text_edit_focused();
    }
}

/// A chip with `text` in the colours (ground, text), without a ground plain text.
fn chip(text: &str, colours: (Option<Color32>, Color32)) -> egui::Button<'static> {
    let (ground, colour) = colours;
    let ground = ground.unwrap_or(Color32::TRANSPARENT);
    egui::Button::new(RichText::new(text).color(colour))
        .fill(ground)
        // edged in its ground: without a stroke the button takes the style's border
        .stroke(Stroke::new(1.0, ground))
        .corner_radius(12)
}

/// `items` beside each other, each whole, in as many lines as they need.
fn summary_items(ui: &mut egui::Ui, items: &[Item]) {
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = Vec2::new(28.0, 8.0);
        for it in items {
            let full = ui.max_rect().width();
            let key = RichText::new(&it.key).size(11.0).color(pal::TEXT_DIM);
            let key = galley(ui, key, full);
            let value = RichText::new(&it.value).monospace().color(pal::TEXT);
            let value = galley(ui, value, full);
            // a nested layout takes the rest of the line unless it is given its size
            let size = Vec2::new(
                key.size().x.max(value.size().x),
                key.size().y + KEY_GAP + value.size().y,
            );
            ui.allocate_ui_with_layout(size, Layout::top_down(Align::Min), |ui| {
                ui.spacing_mut().item_spacing.y = KEY_GAP;
                ui.label(key);
                ui.label(value);
            });
        }
    });
}

/// Corner radius of a filled fault label, px.
const LABEL_RADIUS: u8 = 3;
/// Room of a filled fault label's ground around its text, px: within the item spacing, so the
/// label takes no more room than plain text and the rows keep their height.
const LABEL_PAD: Vec2 = Vec2::new(4.0, 2.0);

/// What `add` adds, on a filled label of `ground`, rounded, a little larger than it; returns the
/// response of what `add` adds.
fn filled(
    ui: &mut egui::Ui,
    ground: Color32,
    add: impl FnOnce(&mut egui::Ui) -> egui::Response,
) -> egui::Response {
    let under = ui.painter().add(egui::Shape::Noop);
    let shown = add(ui);
    let label = shown.rect.expand2(LABEL_PAD);
    ui.painter().set(
        under,
        egui::epaint::RectShape::filled(label, LABEL_RADIUS, ground),
    );
    shown
}

/// `text` laid out in lines of at most `width` px.
fn galley(ui: &egui::Ui, text: RichText, width: f32) -> Arc<egui::Galley> {
    egui::WidgetText::from(text).into_galley(
        ui,
        Some(egui::TextWrapMode::Wrap),
        width,
        egui::TextStyle::Body,
    )
}

/// Dark style with the palette's colours for text, panels and buttons.
fn style(ctx: &egui::Context) {
    ctx.set_theme(egui::Theme::Dark);
    ctx.style_mut_of(egui::Theme::Dark, |s| {
        let v = &mut s.visuals;
        v.panel_fill = pal::BG;
        v.window_fill = pal::BAR;
        v.override_text_color = Some(pal::TEXT);
        for (w, fill) in [
            (&mut v.widgets.inactive, pal::BUTTON),
            (&mut v.widgets.hovered, pal::BUTTON_HOVER),
            (&mut v.widgets.active, pal::BUTTON_HOVER),
        ] {
            w.bg_fill = fill;
            w.weak_bg_fill = fill;
            w.bg_stroke = Stroke::new(1.0, pal::BORDER_STRONG);
            w.corner_radius = CornerRadius::same(6);
        }
        s.spacing.button_padding = Vec2::new(12.0, 6.0);
    });
}

#[cfg(test)]
mod tests;
