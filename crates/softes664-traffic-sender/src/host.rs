// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! What the program asks of the system and has it change, the trait [`Host`], and what the system
//! tells it, as plain data. `sys::Linux` answers with files and system calls, the tests with a
//! machine of their own.
//!
//! Every method names the port it is about; an error says what could not be done and why.

use std::time::Duration;

use softes664_capture_agent::ends::OsError;
use softes664_capture_agent::system::PciIds;

use crate::kernel::{self, Part};

/// The system.
pub trait Host {
    /// The index of the interface `port`; `None` when there is no such interface.
    ///
    /// # Errors
    /// It cannot be read.
    fn index(&mut self, port: &str) -> Result<Option<u32>, OsError>;

    /// The ids of the card of `port`; `None` when it has no PCI card.
    ///
    /// # Errors
    /// They cannot be read.
    fn card(&mut self, port: &str) -> Result<Option<PciIds>, OsError>;

    /// Whether the system may put the card of `port` to sleep.
    ///
    /// # Errors
    /// It cannot be read.
    fn may_sleep(&mut self, port: &str) -> Result<bool, OsError>;

    /// Whether a recorder of the capture agent may run on `port`.
    ///
    /// # Errors
    /// It cannot be told.
    fn is_recorded(&mut self, port: &str) -> Result<bool, OsError>;

    /// The packet sockets of all programs.
    ///
    /// # Errors
    /// They cannot be read.
    fn packet_sockets(&mut self) -> Result<Vec<PacketSocket>, OsError>;

    /// The qdiscs of `port`.
    ///
    /// # Errors
    /// They cannot be read.
    fn qdiscs(&mut self, port: &str) -> Result<Vec<Qdisc>, OsError>;

    /// The setting `part` of `port`: a whole structure of ethtool as the driver gives it
    /// ([`kernel::structure`]).
    ///
    /// # Errors
    /// It cannot be read.
    fn ethtool(&mut self, port: &str, part: Part) -> Result<Vec<u32>, OsError>;

    /// How many transmit queues the card can give `port`.
    ///
    /// # Errors
    /// It cannot be read.
    fn most_transmit_queues(&mut self, port: &str) -> Result<u32, OsError> {
        let channels = self.ethtool(port, Part::Channels)?;
        Ok(kernel::most_transmit_queues(&channels))
    }

    /// How the link of `port` is set.
    ///
    /// # Errors
    /// It cannot be read.
    fn link_settings(&mut self, port: &str) -> Result<LinkSettings, OsError> {
        Ok(kernel::link_settings(&self.ethtool(port, Part::Link)?))
    }

    /// Tries whether a thread of this program gets the real-time priority it sends with.
    ///
    /// # Errors
    /// It does not.
    fn try_real_time(&mut self) -> Result<(), OsError>;

    /// Keeps the memory of this program from being paged out, for as long as it runs.
    ///
    /// # Errors
    /// The system does not allow it.
    fn lock_memory(&mut self) -> Result<(), OsError>;

    /// Whether `port` is switched on (`IFF_UP`).
    ///
    /// # Errors
    /// It cannot be read.
    fn is_on(&mut self, port: &str) -> Result<bool, OsError>;

    /// Whether `port` has a link; one that is switched off has none.
    ///
    /// # Errors
    /// It cannot be read.
    fn has_link(&mut self, port: &str) -> Result<bool, OsError>;

    /// By how much the clock of `port` was last told to run faster, in 2^-16 ppm (`freq` of
    /// `clock_adjtime`(2)).
    ///
    /// # Errors
    /// It cannot be read.
    fn clock_rate(&mut self, port: &str) -> Result<i64, OsError>;

    /// Switches `port` on or off.
    ///
    /// # Errors
    /// The system does not do it.
    fn set_on(&mut self, port: &str, on: bool) -> Result<(), OsError>;

    /// Sets `part` of `port` to `words`, a whole structure as [`Host::ethtool`] gives it.
    ///
    /// # Errors
    /// The driver refuses it.
    fn set_ethtool(&mut self, port: &str, part: Part, words: &[u32]) -> Result<(), OsError>;

    /// Gives `port`, which has those of the kernel, the qdiscs of a sending
    /// ([`kernel::sending_qdiscs`]).
    ///
    /// # Errors
    /// The system refuses one of them; those before it are there.
    fn set_qdiscs(&mut self, port: &str) -> Result<(), OsError>;

    /// Takes the qdisc at the root of `port` away, and all below it: the kernel gives it its own
    /// again.
    ///
    /// # Errors
    /// The system does not do it.
    fn remove_qdiscs(&mut self, port: &str) -> Result<(), OsError>;

    /// Has the clock of `port` run faster by `rate`, as [`Host::clock_rate`] gives it.
    ///
    /// # Errors
    /// The system does not do it.
    fn set_clock_rate(&mut self, port: &str, rate: i64) -> Result<(), OsError>;

    /// Reads the clock of `port` against the raw clock.
    ///
    /// # Errors
    /// It cannot be read.
    fn read_clock(&mut self, port: &str) -> Result<ClockReading, OsError>;

    /// How often `port` has lost its link since the interface is there. A restart of the card counts
    /// as well.
    ///
    /// # Errors
    /// It cannot be read.
    fn link_losses(&mut self, port: &str) -> Result<u32, OsError>;

    /// Restarts the card of `port`, which forgets the frames that are in it. Its settings stay; its clock
    /// is set anew, as at every restart.
    ///
    /// # Errors
    /// The system does not do it.
    fn restart_card(&mut self, port: &str) -> Result<(), OsError>;

    /// The raw clock of the machine, `CLOCK_MONOTONIC_RAW`, in ns: nobody sets it, and nothing corrects it.
    fn raw_ns(&mut self) -> i64;

    /// Has the calling thread run on the core for sending only, where the capture agent runs no recorder
    /// ([`mod@crate::cores`]); a machine with one core leaves it as it is.
    ///
    /// # Errors
    /// The system does not do it.
    fn keep_to_one_core(&mut self) -> Result<(), OsError>;

    /// Gives the calling thread the real-time priority to send with.
    ///
    /// # Errors
    /// The system does not do it.
    fn take_real_time(&mut self) -> Result<(), OsError>;

    /// Opens what the frames of `port` are handed over by, sockets that receive nothing;
    /// `with_wrong_fcs` tells whether some of them bring their own FCS. They are closed with this host.
    ///
    /// # Errors
    /// The system does not do it.
    fn open_sockets(&mut self, port: &str, with_wrong_fcs: bool) -> Result<(), OsError>;

    /// Hands a frame over to `port`, whose sockets are open, straight into the ring of its card, to be sent
    /// at `launch_ns` of the clock of that card: its `bytes`, and its FCS when that is not to be the right one.
    /// It never waits. The driver can drop a frame without an error; only the count of the card
    /// ([`Host::frames_sent`]) shows that.
    ///
    /// # Errors
    /// The frame is not taken: the ring is full, or the port is switched off or has no link.
    fn hand_over(
        &mut self,
        port: &str,
        bytes: &[u8],
        wrong_fcs: Option<[u8; 4]>,
        launch_ns: i64,
    ) -> Result<(), OsError>;

    /// How many frames the card of `port` has counted as sent ([`mod@crate::count`]).
    ///
    /// # Errors
    /// It cannot be told.
    fn frames_sent(&mut self, port: &str) -> Result<u64, OsError>;

    /// Waits for `time`.
    fn wait(&mut self, time: Duration);
}

/// The clock of a card at a moment of the raw clock, in ns.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClockReading {
    /// The raw clock, [`Host::raw_ns`].
    pub raw_ns: i64,
    /// The clock of the card.
    pub card_ns: i64,
    /// How long the reading took: the card was read at some moment of this time, `raw_ns` is its middle.
    pub window_ns: i64,
}

/// A packet socket of some program (packet(7)).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PacketSocket {
    /// The protocol whose frames it takes, as an `EtherType`; [`PacketSocket::ALL`] for every one.
    pub protocol: u16,
    /// The index of the interface it is bound to; 0 for all.
    pub interface: u32,
}

impl PacketSocket {
    /// The protocol of a socket that takes every frame (`ETH_P_ALL`).
    pub const ALL: u16 = 3;
}

/// A qdisc of a port (tc(8)).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Qdisc {
    /// Its kind, such as `mq`.
    pub kind: String,
    /// Its handle, such as `100:`; [`Qdisc::OF_THE_KERNEL`] when nobody has set it.
    pub handle: String,
}

impl Qdisc {
    /// The handle of the qdiscs that the kernel gives a port by itself.
    pub const OF_THE_KERNEL: &str = "0:";
}

/// How the link of a port is set.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LinkSettings {
    /// Its speed is fixed: there is no auto-negotiation.
    pub fixed: bool,
    /// It sends and receives at the same time.
    pub full_duplex: bool,
    /// The speed in Mb/s; `None` when the card does not tell it, as without a link.
    pub speed_mbps: Option<u32>,
}
