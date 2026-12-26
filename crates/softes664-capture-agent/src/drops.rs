// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The frames the socket dropped (TOR-CAPAG-019).
//!
//! Input: the clock at the bind, then every read of the drops (`tp_drops`, which a read resets)
//! with the clock before and after it. Output: their sum, `isb_osdrop`, or the abort when a read
//! came too late to be sure of its number.

use crate::ends::Abort;

/// The longest time from the bind to the first read and between two reads (TOR-CAPAG-019): the
/// 32-bit counter cannot wrap in it.
const READS_APART_MAX_NS: u64 = 60_000_000_000;

/// The drops of the socket so far.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Drops {
    sum: u64,
    /// The clock before the last read, or before the bind.
    since_ns: u64,
}

impl Drops {
    /// No drops yet. `bind_ns` is the clock just before the bind, from which the socket can drop.
    ///
    /// Implements: TOR-CAPAG-019
    #[must_use]
    pub fn new(bind_ns: u64) -> Drops {
        Drops {
            sum: 0,
            since_ns: bind_ns,
        }
    }

    /// Adds `drops`, read between the clocks `before_ns` and `after_ns`.
    ///
    /// # Errors
    /// The abort when the read ended more than 60 s after the read before, or the bind, began.
    ///
    /// Implements: TOR-CAPAG-019
    pub fn read(&mut self, drops: u32, before_ns: u64, after_ns: u64) -> Result<(), Abort> {
        let elapsed_ns = after_ns.saturating_sub(self.since_ns);
        if elapsed_ns > READS_APART_MAX_NS {
            return Err(Abort::DropsLate { elapsed_ns });
        }
        // Each read adds less than 2^32: 2^32 reads could not reach the end of the sum.
        self.sum = self.sum.saturating_add(u64::from(drops));
        self.since_ns = before_ns;
        Ok(())
    }

    /// The frames dropped so far.
    ///
    /// Implements: TOR-CAPAG-019
    #[must_use]
    pub fn sum(&self) -> u64 {
        self.sum
    }
}

#[cfg(test)]
mod tests;
