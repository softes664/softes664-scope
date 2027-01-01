// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The system as the recorder meets it: [`System`] by the calls of Linux (TOR-CAPAG-003, 007, 008,
//! 011, 014 to 017, 019 to 028, 032, 034 and 035, each named by the function that builds it).
//!
//! Input: the name of the interface and the stop request. The facts of the interface come from
//! rtnetlink, the requests to its driver and `/sys`; no call runs another program.

use std::io;
use std::os::fd::OwnedFd;
use std::path::Path;

use super::clock::{ClockDevice, ProgramClock, raw_ns, sleep_ns};
use super::ring::Ring;
use super::{StopRequest, ioctl, route, socket};
use crate::card::{Access, Card};
use crate::driver::KnownDriver;
use crate::ends::OsError;
use crate::ethtool::Request;
use crate::netlink;
use crate::request::Mode;
use crate::sysfs::{LinkFiles, Steering, Sysfs};
use crate::system::{
    BootId, CLOCK_SAMPLES, CardRead, ClockSample, Driver, Frame, LinkRead, LinkState, PciIds,
    Setting, System,
};

/// The questions about one interface of this system.
#[derive(Debug)]
struct Port {
    interface: String,
    clock: ProgramClock,
    files: Sysfs,
    /// The socket for the questions.
    route: OwnedFd,
    /// The number of the last question to rtnetlink.
    sequence: u32,
    link: Option<LinkFiles>,
    card_clock: Option<ClockDevice>,
}

/// One interface of this system.
#[derive(Debug)]
pub struct Linux {
    port: Port,
    card: Card,
    stop: StopRequest,
    ring: Option<Ring>,
    socket: Option<OwnedFd>,
}

/// The failure of the work `what`.
fn failed(what: &str) -> impl Fn(io::Error) -> OsError {
    move |error| OsError {
        what: what.to_owned(),
        why: error.to_string(),
    }
}

/// `part`, which another call has to have made.
fn made<'a, T>(part: Option<&'a T>, what: &str) -> Result<&'a T, OsError> {
    part.ok_or_else(|| OsError {
        what: what.to_owned(),
        why: "there is none yet".to_owned(),
    })
}

impl Port {
    /// The files of the loss count and the carrier, opened once: they stay with the interface.
    fn link_files(&mut self) -> Result<&LinkFiles, OsError> {
        if self.link.is_none() {
            self.link = Some(self.files.open_link()?);
        }
        made(self.link.as_ref(), "files of the link")
    }
}

impl Access for Port {
    fn now_ns(&self) -> u64 {
        self.clock.now_ns()
    }

    fn ask(&mut self, what: &str, mut request: Request) -> Result<Request, OsError> {
        ioctl::ask_driver(&self.route, &self.interface, &mut request).map_err(failed(what))?;
        Ok(request)
    }

    /// Implements: TOR-CAPAG-011, TOR-CAPAG-017
    fn state(&mut self) -> Result<Option<LinkState>, OsError> {
        self.sequence = self.sequence.wrapping_add(1);
        let request = netlink::link_request(&self.interface, self.sequence);
        let answer = route::ask(&self.route, &request).map_err(failed("state of the interface"))?;
        netlink::link_state(&answer, &self.interface, self.sequence)
    }

    /// Implements: TOR-CAPAG-027
    fn loss_count(&mut self) -> Result<u64, OsError> {
        self.link_files()?.count()
    }

    /// Implements: TOR-CAPAG-027, TOR-CAPAG-028
    fn carrier(&mut self) -> Result<bool, OsError> {
        self.link_files()?.carrier()
    }

    /// Implements: TOR-CAPAG-017
    fn steering_is_off(&mut self, steering: Steering) -> Result<bool, OsError> {
        self.files.steering_is_off(steering)
    }

    /// Implements: TOR-CAPAG-017
    fn switch_steering_off(&mut self, steering: Steering) -> Result<(), OsError> {
        self.files.switch_steering_off(steering)
    }

    /// Implements: TOR-CAPAG-032
    fn read_clock(&mut self, index: u32) -> Result<[ClockSample; CLOCK_SAMPLES], OsError> {
        if self.card_clock.is_none() {
            self.card_clock = Some(ClockDevice::open(index)?);
        }
        made(self.card_clock.as_ref(), "clock of the card")?.read()
    }
}

impl Linux {
    /// The interface `interface`; nothing is asked of it yet.
    ///
    /// # Errors
    /// The system gives no socket for the questions about it.
    pub fn new(interface: &str, stop: StopRequest) -> Result<Linux, OsError> {
        Ok(Linux {
            port: Port {
                interface: interface.to_owned(),
                clock: ProgramClock::begin(),
                files: Sysfs::new(Path::new("/"), interface),
                route: route::open().map_err(failed("socket of rtnetlink"))?,
                sequence: 0,
                link: None,
                card_clock: None,
            },
            card: Card::default(),
            stop,
            ring: None,
            socket: None,
        })
    }

    /// The packet socket.
    fn socket(&self) -> Result<&OwnedFd, OsError> {
        made(self.socket.as_ref(), "packet socket")
    }
}

impl System for Linux {
    fn now_ns(&self) -> u64 {
        self.port.now_ns()
    }

    /// Implements: TOR-CAPAG-036
    fn raw_ns(&mut self) -> Result<u64, OsError> {
        raw_ns()
    }

    fn sleep_ns(&mut self, ns: u64) {
        sleep_ns(ns);
    }

    /// Implements: TOR-CAPAG-007
    fn pci_ids(&mut self) -> Result<Option<PciIds>, OsError> {
        self.port.files.pci_ids()
    }

    /// Implements: TOR-CAPAG-011, TOR-CAPAG-017
    fn link_state(&mut self) -> Result<Option<LinkState>, OsError> {
        self.card.state(&mut self.port)
    }

    /// Implements: TOR-CAPAG-011
    fn virtual_functions(&mut self) -> Result<u32, OsError> {
        self.port.files.virtual_functions()
    }

    /// Implements: TOR-CAPAG-011, TOR-CAPAG-014
    fn driver(&mut self) -> Result<Driver, OsError> {
        Card::driver(&mut self.port)
    }

    /// Implements: TOR-CAPAG-014
    fn os_release(&mut self) -> Result<Vec<u8>, OsError> {
        self.port.files.os_release()
    }

    /// Implements: TOR-CAPAG-014
    fn kernel_release(&mut self) -> Result<String, OsError> {
        self.port.files.kernel_release()
    }

    /// Implements: TOR-CAPAG-035
    fn boot_id(&mut self) -> Result<BootId, OsError> {
        self.port.files.boot_id()
    }

    /// Implements: TOR-CAPAG-017
    fn is_right(&mut self, setting: Setting) -> Result<bool, OsError> {
        Card::is_right(&mut self.port, setting)
    }

    /// Implements: TOR-CAPAG-017
    fn correct(&mut self, driver: KnownDriver, setting: Setting) -> Result<(), OsError> {
        Card::correct(&mut self.port, driver, setting)
    }

    /// Implements: TOR-CAPAG-008, TOR-CAPAG-015
    fn set_stamp_filter_all(&mut self) -> Result<(), OsError> {
        Card::set_stamp_filter_all(&mut self.port)
    }

    /// Implements: TOR-CAPAG-015
    fn stamp_filter_is_all(&mut self) -> Result<bool, OsError> {
        Card::stamp_filter_is_all(&mut self.port)
    }

    /// Implements: TOR-CAPAG-024
    fn open_socket(&mut self) -> Result<(), OsError> {
        self.socket = Some(socket::open_packet().map_err(failed("packet socket"))?);
        Ok(())
    }

    /// Implements: TOR-CAPAG-011
    fn ask_promiscuous(&mut self) -> Result<(), OsError> {
        let index = self.card.index()?;
        socket::ask_promiscuous(self.socket()?, index).map_err(failed("promiscuous mode"))
    }

    /// Implements: TOR-CAPAG-008, TOR-CAPAG-016, TOR-CAPAG-023
    fn ask_stamps(&mut self, mode: Mode) -> Result<(), OsError> {
        socket::ask_stamps(self.socket()?, mode).map_err(failed("stamps of the socket"))
    }

    /// Implements: TOR-CAPAG-025, TOR-CAPAG-026
    fn make_ring(&mut self) -> Result<(), OsError> {
        let socket = self.socket()?;
        socket::make_ring(socket).map_err(failed("ring of the socket"))?;
        self.ring = Some(Ring::map(socket).map_err(failed("memory of the ring"))?);
        Ok(())
    }

    /// Implements: TOR-CAPAG-017
    fn ignore_outgoing(&mut self) -> Result<bool, OsError> {
        socket::ignore_outgoing(self.socket()?).map_err(failed("ignoring outgoing frames"))
    }

    /// Implements: TOR-CAPAG-024
    fn bind(&mut self) -> Result<(), OsError> {
        let index = self.card.index()?;
        socket::bind(self.socket()?, index).map_err(failed("bind to the interface"))
    }

    /// Implements: TOR-CAPAG-003
    fn stop_requested(&mut self) -> Result<bool, OsError> {
        self.stop.came()
    }

    /// Implements: TOR-CAPAG-022, TOR-CAPAG-027
    fn ready(&mut self) -> usize {
        self.ring.as_mut().map_or(0, Ring::take)
    }

    /// Implements: TOR-CAPAG-022
    fn frame(&self, place: usize) -> Result<Frame<'_>, OsError> {
        made(self.ring.as_ref(), "ring of the socket")?.frame(place)
    }

    /// Implements: TOR-CAPAG-022
    fn release(&mut self, count: usize) {
        if let Some(ring) = &mut self.ring {
            ring.release(count);
        }
    }

    /// Implements: TOR-CAPAG-021, TOR-CAPAG-027
    fn wait(&mut self, ms: u32) -> Result<(), OsError> {
        socket::wait(self.socket()?, &self.stop, ms).map_err(failed("wait for a frame"))
    }

    /// Implements: TOR-CAPAG-019
    fn drops(&mut self) -> Result<u32, OsError> {
        socket::drops(self.socket()?).map_err(failed("drops of the socket"))
    }

    /// Implements: TOR-CAPAG-021
    fn socket_error(&mut self) -> Result<(), OsError> {
        socket::held_error(self.socket()?).map_err(failed("packet socket"))
    }

    /// Implements: TOR-CAPAG-027, TOR-CAPAG-028
    fn link(&mut self) -> Result<LinkRead, OsError> {
        Card::link(&mut self.port)
    }

    /// Implements: TOR-CAPAG-020, TOR-CAPAG-021, TOR-CAPAG-034
    fn card(&mut self, driver: KnownDriver) -> Result<CardRead, OsError> {
        self.card.read(&mut self.port, driver)
    }

    /// Implements: TOR-CAPAG-032
    fn tx_timeouts(&mut self, driver: KnownDriver) -> Result<u64, OsError> {
        self.card.tx_timeouts(&mut self.port, driver)
    }

    /// Implements: TOR-CAPAG-032
    fn clock(&mut self) -> Result<[ClockSample; CLOCK_SAMPLES], OsError> {
        self.card.clock(&mut self.port)
    }
}
