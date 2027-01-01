// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! What the searches for a placement did, and how many lists of mismatches were made for one,
//! counted for the tests of their bounds (TOR-TXCAP-012). The tool is built without it. Every count
//! saturates, so none can end a search.

use std::cell::Cell;

thread_local! {
    /// The lists of mismatches made on this thread; a test has a thread of its own.
    static MISMATCH_LISTS: Cell<u64> = const { Cell::new(0) };
}

/// Counts a list of mismatches made on this thread.
pub(super) fn makes_mismatches() {
    MISMATCH_LISTS.set(mismatch_lists().saturating_add(1));
}

/// The number of lists of mismatches made on this thread.
pub(super) fn mismatch_lists() -> u64 {
    MISMATCH_LISTS.get()
}

/// The counts of the searches that share what is remembered or held.
#[derive(Debug, Default)]
pub(super) struct Counts {
    /// The searches from the first segment on.
    pub searches: u64,
    /// The regions searched.
    pub searched: u64,
    /// The placements found with other pieces of a region left to search.
    pub found_in_pieces: u64,
    /// The points pushed on the hulls of segments.
    pub pushed: usize,
    /// The most points held at once.
    pub peak: usize,
}

impl Counts {
    /// Counts a search from the first segment on.
    pub(super) fn searches_all(&mut self) {
        self.searches = self.searches.saturating_add(1);
    }

    /// Counts a region searched.
    pub(super) fn searches_region(&mut self) {
        self.searched = self.searched.saturating_add(1);
    }

    /// Counts a placement found with so many regions left to search at each `waiting` place.
    pub(super) fn found(&mut self, mut waiting: impl Iterator<Item = usize>) {
        let is_left = waiting.any(|regions| regions > 0);
        self.found_in_pieces = self.found_in_pieces.saturating_add(u64::from(is_left));
    }

    /// Counts `points` pushed.
    pub(super) fn pushes(&mut self, points: usize) {
        self.pushed = self.pushed.saturating_add(points);
    }

    /// Notes that `points` are held now.
    pub(super) fn holds(&mut self, points: usize) {
        self.peak = self.peak.max(points);
    }
}
