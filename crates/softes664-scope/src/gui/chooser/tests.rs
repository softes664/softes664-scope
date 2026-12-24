// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The chooser without a native dialog: [`StandIn`] takes its place, here and in the tests of the
//! viewer and of the capture dialog.

use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use super::*;

/// The choosers shown and not yet answered, oldest first.
#[derive(Clone, Default)]
pub struct StandIn(Rc<RefCell<Vec<(What, Reply)>>>);

impl StandIn {
    /// A chooser that shows this stand-in.
    pub fn chooser(&self) -> Chooser {
        let shown = Rc::clone(&self.0);
        Chooser::with(Box::new(move |what, _, reply| {
            shown.borrow_mut().push((what, reply));
        }))
    }

    /// What the choosers on the screen are for.
    pub fn shown(&self) -> Vec<What> {
        self.0.borrow().iter().map(|(what, _)| *what).collect()
    }

    /// The user chooses `file` in the oldest chooser, or cancels it.
    pub fn choose(&self, file: Option<&Path>) {
        let (_, reply) = self.0.borrow_mut().remove(0);
        reply.send(file.map(Path::to_owned));
    }

    /// The oldest chooser ends without an answer.
    pub fn fail(&self) {
        drop(self.0.borrow_mut().remove(0));
    }
}

/// Shows what was asked for.
pub fn show(chooser: &mut Chooser, ctx: &egui::Context) {
    chooser.show_asked(ctx, &eframe::Frame::_new_kittest());
}

#[test]
fn one_chooser_is_open_at_a_time() {
    let (screen, ctx) = (StandIn::default(), egui::Context::default());
    let mut c = screen.chooser();
    let file = PathBuf::from("/f.pcap");
    for what in [What::Capture, What::Table] {
        assert!(c.ask(what));
        assert!(!c.ask(What::Capture), "asked for in this pass");
        show(&mut c, &ctx);
        assert!(!c.ask(What::Table), "open");
        show(&mut c, &ctx);
        assert_eq!(screen.shown(), [what]);
        assert_eq!(c.answer(), None);
        screen.choose(Some(&file));
        assert_eq!(c.answer(), Some((what, Some(file.clone()))));
        assert_eq!(c.answer(), None, "once");
    }
}

#[test]
fn a_cancelled_or_failed_chooser_can_be_opened_again() {
    let (screen, ctx) = (StandIn::default(), egui::Context::default());
    let mut c = screen.chooser();
    for end in [|s: &StandIn| s.choose(None), StandIn::fail] {
        assert!(c.ask(What::Table));
        show(&mut c, &ctx);
        end(&screen);
        assert_eq!(c.answer(), Some((What::Table, None)));
    }
    assert!(c.ask(What::Capture));
}

/// An answer repaints the window, and so does a chooser that ends without one; the answer is
/// there by then.
#[test]
fn the_answer_repaints_the_window() {
    let (screen, ctx) = (StandIn::default(), egui::Context::default());
    let mut c = screen.chooser();
    let repaints = Arc::new(AtomicUsize::new(0));
    let count = Arc::clone(&repaints);
    ctx.set_request_repaint_callback(move |_| {
        count.fetch_add(1, Ordering::SeqCst);
    });
    for end in [|s: &StandIn| s.choose(None), StandIn::fail] {
        assert!(c.ask(What::Capture));
        show(&mut c, &ctx);
        // the window at rest: egui passes on no request while a repaint is due anyway
        for _ in 0..4 {
            let mut out = ctx.run_ui(egui::RawInput::default(), |_| {});
            out.textures_delta.clear();
        }
        let before = repaints.load(Ordering::SeqCst);
        end(&screen);
        assert!(repaints.load(Ordering::SeqCst) > before);
        assert!(c.answer().is_some());
    }
}

/// The system's chooser needs a window: without one it is not shown, and fails.
#[test]
fn without_a_window_there_is_no_chooser() {
    let mut c = Chooser::new();
    assert!(c.ask(What::Capture));
    show(&mut c, &egui::Context::default());
    assert_eq!(c.answer(), Some((What::Capture, None)));
}

#[test]
fn a_reply_knows_when_the_window_is_gone() {
    let (screen, ctx) = (StandIn::default(), egui::Context::default());
    let mut c = screen.chooser();
    assert!(c.ask(What::Capture));
    show(&mut c, &ctx);
    assert!(screen.0.borrow()[0].1.wanted());
    drop(c);
    assert!(!screen.0.borrow()[0].1.wanted());
    screen.choose(None);
}

/// A dialog that is answered later, from another thread, as rfd's are.
#[test]
fn the_file_of_a_dialog_comes_from_its_thread() {
    let (screen, ctx) = (StandIn::default(), egui::Context::default());
    let mut c = screen.chooser();
    assert!(c.ask(What::Table));
    show(&mut c, &ctx);
    let (_, reply) = screen.0.borrow_mut().remove(0);
    let (waiting, polled) = mpsc::channel();
    let mut first = true;
    let picked = std::future::poll_fn(move |cx| {
        if first {
            first = false;
            let _ = waiting.send(cx.waker().clone());
            return Poll::Pending;
        }
        Poll::Ready(Some(FileHandle::from(PathBuf::from("/t.bin"))))
    });
    wait_for(picked, reply);
    let waker = polled.recv_timeout(Duration::from_secs(10)).unwrap();
    assert_eq!(c.answer(), None);
    waker.wake();
    let open = c.open.as_ref().unwrap();
    let file = open.answer.recv_timeout(Duration::from_secs(10));
    assert_eq!(file, Ok(Some(PathBuf::from("/t.bin"))));
}
