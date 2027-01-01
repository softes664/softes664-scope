// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! [`Chooser`], the system's file chooser, for "Open…" and for a table of this computer. It never
//! blocks the window: [`Chooser::ask`] asks for it in one pass, [`Chooser::answer`] gives the file
//! in a later one.
//!
//! The blocking `rfd::FileDialog` is forbidden (`clippy.toml`): on macOS it runs an event loop of
//! its own inside the event handler of the window, which ends the program at the next window event.

use std::future::Future;
use std::path::PathBuf;
use std::pin::pin;
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::sync::{Arc, Weak};
use std::task::{Context, Poll, Wake, Waker};
use std::thread::{self, Thread};

use rfd::{AsyncFileDialog, FileHandle};

#[cfg(target_os = "macos")]
mod edit_menu;

/// What a file is chosen for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum What {
    /// A capture to open.
    Capture,
    /// The configuration table of the next capture.
    Table,
    /// The configuration table of the open capture, which has none.
    TableOfCapture,
}

/// Shows a chooser and returns at once; the answer goes to the [`Reply`], which is dropped when
/// there will be none.
type Show = Box<dyn FnMut(What, &eframe::Frame, Reply)>;

/// The file chooser of the window; one is open at a time.
pub struct Chooser {
    show: Show,
    /// Asked for in this pass, not yet shown.
    asked: Option<What>,
    open: Option<Open>,
}

/// A chooser that is open.
struct Open {
    what: What,
    answer: Receiver<Option<PathBuf>>,
    /// Alive as long as the answer is wanted.
    _wanted: Arc<()>,
}

impl Chooser {
    /// The system's chooser.
    pub fn new() -> Self {
        Self::with(Box::new(native))
    }

    fn with(show: Show) -> Self {
        Self {
            show,
            asked: None,
            open: None,
        }
    }

    /// Asks for a chooser, which [`Self::show_asked`] shows; `false` while one is open.
    pub fn ask(&mut self, what: What) -> bool {
        if self.asked.is_some() || self.open.is_some() {
            return false;
        }
        self.asked = Some(what);
        true
    }

    /// Shows the chooser asked for, if any, over the window of `frame`. Its answer repaints `ctx`.
    pub fn show_asked(&mut self, ctx: &egui::Context, frame: &eframe::Frame) {
        let Some(what) = self.asked.take() else {
            return;
        };
        let (tx, answer) = mpsc::channel();
        let wanted = Arc::new(());
        let reply = Reply {
            tx: Some(tx),
            wanted: Arc::downgrade(&wanted),
            ctx: ctx.clone(),
        };
        self.open = Some(Open {
            what,
            answer,
            _wanted: wanted,
        });
        (self.show)(what, frame, reply);
    }

    /// The answer, once: the file, or `None` when none was chosen or the chooser failed.
    pub fn answer(&mut self) -> Option<(What, Option<PathBuf>)> {
        let open = self.open.as_ref()?;
        let file = match open.answer.try_recv() {
            Ok(file) => file,
            Err(TryRecvError::Disconnected) => None,
            Err(TryRecvError::Empty) => return None,
        };
        let what = open.what;
        self.open = None;
        Some((what, file))
    }
}

/// Where the answer of a chooser goes. Sent or dropped, it repaints the window, which then takes
/// the answer.
pub struct Reply {
    /// `None` once dropped.
    tx: Option<Sender<Option<PathBuf>>>,
    wanted: Weak<()>,
    ctx: egui::Context,
}

impl Reply {
    /// The window still waits for the answer.
    fn wanted(&self) -> bool {
        self.wanted.strong_count() > 0
    }

    /// The chosen file, `None` for a cancel.
    fn send(self, file: Option<PathBuf>) {
        if let Some(tx) = &self.tx {
            let _ = tx.send(file);
        }
    }
}

impl Drop for Reply {
    fn drop(&mut self) {
        // closed before the repaint, so that the pass finds it closed
        self.tx = None;
        self.ctx.request_repaint();
    }
}

/// Shows the system's chooser over the window of `frame`. Without a window there is none: rfd
/// would fall back to the blocking one.
fn native(what: What, frame: &eframe::Frame, reply: Reply) {
    let Some(window) = frame.winit_window().cloned() else {
        return;
    };
    let begin = move || {
        // not over a window that is closing
        if !reply.wanted() {
            return;
        }
        let dialog = dialog(what);
        // Linux gets no parent: rfd would use the pointers of a Wayland window on its thread, with
        // nothing to keep them alive.
        let dialog = if cfg!(any(target_os = "macos", windows)) {
            dialog.set_parent(&*window)
        } else {
            dialog
        };
        #[cfg(target_os = "macos")]
        let picked = edit_menu::with_edit_menu(|| dialog.pick_file());
        #[cfg(not(target_os = "macos"))]
        let picked = dialog.pick_file();
        wait_for(picked, reply);
    };
    // On macOS the chooser is a sheet of the window. The main run loop begins it once the event
    // handler that runs this pass has returned: should that run a nested event loop, no window
    // event comes while another is handled. `begin` keeps the window alive, whose raw handle rfd
    // takes, and lets go of it on the main thread.
    #[cfg(target_os = "macos")]
    dispatch2::DispatchQueue::main().exec_async(begin);
    // Elsewhere rfd shows the chooser from a thread of its own.
    #[cfg(not(target_os = "macos"))]
    begin();
}

fn dialog(what: What) -> AsyncFileDialog {
    match what {
        // `failed`: a recording that was set aside, `NAME-A.pcapng.failed`
        What::Capture => {
            AsyncFileDialog::new().add_filter("capture", &["pcapng", "pcap", "failed"])
        }
        What::Table | What::TableOfCapture => AsyncFileDialog::new(),
    }
}

/// Waits on a thread for the file `picked` gives and sends it to `reply`.
fn wait_for(picked: impl Future<Output = Option<FileHandle>> + Send + 'static, reply: Reply) {
    // without a thread `reply` is dropped: no answer
    let _ = thread::Builder::new().spawn(move || {
        let file = block_on(picked);
        reply.send(file.map(|f| f.path().to_owned()));
    });
}

/// Runs `future` to its end on this thread.
fn block_on<T>(future: impl Future<Output = T>) -> T {
    struct Unpark(Thread);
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

#[cfg(test)]
pub(in crate::gui) mod tests;
