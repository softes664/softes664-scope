// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The request of a recording: the command line of the program (TOR-CAPAG-002).
//!
//! Input: the arguments, bytes as the system gives them. Output: a [`Request`] whose form holds, or
//! the first thing wrong with the arguments, a [`RequestError`]. Nothing is read from the system
//! here, so whether the interface and the files exist is not known yet.
//!
//! The options `--interface IF --config FILE --output FILE [--mode adapter|host]` come in any
//! order, each once, with the value as the next argument, whatever that holds; the stop request is
//! a signal and no argument.

use std::ffi::OsString;
use std::fmt;
use std::path::PathBuf;

/// The room the kernel has for the name of an interface, its ending NUL included: `IFNAMSIZ` of
/// `linux/if.h` (netdevice(7)).
pub(crate) const INTERFACE_NAME_BYTES: usize = 16;
/// The longest name of an interface.
const INTERFACE_MAX_BYTES: usize = INTERFACE_NAME_BYTES - 1;

/// The source of the frames' time stamps.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// Raw hardware stamps of the card.
    Adapter,
    /// Stamps of the kernel.
    Host,
}

impl Mode {
    /// Both modes.
    const ALL: [Mode; 2] = [Mode::Adapter, Mode::Host];

    /// Its name in the request, the configuration file and the capture.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Mode::Adapter => "adapter",
            Mode::Host => "host",
        }
    }

    /// The mode with this name.
    ///
    /// Implements: TOR-CAPAG-002
    #[must_use]
    pub fn named(name: &str) -> Option<Mode> {
        Mode::ALL.into_iter().find(|mode| mode.name() == name)
    }
}

impl fmt::Display for Mode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// An option of the command line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Opt {
    /// `--interface`: the interface to record.
    Interface,
    /// `--config`: the configuration file.
    Config,
    /// `--output`: the output file.
    Output,
    /// `--mode`: the mode requested.
    Mode,
}

impl Opt {
    /// Every option, in the order of the synopsis.
    const ALL: [Opt; 4] = [Opt::Interface, Opt::Config, Opt::Output, Opt::Mode];

    /// The argument that names it.
    #[must_use]
    pub fn word(self) -> &'static str {
        match self {
            Opt::Interface => "--interface",
            Opt::Config => "--config",
            Opt::Output => "--output",
            Opt::Mode => "--mode",
        }
    }
}

impl fmt::Display for Opt {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.word())
    }
}

/// What the operator asks for: one recording.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    /// The interface to record: 1 to 15 bytes that name one folder of `/sys/class/net`.
    pub interface: String,
    /// The path of the configuration file.
    pub config: PathBuf,
    /// The path of the output file.
    pub output: PathBuf,
    /// The mode requested, `None` to take the one the system grants.
    pub mode: Option<Mode>,
}

/// Why the arguments are no request. An argument is shown quoted, with what is no UTF-8 and every
/// control character escaped.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RequestError {
    /// An argument where an option belongs that names none.
    Unknown(OsString),
    /// The option is the last argument, without its value.
    NoValue(Opt),
    /// The option is given a second time.
    Twice(Opt),
    /// The option is required and not given.
    Missing(Opt),
    /// The value of `--interface` cannot be the name of an interface.
    Interface(OsString),
    /// The value of `--mode` is no mode.
    Mode(OsString),
}

impl fmt::Display for RequestError {
    #[expect(
        clippy::unnecessary_debug_formatting,
        reason = "the quotes and escapes show where it ends and what is no UTF-8"
    )]
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RequestError::Unknown(word) => write!(f, "{word:?} is no option"),
            RequestError::NoValue(opt) => write!(f, "{opt} has no value"),
            RequestError::Twice(opt) => write!(f, "{opt} is given twice"),
            RequestError::Missing(opt) => write!(f, "{opt} is missing"),
            RequestError::Interface(name) => write!(
                f,
                "{name:?} is no interface name (1 to {INTERFACE_MAX_BYTES} bytes of UTF-8 without \
                 a slash or white space, not \".\" or \"..\")"
            ),
            RequestError::Mode(word) => write!(f, "{word:?} is no mode (adapter or host)"),
        }
    }
}

impl std::error::Error for RequestError {}

/// Reads the arguments `args`, without the program's own name, as a request.
///
/// # Errors
/// The first thing wrong with them; nothing is taken in part.
///
/// Implements: TOR-CAPAG-002
pub fn parse(args: impl IntoIterator<Item = OsString>) -> Result<Request, RequestError> {
    let mut args = args.into_iter();
    let (mut interface, mut config, mut output, mut mode) = (None, None, None, None);
    while let Some(word) = args.next() {
        let Some(opt) = Opt::ALL.into_iter().find(|opt| word == opt.word()) else {
            return Err(RequestError::Unknown(word));
        };
        let value = args.next().ok_or(RequestError::NoValue(opt))?;
        let place = match opt {
            Opt::Interface => &mut interface,
            Opt::Config => &mut config,
            Opt::Output => &mut output,
            Opt::Mode => &mut mode,
        };
        if place.replace(value).is_some() {
            return Err(RequestError::Twice(opt));
        }
    }
    Ok(Request {
        interface: interface_name(interface.ok_or(RequestError::Missing(Opt::Interface))?)?,
        config: config.ok_or(RequestError::Missing(Opt::Config))?.into(),
        output: output.ok_or(RequestError::Missing(Opt::Output))?.into(),
        mode: mode.map(mode_named).transpose()?,
    })
}

/// The name in `value` when an interface can have it, by the kernel's rule (`dev_valid_name`,
/// which refuses a colon too), so that it names a folder of `/sys/class/net` and leads nowhere
/// else. It has to be UTF-8 as well, since it is written into the capture as `if_name`, a UTF-8
/// string (draft-ietf-opsawg-pcapng-06, 4.2).
///
/// Implements: TOR-CAPAG-002
fn interface_name(value: OsString) -> Result<String, RequestError> {
    let name = value.into_string().map_err(RequestError::Interface)?;
    let of_the_form = (1..=INTERFACE_MAX_BYTES).contains(&name.len())
        && !name.contains(|c: char| c == '/' || c.is_whitespace())
        && name != "."
        && name != "..";
    if of_the_form {
        Ok(name)
    } else {
        Err(RequestError::Interface(name.into()))
    }
}

/// The mode that `value` names.
///
/// Implements: TOR-CAPAG-002
fn mode_named(value: OsString) -> Result<Mode, RequestError> {
    value
        .to_str()
        .and_then(Mode::named)
        .ok_or(RequestError::Mode(value))
}

#[cfg(test)]
mod tests;
