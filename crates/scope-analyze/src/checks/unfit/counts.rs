// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! How much was done to tell a placement, counted for the tests of its bound (TOR-TXCAP-012). The
//! tool is built without it.

use std::cell::Cell;

thread_local! {
    /// The cuts of this thread, a test's own, under which every frame was judged.
    static CUTS: Cell<u64> = const { Cell::new(0) };
}

/// Counts a cut under which each frame of the VLs that count was held against those around it.
pub(super) fn counts_a_cut() {
    CUTS.set(cuts_counted().saturating_add(1));
}

/// The number of these cuts on this thread.
pub(crate) fn cuts_counted() -> u64 {
    CUTS.get()
}
