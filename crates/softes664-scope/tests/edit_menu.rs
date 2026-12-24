// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The Edit menu that macOS has while a file chooser is open. It runs on the main thread, so
//! without the test harness, and shows nothing: no window, no Dock icon. No key is sent and no
//! item is chosen, so the clipboard stays as it is. On the other systems there is nothing to test.

#[cfg(all(target_os = "macos", feature = "gui"))]
#[path = "../src/gui/chooser/edit_menu.rs"]
mod edit_menu;

#[cfg(all(target_os = "macos", feature = "gui"))]
fn main() {
    macos::run();
}

#[cfg(not(all(target_os = "macos", feature = "gui")))]
fn main() {}

#[cfg(all(target_os = "macos", feature = "gui"))]
mod macos {
    use std::future::{Future, poll_fn};
    use std::pin::pin;
    use std::sync::Arc;
    use std::sync::mpsc::{self, TryRecvError};
    use std::task::{Context, Poll, Wake, Waker};
    use std::thread;
    use std::time::{Duration, Instant};

    use objc2::rc::Retained;
    use objc2::{MainThreadMarker, Message, sel};
    use objc2_app_kit::{
        NSApplication, NSApplicationActivationPolicy, NSEventModifierFlags, NSMenu, NSMenuItem,
    };
    use objc2_foundation::{NSDate, NSRunLoop, ns_string};

    use super::edit_menu::with_edit_menu;

    /// How long the main thread waits for a chooser to end.
    const DEADLINE: Duration = Duration::from_secs(10);

    pub fn run() {
        let mtm = MainThreadMarker::new().unwrap();
        let app = NSApplication::sharedApplication(mtm);
        app.setActivationPolicy(NSApplicationActivationPolicy::Prohibited);

        without_a_main_menu_the_chooser_still_opens(&app);
        let bar = main_menu(mtm);
        app.setMainMenu(Some(&bar));
        // twice: a second chooser finds the menu bar as the first one did
        for answer in [Some("/t.bin"), None] {
            the_menu_is_there_until_the_answer(&bar, answer);
        }
        a_chooser_nobody_waits_for_leaves_no_menu(&bar);
        a_menu_taken_out_by_others_is_no_error(&bar);
        assert_eq!(app.windows().count(), 0);
    }

    /// A menu bar as winit makes it: the application menu alone, with Cmd+Q.
    fn main_menu(mtm: MainThreadMarker) -> Retained<NSMenu> {
        let (bar, app_item, app_menu) = (NSMenu::new(mtm), NSMenuItem::new(mtm), NSMenu::new(mtm));
        let quit = NSMenuItem::new(mtm);
        quit.setTitle(ns_string!("Quit"));
        quit.setKeyEquivalent(ns_string!("q"));
        app_menu.addItem(&quit);
        app_item.setSubmenu(Some(&app_menu));
        bar.addItem(&app_item);
        bar
    }

    /// The menus of `bar` after the application menu, which is unchanged.
    fn added(bar: &NSMenu) -> Vec<Retained<NSMenu>> {
        let mut menus = bar.itemArray().to_vec().into_iter();
        let app_menu = menus.next().unwrap().submenu().unwrap();
        let items = app_menu.itemArray().to_vec();
        let keys: Vec<_> = items
            .iter()
            .map(|i| i.keyEquivalent().to_string())
            .collect();
        assert_eq!(keys, ["q"]);
        menus.map(|item| item.submenu().unwrap()).collect()
    }

    /// One Edit menu with the four items, each for whatever has the keyboard.
    fn assert_edit_menu(bar: &NSMenu) {
        let menus = added(bar);
        assert_eq!(menus.len(), 1);
        assert_eq!(menus[0].title().to_string(), "Edit");
        let items = menus[0].itemArray().to_vec();
        let found: Vec<_> = items
            .iter()
            .map(|i| (i.action(), i.keyEquivalent().to_string()))
            .collect();
        let wanted = [
            (sel!(cut:), "x"),
            (sel!(copy:), "c"),
            (sel!(paste:), "v"),
            (sel!(selectAll:), "a"),
        ];
        assert_eq!(found, wanted.map(|(a, k)| (Some(a), k.to_owned())));
        for item in &items {
            assert_eq!(
                item.keyEquivalentModifierMask(),
                NSEventModifierFlags::Command
            );
            assert!(item.target().is_none());
            assert!(!item.isHidden());
        }
    }

    fn the_menu_is_there_until_the_answer(bar: &NSMenu, answer: Option<&'static str>) {
        assert_eq!(added(bar).len(), 0);
        let (answer_tx, answered) = mpsc::channel();
        let (polled_tx, polled) = mpsc::channel();
        let shown_over = bar.retain();
        let picked = with_edit_menu(move || {
            // before the chooser is shown
            assert_edit_menu(&shown_over);
            poll_fn(move |_| {
                let _ = polled_tx.send(());
                match answered.try_recv() {
                    Ok(file) => Poll::Ready(file),
                    Err(TryRecvError::Empty) => Poll::Pending,
                    Err(TryRecvError::Disconnected) => Poll::Ready(None),
                }
            })
        });
        let (done_tx, done) = mpsc::channel();
        let waiting = thread::spawn(move || {
            let file = block_on(picked);
            let _ = done_tx.send(file);
        });
        polled.recv_timeout(DEADLINE).unwrap();
        assert_edit_menu(bar);
        answer_tx.send(answer).unwrap();
        waiting.thread().unpark();
        // the menu goes on the main thread, whose run loop the window runs
        let end = Instant::now() + DEADLINE;
        let file = loop {
            match done.try_recv() {
                Ok(file) => break file,
                Err(TryRecvError::Disconnected) => panic!("the waiting thread failed"),
                Err(TryRecvError::Empty) => assert!(Instant::now() < end, "no answer"),
            }
            NSRunLoop::mainRunLoop().runUntilDate(&NSDate::dateWithTimeIntervalSinceNow(0.01));
        };
        assert_eq!(file, answer);
        assert_eq!(added(bar).len(), 0, "gone before the answer is out");
        waiting.join().unwrap();
    }

    /// No thread could be started: what waits for the chooser is dropped.
    fn a_chooser_nobody_waits_for_leaves_no_menu(bar: &NSMenu) {
        let picked = with_edit_menu(std::future::pending::<()>);
        assert_edit_menu(bar);
        drop(picked);
        assert_eq!(added(bar).len(), 0);
    }

    fn a_menu_taken_out_by_others_is_no_error(bar: &NSMenu) {
        let picked = with_edit_menu(std::future::pending::<()>);
        bar.removeItemAtIndex(1);
        drop(picked);
        assert_eq!(added(bar).len(), 0);
    }

    fn without_a_main_menu_the_chooser_still_opens(app: &NSApplication) {
        assert!(app.mainMenu().is_none());
        assert_eq!(block_on(with_edit_menu(|| std::future::ready(7))), 7);
        assert!(app.mainMenu().is_none());
    }

    fn block_on<T>(future: impl Future<Output = T>) -> T {
        struct Unpark(thread::Thread);
        impl Wake for Unpark {
            fn wake(self: Arc<Self>) {
                self.0.unpark();
            }
        }
        let waker = Waker::from(Arc::new(Unpark(thread::current())));
        let mut future = pin!(future);
        loop {
            match future.as_mut().poll(&mut Context::from_waker(&waker)) {
                Poll::Ready(value) => return value,
                Poll::Pending => thread::park(),
            }
        }
    }
}
