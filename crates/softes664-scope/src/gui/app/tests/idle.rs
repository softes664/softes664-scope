// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! A window that nobody touches draws nothing: a pass that asks for the next one empties a battery.

use std::time::Duration;

use scope_core::model::Net;

use super::judged::opened;
use super::*;
use crate::gui::judge::states;

/// Passes after which every move on the screen has ended.
const ENDED: usize = 240;

impl Window {
    /// Checks that the window comes to rest without input; `what` was done before.
    fn rests(&mut self, what: &str) {
        for _ in 0..ENDED {
            self.pass(vec![]);
            if self.wait > Duration::from_secs(3600) {
                return;
            }
        }
        let causes = self.ctx.repaint_causes();
        panic!("{what}: draws again after {:?}: {causes:?}", self.wait);
    }
}

/// Sizes of the window; in some of them the last line of the bytes ends a part of a pixel too low.
const SCREENS: [Vec2; 4] = [
    SCREEN,
    Vec2::new(961.0, 597.5),
    Vec2::new(1327.0, 822.5),
    Vec2::new(640.0, 360.0),
];

#[test]
fn an_untouched_window_rests() {
    for (screen, scale) in SCREENS.into_iter().zip([1.0, 1.0, 2.0, 2.0]) {
        let (mut w, _dir) = opened("fail");
        w.ctx.set_pixels_per_point(scale);
        w.screen = screen;
        w.rests(&format!("{screen}: opened"));
        for order in ["By count", "By time"] {
            w.press(order);
            w.rests(&format!("{screen} {order}"));
            // the faults of other kinds, and the last ones
            for n in 1..=17 {
                w.key(Key::N, Modifiers::NONE);
                if !(3..=12).contains(&n) {
                    w.rests(&format!("{screen} {order}: step {n}"));
                }
            }
            for _ in 1..17 {
                w.key(Key::N, Modifiers::SHIFT);
            }
            w.rests(&format!("{screen} {order}: back"));
        }
        // with the pointer on a line, on a button and in the timeline
        for x in [0.3, 0.7, 0.9] {
            for y in [0.22, 0.3, 0.45] {
                let at = Pos2::new(screen.x * x, screen.y * y);
                w.hover(at);
                w.rests(&format!("{screen}: the pointer at {at}"));
            }
        }
    }
}

/// The sequence number, the last byte of a frame, is wrong: its line is the last one of the bytes, and the
/// place where these can be scrolled to at most.
#[test]
fn a_wrong_last_byte_lets_the_window_rest() {
    let dir = tempfile::tempdir().unwrap();
    let values = "found=9 expected=8 before=1";
    let path = states::with_fault(dir.path(), "SEQ-001", values, &[(18, 9)]);
    let run = scope_file::open(&path).unwrap();
    let mut w = Window::started(Some((path, run)), &Start::default());
    let (c, i) = w.frame(Net::A, (18, 9));
    let len = crate::gui::details::frame_bytes(w.run(), c, i).len();
    let wrong = crate::gui::details::wrong_bytes(w.run(), &w.doc().results, c, i);
    assert!(wrong.contains(&(len - 1..len)), "{wrong:?}");
    for height in 0..40u8 {
        w.screen = Vec2::new(1200.0, 560.0 + 7.3 * f32::from(height));
        w.app.select_frame(c, i);
        w.app.fields_shown = None;
        w.rests(&format!("{}", w.screen));
    }
}
