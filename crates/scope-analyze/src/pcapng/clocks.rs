// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The clock blocks of a capture (TOR-TXCAP-116, 128, 131): the readings of the card clock
//! against the clock of the host, whether they fit one another, and what they say of the stamps
//! behind them.

use super::blocks::Block;
use super::{AT_STAMP_UPPER, ISB_OPTIONS, Interface, PcapngError, PcapngErrorKind, Resolution};
use super::{check_interface, options, stamp_units, text};
use crate::host::Rates;
use crate::result::codes::Code;

/// One reading of the clock of the card against that of the host.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Reading {
    /// The time of the card clock, ns.
    pub card_ns: i64,
    /// The time of the host clock before the card clock was read, ns.
    pub before_ns: i64,
    /// The time of the host clock after it, at least `before_ns`, ns.
    pub after_ns: i64,
    /// The link was up.
    pub link_up: bool,
}

/// The clock blocks of a capture, taken in file order.
pub(super) struct Clocks<'a> {
    /// The unit of their stamps.
    resolution: Resolution,
    /// The most a stamp is off, ns.
    stamp_acc_ns: i64,
    pub(super) readings: Vec<Reading>,
    /// The boot of the first one.
    pub(super) boot: Option<&'a str>,
    /// How far the clocks of the card and the host may run apart.
    rates: Rates,
    /// The least lead of a host time after a reading over its card time, as
    /// [`Rates::scaled_lead`] gives it; the largest number without a reading.
    least_host_lead: i128,
    /// The least lead of a card time over the host time before its reading, alike.
    least_card_lead: i128,
}

impl<'a> Clocks<'a> {
    pub(super) fn new(interface: &Interface<'_>) -> Self {
        Clocks {
            resolution: interface.resolution,
            stamp_acc_ns: interface.setup.stamp_acc_ns.into(),
            readings: Vec::new(),
            boot: None,
            rates: Rates::new(interface.setup.timebase_ppb),
            least_host_lead: i128::MAX,
            least_card_lead: i128::MAX,
        }
    }

    /// Takes the clock block `block`, the next one of the file.
    ///
    /// Implements: TOR-TXCAP-004, TOR-TXCAP-116, TOR-TXCAP-128, TOR-TXCAP-131
    pub(super) fn take(&mut self, block: &Block<'a>) -> Result<(), PcapngError> {
        check_interface(block, Code::Cap012)?;
        if self.resolution != Resolution::Nanos {
            return Err(block.error(0, PcapngErrorKind::ClockResolution, Code::Clock013));
        }
        let units = stamp_units(block)?;
        let Some(card_ns) = self.resolution.stamp_ns(units) else {
            let kind = PcapngErrorKind::Stamp(units);
            return Err(block.error(AT_STAMP_UPPER, kind, Code::Clock014));
        };
        if let Some(last) = self.readings.last().filter(|r| card_ns <= r.card_ns) {
            let kind = PcapngErrorKind::ClockOrder(last.card_ns);
            return Err(block.error(AT_STAMP_UPPER, kind, Code::Clock015));
        }
        let options = options::read(block, ISB_OPTIONS, &options::CLOCK)?;
        let comment = options.needed(block, options::COMMENT, Code::Clock001)?;
        let line = comment.read(block, text::clock)?;
        if *self.boot.get_or_insert(line.boot) != line.boot {
            return Err(block.error(comment.at, PcapngErrorKind::ClockBoot, Code::Clock016));
        }
        let reading = Reading {
            card_ns,
            before_ns: line.before_ns,
            after_ns: line.after_ns,
            link_up: line.link_up,
        };
        if let Some(code) = self.off_rates(&reading) {
            return Err(block.error(comment.at, PcapngErrorKind::ClockRates, code));
        }
        self.readings.push(reading);
        Ok(())
    }

    /// The code of a card clock that ran too fast or too slow from some reading before `reading`
    /// on to it, `None` when both clocks may have run at their rates, by the least lead of each
    /// kind among them; takes its own leads for those behind it.
    ///
    /// A whole number is at most an error rounded up when it is less than 1 ns above the exact one,
    /// so the leads are compared unrounded, less 1 ns.
    ///
    /// Implements: TOR-TXCAP-128
    fn off_rates(&mut self, reading: &Reading) -> Option<Code> {
        let card_ns = i128::from(reading.card_ns);
        // No sum here saturates: a lead is below 2^64 ns, its scaled form below 2^95.
        let host_lead = |host_ns: i64| i128::from(host_ns).saturating_sub(card_ns);
        let (before, after) = (host_lead(reading.before_ns), host_lead(reading.after_ns));
        let scaled = |lead_ns: i128| self.rates.scaled_lead(lead_ns, card_ns);
        // The host went ahead of the card by more than their rates allow, or the card of the host.
        let slow = scaled(before.saturating_sub(1)) >= self.least_host_lead;
        let fast = scaled(after.saturating_neg().saturating_sub(1)) >= self.least_card_lead;
        let (host, card) = (scaled(after), scaled(before.saturating_neg()));
        self.least_host_lead = self.least_host_lead.min(host);
        self.least_card_lead = self.least_card_lead.min(card);
        match (fast, slow) {
            (true, _) => Some(Code::Clock011),
            (false, true) => Some(Code::Clock012),
            (false, false) => None,
        }
    }

    /// Refuses the packet `block` of the stamp `stamp_ns` when a clock block before it has a stamp
    /// more than the accuracy above that. The last one decides, as their stamps rise.
    ///
    /// Implements: TOR-TXCAP-131
    pub(super) fn check_behind(&self, block: &Block<'_>, stamp_ns: i64) -> Result<(), PcapngError> {
        let Some(last) = self.readings.last() else {
            return Ok(());
        };
        // Neither is negative, so the difference fits.
        let behind_ns = last.card_ns.saturating_sub(stamp_ns);
        if behind_ns > self.stamp_acc_ns {
            let kind = PcapngErrorKind::BehindClock(behind_ns);
            return Err(block.error(AT_STAMP_UPPER, kind, Code::Clock017));
        }
        Ok(())
    }
}
