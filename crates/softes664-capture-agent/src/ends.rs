// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The three ends of a run (TOR-CAPAG-003 to 005): the causes of a refusal and of an abort, the
//! one line each prints on standard error, and the exit statuses.
//!
//! Input: the cause, found by the module that does the work. Output: the text and the number the
//! program ends with. This is the only place that defines an exit status:
//!
//! | End | Exit status | File |
//! |---|---|---|
//! | recording ended by the stop request | 0 | whole |
//! | abort | 1 | the frames so far, no statistics block |
//! | refusal | 2 | none |
//!
//! Where the system lets the program neither cut nor remove the file, an abort can leave the
//! statistics block in it, and a refusal leaves it empty and says so.
//!
//! Each cause names the requirement that asks for it.

use std::fmt;
use std::io;
use std::path::{Path, PathBuf};

use crate::driver::KnownDriver;
use crate::request::{Mode, RequestError};

/// Exit status after a recording ended by the stop request (TOR-CAPAG-005).
const RECORDED: u8 = 0;
/// Exit status after an abort (TOR-CAPAG-004).
const ABORTED: u8 = 1;
/// Exit status after a refusal (TOR-CAPAG-003).
const REFUSED: u8 = 2;

/// The version of the program, as the capture names it (TOR-CAPAG-012, TOR-CAPAG-013).
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// The name and version of the program: they begin every line on standard error and are the
/// `shb_userappl` of a capture (TOR-CAPAG-012).
pub const PROGRAM: &str = concat!(env!("CARGO_PKG_NAME"), " ", env!("CARGO_PKG_VERSION"));

/// The cause when the counters of the card do not fit in 64 bits together. Each was read well.
const COUNTERS_TOO_LARGE: &str = "the counters of the card are above 64 bits together";

/// Something the operating system did not do or answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OsError {
    /// What was asked for, naming the file or the call.
    pub what: String,
    /// Why it failed, the system's text or what is wrong with the answer.
    pub why: String,
}

impl OsError {
    /// The failure `error` of the work `what` on the file at `path`.
    #[expect(
        clippy::unnecessary_debug_formatting,
        reason = "the quotes and escapes show where it ends and what is no UTF-8"
    )]
    #[must_use]
    pub fn of_file(what: &str, path: &Path, error: &io::Error) -> OsError {
        OsError {
            what: format!("{what} {path:?}"),
            why: error.to_string(),
        }
    }
}

impl fmt::Display for OsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.what, self.why)
    }
}

impl std::error::Error for OsError {}

/// Why the program refuses to record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    /// TOR-CAPAG-001: this build of the program has nothing that records.
    NoRecorder,
    /// TOR-CAPAG-002: the arguments are no request.
    Request(RequestError),
    /// TOR-CAPAG-003: the stop request was found by the last look for it, before the bind. One
    /// found later ends a recording.
    Stopped,
    /// TOR-CAPAG-006: the configuration file cannot be read.
    ConfigUnread(OsError),
    /// TOR-CAPAG-006: a line of the configuration file is not of the form.
    ConfigForm {
        /// The line, counted from 1.
        line: usize,
        /// What is wrong with it.
        why: String,
    },
    /// TOR-CAPAG-006: two lines of the configuration file are of one card and mode.
    ConfigRepeated {
        /// The second of the two lines, counted from 1.
        line: usize,
        /// The card of both.
        card: String,
        /// The mode of both.
        mode: Mode,
    },
    /// TOR-CAPAG-006, TOR-CAPAG-037: two lines of the configuration file for sending are of one card.
    ConfigSendingRepeated {
        /// The second of the two lines, counted from 1.
        line: usize,
        /// The card of both.
        card: String,
    },
    /// TOR-CAPAG-007: the interface has no PCI device.
    NoPciDevice {
        /// The interface of the request.
        interface: String,
    },
    /// TOR-CAPAG-008: mode adapter is requested and the system does not grant it, so that mode host
    /// is obtained. Mode host is always granted.
    NoAdapter(OsError),
    /// TOR-CAPAG-010: the configuration file has no line for the card and the mode obtained.
    NoConfigLine {
        /// The card of the interface.
        card: String,
        /// The mode obtained.
        mode: Mode,
        /// Why the system does not grant mode adapter, when it was asked for and refused.
        no_adapter: Option<OsError>,
    },
    /// TOR-CAPAG-011: the interface does not exist.
    NoInterface {
        /// The interface of the request.
        interface: String,
    },
    /// TOR-CAPAG-011: the interface is not administratively up.
    InterfaceDown {
        /// The interface of the request.
        interface: String,
    },
    /// TOR-CAPAG-011: the driver is none that the recorder knows.
    OtherDriver {
        /// The interface of the request.
        interface: String,
        /// Its driver.
        driver: String,
    },
    /// TOR-CAPAG-011: the card has virtual functions.
    VirtualFunctions {
        /// The interface of the request.
        interface: String,
        /// How many it has.
        count: u32,
    },
    /// TOR-CAPAG-011: the interface is not promiscuous though the socket asked for it.
    NotPromiscuous {
        /// The interface of the request.
        interface: String,
    },
    /// TOR-CAPAG-014: the file that names the operating system cannot be read.
    OsReleaseUnread(OsError),
    /// TOR-CAPAG-035: the id of this boot of the host cannot be read.
    BootIdUnread(OsError),
    /// TOR-CAPAG-015: the card does not stamp all frames though it accepted the request.
    StampFilter {
        /// The interface of the request.
        interface: String,
    },
    /// TOR-CAPAG-017: a setting of the interface is wrong and could not be corrected.
    Setting {
        /// The setting, with the value it must have.
        setting: String,
        /// Why it is still wrong.
        why: String,
    },
    /// TOR-CAPAG-017: the socket does not ignore the frames the host sends.
    OutgoingNotIgnored,
    /// TOR-CAPAG-017: an XDP program is attached to the interface.
    XdpProgram {
        /// The interface of the request.
        interface: String,
    },
    /// TOR-CAPAG-024: a step of the set-up failed that no other cause names.
    SetUp(OsError),
    /// TOR-CAPAG-024: a counter, the carrier or the clock could not be read before the bind.
    StartRead(OsError),
    /// TOR-CAPAG-024: the start read of the counters of the card is above 64 bits as a sum, so the
    /// frames counted from it on are not known.
    CountersTooLarge,
    /// TOR-CAPAG-024: the bind that opens the recording window failed.
    Bind(OsError),
    /// TOR-CAPAG-033: something exists at the output path.
    OutputExists {
        /// The output path of the request.
        path: PathBuf,
    },
    /// TOR-CAPAG-033: the output file cannot be made.
    OutputNotMade(OsError),
    /// TOR-CAPAG-003: the empty output file could not be taken away after a refusal.
    FileLeft {
        /// The refusal.
        cause: Box<Refusal>,
        /// Why the file is still there.
        error: OsError,
    },
}

impl fmt::Display for Refusal {
    #[expect(
        clippy::unnecessary_debug_formatting,
        reason = "the quotes and escapes show where it ends and what is no UTF-8"
    )]
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Refusal::NoRecorder => {
                f.write_str("this build of the program cannot record (it records on Linux x86-64)")
            }
            Refusal::Request(error) => write!(f, "{error}"),
            Refusal::Stopped => f.write_str("stop request before the recording began"),
            Refusal::ConfigUnread(error) => {
                write!(f, "reading the configuration file failed: {error}")
            }
            Refusal::ConfigForm { line, why } => {
                write!(f, "configuration file, line {line}: {why}")
            }
            Refusal::ConfigRepeated { line, card, mode } => write!(
                f,
                "configuration file, line {line}: a second line of card {card} and mode {mode}"
            ),
            Refusal::ConfigSendingRepeated { line, card } => write!(
                f,
                "configuration file, line {line}: a second line of card {card} for sending"
            ),
            Refusal::NoPciDevice { interface } => {
                write!(f, "interface {interface} has no PCI device")
            }
            Refusal::NoAdapter(error) => write!(
                f,
                "mode adapter is requested, but the system grants mode host: {error}"
            ),
            Refusal::NoConfigLine {
                card,
                mode,
                no_adapter,
            } => {
                write!(
                    f,
                    "configuration file: no line of card {card} and mode {mode}"
                )?;
                match no_adapter {
                    Some(error) => write!(f, " (mode adapter is not granted: {error})"),
                    None => Ok(()),
                }
            }
            Refusal::NoInterface { interface } => {
                write!(f, "interface {interface} does not exist")
            }
            Refusal::InterfaceDown { interface } => write!(f, "interface {interface} is not up"),
            Refusal::OtherDriver { interface, driver } => {
                write!(
                    f,
                    "interface {interface} has the driver {driver}, not {}",
                    KnownDriver::names()
                )
            }
            Refusal::VirtualFunctions { interface, count } => {
                write!(f, "interface {interface} has virtual functions ({count})")
            }
            Refusal::NotPromiscuous { interface } => {
                write!(f, "interface {interface} is not in promiscuous mode")
            }
            Refusal::OsReleaseUnread(error) => {
                write!(
                    f,
                    "reading the name of the operating system failed: {error}"
                )
            }
            Refusal::BootIdUnread(error) => {
                write!(f, "reading the boot id of the system failed: {error}")
            }
            Refusal::StampFilter { interface } => write!(
                f,
                "the card of interface {interface} does not stamp all frames"
            ),
            Refusal::Setting { setting, why } => write!(f, "setting {setting} failed: {why}"),
            Refusal::OutgoingNotIgnored => {
                f.write_str("the socket does not ignore outgoing frames")
            }
            Refusal::XdpProgram { interface } => {
                write!(f, "an XDP program is attached to interface {interface}")
            }
            Refusal::SetUp(error) => write!(f, "set-up failed: {error}"),
            Refusal::StartRead(error) => write!(f, "start read failed: {error}"),
            Refusal::CountersTooLarge => f.write_str(COUNTERS_TOO_LARGE),
            Refusal::Bind(error) => write!(f, "bind failed: {error}"),
            Refusal::OutputExists { path } => write!(f, "output path {path:?} exists already"),
            Refusal::OutputNotMade(error) => write!(f, "making the output file failed: {error}"),
            Refusal::FileLeft { cause, error } => {
                write!(f, "{cause}; the empty output file is still there: {error}")
            }
        }
    }
}

impl std::error::Error for Refusal {}

/// Why the program aborts a recording. A frame is named by its number in the order of delivery,
/// counted from 1 (TOR-CAPAG-004).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Abort {
    /// TOR-CAPAG-016, TOR-CAPAG-023: a frame has no stamp of the mode obtained.
    NoStamp {
        /// The number of the frame.
        frame: u64,
        /// The mode whose stamp it lacks.
        mode: Mode,
    },
    /// TOR-CAPAG-019: the socket's drops were read too late to be whole.
    DropsLate {
        /// The time since the read before, or since the bind.
        elapsed_ns: u64,
    },
    /// TOR-CAPAG-021: a counter, the carrier or the clock of the card could not be read. Also when
    /// the look for the stop request fails (TOR-CAPAG-005).
    Unread(OsError),
    /// TOR-CAPAG-021: the counters of the card are above 64 bits as a sum, so the frames they count
    /// are not known.
    CountersTooLarge,
    /// TOR-CAPAG-021: the socket reported an error.
    Socket(OsError),
    /// TOR-CAPAG-021: a counter reads below its read before.
    CounterFell {
        /// The counter.
        counter: &'static str,
        /// Its value at the read before.
        before: u64,
        /// Its value now.
        now: u64,
    },
    /// TOR-CAPAG-021, TOR-CAPAG-034: the carrier is absent at the end read.
    NoCarrierAtEnd,
    /// TOR-CAPAG-021, TOR-CAPAG-034: the carrier was lost while the end read was made.
    LossInEndRead,
    /// TOR-CAPAG-021, TOR-CAPAG-034: the link speed is not known at the end read.
    NoSpeedAtEnd,
    /// TOR-CAPAG-022: the socket delivered a frame cut.
    FrameCut {
        /// The number of the frame.
        frame: u64,
        /// Its length as received, without a tag the kernel took out.
        wire_bytes: u32,
        /// The length delivered.
        delivered_bytes: u32,
    },
    /// TOR-CAPAG-022: a frame cannot be taken from the socket.
    FrameUnread {
        /// The number of the frame.
        frame: u64,
        /// What is wrong with it.
        error: OsError,
    },
    /// TOR-CAPAG-026: a frame is too short to have its tag put back after the source address.
    TagWithoutAddresses {
        /// The number of the frame.
        frame: u64,
        /// Its length.
        frame_bytes: u32,
    },
    /// TOR-CAPAG-046: a loss of the link was found too late to place its mark.
    LossLate {
        /// The time from the last read of the loss count of the pass before to the second one of the
        /// pass that found the loss.
        elapsed_ns: u64,
    },
    /// TOR-CAPAG-046: a pass found more than one loss of the link.
    LossesAtOnce {
        /// Their number.
        losses: u64,
    },
    /// TOR-CAPAG-046: the loss count rose again between the two looks of a pass that found a loss.
    LostAgain,
    /// TOR-CAPAG-046: the carrier was present at one of these two looks, or at both.
    LinkBack,
    /// TOR-CAPAG-031: the losses before a frame are more than its mark may say.
    MarkTooLarge {
        /// The number of the frame.
        frame: u64,
        /// The number of losses.
        value: u64,
    },
    /// TOR-CAPAG-031: a number of the totals is above what its text in the capture may hold.
    TooLarge {
        /// The number.
        what: &'static str,
        /// Its value.
        value: u64,
    },
    /// TOR-CAPAG-032: the clock of the card made a step.
    ClockStep {
        /// The change of its offset to the clock of the host.
        change_ns: i128,
        /// The time over which it changed.
        elapsed_ns: u64,
    },
    /// TOR-CAPAG-032: no good sample of the clock of the card for too long.
    ClockUnsteady {
        /// The time since the last good one.
        elapsed_ns: u64,
    },
    /// TOR-CAPAG-032: the driver restarted the port at a transmit timeout.
    TransmitTimeout {
        /// The count of transmit timeouts at the start.
        before: u64,
        /// The count now.
        now: u64,
    },
    /// TOR-CAPAG-033: the output file could not be written, brought to the storage or closed.
    Output(OsError),
}

impl fmt::Display for Abort {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Abort::NoStamp { frame, mode } => {
                write!(f, "frame {frame} has no time stamp of mode {mode}")
            }
            Abort::DropsLate { elapsed_ns } => write!(
                f,
                "the drops of the socket were read {elapsed_ns} ns after the read before"
            ),
            Abort::Unread(error) => write!(f, "read failed: {error}"),
            Abort::CountersTooLarge => f.write_str(COUNTERS_TOO_LARGE),
            Abort::Socket(error) => write!(f, "socket failed: {error}"),
            Abort::CounterFell {
                counter,
                before,
                now,
            } => write!(f, "counter {counter} fell from {before} to {now}"),
            Abort::NoCarrierAtEnd => f.write_str("the carrier is absent at the end read"),
            Abort::LossInEndRead => f.write_str("the carrier was lost during the end read"),
            Abort::NoSpeedAtEnd => f.write_str("the link speed is not known at the end read"),
            Abort::FrameCut {
                frame,
                wire_bytes,
                delivered_bytes,
            } => write!(
                f,
                "frame {frame} was delivered cut, {delivered_bytes} of {wire_bytes} bytes"
            ),
            Abort::FrameUnread { frame, error } => {
                write!(f, "frame {frame} cannot be taken from the socket: {error}")
            }
            Abort::TagWithoutAddresses { frame, frame_bytes } => write!(
                f,
                "frame {frame} has a VLAN tag and only {frame_bytes} bytes, less than its addresses"
            ),
            Abort::LossLate { elapsed_ns } => write!(
                f,
                "a loss of the link was found {elapsed_ns} ns after the read before, too late to \
                 mark it"
            ),
            Abort::LossesAtOnce { losses } => write!(
                f,
                "{losses} losses of the link were found at once, so their place is not certain"
            ),
            Abort::LostAgain => f.write_str(
                "the link was lost again while a loss was looked at, so the place of the loss is \
                 not certain",
            ),
            Abort::LinkBack => f.write_str(
                "the link was back when its loss was found, so the place of the loss is not certain",
            ),
            Abort::MarkTooLarge { frame, value } => write!(
                f,
                "the number of losses before frame {frame}, {value}, is above {}",
                u32::MAX
            ),
            Abort::TooLarge { what, value } => {
                write!(f, "the number of {what}, {value}, is above {}", u32::MAX)
            }
            Abort::ClockStep {
                change_ns,
                elapsed_ns,
            } => write!(
                f,
                "the clock of the card moved by {change_ns} ns against the host in {elapsed_ns} ns"
            ),
            Abort::ClockUnsteady { elapsed_ns } => write!(
                f,
                "the clock of the card could not be read closely for {elapsed_ns} ns"
            ),
            Abort::TransmitTimeout { before, now } => write!(
                f,
                "the driver restarted the port (tx_timeout_count rose from {before} to {now})"
            ),
            Abort::Output(error) => write!(f, "writing the output file failed: {error}"),
        }
    }
}

impl std::error::Error for Abort {}

/// How a run of the program ends.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum End {
    /// The stop request ended the recording and the file is whole.
    Recorded,
    /// The recording was given up.
    Aborted(Abort),
    /// Nothing was recorded.
    Refused(Refusal),
}

impl End {
    /// The exit status of the program.
    ///
    /// Implements: TOR-CAPAG-003, TOR-CAPAG-004, TOR-CAPAG-005
    #[must_use]
    pub fn status(&self) -> u8 {
        match self {
            End::Recorded => RECORDED,
            End::Aborted(_) => ABORTED,
            End::Refused(_) => REFUSED,
        }
    }

    /// The line on standard error, without its line feed; `None` after a recording.
    ///
    /// Implements: TOR-CAPAG-003, TOR-CAPAG-004
    #[must_use]
    pub fn line(&self) -> Option<String> {
        match self {
            End::Recorded => None,
            End::Aborted(cause) => Some(on_one_line(&format!("{PROGRAM}: aborted: {cause}"))),
            End::Refused(cause) => Some(on_one_line(&format!("{PROGRAM}: refused: {cause}"))),
        }
    }
}

/// `text` with every control character and Unicode line end escaped: a path or a field of the
/// configuration file may hold one, and a cause takes one line.
///
/// Implements: TOR-CAPAG-003, TOR-CAPAG-004
fn on_one_line(text: &str) -> String {
    let mut line = String::with_capacity(text.len());
    for character in text.chars() {
        if character.is_control() || matches!(character, '\u{2028}' | '\u{2029}') {
            line.extend(character.escape_debug());
        } else {
            line.push(character);
        }
    }
    line
}

#[cfg(test)]
mod tests;
