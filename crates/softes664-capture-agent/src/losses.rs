// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The losses of the link: their marks and their number (TOR-CAPAG-018, 021, 027, 029, 030, 031).
//!
//! Input: the reads of the loss count, in the order they were made: the start read, one read in
//! each pass, those made with the counters of the card, the end read. Output: the number N of the
//! mark of each frame and the total K, or the abort when a loss was found too late to place its
//! mark, the count fell or a number does not fit in 32 bits.
//!
//! In a pass the frames are taken first and the count is read after, so the frames of a pass lie
//! behind the losses that the read before it found, and before those its own read finds.

use crate::ends::Abort;
use crate::system::LinkRead;

/// The longest time from the clock before a read to the clock after the next one in which a loss
/// can still be placed between the frames (TOR-CAPAG-027).
const LOSS_FOUND_WITHIN_NS: u64 = 20_000_000;
/// The name of the loss count in the system.
const LOSS_COUNT: &str = "carrier_down_count";

/// The losses of the link so far.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Losses {
    /// The count of the start read.
    start: u64,
    /// The last read of a pass, or the start read.
    last: LinkRead,
    /// The count read last, also with the counters of the card.
    newest: u64,
    /// The count of the read that began the present pass.
    began: u64,
    /// The count of the read that began the pass of the last frame written.
    marked: u64,
}

impl Losses {
    /// No losses yet, `start` being the start read.
    ///
    /// Implements: TOR-CAPAG-018, TOR-CAPAG-027, TOR-CAPAG-030
    #[must_use]
    pub fn new(start: &LinkRead) -> Losses {
        Losses {
            start: start.count,
            last: *start,
            newest: start.count,
            began: start.count,
            marked: start.count,
        }
    }

    /// Takes the read of a pass, made after its frames were taken and before they are written.
    /// Returns whether it found a loss.
    ///
    /// # Errors
    /// The abort when the count fell, or when it rose and the read ended more than 20 ms after the
    /// read of the pass before began.
    ///
    /// Implements: TOR-CAPAG-018, TOR-CAPAG-021, TOR-CAPAG-027
    pub fn pass(&mut self, read: &LinkRead) -> Result<bool, Abort> {
        self.not_fallen(read)?;
        let raised = read.count > self.last.count;
        let elapsed_ns = read.after_ns.saturating_sub(self.last.before_ns);
        if raised && elapsed_ns > LOSS_FOUND_WITHIN_NS {
            return Err(Abort::LossLate { elapsed_ns });
        }
        self.began = self.last.count;
        self.last = *read;
        Ok(raised)
    }

    /// Takes the read made with the counters of the card in the window. It finds no loss, the next
    /// pass does; it only must not have fallen.
    ///
    /// # Errors
    /// The abort when the count fell.
    ///
    /// Implements: TOR-CAPAG-021
    pub fn card(&mut self, read: &LinkRead) -> Result<(), Abort> {
        self.not_fallen(read)
    }

    /// Takes the end read. Returns whether it found a loss; no frame follows it, so there is no
    /// bound on its time.
    ///
    /// # Errors
    /// The abort when the count fell.
    ///
    /// Implements: TOR-CAPAG-021, TOR-CAPAG-027
    pub fn end(&mut self, read: &LinkRead) -> Result<bool, Abort> {
        self.not_fallen(read)?;
        let raised = read.count > self.last.count;
        self.last = *read;
        Ok(raised)
    }

    /// N of the next frame written, one of the pass whose read was taken last: the losses since the
    /// frame before it, 0 for no mark. `frame` is the number of that frame.
    ///
    /// # Errors
    /// The abort at that frame when N is above 4294967295.
    ///
    /// Implements: TOR-CAPAG-004, TOR-CAPAG-029, TOR-CAPAG-031
    pub fn mark(&mut self, frame: u64) -> Result<u32, Abort> {
        // No count is below the one before it, so nothing is cut off here or in `total`.
        let losses = self.began.saturating_sub(self.marked);
        self.marked = self.began;
        u32::try_from(losses).map_err(|_| Abort::MarkTooLarge {
            frame,
            value: losses,
        })
    }

    /// K, the losses from the start read to the read taken last, which is the end read when the
    /// totals are written.
    ///
    /// # Errors
    /// The abort when it is above 4294967295.
    ///
    /// Implements: TOR-CAPAG-030, TOR-CAPAG-031
    pub fn total(&self) -> Result<u32, Abort> {
        in_32_bits("losses", self.last.count.saturating_sub(self.start))
    }

    /// Compares the count of `read` with the one read before it.
    ///
    /// Implements: TOR-CAPAG-021
    fn not_fallen(&mut self, read: &LinkRead) -> Result<(), Abort> {
        if read.count < self.newest {
            return Err(Abort::CounterFell {
                counter: LOSS_COUNT,
                before: self.newest,
                now: read.count,
            });
        }
        self.newest = read.count;
        Ok(())
    }
}

/// `value`, the number of `what` in the totals, as the 32-bit number the analyzer takes.
///
/// # Errors
/// The abort when it is above 4294967295.
///
/// Implements: TOR-CAPAG-031
pub(crate) fn in_32_bits(what: &'static str, value: u64) -> Result<u32, Abort> {
    u32::try_from(value).map_err(|_| Abort::TooLarge { what, value })
}

#[cfg(test)]
#[expect(
    clippy::arithmetic_side_effects,
    reason = "test arithmetic on the times and counts of the reads it builds"
)]
mod tests;
