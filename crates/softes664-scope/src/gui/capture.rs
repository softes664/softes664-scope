// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The capture dialog of `view`: the capture machine's address, an End System and its channels,
//! the configuration table, then Start; while the capture runs its time and frames, and Stop.
//! The finished capture is copied to a folder of its own on this computer, with the table and the note,
//! and opens in the main view. Nothing else is stored between runs.
//!
//! Who starts a capture owns it. The dialog reserves the End System before the start, so nobody
//! else stops its capture, and it neither shows nor stops one that is not its own. Closing the
//! window only hides it, and it opens by itself when the connection of a capture is lost. Such a
//! capture goes on for a minute, and a Connect within it takes the capture up again, or stops it
//! when a Stop had no answer; the program remembers it by its reservation, and a later run of the
//! viewer knows it by its user and its reason ([`own`]).
//!
//! [`Machine`] is the dialog without I/O: the form, what the agent listed, and the [`Phase`]. The
//! agent session lives on a worker thread: the dialog sends it [`Job`]s and applies its
//! [`Report`]s on every frame, so the UI never waits for the agent. The window is drawn by
//! `form.rs` from the widgets of `widgets.rs`: every row has one width, every field one height.

use std::time::Duration;

mod commands;
mod dialog;
mod form;
mod machine;
mod own;
mod popup;
mod steady;
mod table;
mod terminal;
mod widgets;
mod words;
mod worker;

pub use dialog::Dialog;
pub use machine::{Job, Machine, Phase, Report};
pub use table::ChosenTable;
pub use worker::Worker;

/// The two forms of an address, shown in the empty address field.
pub const ADDRESS_HINT: &str = "ssh://user@host or unix:///path/agent.sock";

/// Elapsed capture time: `m:ss`, or `h:mm:ss` from an hour on.
pub fn fmt_elapsed(d: Duration) -> String {
    let s = d.as_secs();
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
}

/// A byte count for people: `512 B`, `1.5 kB`, `12.3 MB`, `1.2 GB`.
pub fn fmt_size(n: u64) -> String {
    // display only: the precision lost in the float does not show
    let f = n as f64;
    match n {
        0..1_000 => format!("{n} B"),
        1_000..1_000_000 => format!("{:.1} kB", f / 1e3),
        1_000_000..1_000_000_000 => format!("{:.1} MB", f / 1e6),
        _ => format!("{:.1} GB", f / 1e9),
    }
}

/// A frame count: `1 frame`, `500 frames`, `frames unknown`.
pub fn fmt_frames(n: Option<u64>) -> String {
    match n {
        Some(1) => "1 frame".into(),
        Some(n) => format!("{n} frames"),
        None => "frames unknown".into(),
    }
}

/// Fraction of a copy done, 0..=1; 0 while its `size` is not known.
pub fn progress(done: u64, size: u64) -> f32 {
    if size == 0 {
        return 0.0;
    }
    // display only
    (done.min(size) as f64 / size as f64) as f32
}

#[cfg(test)]
pub(in crate::gui) mod tests;
