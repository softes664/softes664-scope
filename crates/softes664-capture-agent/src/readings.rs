// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! Where the readings of the clock of the card go in the file (TOR-CAPAG-036), and whether the
//! carrier was absent before each (TOR-CAPAG-035).
//!
//! Input: the readings as they are made, every absence of the carrier, the begin of each take of
//! frames. Output: the clock blocks in the order of the readings, each when its time has come, and
//! whether a take ends the recording window.
//!
//! A frame can be taken some time after its stamp was made. A reading waits until a take begins
//! so long after it that every frame stamped before the reading is in that take or an earlier one.
//! Both times are of `CLOCK_MONOTONIC_RAW`.

use std::collections::VecDeque;

use crate::clock::Reading;
use crate::pcapng::ClockBlock;
use crate::system::BootId;

/// The longest time from the stamp of a frame until it can be taken (TOR-CAPAG-036).
const TAKEN_WITHIN_NS: u64 = 100_000_000;

/// A reading that is not in the file yet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Waiting {
    reading: Reading,
    link_down: bool,
}

/// The readings of a recording window in mode adapter.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Readings {
    boot: BootId,
    /// Whether the carrier was absent at a read of it since the last reading.
    link_down: bool,
    /// The oldest first.
    waiting: VecDeque<Waiting>,
    /// The clock of the host after the last reading; `None` before the first.
    last_after_ns: Option<u64>,
}

impl Readings {
    /// No reading yet, on the host of `boot`. `carrier_absent`: the start read found it so.
    ///
    /// Implements: TOR-CAPAG-035
    #[must_use]
    pub fn new(boot: BootId, carrier_absent: bool) -> Readings {
        Readings {
            boot,
            link_down: carrier_absent,
            waiting: VecDeque::new(),
            last_after_ns: None,
        }
    }

    /// Takes note that a read found the carrier absent.
    ///
    /// Implements: TOR-CAPAG-035
    pub fn carrier_absent(&mut self) {
        self.link_down = true;
    }

    /// Adds `reading`, the next one.
    ///
    /// Implements: TOR-CAPAG-035, TOR-CAPAG-036
    pub fn made(&mut self, reading: Reading) {
        self.waiting.push_back(Waiting {
            reading,
            link_down: std::mem::take(&mut self.link_down),
        });
        self.last_after_ns = Some(reading.after_ns);
    }

    /// Takes the oldest reading out whose block goes behind the frames of the take that began at
    /// `take_ns`; `None` when there is none.
    ///
    /// Implements: TOR-CAPAG-036
    pub fn next_due(&mut self, take_ns: u64) -> Option<ClockBlock<'_>> {
        let oldest = self.waiting.front()?;
        if !has_all_before(take_ns, oldest.reading.after_ns) {
            return None;
        }
        let Waiting { reading, link_down } = self.waiting.pop_front()?;
        Some(ClockBlock {
            reading,
            link_down,
            boot: &self.boot,
        })
    }

    /// Whether the window ends with a take that began at `take_ns`, the stop request being found:
    /// every reading there is can be written behind its frames.
    ///
    /// Implements: TOR-CAPAG-036
    #[must_use]
    pub fn end_with(&self, take_ns: u64) -> bool {
        self.last_after_ns
            .is_none_or(|after_ns| has_all_before(take_ns, after_ns))
    }
}

/// Whether every frame stamped before `after_ns` is in the take that began at `take_ns` or in one
/// before it.
///
/// Implements: TOR-CAPAG-036
fn has_all_before(take_ns: u64, after_ns: u64) -> bool {
    take_ns.saturating_sub(after_ns) >= TAKEN_WITHIN_NS
}

#[cfg(test)]
#[expect(
    clippy::arithmetic_side_effects,
    reason = "test arithmetic on the times of the readings"
)]
mod tests;
