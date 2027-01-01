// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! What the recorder asks of the system, the trait [`System`], and what the system tells it of the
//! interface and its card, as plain data (TOR-CAPAG-007, 011, 014 to 017, 019 to 021, 024 to 027,
//! 032, 034).
//!
//! Nothing here reads anything: `sys::Linux` answers with system calls, the tests with a card of
//! their own. A time that ends in `_ns` is `CLOCK_MONOTONIC`, counted from a point of its own, in
//! [`LinkRead`], [`CardRead`] and [`System::now_ns`], and `CLOCK_MONOTONIC_RAW` in [`ClockSample`];
//! the two are never compared.

use std::fmt;

use crate::driver::KnownDriver;
use crate::ends::OsError;
pub use crate::environment::{BootId, Driver};
pub use crate::pcapng::Tag;
use crate::request::Mode;

/// The samples of one read of the clock of the card, of which the narrowest counts. The number is
/// a choice: one sample can be held up, and only one needs to be as exact as TOR-CAPAG-032 asks.
pub const CLOCK_SAMPLES: usize = 5;

/// The hex digits of a PCI vendor or device id (TOR-CAPAG-007, TOR-TXCAP-105).
pub const PCI_ID_DIGITS: usize = 4;

/// The ids that name the model of a card (TOR-CAPAG-007).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PciIds {
    /// The id of the vendor.
    pub vendor: u16,
    /// The id of the device.
    pub device: u16,
}

impl fmt::Display for PciIds {
    /// As the configuration file and the capture name a card, such as `8086:1521`.
    ///
    /// Implements: TOR-CAPAG-007
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let PciIds { vendor, device } = self;
        write!(f, "{vendor:0PCI_ID_DIGITS$x}:{device:0PCI_ID_DIGITS$x}")
    }
}

/// The state of an interface as the kernel gives it (TOR-CAPAG-011, TOR-CAPAG-017).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LinkState {
    /// Its index.
    pub index: i32,
    /// Whether it is administratively up.
    pub up: bool,
    /// How many ask for promiscuous mode on it.
    pub promiscuity: u32,
    /// Whether an XDP program is attached to it.
    pub xdp: bool,
}

/// One read of the loss count and, after it, of the carrier (TOR-CAPAG-027).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LinkRead {
    /// The loss count, `carrier_down_count`.
    pub count: u64,
    /// Whether the carrier is present.
    pub carrier: bool,
    /// The clock just before the read of the count.
    pub before_ns: u64,
    /// The clock just after the read of the count.
    pub after_ns: u64,
    /// The clock just after the read of the carrier.
    pub carrier_after_ns: u64,
}

/// Whether the card gave its counters anew for a read of them (TOR-CAPAG-034).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refresh {
    /// It did.
    Done,
    /// The carrier was absent before or after the counters.
    NoCarrier,
    /// The loss count was another one after the counters than before them.
    CountChanged,
    /// The link speed was not known after the counters.
    SpeedUnknown,
}

impl Refresh {
    /// Judges a read of the counters by the link reads just before and just after it and by whether
    /// the link speed, read last, is known.
    ///
    /// # Errors
    /// The second loss count is below the first: the count is not one that only rises, and
    /// [`CardRead`] keeps the second alone (TOR-CAPAG-021).
    ///
    /// Implements: TOR-CAPAG-021, TOR-CAPAG-034
    pub fn of(before: &LinkRead, after: &LinkRead, speed_known: bool) -> Result<Refresh, OsError> {
        if after.count < before.count {
            return Err(OsError {
                what: "loss count of the interface".to_owned(),
                why: format!(
                    "it fell from {} to {} within one read of the counters",
                    before.count, after.count
                ),
            });
        }
        Ok(if !(before.carrier && after.carrier) {
            Refresh::NoCarrier
        } else if after.count != before.count {
            Refresh::CountChanged
        } else if !speed_known {
            Refresh::SpeedUnknown
        } else {
            Refresh::Done
        })
    }
}

/// One read of the counters of the card with what shows that they are fresh (TOR-CAPAG-020,
/// TOR-CAPAG-034).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CardRead {
    /// `rx_missed_errors`: the frames the card had no buffer for.
    pub missed: u64,
    /// `rx_errors`: the damaged frames the statistics count.
    pub errors: u64,
    /// RFC of the register dump: the short frames with a bad FCS.
    pub rfc: u32,
    /// RJC of the register dump: the long frames with a bad FCS.
    pub rjc: u32,
    /// `tx_timeout_count`: the restarts of the port at a frame queued (TOR-CAPAG-032).
    pub tx_timeouts: u64,
    /// The loss count and the carrier, read after the register dump.
    pub link: LinkRead,
    /// Whether the counters are fresh from the card.
    pub refresh: Refresh,
    /// The clock just before the whole read.
    pub before_ns: u64,
    /// The clock just after the whole read.
    pub after_ns: u64,
}

/// One sample of the clock of the card between two of the host (TOR-CAPAG-032).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClockSample {
    /// The clock of the host just before.
    pub host_before_ns: u64,
    /// The clock of the card.
    pub card_ns: u64,
    /// The clock of the host just after.
    pub host_after_ns: u64,
}

/// The time stamp the socket gives with a frame (TOR-CAPAG-016, TOR-CAPAG-023).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stamp {
    /// The raw stamp of the card, in ns.
    RawHardware(u64),
    /// The stamp of the kernel, in ns.
    Software(u64),
    /// Neither of the two.
    None,
}

/// A frame in the socket (TOR-CAPAG-022, TOR-CAPAG-026).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Frame<'a> {
    /// Its stamp.
    pub stamp: Stamp,
    /// The VLAN tag the kernel took out of it.
    pub tag: Option<Tag>,
    /// Its length as received, without that tag.
    pub wire_bytes: u32,
    /// The bytes delivered, fewer than `wire_bytes` when the frame was cut.
    pub data: &'a [u8],
}

/// A setting of the interface that a recording needs (TOR-CAPAG-017).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Setting {
    /// One receive queue.
    Queues,
    /// Generic receive offload off.
    Gro,
    /// Large receive offload off.
    Lro,
    /// VLAN stripping off.
    VlanStrip,
    /// The FCS not delivered.
    RxFcs,
    /// Damaged frames not delivered.
    RxAll,
    /// Receive packet steering off in every receive queue.
    RpsCpus,
    /// Receive flow steering off in every receive queue.
    RpsFlowCnt,
}

/// Everything the recorder asks of the system: the facts and settings of the one interface, its
/// socket, the clocks and the stop request. A call that a signal interrupts is made again; that is
/// no error (TOR-CAPAG-021).
#[expect(
    clippy::missing_errors_doc,
    reason = "every error is the answer of the system to the one thing the method asks"
)]
pub trait System {
    /// The clock that times the reads.
    fn now_ns(&self) -> u64;
    /// The clock of the host in which [`System::clock`] gives its times.
    fn raw_ns(&mut self) -> Result<u64, OsError>;
    /// Waits for `ns`.
    fn sleep_ns(&mut self, ns: u64);

    /// The PCI ids of the interface; `None` when it has no PCI device.
    fn pci_ids(&mut self) -> Result<Option<PciIds>, OsError>;
    /// The state of the interface; `None` when it does not exist. An interface made again under the
    /// same name since the first call is an error.
    fn link_state(&mut self) -> Result<Option<LinkState>, OsError>;
    /// The number of virtual functions of the card.
    fn virtual_functions(&mut self) -> Result<u32, OsError>;
    /// The driver of the interface.
    fn driver(&mut self) -> Result<Driver, OsError>;
    /// The bytes of `/etc/os-release`.
    fn os_release(&mut self) -> Result<Vec<u8>, OsError>;
    /// The release of the kernel (`uname -r`).
    fn kernel_release(&mut self) -> Result<String, OsError>;
    /// The id of this boot of the host.
    fn boot_id(&mut self) -> Result<BootId, OsError>;
    /// Whether `setting` is as a recording needs it.
    fn is_right(&mut self, setting: Setting) -> Result<bool, OsError>;
    /// Makes `setting` of a card of `driver` as a recording needs it. Only a new read shows whether
    /// it is.
    fn correct(&mut self, driver: KnownDriver, setting: Setting) -> Result<(), OsError>;
    /// Asks the card to stamp every frame it receives. An error: the system does not grant it.
    fn set_stamp_filter_all(&mut self) -> Result<(), OsError>;
    /// Whether the card stamps every frame it receives.
    fn stamp_filter_is_all(&mut self) -> Result<bool, OsError>;

    /// Opens the socket, which receives nothing before [`System::bind`].
    fn open_socket(&mut self) -> Result<(), OsError>;
    /// Asks for promiscuous mode of the interface as long as the socket is open.
    fn ask_promiscuous(&mut self) -> Result<(), OsError>;
    /// Asks for the stamps of `mode` with each frame. The kernel begins to make its own stamps, those
    /// of mode host, a little later.
    fn ask_stamps(&mut self, mode: Mode) -> Result<(), OsError>;
    /// Makes the ring in which the socket keeps the frames.
    fn make_ring(&mut self) -> Result<(), OsError>;
    /// Asks the socket to ignore the frames the host sends; whether it does, read back.
    fn ignore_outgoing(&mut self) -> Result<bool, OsError>;
    /// Binds the socket to the interface for all frames: from here on it receives. An interface that
    /// is down is no error here, only of the socket.
    fn bind(&mut self) -> Result<(), OsError>;

    /// Whether the stop request has come.
    fn stop_requested(&mut self) -> Result<bool, OsError>;
    /// The number of frames waiting in the ring, at most one lap of it, with those counted before
    /// and not released.
    fn ready(&mut self) -> usize;
    /// The frame at `place` among those that [`System::ready`] counted, from 0, without those
    /// released since.
    fn frame(&self, place: usize) -> Result<Frame<'_>, OsError>;
    /// Gives the slots of the first `count` of these frames back to the kernel.
    fn release(&mut self, count: usize);
    /// Waits for a frame or the stop request, at most `ms`. An error: that of the socket.
    fn wait(&mut self, ms: u32) -> Result<(), OsError>;
    /// The frames the socket has dropped since the last call.
    fn drops(&mut self) -> Result<u32, OsError>;
    /// The error the socket holds, as an error; reading it clears it.
    fn socket_error(&mut self) -> Result<(), OsError>;
    /// Reads the loss count and the carrier.
    fn link(&mut self) -> Result<LinkRead, OsError>;
    /// Reads the counters of the card of `driver` with what shows that they are fresh.
    fn card(&mut self, driver: KnownDriver) -> Result<CardRead, OsError>;
    /// Reads the count of transmit timeouts of `driver` alone.
    fn tx_timeouts(&mut self, driver: KnownDriver) -> Result<u64, OsError>;
    /// Reads the clock of the card between two reads of that of the host, several times.
    fn clock(&mut self) -> Result<[ClockSample; CLOCK_SAMPLES], OsError>;
}

#[cfg(test)]
mod tests;
