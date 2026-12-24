// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The Edit menu of macOS, in the menu bar while a file chooser is open: [`with_edit_menu`].
//!
//! Cmd+X, Cmd+C, Cmd+V and Cmd+A reach a text field of the system through the menu bar, and the
//! menu bar of winit has no items for them. The menu does not stay: an item takes its key also when
//! it is disabled, and the fields of the viewer, which are not the system's, would get none.

use std::future::Future;

use dispatch2::MainThreadBound;
use objc2::rc::Retained;
use objc2::{MainThreadMarker, MainThreadOnly, sel};
use objc2_app_kit::{NSApplication, NSMenu, NSMenuItem};
use objc2_foundation::ns_string;

/// Puts the Edit menu into the menu bar, then shows a chooser with `show`. The menu is gone before
/// the returned future gives its answer, and when the future is dropped. To be called on the main
/// thread, elsewhere there is no menu; the future may go to another thread while the main thread
/// runs its run loop.
pub fn with_edit_menu<F: Future + Send>(
    show: impl FnOnce() -> F,
) -> impl Future<Output = F::Output> + Send {
    let menu = MainThreadMarker::new().map(|mtm| MainThreadBound::new(EditMenu::insert(mtm), mtm));
    let chooser = show();
    async move {
        let answer = chooser.await;
        drop(menu);
        answer
    }
}

/// The Edit menu in the menu bar, taken out when dropped.
struct EditMenu {
    bar: Retained<NSMenu>,
    item: Retained<NSMenuItem>,
}

impl EditMenu {
    /// Adds the menu after the others; `None` without a menu bar.
    fn insert(mtm: MainThreadMarker) -> Option<Self> {
        let bar = NSApplication::sharedApplication(mtm).mainMenu()?;
        let item = NSMenuItem::new(mtm);
        item.setSubmenu(Some(&edit_menu(mtm)));
        bar.addItem(&item);
        Some(Self { bar, item })
    }
}

impl Drop for EditMenu {
    fn drop(&mut self) {
        // negative when it is no longer there, which AppKit would not forgive
        let index = self.bar.indexOfItem(&self.item);
        if index >= 0 {
            self.bar.removeItemAtIndex(index);
        }
    }
}

/// The four items, without a target: each acts on what has the keyboard.
#[expect(unsafe_code, reason = "AppKit takes the action of an item unchecked")]
fn edit_menu(mtm: MainThreadMarker) -> Retained<NSMenu> {
    let menu = NSMenu::initWithTitle(NSMenu::alloc(mtm), ns_string!("Edit"));
    for (title, action, key) in [
        (ns_string!("Cut"), sel!(cut:), ns_string!("x")),
        (ns_string!("Copy"), sel!(copy:), ns_string!("c")),
        (ns_string!("Paste"), sel!(paste:), ns_string!("v")),
        (ns_string!("Select All"), sel!(selectAll:), ns_string!("a")),
    ] {
        // SAFETY: the actions are the standard ones of NSResponder and NSText, which take the
        // sender alone, as the action of a menu item must.
        unsafe { menu.addItemWithTitle_action_keyEquivalent(title, Some(action), key) };
    }
    menu
}
