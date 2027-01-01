// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The viewer drawn to a PNG with the GPU and no window: `tools/render-view.sh` runs
//! [`render_view_png`], which takes the `view` arguments from the environment, and
//! `tools/render-dialog.sh` runs [`render_dialog_png`] for a state of the capture dialog and
//! `tools/render-result.sh` [`render_result_png`] for one with results of the analyzer.

use std::ffi::OsString;
use std::sync::Arc;

use clap::Parser;
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;

use super::*;
use crate::gui::app::legend::line_id;
use crate::gui::capture::tests::states;
use crate::gui::judge::states as judged;
use crate::gui::start;
use crate::{Cli, Command};

/// Separator of the `view` arguments in `SCOPE_RENDER_ARGS` (ASCII unit separator).
const ARG_SEP: char = '\u{1f}';
/// Passes drawn before the picture, enough for the start's reveal to finish.
const PASSES: usize = 60;

/// Draws `view ARGS` to `SCOPE_RENDER_OUT` (PNG). `SCOPE_RENDER_ARGS` holds the `view` arguments
/// (the file first), split by U+001F; `SCOPE_RENDER_SCALE` the pixels per point (default 1);
/// `SCOPE_RENDER_FIELD`, if set, the name of a field of the frame `--at` or `--find` selected to
/// select in the details, as the field tree (titled Fields) names it, e.g. `Destination port`;
/// it panics without a selected frame or with a name that is no field of it;
/// `SCOPE_RENDER_SUMMARY`, if set to 1, shows the summary block, as its button does;
/// `SCOPE_RENDER_DETAILS`, if set to 1, drags the upper edge of the details panel to the top of the
/// window; it panics without a selected frame;
/// `SCOPE_RENDER_LEGEND`, if set to 1, shows the list of the legend, with a pointer on its line;
/// `SCOPE_RENDER_SPAN`, if set, the part of the run to show, `FROM-TO` in whole ms;
/// `SCOPE_RENDER_POINTER`, if set, where the pointer rests, `X,Y` in points from the top left corner;
/// `SCOPE_RENDER_SIZE` the window, as for [`render_dialog_png`].
#[test]
#[ignore = "draws with the GPU; run by tools/render-view.sh"]
fn render_view_png() {
    let args = std::env::var("SCOPE_RENDER_ARGS").expect("SCOPE_RENDER_ARGS holds the view args");
    let argv = ["softes664-scope", "view"]
        .into_iter()
        .map(str::to_owned)
        .chain(args.split(ARG_SEP).map(str::to_owned));
    let cli = Cli::try_parse_from(argv).unwrap_or_else(|e| panic!("view arguments: {e}"));
    let Some(Command::View {
        path: Some(path),
        flags,
    }) = cli.command
    else {
        panic!("SCOPE_RENDER_ARGS starts with the file to show");
    };
    let run = scope_file::open(&path).unwrap_or_else(|e| panic!("{e}"));
    let start = start::resolve(&run, &flags).unwrap_or_else(|e| panic!("{e}"));
    let mut h = harness(size(), |cc| App::new(cc, Some((path, run)), &start));
    h.state_mut().summary_open = std::env::var("SCOPE_RENDER_SUMMARY").is_ok_and(|v| v == "1");
    h.run_steps(PASSES);
    if let Ok(name) = std::env::var("SCOPE_RENDER_FIELD") {
        select_field(h.state_mut(), &name);
        h.run_steps(PASSES);
    }
    if std::env::var("SCOPE_RENDER_DETAILS").is_ok_and(|v| v == "1") {
        assert!(
            h.state().details_open,
            "the details of a frame (view --find or --at)"
        );
        drag_details_up(&mut h);
    }
    if std::env::var("SCOPE_RENDER_LEGEND").is_ok_and(|v| v == "1") {
        let line = h.ctx.read_response(line_id());
        let line = line.expect("the line of the legend").rect;
        h.event(Event::PointerMoved(line.center()));
        h.run_steps(PASSES);
    }
    if let Some([from, to]) = pair::<i64>("SCOPE_RENDER_SPAN", '-') {
        h.state_mut().set_view(ViewWindow {
            v0_ns: from * 1_000_000,
            span_ns: (to - from) * 1_000_000,
        });
        h.run_steps(PASSES);
    }
    if let Some([x, y]) = pair::<f32>("SCOPE_RENDER_POINTER", ',') {
        h.event(Event::PointerMoved(Pos2::new(x, y)));
        h.run_steps(PASSES);
    }
    save(&mut h);
}

/// The two numbers, `sep` between them, that the variable `name` holds, if it is set.
fn pair<T: std::str::FromStr>(name: &str, sep: char) -> Option<[T; 2]> {
    let text = std::env::var(name).ok()?;
    let numbers = text
        .split_once(sep)
        .and_then(|(a, b)| Some([a.parse().ok()?, b.parse().ok()?]));
    Some(numbers.unwrap_or_else(|| panic!("{name} is two numbers with {sep:?} between them")))
}

/// Draws the viewer, without a run unless the state opens one, and the capture dialog over it, in
/// the state `SCOPE_RENDER_STATE` (one of [`states::STATES`]), to `SCOPE_RENDER_OUT` (PNG);
/// `SCOPE_RENDER_SIZE` the window, `WIDTHxHEIGHT` in points (default 1440x900);
/// `SCOPE_RENDER_SCALE` the pixels per point (default 1).
#[test]
#[ignore = "draws with the GPU; run by tools/render-dialog.sh"]
fn render_dialog_png() {
    let state = std::env::var("SCOPE_RENDER_STATE").expect("SCOPE_RENDER_STATE names the state");
    let temp = tempfile::tempdir().expect("a folder");
    let mut h = harness(size(), |cc| {
        let mut app = App::new(cc, None, &start::Start::default());
        app.capture = states::dialog(&state, temp.path());
        app
    });
    h.run_steps(PASSES);
    if states::scrolled(&state) {
        // to the end of the form, the pointer in its margin
        let margin = size() / 2.0 - Vec2::new(290.0, 0.0);
        h.event(egui::Event::PointerMoved(margin.to_pos2()));
        h.event(egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: Vec2::new(0.0, -2000.0),
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Unknown,
            modifiers: egui::Modifiers::NONE,
        });
        h.run_steps(PASSES);
        h.event(egui::Event::PointerGone);
        h.run_steps(PASSES);
    }
    save(&mut h);
}

/// Draws the viewer on a capture with results of the analyzer, in the state `SCOPE_RENDER_STATE` (one
/// of [`judged::STATES`], or of the runs of the analyzer, [`super::analyzing::STATES`]), to `SCOPE_RENDER_OUT` (PNG). `SCOPE_RENDER_CLICK`, if set, holds labels of
/// widgets split by U+001F, clicked one after the other; one that begins a label is enough. The capture is
/// left in `SCOPE_RENDER_FOLDER`, if set, a folder that is there. The size and
/// the scale as for [`render_dialog_png`].
#[test]
#[ignore = "draws with the GPU; run by tools/render-result.sh"]
fn render_result_png() {
    let state = std::env::var("SCOPE_RENDER_STATE").expect("SCOPE_RENDER_STATE names the state");
    let temp = tempfile::tempdir().expect("a folder");
    let folder = std::env::var_os("SCOPE_RENDER_FOLDER").map(std::path::PathBuf::from);
    let folder = folder.as_deref().unwrap_or(temp.path());
    let of_runs = super::analyzing::in_state(&state, folder);
    let path = match &of_runs {
        Some((_, path)) => path.clone(),
        None => judged::write(&state, folder),
    };
    let run = scope_file::open(&path).unwrap_or_else(|e| panic!("{e}"));
    let start = start::Start::default();
    let mut h = harness(size(), |cc| App::new(cc, Some((path, run)), &start));
    h.run_steps(PASSES);
    if let Some((stand_in, _)) = &of_runs {
        crate::analyzer::tests::until("the runs that this state has", || {
            h.step();
            stand_in.path("there").exists()
        });
        std::thread::sleep(std::time::Duration::from_millis(200));
        h.run_steps(PASSES);
    }
    let clicks = std::env::var("SCOPE_RENDER_CLICK").unwrap_or_default();
    for label in clicks.split(ARG_SEP).filter(|l| !l.is_empty()) {
        let found = h.query_all_by(|n| n.label().is_some_and(|l| l.starts_with(label)));
        let at = found.map(|n| n.rect().center()).next();
        let at = at.unwrap_or_else(|| panic!("no widget {label:?}"));
        h.hover_at(at);
        h.drag_at(at);
        h.drop_at(at);
        h.run_steps(PASSES);
        h.event(egui::Event::PointerGone);
        h.run_steps(PASSES);
    }
    save(&mut h);
}

/// The window to draw, `SCOPE_RENDER_SIZE` as `WIDTHxHEIGHT` in points, [`SCREEN`] without it.
fn size() -> Vec2 {
    std::env::var("SCOPE_RENDER_SIZE").map_or(SCREEN, |s| {
        let (w, h) = s
            .split_once('x')
            .expect("SCOPE_RENDER_SIZE is WIDTHxHEIGHT");
        Vec2::new(w.parse().expect("a width"), h.parse().expect("a height"))
    })
}

/// The viewer that `app` makes in a window of `size`, at the scale `SCOPE_RENDER_SCALE`.
fn harness(
    size: Vec2,
    app: impl FnOnce(&eframe::CreationContext<'_>) -> App,
) -> Harness<'static, App> {
    let scale = std::env::var("SCOPE_RENDER_SCALE").map_or(1.0, |s| {
        s.parse::<f32>().expect("SCOPE_RENDER_SCALE is a number")
    });
    // a new viewer takes nothing from its context but sets its style, which the harness's own gets below
    let cc = eframe::CreationContext::_new_kittest(egui::Context::default());
    let mut frame = eframe::Frame::_new_kittest();
    Harness::builder()
        .with_size(size)
        .with_pixels_per_point(scale)
        .allow_missing_glyphs()
        .with_context_setup(|ctx| {
            // The window's own fallback for glyphs its fonts lack (eframe's `system_fonts`).
            ctx.add_font_provider(Arc::new(
                egui_system_font_provider::SystemFontProvider::new(),
            ));
            style(ctx);
        })
        .build_ui_state(
            move |ui, app| {
                // the whole window, without the margin that the harness puts around a drawing
                let whole = egui::UiBuilder::new().max_rect(ui.ctx().content_rect());
                let mut root = egui::Ui::new(ui.ctx().clone(), egui::Id::unique("window"), whole);
                eframe::App::ui(app, &mut root, &mut frame);
            },
            app(&cc),
        )
}

/// Draws `h` to `SCOPE_RENDER_OUT`.
fn save(h: &mut Harness<'_, App>) {
    let out: OsString = std::env::var_os("SCOPE_RENDER_OUT").expect("SCOPE_RENDER_OUT is the PNG");
    let img = h.render().unwrap_or_else(|e| panic!("render: {e}"));
    img.save(&out)
        .unwrap_or_else(|e| panic!("{}: {e}", Path::new(&out).display()));
}

/// Drags the upper edge of the details panel to the top of the window.
fn drag_details_up(h: &mut Harness<'_, App>) {
    let edge = h.get_by_label("Resize panel").rect().center();
    let top = Pos2::new(edge.x, 0.0);
    h.hover_at(edge);
    h.drag_at(edge);
    h.hover_at(top);
    h.drop_at(top);
    h.run_steps(PASSES);
}

/// Selects the field `name` of the selected frame in the details, as a click on its row does.
fn select_field(app: &mut App, name: &str) {
    let doc = app.doc.as_ref().expect("a run");
    let sel = app
        .selected
        .expect("a selected frame (view --find or --at)");
    app.field_sel = Some(field_named(&doc.run, sel, name));
}
