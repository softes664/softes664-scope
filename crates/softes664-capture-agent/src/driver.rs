// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The drivers of a card that the recorder knows, today igb alone, and its facts about each
//! (TOR-CAPAG-011, 017, 020, 032).
//!
//! Input: the name of a driver. Output: the known driver with that name or none; for a known one
//! the names of its counters, the places in its register dump, the step of its cards' clock and the
//! channels it takes for one queue.
//!
//! # Before another driver is added
//!
//! It becomes a variant of [`KnownDriver`] and an entry of [`KnownDriver::ALL`]; the compiler then
//! asks for the facts here. That is not all. The recorder also relies on how igb behaves, at the
//! places named below. Each point has to be looked up for the new driver and then checked on a real
//! card. Where the answer is another one, the place named changes too, and with it the requirement
//! that it builds: TOR-CAPAG-011 and TOR-CAPAG-020 name igb and its counters.
//!
//! - **What the counters mean.** `rx_missed_errors` has the frames the card had no buffer for,
//!   `rx_errors` damaged ones, RFC the short and RJC the long ones with a bad FCS, which igb gives
//!   in the register dump alone. [`crate::damage`] adds the last three. Is each dropped or damaged
//!   frame in one of the counters, and is any in two? With igb one damaged frame can count more
//!   than once.
//! - **What refreshes them.** A read of the statistics makes igb read the card, but only while the
//!   link speed it keeps is not 0; the dump holds the values of the last such read. So
//!   [`Card::read`](crate::card::Card::read) asks for the statistics, then the dump, then the link
//!   speed, which igb reads from the card each time, and
//!   [`Refresh::of`](crate::system::Refresh::of) takes the values as fresh only with the carrier
//!   there before and after, the loss count unchanged and the speed known.
//! - **How soon they show an event.** igb: within 1 us, by the datasheets of the 82580 and the
//!   I350. The 1 s of [`crate::damage`] and of the end read in [`crate::record`] is far longer.
//! - **Whether one falls.** [`crate::damage`] aborts when a counter is below its last read. RFC and
//!   RJC have 32 bits, and one that wraps has fallen too. What does a restart of the port do to
//!   counts that were not read yet? The simulated card leaves that open for igb.
//! - **A loss of the link.** [`crate::losses`] sees it by `carrier_down_count` alone, and places it
//!   after the frames received before it. Does the driver take the carrier away at every loss, and
//!   are those frames in the socket by then?
//! - **What sets the clock of the card anew.** With igb a restart of the port does: when the link
//!   is lost while a frame of the host waits to be sent, which `tx_timeout_count` counts, and when
//!   a setting of the port is changed. [`crate::clock`] sees that count rise or the clock make a
//!   step; a small step after a changed setting stays unseen. Does the new driver count its
//!   restarts, and can its clock be read within 10 us?
//! - **In what steps the clock of the card goes.** A value read can be one step old. igb: 8 ns, for
//!   the 82580, the I350 and the I210 at every link speed (`igb_ptp.c`, the datasheets).
//! - **One receive queue.** igb takes one combined channel, none that only receives or sends, and
//!   the number of other channels it reported, which has to be 1.
//! - **The settings** of [`crate::settings`]. A change of the queues or of `rx-all` restarts the
//!   port of igb, so they are made before the start reads. Which can the driver change, and which
//!   of them restart the port?
//! - **Stamps of all frames.** [`crate::setup`] asks for the filter of all received frames and
//!   reads back the one in force. Of the cards of igb the 82575 and the 82576 cannot stamp every
//!   frame; with them only mode host works. Which cards of the new driver can?
//!
//! The tests know the card of igb alone, `sim/igb.rs` with the names in `sim/names.rs`. A new
//! driver needs one of its own there, written from the source of the driver and not from this
//! module.

use crate::ethtool::{ChannelCounts, CounterNames, RegisterDump};

/// A driver whose cards the recorder can record with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KnownDriver {
    /// igb, for cards of Intel.
    Igb,
}

impl KnownDriver {
    /// Every known driver.
    pub const ALL: [KnownDriver; 1] = [KnownDriver::Igb];

    /// The known driver with exactly this `name`, as the system gives it; `None` for any other.
    ///
    /// Implements: TOR-CAPAG-011
    #[must_use]
    pub fn of(name: &str) -> Option<KnownDriver> {
        KnownDriver::ALL
            .into_iter()
            .find(|driver| driver.name() == name)
    }

    /// Its name.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            KnownDriver::Igb => "igb",
        }
    }

    /// The names of all, for the line that refuses another driver.
    #[must_use]
    pub fn names() -> String {
        KnownDriver::ALL.map(KnownDriver::name).join(" or ")
    }

    /// The names of its counters among its statistics.
    ///
    /// Implements: TOR-CAPAG-020, TOR-CAPAG-032
    #[must_use]
    pub fn counter_names(self) -> CounterNames {
        match self {
            KnownDriver::Igb => CounterNames {
                missed: "rx_missed_errors",
                errors: "rx_errors",
                tx_timeouts: "tx_timeout_count",
            },
        }
    }

    /// Where its register dump has RFC and RJC.
    ///
    /// Implements: TOR-CAPAG-020
    #[must_use]
    pub fn register_dump(self) -> RegisterDump {
        match self {
            // `igb_get_regs`.
            KnownDriver::Igb => RegisterDump {
                form: 1,
                rfc_word: 90,
                rjc_word: 92,
            },
        }
    }

    /// The step in which the clock of its cards goes, in ns.
    ///
    /// Implements: TOR-CAPAG-032, TOR-CAPAG-035
    #[must_use]
    pub fn clock_step_ns(self) -> u64 {
        match self {
            KnownDriver::Igb => 8,
        }
    }

    /// The channels to ask it for, so that one queue alone receives.
    ///
    /// Implements: TOR-CAPAG-017
    #[must_use]
    pub fn one_queue(self) -> ChannelCounts {
        match self {
            // `igb_set_channels`.
            KnownDriver::Igb => ChannelCounts {
                receive: 0,
                send: 0,
                combined: 1,
            },
        }
    }
}

#[cfg(test)]
mod tests;
