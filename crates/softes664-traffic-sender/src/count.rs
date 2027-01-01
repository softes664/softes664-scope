// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The frames that the card of a port counts as sent, by which a sending is judged (TOR-CAPAG-043,
//! TOR-CAPAG-044): [`TX_PACKETS`] of the driver, read at every look at the port ([`mod@crate::clocks`]).
//!
//! A read of it has igb read the register of the card, but only while it knows of a link (`igb_update_stats`).
//! A restart of the card clears that register, and the sum of the driver goes on. So what was sent between the
//! last look and the loss of a link is never counted, and a count is one of a [`Part`] of the sending, from one
//! return of the link to the next loss.

use std::ops::RangeInclusive;

use scope_file::traffic::Frame;

/// The name of the count among the statistics of the driver. The one of `/sys` with this name is counted when
/// a frame is handed over, before it has left.
pub const TX_PACKETS: &str = "tx_packets";

/// A frame has left the card and is counted at this time after its launch time. The longest one takes 1.23 ms at
/// 10 Mb/s.
pub(crate) const COUNTED_AFTER_NS: i64 = 2_000_000;
/// A frame can leave so long before its launch time, as far as the clock of the card may be off.
const EARLY_NS: i64 = 20_000;

/// The count of a card, read at a look that found the link there before and after it. Its times are those of the
/// raw clock.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Reading {
    /// The number of the look ([`State::looks`](crate::clocks::State::looks)).
    pub look: u64,
    /// The time right before the count was read, for which a restart of a card can hold it up ...
    pub before_ns: i64,
    /// ... and right after it.
    pub after_ns: i64,
    /// The sum of the driver, which goes on over a restart.
    pub sent: u64,
}

/// A time in which a port could send, from a look with its link there and its clock known to the next loss.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Part {
    /// What the driver had counted before the first frame.
    base: u64,
    /// The last reading.
    pub last: Reading,
    /// How it has ended, once it has.
    pub loss: Option<Loss>,
}

/// The look that found a link lost.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Loss {
    /// Its number.
    pub look: u64,
    /// The raw time at which it began.
    pub at_ns: i64,
}

impl Part {
    /// A part that begins with `reading`, before a frame is handed over.
    #[must_use]
    pub fn new(reading: Reading) -> Part {
        Part {
            base: reading.sent,
            last: reading,
            loss: None,
        }
    }

    /// How many frames the card has sent in it up to the last reading; 0 when the count has gone back.
    ///
    /// Implements: TOR-CAPAG-043
    #[must_use]
    pub fn sent(&self) -> u64 {
        self.last.sent.saturating_sub(self.base)
    }
}

/// What the card counts for `frame` when it has sent it.
///
/// It counts all frames, also one with a wrong FCS: seen on an I210. This is the one place that says so.
///
/// Implements: TOR-CAPAG-044
#[must_use]
pub const fn expected(_frame: &Frame) -> u64 {
    1
}

/// Which frames a card can have sent at a reading, in one part of a sending. The readings come in their order, and
/// each frame is looked at twice in all, however many they are.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Tally {
    least: UpTo,
    most: UpTo,
}

/// What the card counts for the frames of a part before a place of the file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct UpTo {
    place: usize,
    count: u64,
}

impl Tally {
    /// That of a part whose first frame is the one at `place` of the file.
    pub(crate) fn from(place: usize) -> Tally {
        let none = UpTo { place, count: 0 };
        Tally {
            least: none,
            most: none,
        }
    }

    /// The counts that are right at `reading`: at least that of the frames `in_time` whose time is
    /// [`COUNTED_AFTER_NS`] or more before it, at most that of all frames `handed` over whose time is not behind it.
    /// `frames` are those of the file that have been dealt with, whose time 0 is `begin_ns`.
    ///
    /// Implements: TOR-CAPAG-044
    pub(crate) fn bounds(
        &mut self,
        reading: &Reading,
        begin_ns: i64,
        frames: &[Frame],
        in_time: impl Fn(usize) -> bool,
        handed: impl Fn(usize) -> bool,
    ) -> RangeInclusive<u64> {
        let before_ns = reading.before_ns.saturating_sub(begin_ns);
        let after_ns = reading.after_ns.saturating_sub(begin_ns);
        self.least
            .go_on(frames, before_ns.saturating_sub(COUNTED_AFTER_NS), in_time);
        self.most
            .go_on(frames, after_ns.saturating_add(EARLY_NS), handed);
        self.least.count..=self.most.count
    }
}

impl UpTo {
    /// Goes on to the first of `frames` whose time is behind `until_ns`; those that `counts` names are counted.
    fn go_on(&mut self, frames: &[Frame], until_ns: i64, counts: impl Fn(usize) -> bool) {
        let is_until = |frame: &Frame| i64::try_from(frame.t_ns).is_ok_and(|t_ns| t_ns <= until_ns);
        while let Some(frame) = frames.get(self.place).filter(|frame| is_until(frame)) {
            if counts(self.place) {
                self.count += expected(frame);
            }
            self.place += 1;
        }
    }
}

#[cfg(test)]
mod tests;
