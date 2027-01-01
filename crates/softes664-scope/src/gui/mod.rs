// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The viewer (`view [PATH]`): an eframe window with the run on a time axis.

use std::path::PathBuf;
use std::process::ExitCode;

mod app;
mod axis;
mod capture;
mod chooser;
mod details;
pub(crate) mod judge;
mod markers;
mod palette;
#[cfg(target_os = "macos")]
mod quit_item;
mod reasons;
mod search;
mod start;
mod summary;
mod timeline;

/// The product icon (`assets/icon/softes664-256.png`), shown as the window and Dock icon.
const ICON_PNG: &[u8] = include_bytes!("../../../../assets/icon/softes664-256.png");

/// Exit code of `view` when `SCOPE_NO_WINDOW` keeps the window shut (tests set it).
const EXIT_NO_WINDOW: u8 = 3;

/// Opens the window, with the run at `path` when given, on the start `args` give
/// ([`start::resolve`]). A file that cannot be opened is an error before any window shows (exit
/// 1, the text names the file); so is a start that cannot be resolved (exit 2, the reason). With
/// `SCOPE_NO_WINDOW` set, a start that would open the window exits 3 instead.
pub fn view(path: Option<PathBuf>, args: &crate::ViewFlags) -> ExitCode {
    let opened = match path {
        Some(p) => match scope_file::open(&p) {
            Ok(run) => Some((p, run)),
            Err(e) => {
                eprintln!("softes664-scope: {e}");
                return ExitCode::FAILURE;
            }
        },
        None => None,
    };
    let start = match &opened {
        Some((_, run)) => match start::resolve(run, args) {
            Ok(start) => start,
            Err(e) => {
                eprintln!("softes664-scope: {e}");
                return ExitCode::from(crate::EXIT_USAGE);
            }
        },
        None => start::Start::default(),
    };
    if std::env::var_os("SCOPE_NO_WINDOW").is_some() {
        eprintln!("softes664-scope: SCOPE_NO_WINDOW is set: the window is not opened");
        return ExitCode::from(EXIT_NO_WINDOW);
    }
    let title = app::window_title(opened.as_ref().map(|(p, _)| p.as_path()));
    let viewport = egui::ViewportBuilder::default()
        .with_inner_size([1440.0, 900.0])
        .with_min_inner_size([640.0, 360.0])
        .with_title(title)
        .with_icon(eframe::icon_data::from_png_bytes(ICON_PNG).expect("the embedded icon decodes"));
    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };
    match eframe::run_native(
        "softes664-scope",
        options,
        Box::new(|cc| {
            let app = app::App::new(cc, opened, &start);
            app.quit_on_signals()?;
            Ok(Box::new(app))
        }),
    ) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("softes664-scope: {e}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn icon_decodes_at_256_px() {
        let icon = eframe::icon_data::from_png_bytes(super::ICON_PNG).expect("the icon decodes");
        assert_eq!((icon.width, icon.height), (256, 256));
        assert_eq!(icon.rgba.len(), 256 * 256 * 4);
    }
}
