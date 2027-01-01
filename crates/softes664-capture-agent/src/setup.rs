// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The set-up of a recording in the order of TOR-CAPAG-024, made while the socket can receive no
//! frame: checks that change nothing, settings, requests of the socket, their read backs, the wait
//! for the link to settle, output file, start reads, and last the bind, which opens the recording
//! window.
//!
//! Input: the request, the system, the output file. Output: what the recording begins with, the
//! file made and still empty, or the refusal, which takes that file away or says that it is still
//! there.
//!
//! (TOR-CAPAG-003, 006 to 008, 010 to 015, 017, 019, 020, 024, 027, 032, 033, 035.)

use crate::clock::{CardClock, read_at_once};
use crate::config::Config;
use crate::damage::LossWindows;
use crate::driver::KnownDriver;
use crate::drops::Drops;
use crate::ends::{OsError, Refusal, VERSION};
use crate::environment::{self, BootId, OsRelease};
use crate::losses::Losses;
use crate::output::{self, Output};
use crate::pcapng::{self, Section};
use crate::request::{Mode, Request};
use crate::settings;
use crate::setup_line;
use crate::system::{LinkState, Refresh, System};

/// How long the kernel may take to begin its own stamps, the only ones mode host records
/// (TOR-CAPAG-023), after the socket asked for them: it switches them on in deferred work
/// (`net_enable_timestamp`). The kernel names no bound, so the number is a choice; a frame that
/// still came without its stamp would abort the recording.
const KERNEL_STAMPS_WAIT_NS: u64 = 100_000_000;
/// The longest wait for the carrier: it came 1.38 to 2.01 s after the stamp filter was set in 12
/// measured starts.
const CARRIER_WAIT_NS: u64 = 3_000_000_000;
/// How long the carrier has to be present before the window opens, a choice: in captures under
/// traffic the first frame came 17 to 24 ms after the carrier, so it and the damage of the link
/// coming up stay out of the window. A VL that sends has a frame within its BAG, at most 128 ms.
const SETTLED_AFTER_NS: u64 = 1_000_000_000;
/// The longest wait in all, for a link that comes and goes.
const LINK_WAIT_NS: u64 = CARRIER_WAIT_NS + SETTLED_AFTER_NS;
/// The time between two looks at the carrier and for the stop request.
const LOOK_EVERY_NS: u64 = 10_000_000;

/// A recording whose window is open and in which nothing is written yet.
#[derive(Debug)]
pub struct Recording {
    /// The mode obtained: the stamp every frame must have.
    pub mode: Mode,
    /// The driver of the card, which the reads of its counters need.
    pub driver: KnownDriver,
    /// The first two blocks of the file, to be written before the first frame.
    pub first_blocks: Vec<u8>,
    /// The drops of the socket since the bind.
    pub drops: Drops,
    /// The losses of the link since the start read.
    pub losses: Losses,
    /// The counters of the card since the start read.
    pub windows: LossWindows,
    /// The clock of the card since the start read; none in mode host.
    pub clock: Option<CardClock>,
    /// The boot of the host; there in mode adapter, whose file names it.
    pub boot: Option<BootId>,
    /// Whether the start read found the carrier absent, at either of its two looks.
    pub carrier_absent: bool,
    /// The clock before the start reads of the card and its clock: the next are timed from it.
    pub start_read_ns: u64,
}

/// What the checks before any change found.
struct Facts {
    config: Config,
    /// The card, as the configuration file names it.
    card: String,
    /// Its driver.
    driver: KnownDriver,
    /// The environment, as the capture names it.
    system: String,
    /// The boot of the host; none when mode host is requested, whose file does not name it.
    boot: Option<BootId>,
}

/// What the system answered to the requests of the socket.
struct Granted {
    /// Whose stamps the frames get.
    mode: Mode,
    /// Why the card gives none, when it was asked and refused.
    no_adapter: Option<OsError>,
    ignores_outgoing: bool,
}

/// What the read backs confirmed.
struct Obtained {
    mode: Mode,
    /// Of the line of the configuration file used.
    timebase_ppb: u32,
    first_blocks: Vec<u8>,
}

/// Makes the set-up of `request` and opens the recording window.
///
/// # Errors
/// The first cause to refuse; the output file, once made, is taken away again.
///
/// Implements: TOR-CAPAG-003, TOR-CAPAG-024, TOR-CAPAG-033
pub fn make(
    request: &Request,
    system: &mut impl System,
    output: &mut impl Output,
) -> Result<Recording, Refusal> {
    let facts = check(request, system, output)?;
    settings::make(facts.driver, system)?;
    let granted = open_socket(request.mode, system)?;
    let obtained = read_back(request, &facts, granted, system)?;
    wait_for_link(system)?;
    let refusal = |error| output::refusal(&request.output, &error);
    output.create().map_err(refusal)?;
    open_window(obtained, facts, system).map_err(|cause| match output.remove() {
        Ok(()) => cause,
        Err(error) => Refusal::FileLeft {
            cause: Box::new(cause),
            error: OsError::of_file("removal of", &request.output, &error),
        },
    })
}

/// The checks that change nothing.
///
/// Implements: TOR-CAPAG-006, TOR-CAPAG-007, TOR-CAPAG-011, TOR-CAPAG-014, TOR-CAPAG-017,
/// TOR-CAPAG-033, TOR-CAPAG-035
fn check(
    request: &Request,
    system: &mut impl System,
    output: &mut impl Output,
) -> Result<Facts, Refusal> {
    let interface = || request.interface.clone();
    let config = Config::read(&request.config)?;
    let os = system.os_release().map_err(Refusal::OsReleaseUnread)?;
    let kernel_release = system.kernel_release().map_err(Refusal::SetUp)?;
    // The mode is not known yet: without one in the request it has to be there as well.
    let boot = match request.mode {
        Some(Mode::Host) => None,
        Some(Mode::Adapter) | None => Some(system.boot_id().map_err(Refusal::BootIdUnread)?),
    };
    let state = link_state(request, system)?;
    let ids = system.pci_ids().map_err(Refusal::SetUp)?;
    let ids = ids.ok_or_else(|| Refusal::NoPciDevice {
        interface: interface(),
    })?;
    if !state.up {
        return Err(Refusal::InterfaceDown {
            interface: interface(),
        });
    }
    if state.xdp {
        return Err(Refusal::XdpProgram {
            interface: interface(),
        });
    }
    let driver = system.driver().map_err(Refusal::SetUp)?;
    let known = KnownDriver::of(&driver.name).ok_or_else(|| Refusal::OtherDriver {
        interface: interface(),
        driver: driver.name.clone(),
    })?;
    let count = system.virtual_functions().map_err(Refusal::SetUp)?;
    if count > 0 {
        return Err(Refusal::VirtualFunctions {
            interface: interface(),
            count,
        });
    }
    let refusal = |error| output::refusal(&request.output, &error);
    output.look().map_err(refusal)?;
    Ok(Facts {
        config,
        card: ids.to_string(),
        driver: known,
        system: environment::shb_os(&OsRelease::decode(&os), &kernel_release, &driver),
        boot,
    })
}

/// The state of the interface, which has to exist.
///
/// Implements: TOR-CAPAG-011
fn link_state(request: &Request, system: &mut impl System) -> Result<LinkState, Refusal> {
    let state = system.link_state().map_err(Refusal::SetUp)?;
    state.ok_or_else(|| Refusal::NoInterface {
        interface: request.interface.clone(),
    })
}

/// Opens the socket and makes its requests; nothing is judged yet. The stamps are those of the
/// card, unless mode host is `requested` or the system does not grant them, for any reason.
///
/// Implements: TOR-CAPAG-008, TOR-CAPAG-011, TOR-CAPAG-015, TOR-CAPAG-024
fn open_socket(requested: Option<Mode>, system: &mut impl System) -> Result<Granted, Refusal> {
    system.open_socket().map_err(Refusal::SetUp)?;
    system.ask_promiscuous().map_err(Refusal::SetUp)?;
    let (mode, no_adapter) = if requested == Some(Mode::Host) {
        (Mode::Host, None)
    } else {
        match system.set_stamp_filter_all() {
            Ok(()) => (Mode::Adapter, None),
            Err(error) => (Mode::Host, Some(error)),
        }
    };
    system.ask_stamps(mode).map_err(Refusal::SetUp)?;
    if mode == Mode::Host {
        system.sleep_ns(KERNEL_STAMPS_WAIT_NS);
    }
    system.make_ring().map_err(Refusal::SetUp)?;
    Ok(Granted {
        mode,
        no_adapter,
        ignores_outgoing: system.ignore_outgoing().map_err(Refusal::SetUp)?,
    })
}

/// Judges what was `granted`: the mode, its line of the configuration file, promiscuous mode, the
/// stamp filter and the outgoing frames. Makes the first two blocks, which can still refuse the
/// recording here.
///
/// Implements: TOR-CAPAG-008, TOR-CAPAG-010, TOR-CAPAG-011, TOR-CAPAG-012, TOR-CAPAG-013,
/// TOR-CAPAG-015, TOR-CAPAG-017
fn read_back(
    request: &Request,
    facts: &Facts,
    granted: Granted,
    system: &mut impl System,
) -> Result<Obtained, Refusal> {
    let interface = || request.interface.clone();
    let Granted {
        mode,
        mut no_adapter,
        ignores_outgoing,
    } = granted;
    if request.mode == Some(Mode::Adapter)
        && let Some(error) = no_adapter.take()
    {
        return Err(Refusal::NoAdapter(error));
    }
    let line = facts.config.line_of(&facts.card, mode);
    let line = line.ok_or_else(|| Refusal::NoConfigLine {
        card: facts.card.clone(),
        mode,
        no_adapter,
    })?;
    if link_state(request, system)?.promiscuity == 0 {
        return Err(Refusal::NotPromiscuous {
            interface: interface(),
        });
    }
    if mode == Mode::Adapter && !system.stamp_filter_is_all().map_err(Refusal::SetUp)? {
        return Err(Refusal::StampFilter {
            interface: interface(),
        });
    }
    if !ignores_outgoing {
        return Err(Refusal::OutgoingNotIgnored);
    }
    let first_blocks = pcapng::first_blocks(&Section {
        interface: &request.interface,
        card: &facts.card,
        system: &facts.system,
        set_up: &setup_line::text(line, VERSION, &facts.config.sha256),
    })?;
    Ok(Obtained {
        mode,
        timebase_ppb: line.timebase_ppb,
        first_blocks,
    })
}

/// Waits until the link has settled: for the carrier, and once it is read present until it has been
/// so for [`SETTLED_AFTER_NS`]. A link that does not come is no refusal, and neither is one that
/// does not settle: the wait then ends after [`CARRIER_WAIT_NS`], or [`LINK_WAIT_NS`] when the
/// carrier was present before. A read that fails refuses as the start read of the same values does.
///
/// Implements: TOR-CAPAG-003, TOR-CAPAG-024
fn wait_for_link(system: &mut impl System) -> Result<(), Refusal> {
    let mut end_ns = system.now_ns().saturating_add(CARRIER_WAIT_NS);
    let latest_ns = system.now_ns().saturating_add(LINK_WAIT_NS);
    // The loss count since the carrier is present; one that rose shows a loss between two looks.
    let mut present = None;
    loop {
        if system.stop_requested().map_err(Refusal::SetUp)? {
            return Err(Refusal::Stopped);
        }
        let link = system.link().map_err(Refusal::StartRead)?;
        let now_ns = system.now_ns();
        let is_present = link.carrier.then_some(link.count);
        if is_present != present {
            present = is_present;
            end_ns = match present {
                Some(_) => now_ns.saturating_add(SETTLED_AFTER_NS).min(latest_ns),
                None => latest_ns,
            };
        }
        let left_ns = end_ns.saturating_sub(now_ns);
        if left_ns == 0 {
            return Ok(());
        }
        system.sleep_ns(left_ns.min(LOOK_EVERY_NS));
    }
}

/// Makes the start reads and, unless the stop request has come, the bind.
///
/// Implements: TOR-CAPAG-003, TOR-CAPAG-019, TOR-CAPAG-020, TOR-CAPAG-024, TOR-CAPAG-027,
/// TOR-CAPAG-032
fn open_window(
    obtained: Obtained,
    facts: Facts,
    system: &mut impl System,
) -> Result<Recording, Refusal> {
    let driver = facts.driver;
    let start_read_ns = system.now_ns();
    let card = system.card(driver).map_err(Refusal::StartRead)?;
    let windows = LossWindows::new(&card).ok_or(Refusal::CountersTooLarge)?;
    let clock = match obtained.mode {
        Mode::Adapter => {
            let clock = start_clock(driver, card.tx_timeouts, obtained.timebase_ppb, system);
            Some(clock.map_err(Refusal::StartRead)?)
        }
        Mode::Host => None,
    };
    if system.stop_requested().map_err(Refusal::SetUp)? {
        return Err(Refusal::Stopped);
    }
    let bind_ns = system.now_ns();
    system.bind().map_err(Refusal::Bind)?;
    Ok(Recording {
        mode: obtained.mode,
        driver,
        first_blocks: obtained.first_blocks,
        drops: Drops::new(bind_ns),
        losses: Losses::new(&card.link),
        windows,
        clock,
        boot: facts.boot,
        carrier_absent: card.refresh == Refresh::NoCarrier,
        start_read_ns,
    })
}

/// The start read of the clock of the card of `driver`, made again at once until a sample is good.
///
/// Implements: TOR-CAPAG-032
fn start_clock(
    driver: KnownDriver,
    tx_timeouts: u64,
    timebase_ppb: u32,
    system: &mut impl System,
) -> Result<CardClock, OsError> {
    // The clock of the program before the good read.
    let mut before_ns = system.now_ns();
    let reading = read_at_once(driver, || {
        before_ns = system.now_ns();
        system.clock()
    })?;
    Ok(CardClock::new(
        driver,
        reading,
        tx_timeouts,
        timebase_ppb,
        before_ns,
    ))
}

#[cfg(test)]
mod tests;
