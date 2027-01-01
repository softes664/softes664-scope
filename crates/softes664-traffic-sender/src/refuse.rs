// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! What refuses a sending (TOR-CAPAG-037, TOR-CAPAG-039). Before anything is changed: the request
//! against the installation and the configuration file, then the ports as they are; [`look`] only
//! reads, and the first ground found is the one named; and the files against the request and each other
//! ([`read_files`]). Then what goes wrong before the first frame ([`mod@crate::run`]).

use std::fmt;
use std::time::Duration;

use scope_file::traffic::{self, Frame, TrafficError};
use softes664_capture_agent::config::{Config, Sending};
use softes664_capture_agent::ends::{self, OsError};
use softes664_capture_agent::sha256;
use softes664_capture_agent::system::PciIds;

use crate::host::{Host, PacketSocket, Qdisc};
use crate::kernel::{self, Part};
use crate::port;
use crate::proto::Network;
use crate::request::{BadRequest, Request};
use crate::send::{LEAST_LEAD_NS, Outgoing, lead_ns};

/// The speeds that can be asked for, in Mb/s.
pub const SPEEDS_MBPS: [u32; 2] = [10, 100];
/// The most ports of a sending, one for each network.
pub const MOST_PORTS: usize = 2;
/// The transmit queues a port needs: one for the frames of the file, one for everything else.
pub const QUEUES_NEEDED: u32 = 2;
/// How long the link of a port with a fixed speed may take to come: right after a sending or a recording it
/// is still on its way.
const LINK_WITHIN: Duration = Duration::from_secs(10);

/// Why nothing is sent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    /// There is no whole request.
    Request(BadRequest),
    /// The configuration file cannot be read or is not of its form.
    Config(ends::Refusal),
    /// The folder of the program cannot be used, or the notes in it.
    RunFolder(OsError),
    /// Another sending or a put-back runs.
    Busy,
    /// This was changed by an earlier run and cannot be put back.
    NotPutBack(Vec<String>),
    /// The speed is none that can be asked for.
    Speed(u32),
    /// Not one or two ports.
    PortCount(usize),
    /// A port is named twice.
    Twice(String),
    /// Something is in the way at a port.
    Port {
        /// The name of its interface.
        port: String,
        /// What it is.
        why: PortRefusal,
    },
    /// The file for a port is no traffic file.
    NoTrafficFile {
        /// The name of its interface.
        port: String,
        /// What is wrong with it.
        why: TrafficError,
    },
    /// The file for a port is made for another speed, in Mb/s.
    FileSpeed {
        /// The name of its interface.
        port: String,
        /// The speed of the file.
        file: u32,
        /// The one asked for.
        asked: u32,
    },
    /// The frames of the file for a port follow each other so closely that the card cannot have each of them
    /// in time.
    TooDense {
        /// The name of its interface.
        port: String,
        /// The number of the frame with the least lead, from 1.
        frame: usize,
        /// That lead, in us, rounded down.
        lead_us: i64,
    },
    /// The two files do not belong together.
    NoPair(NoPair),
    /// The packet sockets of the machine cannot be read.
    SocketsUnread(OsError),
    /// The frames cannot be sent with a real-time priority.
    NoRealTime(OsError),
    /// The memory of the program can be paged out.
    MemoryNotLocked(OsError),
    /// The links are there, and in this time the clocks of the ports did not run evenly for long enough.
    UnevenClocks(Duration),
    /// The caller has said nothing for so long after `ready`.
    Silence(Duration),
    /// This program itself has failed.
    Failed(String),
}

/// In what two files differ that belong together, or do not differ.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NoPair {
    /// Both are for this network.
    Network(Network),
    /// The configuration tables they were made from.
    Table,
    /// The scenarios they were made from.
    Scenario,
    /// The numbers of schedule periods.
    Periods([u64; 2]),
    /// The programs that made them, or their versions.
    Tool([String; 2]),
}

/// What is in the way at a port.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PortRefusal {
    /// The installation does not name it; it names these.
    NotInstalled(Vec<String>),
    /// There is no such interface.
    Absent,
    /// It has no PCI card.
    NoCard,
    /// The configuration file has no line for sending for its card.
    NoLine(PciIds),
    /// The line of its card says that it cannot send at given times.
    CannotSend(PciIds),
    /// Its card may be put to sleep.
    MaySleep,
    /// The capture agent may be recording on it.
    Recorded,
    /// A program takes every frame on it, or on every port.
    Watched,
    /// Somebody has set this qdisc.
    OtherQdisc(Qdisc),
    /// Its card can give it only so many transmit queues.
    TooFewQueues(u32),
    /// Its speed is fixed and the card does not tell it.
    SpeedNotTold,
    /// The same, as it is switched off.
    SwitchedOff,
    /// What has to be known of it cannot be read.
    Unread(OsError),
    /// What it was like cannot be noted, so nothing of it was changed.
    NotNoted(OsError),
    /// A setting was refused.
    NotSet(OsError),
    /// This setting was not refused, and is not there.
    NotTaken(&'static str),
    /// It has no link at this speed, in Mb/s.
    NoLink(u32),
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Refusal::Request(why) => write!(f, "{why}"),
            Refusal::Config(why) => write!(f, "{why}"),
            Refusal::RunFolder(why) => write!(f, "{why}"),
            Refusal::Busy => f.write_str("another sending is under way, or is being put back"),
            Refusal::NotPutBack(left) => write!(
                f,
                "the settings of an earlier sending cannot be put back: {}",
                left.join("; ")
            ),
            Refusal::Speed(speed) => {
                let speeds = SPEEDS_MBPS.map(|speed| speed.to_string()).join(" or ");
                write!(f, "{speed} Mb/s is asked for, not {speeds}")
            }
            Refusal::PortCount(count) => {
                write!(f, "{count} ports are asked for, not 1 to {MOST_PORTS}")
            }
            Refusal::Twice(port) => write!(f, "port {port} is asked for twice"),
            Refusal::Port { port, why } => write!(f, "port {port}: {why}"),
            Refusal::NoTrafficFile { port, why } => {
                write!(f, "the file for port {port} is no traffic file: {why}")
            }
            Refusal::FileSpeed { port, file, asked } => write!(
                f,
                "the file for port {port} is for {file} Mb/s, and {asked} Mb/s is asked for"
            ),
            Refusal::TooDense {
                port,
                frame,
                lead_us,
            } => write!(
                f,
                "the file for port {port} is too dense: its frame {frame} could be with the card only \
                 {lead_us} us before its time, and {} are needed",
                LEAST_LEAD_NS / 1_000
            ),
            Refusal::NoPair(why) => write!(f, "the two files do not belong together: {why}"),
            Refusal::SocketsUnread(why) => {
                write!(f, "whether another program records cannot be told: {why}")
            }
            Refusal::NoRealTime(why) => write!(f, "no real-time priority: {why}"),
            Refusal::MemoryNotLocked(why) => write!(f, "the memory cannot be locked: {why}"),
            Refusal::UnevenClocks(within) => write!(
                f,
                "the clocks of the ports did not run evenly within {} s",
                within.as_secs()
            ),
            Refusal::Silence(within) => {
                let mins = within.as_secs() / 60;
                write!(f, "nothing was said for {mins} min after `ready`")
            }
            Refusal::Failed(why) => write!(f, "the traffic sender itself has failed: {why}"),
        }
    }
}

impl fmt::Display for NoPair {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            NoPair::Network(network) => write!(f, "both are for network {network:?}"),
            NoPair::Table => f.write_str("they are made from different configuration tables"),
            NoPair::Scenario => f.write_str("they are made from different scenarios"),
            NoPair::Periods([a, b]) => write!(f, "they have {a} and {b} schedule periods"),
            NoPair::Tool([a, b]) => write!(f, "they are made by {a} and {b}"),
        }
    }
}

impl fmt::Display for PortRefusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PortRefusal::NotInstalled(ports) => write!(
                f,
                "the sender is not installed for it, only for {}",
                ports.join(" and ")
            ),
            PortRefusal::Absent => f.write_str("there is no such interface"),
            PortRefusal::NoCard => f.write_str("this is no PCI network card"),
            PortRefusal::NoLine(card) => write!(
                f,
                "the configuration file has no line for sending with the card {card}"
            ),
            PortRefusal::CannotSend(card) => write!(
                f,
                "the card {card} cannot send at given times, as the configuration file says"
            ),
            PortRefusal::MaySleep => f.write_str(
                "its card may be put to sleep: write `on` into device/power/control of the port",
            ),
            PortRefusal::Recorded => f.write_str("the capture agent may be recording on it"),
            PortRefusal::Watched => f.write_str("another program takes every frame on it"),
            PortRefusal::OtherQdisc(Qdisc { kind, handle }) => {
                write!(f, "somebody has set a qdisc on it: {kind} {handle}")
            }
            PortRefusal::TooFewQueues(count) => write!(
                f,
                "its card has {count} transmit queues at most, and {QUEUES_NEEDED} are needed"
            ),
            PortRefusal::SpeedNotTold => f.write_str(
                "its speed is fixed and cannot be read without a link, so it could not be put back",
            ),
            PortRefusal::SwitchedOff => f.write_str(
                "it is switched off, and its fixed speed, which has to be put back, cannot be read then",
            ),
            PortRefusal::Unread(why) | PortRefusal::NotSet(why) => write!(f, "{why}"),
            PortRefusal::NotNoted(why) => {
                write!(f, "its settings cannot be noted before a change: {why}")
            }
            PortRefusal::NotTaken(what) => {
                write!(f, "it did not take a setting: {what}")
            }
            PortRefusal::NoLink(speed) => {
                write!(f, "it has no link at {speed} Mb/s, full duplex")
            }
        }
    }
}

impl std::error::Error for Refusal {}

impl Refusal {
    /// That of `port`, because of `why`.
    pub(crate) fn of_port(port: &str, why: PortRefusal) -> Refusal {
        let port = port.to_owned();
        Refusal::Port { port, why }
    }
}

/// What is asked for, as far as it can be refused without the files.
#[derive(Debug, Clone, Copy)]
pub struct Asked<'a> {
    /// The speed of the links in Mb/s.
    pub speed_mbps: u32,
    /// The ports to send on.
    pub ports: &'a [&'a str],
}

/// Looks for a ground to refuse what is `asked`, on a machine where the sender is installed for the
/// ports `installed`, by the lines of `config`. Nothing is changed but this program's own memory,
/// which is locked when nothing else is in the way.
///
/// # Errors
/// The first ground.
///
/// Implements: TOR-CAPAG-037, TOR-CAPAG-039
pub fn look(
    asked: Asked<'_>,
    installed: &[String],
    config: &Config,
    host: &mut impl Host,
) -> Result<(), Refusal> {
    let Asked { speed_mbps, ports } = asked;
    if !SPEEDS_MBPS.contains(&speed_mbps) {
        return Err(Refusal::Speed(speed_mbps));
    }
    if !(1..=MOST_PORTS).contains(&ports.len()) {
        return Err(Refusal::PortCount(ports.len()));
    }
    for (before, port) in ports.iter().enumerate() {
        if ports[..before].contains(port) {
            return Err(Refusal::Twice((*port).to_owned()));
        }
    }
    // All of them before the first look at the machine: a name that is not installed is no path.
    for &port in ports {
        if !installed.iter().any(|own| own == port) {
            let why = PortRefusal::NotInstalled(installed.to_vec());
            return Err(Refusal::of_port(port, why));
        }
    }
    let sockets = host.packet_sockets().map_err(Refusal::SocketsUnread)?;
    for &port in ports {
        look_at_port(port, config, &sockets, host).map_err(|why| Refusal::of_port(port, why))?;
    }
    host.try_real_time().map_err(Refusal::NoRealTime)?;
    host.lock_memory().map_err(Refusal::MemoryNotLocked)
}

/// Reads the files of `request`, which have to be traffic files for the speed asked for, and two of them
/// the two networks of one run. The bytes of each are given back as soon as it is read.
///
/// # Errors
/// The first ground to refuse them.
///
/// Implements: TOR-CAPAG-039
pub fn read_files(request: Request) -> Result<Vec<Outgoing>, Refusal> {
    let asked = request.speed_mbps;
    let mut files = Vec::new();
    for file in request.files {
        let port = file.port;
        let traffic = match traffic::read(&file.bytes) {
            Ok(traffic) => traffic,
            Err(why) => return Err(Refusal::NoTrafficFile { port, why }),
        };
        if traffic.speed_mbps != asked {
            let file = traffic.speed_mbps;
            return Err(Refusal::FileSpeed { port, file, asked });
        }
        if let Some((frame, lead_us)) = too_dense(&traffic.frames) {
            return Err(Refusal::TooDense {
                port,
                frame,
                lead_us,
            });
        }
        files.push(Outgoing {
            port,
            file_sha256: sha256::hex(&sha256::digest(&file.bytes)),
            traffic,
        });
    }
    if let [a, b] = &files[..] {
        belong_together(a, b).map_err(Refusal::NoPair)?;
    }
    Ok(files)
}

/// The number of the frame with the least lead ([`lead_ns`]) and that lead in us, if it is less than every
/// frame has to have.
fn too_dense(frames: &[Frame]) -> Option<(usize, i64)> {
    let leads = (0..frames.len()).map(|place| (lead_ns(frames, place), place));
    let (lead_ns, place) = leads.min()?;
    (lead_ns < LEAST_LEAD_NS).then_some((place + 1, lead_ns.div_euclid(1_000)))
}

/// Whether two files are the two networks of one run.
fn belong_together(a: &Outgoing, b: &Outgoing) -> Result<(), NoPair> {
    let network = a.network();
    let (a, b) = (&a.traffic, &b.traffic);
    if a.net == b.net {
        return Err(NoPair::Network(network));
    }
    if a.table_sha256 != b.table_sha256 {
        return Err(NoPair::Table);
    }
    if a.scenario_sha256 != b.scenario_sha256 {
        return Err(NoPair::Scenario);
    }
    if a.periods != b.periods {
        return Err(NoPair::Periods([a.periods, b.periods]));
    }
    if a.tool != b.tool {
        return Err(NoPair::Tool([a.tool.clone(), b.tool.clone()]));
    }
    Ok(())
}

/// Looks for what is in the way at `port`, which is one of the installation.
///
/// Implements: TOR-CAPAG-037, TOR-CAPAG-039
fn look_at_port(
    port: &str,
    config: &Config,
    sockets: &[PacketSocket],
    host: &mut impl Host,
) -> Result<(), PortRefusal> {
    let unread = PortRefusal::Unread;
    let index = host.index(port).map_err(unread)?;
    let index = index.ok_or(PortRefusal::Absent)?;
    let card = host.card(port).map_err(unread)?;
    let card = card.ok_or(PortRefusal::NoCard)?;
    match config.sending_of(&card.to_string()) {
        Some(Sending::LaunchTime) => {}
        Some(Sending::None) => return Err(PortRefusal::CannotSend(card)),
        None => return Err(PortRefusal::NoLine(card)),
    }
    if host.may_sleep(port).map_err(unread)? {
        return Err(PortRefusal::MaySleep);
    }
    if host.is_recorded(port).map_err(unread)? {
        return Err(PortRefusal::Recorded);
    }
    let sees_all = |socket: &PacketSocket| {
        socket.protocol == PacketSocket::ALL && [0, index].contains(&socket.interface)
    };
    if sockets.iter().any(sees_all) {
        return Err(PortRefusal::Watched);
    }
    let qdiscs = host.qdiscs(port).map_err(unread)?;
    let of_somebody = |qdisc: &Qdisc| qdisc.handle != Qdisc::OF_THE_KERNEL;
    if let Some(qdisc) = qdiscs.into_iter().find(of_somebody) {
        return Err(PortRefusal::OtherQdisc(qdisc));
    }
    let queues = host.most_transmit_queues(port).map_err(unread)?;
    if queues < QUEUES_NEEDED {
        return Err(PortRefusal::TooFewQueues(queues));
    }
    // Without it nobody could tell what was sent.
    host.frames_sent(port).map_err(unread)?;
    told_link(port, host).map(|_| ())
}

/// The link settings of `port` as ethtool has them. Waits until the card tells the speed, if that is
/// fixed: it has to be put back.
pub(crate) fn told_link(port: &str, host: &mut impl Host) -> Result<Vec<u32>, PortRefusal> {
    let unread = PortRefusal::Unread;
    let mut waited = Duration::ZERO;
    loop {
        let words = host.ethtool(port, Part::Link).map_err(unread)?;
        let link = kernel::link_settings(&words);
        if !link.fixed || link.speed_mbps.is_some() {
            return Ok(words);
        }
        if !host.is_on(port).map_err(unread)? {
            return Err(PortRefusal::SwitchedOff);
        }
        if waited >= LINK_WITHIN {
            return Err(PortRefusal::SpeedNotTold);
        }
        host.wait(port::LOOK_EVERY);
        waited += port::LOOK_EVERY;
    }
}

#[cfg(test)]
mod tests;
