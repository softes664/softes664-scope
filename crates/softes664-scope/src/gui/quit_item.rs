// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The item Quit in the menu bar of macOS, Cmd+Q. It ends the program and nobody can refuse; a close of
//! the window can be refused.

use objc2::rc::Retained;
use objc2::runtime::Sel;
use objc2::{MainThreadMarker, sel};
use objc2_app_kit::{NSApplication, NSMenuItem};

/// As long as it lives, Quit closes the window that has the keyboard instead of ending the program.
pub struct QuitItem(Retained<NSMenuItem>);

impl QuitItem {
    /// To be called on the main thread; `None` elsewhere and without such an item.
    pub fn closes_window() -> Option<Self> {
        let app = NSApplication::sharedApplication(MainThreadMarker::new()?);
        let menu = app.mainMenu()?.itemAtIndex(0)?.submenu()?;
        let mut items = (0..menu.numberOfItems()).filter_map(|i| menu.itemAtIndex(i));
        let item = Self(items.find(|item| item.action() == Some(sel!(terminate:)))?);
        item.set(sel!(performClose:));
        Some(item)
    }

    #[expect(unsafe_code, reason = "AppKit takes the action of an item unchecked")]
    fn set(&self, action: Sel) {
        // SAFETY: both actions given take the sender alone, as the action of a menu item must.
        unsafe { self.0.setAction(Some(action)) };
    }
}

impl Drop for QuitItem {
    fn drop(&mut self) {
        self.set(sel!(terminate:));
    }
}
