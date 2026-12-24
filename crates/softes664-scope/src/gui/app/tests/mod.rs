// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! Headless tests of the viewer window; [`Window`] drives whole passes of it with pointer and
//! key events.

use egui::{Event, Key, Modifiers, PointerButton};
use scope_core::model::FrameKind;

use super::*;

mod axis;
mod bars;
mod chooser;
mod controls;
mod details;
mod ends;
mod find;
mod legend;
mod loss;
mod render;

/// Size of the headless screen, px.
const SCREEN: Vec2 = Vec2::new(1440.0, 900.0);
/// Time between two passes, s.
const DT: f64 = 1.0 / 60.0;

/// The bench capture: its path and the run.
fn sabre() -> (PathBuf, Run) {
    let path =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/data/sabre_tx100.scope.pcapng");
    let run = scope_file::open(&path).expect("sabre capture");
    (path, run)
}

/// The viewer on the bench capture, driven headless: each pass goes through eframe's
/// `raw_input_hook` and `ui` as eframe runs them; the widgets of the last pass are found by
/// their accessibility label.
struct Window {
    ctx: egui::Context,
    app: App,
    frame: eframe::Frame,
    time: f64,
    tree: Option<egui::accesskit::TreeUpdate>,
    /// What the last pass painted.
    shapes: Vec<egui::epaint::ClippedShape>,
    /// Size of the screen, px: [`SCREEN`] unless a test changes it.
    screen: Vec2,
    /// Files dropped on the window in the next pass.
    dropped: Vec<egui::DroppedFileHandle>,
}

impl Window {
    /// The viewer started on what `start` gives for the bench capture, after one pass.
    fn open(start: impl FnOnce(&Run) -> Start) -> Self {
        let (path, run) = sabre();
        let start = start(&run);
        Self::started(Some((path, run)), &start)
    }

    /// The viewer started with the run `opened`, if any, after one pass.
    fn started(opened: Option<(PathBuf, Run)>, start: &Start) -> Self {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let cc = eframe::CreationContext::_new_kittest(ctx.clone());
        let app = App::new(&cc, opened, start);
        let mut w = Self {
            ctx,
            app,
            frame: eframe::Frame::_new_kittest(),
            time: 0.0,
            tree: None,
            shapes: Vec::new(),
            screen: SCREEN,
            dropped: Vec::new(),
        };
        w.pass(vec![]);
        w
    }

    fn run(&self) -> &Run {
        &self.app.doc.as_ref().expect("a run").run
    }

    /// One pass with `events`, the global keys taken first as eframe does.
    fn pass(&mut self, events: Vec<Event>) {
        self.pass_with(events, true);
    }

    /// One pass with `events`; `hook` false skips `raw_input_hook` (egui alone sees the keys).
    fn pass_with(&mut self, events: Vec<Event>, hook: bool) {
        self.time += DT;
        let mut raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, self.screen)),
            time: Some(self.time),
            events,
            dropped_files: std::mem::take(&mut self.dropped),
            ..Default::default()
        };
        if hook {
            eframe::App::raw_input_hook(&mut self.app, &self.ctx, &mut raw);
        }
        let (app, frame) = (&mut self.app, &mut self.frame);
        let mut out = self.ctx.run_ui(raw, |ui| eframe::App::ui(app, ui, frame));
        out.textures_delta.clear();
        self.tree = out.platform_output.accesskit_update;
        self.shapes = out.shapes;
    }

    /// A press of `key` with `modifiers`, and its release.
    fn key(&mut self, key: Key, modifiers: Modifiers) {
        self.pass(vec![key_event(key, modifiers), released(key)]);
    }

    /// The pointer moved to `p`.
    fn hover(&mut self, p: Pos2) {
        self.pass(vec![Event::PointerMoved(p)]);
    }

    /// A press of `key` with the pointer at `p`.
    fn key_at(&mut self, key: Key, p: Pos2) {
        self.hover(p);
        self.pass(vec![
            Event::PointerMoved(p),
            key_event(key, Modifiers::NONE),
        ]);
    }

    /// A primary click at `p`: press in one pass, release in the next.
    fn click(&mut self, p: Pos2) {
        self.pass(vec![Event::PointerMoved(p), button(p, true)]);
        self.pass(vec![button(p, false)]);
    }

    /// A primary drag from `from` to `to`, in steps.
    fn drag(&mut self, from: Pos2, to: Pos2) {
        self.hover(from);
        self.pass(vec![button(from, true)]);
        for k in 1..=4u8 {
            let p = from + (to - from) * (f32::from(k) / 4.0);
            self.pass(vec![Event::PointerMoved(p)]);
        }
        self.pass(vec![button(to, false)]);
    }

    /// The rectangle of the plain text `text` in the last pass.
    fn text(&self, text: &str) -> Rect {
        self.bounds(|n| n.value() == Some(text))
            .unwrap_or_else(|| panic!("no text {text:?}"))
    }

    /// The rectangle of the widget labelled `label` in the last pass.
    fn widget(&self, label: &str) -> Rect {
        self.bounds(|n| n.label() == Some(label))
            .unwrap_or_else(|| panic!("no widget {label:?}"))
    }

    /// The rectangle of the first widget `is` takes in the last pass.
    fn bounds(&self, is: impl Fn(&egui::accesskit::Node) -> bool) -> Option<Rect> {
        let tree = self.tree.as_ref().expect("an accessibility tree");
        let b = tree.nodes.iter().find(|(_, n)| is(n))?.1.bounds()?;
        Some(Rect::from_min_max(
            Pos2::new(b.x0 as f32, b.y0 as f32),
            Pos2::new(b.x1 as f32, b.y1 as f32),
        ))
    }

    /// Every shape the last pass painted, nested lists flattened.
    fn painted(&self) -> Vec<&egui::Shape> {
        fn flat<'a>(s: &'a egui::Shape, out: &mut Vec<&'a egui::Shape>) {
            match s {
                egui::Shape::Vec(v) => v.iter().for_each(|s| flat(s, out)),
                s => out.push(s),
            }
        }
        let mut out = Vec::new();
        for c in &self.shapes {
            flat(&c.shape, &mut out);
        }
        out
    }

    /// Fill of the smallest filled rectangle painted under the middle of `r` and not much taller
    /// than it in the last pass: the ground of a label at `r`, `None` on the bare panel.
    fn ground_of(&self, r: Rect) -> Option<Color32> {
        self.painted()
            .into_iter()
            .filter_map(|s| match s {
                egui::Shape::Rect(x)
                    if x.fill.a() > 0
                        && x.rect.contains(r.center())
                        && x.rect.height() < r.height() + 12.0 =>
                {
                    Some(x)
                }
                _ => None,
            })
            .min_by(|a, b| a.rect.area().total_cmp(&b.rect.area()))
            .map(|x| x.fill)
    }

    /// Colour of the first text painted in the last pass that starts with `prefix`.
    fn text_colour(&self, prefix: &str) -> Option<Color32> {
        self.painted().into_iter().find_map(|s| match s {
            egui::Shape::Text(t) if t.galley.text().starts_with(prefix) => {
                let own = t.galley.job.sections.first().map(|s| s.format.color);
                let own = own.filter(|c| *c != Color32::PLACEHOLDER);
                Some(t.override_text_color.or(own).unwrap_or(t.fallback_color))
            }
            _ => None,
        })
    }

    /// The value of the widget that has the keyboard (a text field's text).
    fn focused_value(&self) -> Option<String> {
        let tree = self.tree.as_ref()?;
        tree.nodes
            .iter()
            .find(|(id, _)| *id == tree.focus)
            .and_then(|(_, n)| n.value().map(str::to_owned))
    }

    fn geom(&self) -> draw::TimelineGeom {
        self.app.tl_geom.expect("the timeline drawn")
    }

    /// The x of time `t_ns` on the timeline drawn last, px.
    fn x_of(&self, t_ns: i64) -> f32 {
        let g = self.geom();
        g.tl_left + self.app.view.x_of(t_ns, g.width)
    }

    /// The y of the middle of the frame boxes of `row`, px.
    fn row_y(&self, row: RowKind) -> f32 {
        let rows = self.app.row_layout();
        let r = rows.iter().find(|r| r.kind == row).expect("row laid out");
        let top = match row {
            RowKind::Channel(_) => tl::CHANNEL_BOX_TOP,
            RowKind::Vl(..) => tl::VL_BOX_TOP,
        };
        self.geom().rows_rect.top() - self.app.scroll_y + r.top + top + tl::BOX_H / 2.0
    }

    /// The point over frame `f` of channel 0 in its VL row, `frac` of its wire time from its
    /// start.
    fn over_frame(&self, f: u32, frac: f64) -> Pos2 {
        let fr = &self.run().channels[0].frames[f as usize];
        let t = fr.t_ns + (fr.wire_ns.expect("wire time") as f64 * frac) as i64;
        let row = markers::vl_row_of(&self.app.doc.as_ref().unwrap().index, 0, f).unwrap();
        Pos2::new(self.x_of(t), self.row_y(row))
    }

    /// Shows times `t0..t1` across the middle third of the timeline, at once.
    fn show_span(&mut self, t0: i64, t1: i64) {
        let span = (t1 - t0).max(1);
        self.app.set_view(ViewWindow {
            v0_ns: t0 - span,
            span_ns: 3 * span,
        });
        self.pass(vec![]);
    }

    /// Shows frame `f` of channel 0 across the middle third of the timeline.
    fn zoom_on_frame(&mut self, f: u32) {
        let fr = &self.run().channels[0].frames[f as usize];
        let (t0, t1) = (fr.t_ns, fr.t_ns + fr.wire_ns.expect("wire time"));
        self.show_span(t0, t1);
    }

    /// The frame edges (start, FCS end, IFG end) of frame `f` of channel 0.
    fn edges(&self, f: u32) -> [i64; 3] {
        let fr = &self.run().channels[0].frames[f as usize];
        markers::frame_edges(fr.t_ns, fr.wire_ns, fr.captured)
    }
}

fn key_event(key: Key, modifiers: Modifiers) -> Event {
    Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers,
    }
}

fn released(key: Key) -> Event {
    Event::Key {
        key,
        physical_key: None,
        pressed: false,
        repeat: false,
        modifiers: Modifiers::NONE,
    }
}

fn button(pos: Pos2, pressed: bool) -> Event {
    Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    }
}

/// The frames of channel 0 of VL `vl` with a known wire time, in time order.
fn vl_frames(run: &Run, vl: u16) -> Vec<u32> {
    run.channels[0]
        .frames
        .iter()
        .enumerate()
        .filter(|(_, f)| matches!(f.kind, FrameKind::Data) && f.vl == vl && f.wire_ns.is_some())
        .map(|(i, _)| u32::try_from(i).unwrap())
        .collect()
}

/// The place `(group, field)` of the field `name` of frame `f` of channel `c` of `run`, as the
/// field tree lists it; panics when the frame has no such field.
fn field_named(run: &Run, (c, f): (usize, u32), name: &str) -> (usize, usize) {
    let groups = crate::gui::details::frame_layout(run, c, f);
    groups
        .iter()
        .enumerate()
        .find_map(|(g, grp)| {
            let k = grp.fields.iter().position(|fld| fld.name == name)?;
            Some((g, k))
        })
        .unwrap_or_else(|| panic!("no field {name:?} in the frame"))
}

/// Draws the details panel headless for every kind of frame of the bench capture and with a
/// field selected: egui panics on a bad layout (a tree indented in a horizontal layout).
#[test]
fn reveal_is_consumed_by_the_side_that_scrolls() {
    let path =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/data/sabre_tx100.scope.pcapng");
    let run = scope_file::open(&path).expect("sabre capture");
    let f = u32::try_from(
        run.channels[0]
            .frames
            .iter()
            .position(|f| f.udp.is_some())
            .expect("first fragment"),
    )
    .unwrap();
    let mut app = App::blank();
    app.show(Doc::new(&path, run));
    let ctx = egui::Context::default();
    for side in [FieldReveal::Tree, FieldReveal::Dump] {
        app.selected = Some((0, f));
        app.details_open = true;
        // the last field (SN) sits at the end of the dump, below the first view
        app.field_sel = Some((3, 0));
        app.field_reveal = Some(side);
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            egui::CentralPanel::default().show(ui, |ui| app.details_panel(ui));
        });
        out.textures_delta.clear();
        assert_eq!(app.field_reveal, None, "{side:?} request left pending");
        assert_eq!(app.field_sel, Some((3, 0)));
    }
}

/// The summary of two networks is wider than the window: its items go on to the next line whole,
/// none squeezed into what is left of a line.
#[test]
fn summary_items_of_two_networks_wrap_whole() {
    let mut w = Window::open(|_| Start::default());
    let (path, mut run) = sabre();
    let mut b = run.channels[0].clone();
    b.net = scope_core::model::Net::B;
    run.channels.push(b);
    run.copy_skew = scope_core::model::CopySkew::Measured {
        channels: [0, 1],
        error_ns: 400,
        pairs: 2240,
        max_ns: Some(803_500),
    };
    w.app.show(Doc::new(&path, run));
    w.app.summary_open = true;
    let mut items = w.app.doc.as_ref().expect("a run").summary.clone();
    assert!(items.iter().any(|i| i.key == "A/B skew"));
    // the note may be longer than a line
    items.retain(|i| i.key != "Note");
    for width in [1440.0, 1100.0] {
        w.screen.x = width;
        w.pass(vec![]);
        w.pass(vec![]);
        for text in items.iter().flat_map(|i| [&i.key, &i.value]) {
            let r = w.text(text);
            assert!(r.height() < 20.0, "{text:?} is on one line at {width}: {r}");
            assert!(r.right() <= width, "{text:?} ends in the window: {r}");
        }
        // the items of a line share its top
        let mut tops: Vec<f32> = items.iter().map(|i| w.text(&i.key).top()).collect();
        tops.dedup();
        let lines = if width > 1200.0 { 2 } else { 3 };
        assert!(tops.len() <= lines, "keys at {tops:?}");
    }
}

/// The longest texts of the A/B skew go on to the next line in the column of the details panel.
#[test]
fn long_skew_texts_stay_in_the_details_column() {
    let mut w = Window::open(|_| Start::default());
    let (path, mut run) = sabre();
    let f = vl_frames(&run, 17)[0];
    let mut b = run.channels[0].clone();
    b.net = scope_core::model::Net::B;
    b.frames[f as usize].twin = Some(f);
    run.channels[0].frames[f as usize].twin = Some(f);
    run.channels[0].twins = Some(1);
    run.channels.push(b);
    run.copy_skew = scope_core::model::CopySkew::Measured {
        channels: [0, 1],
        error_ns: 400,
        pairs: 1,
        max_ns: None,
    };
    for skew in [None, Some(-99_803_500)] {
        run.channels[0].frames[f as usize].copy_skew_ns = skew;
        let fields = crate::gui::details::fields(&run, 0, f);
        assert!(
            skew.is_some()
                || fields
                    .iter()
                    .any(|d| d.value.contains("IPv4 identification"))
        );
        let text = &fields.iter().find(|d| d.key == "A/B skew").unwrap().value;
        w.app.show(Doc::new(&path, run.clone()));
        w.app.selected = Some((0, f));
        w.app.details_open = true;
        w.pass(vec![]);
        w.pass(vec![]);
        // the first row's key starts the column
        let (column, value) = (w.text(fields[0].key).left(), w.text(text));
        assert!(
            value.right() <= column + 400.0,
            "{text:?} is cut off: {value}"
        );
        assert!(value.height() < 45.0, "{text:?} in two lines: {value}");
    }
}

/// The hint under the search field for a term that does not parse is the filled red label.
#[test]
fn the_search_hint_of_a_bad_term_is_a_filled_red_label() {
    let mut w = Window::open(|_| Start::default());
    let (_, run) = sabre();
    w.app.search.open = true;
    w.app.search.set_text(&run, "vl x");
    assert!(w.app.search.bad_term());
    w.pass(vec![]);
    w.pass(vec![]);
    let hint = w.app.search.counter();
    assert_eq!(w.ground_of(w.text(&hint)), Some(pal::RED_DARK), "{hint:?}");
    assert_eq!(w.text_colour(&hint), Some(pal::RED_TEXT), "{hint:?}");
}

#[test]
fn details_panel_draws_in_a_narrow_and_a_wide_window() {
    let path =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/data/sabre_tx100.scope.pcapng");
    let run = scope_file::open(&path).expect("sabre capture");
    let mut app = App::blank();
    app.show(Doc::new(&path, run));
    let ctx = egui::Context::default();
    for width in [700.0, 1100.0, 2400.0] {
        app.selected = Some((0, 100));
        app.details_open = true;
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(width, 300.0))),
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| {
            egui::CentralPanel::default().show(ui, |ui| app.details_panel(ui));
        });
        out.textures_delta.clear();
    }
}

#[test]
fn details_panel_draws_every_frame_kind() {
    let path =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/data/sabre_tx100.scope.pcapng");
    let run = scope_file::open(&path).expect("sabre capture");
    let ch = &run.channels[0];
    let pick = |want: fn(&scope_core::model::Frame) -> bool| {
        u32::try_from(ch.frames.iter().position(want).expect("frame of that kind")).unwrap()
    };
    let frames = [
        pick(|f| matches!(f.kind, scope_core::model::FrameKind::Data) && f.udp.is_some()),
        pick(|f| matches!(f.kind, scope_core::model::FrameKind::Data) && f.udp.is_none()),
        pick(|f| matches!(f.kind, scope_core::model::FrameKind::Other(_))),
    ];
    let mut app = App::blank();
    app.show(Doc::new(&path, run));
    let ctx = egui::Context::default();
    for f in frames {
        for sel in [None, Some((0, 0)), Some((1, 2))] {
            app.selected = Some((0, f));
            app.details_open = true;
            app.field_sel = sel;
            let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
                egui::CentralPanel::default().show(ui, |ui| app.details_panel(ui));
            });
            out.textures_delta.clear();
        }
    }
}

/// `view --at`'s start: `App::new` with a pick, then whole frames drawn headless as eframe
/// draws them; the selection, the details and the window around the frame survive them.
#[test]
fn a_start_pick_selects_the_frame_in_a_window_around_it() {
    let path =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/data/sabre_tx100.scope.pcapng");
    let run = scope_file::open(&path).expect("sabre capture");
    let (c, f) = scope_core::pick::pick(&run, 50_000_000, Some(17), None).expect("a VL 17 frame");
    let t_ns = run.channels[c].frames[usize::try_from(f).unwrap()].t_ns;
    let ctx = egui::Context::default();
    let cc = eframe::CreationContext::_new_kittest(ctx.clone());
    let start = crate::gui::start::Start {
        target: Some(Target::Frame {
            channel: c,
            frame: f,
            t_ns,
        }),
        ..Default::default()
    };
    let mut app = App::new(&cc, Some((path, run)), &start);
    let mut frame = eframe::Frame::_new_kittest();
    let input = || egui::RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1440.0, 900.0))),
        ..Default::default()
    };
    for _ in 0..2 {
        let mut out = ctx.run_ui(input(), |ui| eframe::App::ui(&mut app, ui, &mut frame));
        out.textures_delta.clear();
        assert_eq!(app.selected, Some((c, f)));
        assert!(app.details_open);
        assert!(app.open[c]);
        assert!(
            app.view.v0_ns <= t_ns && t_ns < app.view.v0_ns + app.view.span_ns,
            "{t_ns} outside {:?}",
            app.view
        );
    }
}

/// ▲ steps back like ⇧Enter, ▼ forward like Enter, each with its key in the hover text.
#[test]
fn step_buttons_match_the_keys() {
    let [up, down] = search_bar::STEP_BUTTONS;
    assert_eq!(
        (up.icon, up.back, up.hover),
        ("▲", true, "Previous match (⇧Enter)")
    );
    assert_eq!(
        (down.icon, down.back, down.hover),
        ("▼", false, "Next match (Enter)")
    );
}
