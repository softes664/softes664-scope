// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The losses of the link: their marks and their number (TOR-CAPAG-018, 021, 027, 029, 030, 031,
//! 046).
//!
//! Input: the reads of the loss count, in the order they were made: the start read, one read in
//! each pass, or two where the first found a loss, those made with the counters of the card, the end
//! read. Output: the number N of the mark of each frame and the total K, or the abort when the place
//! of a loss among the frames is not certain, the count fell or a number does not fit in 32 bits.
//!
//! In a pass the frames are taken first and the count is read after, so the frames of a pass lie
//! behind the losses that the read before it found, and before those its own read finds. Where that
//! read finds one, frames of before the loss can have come since they were taken: they are taken
//! again and the link is read again. What the place of the mark rests on then, both taken for
//! granted: every frame of before the loss can be taken by the second time, and a link that is lost
//! stays away for longer than the 200 ms in which it has to be found, so that no frame of after the
//! return is among them. One that is back sooner is mostly seen, by its carrier or by a second loss.

use crate::ends::Abort;
use crate::system::LinkRead;

/// The longest time from the clock before the last read of the count of a pass to the clock after the
/// second read of the next one, with which a loss found there can be placed between the frames
/// (TOR-CAPAG-046). Clock time: that in which the program was held is a part of it.
const LOSS_FOUND_WITHIN_NS: u64 = 200_000_000;
/// The name of the loss count in the system.
const LOSS_COUNT: &str = "carrier_down_count";

/// The losses of the link so far.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Losses {
    /// The count of the start read.
    start: u64,
    /// The last read of the pass before, or the start read.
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
    /// Returns whether it found a loss. `look_again` takes the frames that have come since and reads
    /// the link once more; it is called only when the count is above that of the read before the
    /// pass.
    ///
    /// # Errors
    /// The abort when the count fell, when the second look failed, and when the place of the loss is
    /// not certain: unless the count rose by one and stands at the second read, the carrier is absent
    /// at both, and the second read of the count ended at most 200 ms after the last one of the pass
    /// before began.
    ///
    /// Implements: TOR-CAPAG-018, TOR-CAPAG-021, TOR-CAPAG-027, TOR-CAPAG-046
    pub fn pass(
        &mut self,
        read: &LinkRead,
        look_again: impl FnOnce() -> Result<LinkRead, Abort>,
    ) -> Result<bool, Abort> {
        self.not_fallen(read)?;
        let raised = read.count > self.last.count;
        let last = if raised {
            let again = look_again()?;
            self.not_fallen(&again)?;
            self.placed(read, &again)?;
            again
        } else {
            *read
        };
        self.began = self.last.count;
        self.last = last;
        Ok(raised)
    }

    /// Judges the two reads of a pass that found a loss. Where more than one condition does not hold,
    /// the time is the cause, since it can have made the others.
    ///
    /// # Errors
    /// The abort for the condition that does not hold.
    ///
    /// Implements: TOR-CAPAG-046
    fn placed(&self, read: &LinkRead, again: &LinkRead) -> Result<(), Abort> {
        let elapsed_ns = again.after_ns.saturating_sub(self.last.before_ns);
        let losses = read.count.saturating_sub(self.last.count);
        if elapsed_ns > LOSS_FOUND_WITHIN_NS {
            Err(Abort::LossLate { elapsed_ns })
        } else if losses != 1 {
            Err(Abort::LossesAtOnce { losses })
        } else if again.count != read.count {
            Err(Abort::LostAgain)
        } else if read.carrier || again.carrier {
            Err(Abort::LinkBack)
        } else {
            Ok(())
        }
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

    /// Takes the end read. Returns whether it found a loss; no frame follows it, so its place is not
    /// asked for.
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
