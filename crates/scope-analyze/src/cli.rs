// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The analyzer's command line (TOR-TXCAP-002, 006, 011, 013, 113):
//! `--table <file> --capture <file> --net A`, each option exactly once, in any order.
//!
//! [`parse`] goes through every argument. The one after an option is its value, whatever it holds;
//! any other word is an unknown option, and the next word is read as if it was not there. Every
//! occurrence of an option is kept with its value as given, for the identification lines, and so
//! is the first defect. [`Parsed::check`] then gives the options of the run or refuses it, naming
//! that defect and every option without a value. A refusal never repeats an argument: its place or
//! its option names it.

use std::ffi::{OsStr, OsString};
use std::fmt;

use crate::word;

/// An option of the command line.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Opt {
    /// `--table`: the configuration table file.
    Table,
    /// `--capture`: the capture file.
    Capture,
    /// `--net`: the network.
    Net,
}

impl Opt {
    /// Every option, in the order of the command line's synopsis, which is the order missing
    /// options are named in.
    ///
    /// Implements: TOR-TXCAP-002, TOR-TXCAP-013
    pub const ALL: [Opt; 3] = [Opt::Table, Opt::Capture, Opt::Net];

    /// Its name without the leading `--`.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Opt::Table => "table",
            Opt::Capture => "capture",
            Opt::Net => "net",
        }
    }

    /// The option the argument `word` is, if it is one.
    fn from_word(word: &OsStr) -> Option<Opt> {
        let name = word.to_str()?.strip_prefix("--")?;
        Opt::ALL.into_iter().find(|o| o.name() == name)
    }
}

impl fmt::Display for Opt {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "--{}", self.name())
    }
}

/// The role of an input file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Role {
    /// The configuration table.
    Table,
    /// The capture.
    Capture,
}

impl Role {
    /// Every role, in the order of the `input` lines.
    pub const ALL: [Role; 2] = [Role::Table, Role::Capture];

    /// Its name on an `input` line: that of its option.
    #[must_use]
    pub fn name(self) -> &'static str {
        self.opt().name()
    }

    /// The option that names its file.
    #[must_use]
    pub fn opt(self) -> Opt {
        match self {
            Role::Table => Opt::Table,
            Role::Capture => Opt::Capture,
        }
    }
}

/// A network of the End System. A run judges network A; [`Parsed::check`] gives no other.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Net {
    /// Network A.
    A,
    /// Network B.
    B,
}

impl Net {
    /// Both networks.
    pub const ALL: [Net; 2] = [Net::A, Net::B];

    /// The name of the network in the output: `A` or `B`.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Net::A => "A",
            Net::B => "B",
        }
    }

    /// The bit of the network in the networks of a VL record of the table.
    #[must_use]
    pub fn bit(self) -> u8 {
        match self {
            Net::A => scope_decode::table::NETWORK_A,
            Net::B => scope_decode::table::NETWORK_B,
        }
    }

    /// The last byte of an End System's source MAC on the network (ARINC 664 P7, 3.2.5.2): its
    /// `Interface_ID` in bits 7 to 5 (001 for A, 010 for B), then 5 zero bits.
    #[must_use]
    pub fn interface_byte(self) -> u8 {
        match self {
            Net::A => 0x20,
            Net::B => 0x40,
        }
    }
}

/// The option values of a run beside its files, each within its set.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Options {
    /// The network.
    pub net: Net,
}

/// Why an argument is refused: an input error.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    /// A word that is no option, where one is expected.
    Unknown {
        /// Its place among the arguments, from 1.
        arg: usize,
    },
    /// An option given before.
    Twice(Opt),
    /// An option at the end of the arguments, without its value.
    NoValue(Opt),
    /// A `--net` other than `A`.
    Net,
    /// A path that is not UTF-8 or holds a backslash or a control character: its `input` line
    /// cannot show it as given.
    Path(Role),
    /// A path that begins with `unreadable` and a blank: its `input` line would be that of a file
    /// that cannot be read.
    PathUnreadable(Role),
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Refusal::Unknown { arg } => write!(f, "argument {arg} is an unknown option"),
            Refusal::Twice(opt) => write!(f, "option {opt} given twice"),
            Refusal::NoValue(opt) => write!(f, "option {opt} without its value"),
            Refusal::Net => write!(f, "option {} value outside its set: A", Opt::Net),
            Refusal::Path(role) => write!(
                f,
                "option {} path not UTF-8 or with a backslash or a control character",
                role.opt()
            ),
            Refusal::PathUnreadable(role) => write!(
                f,
                "option {} path begins with unreadable and a blank: put ./ before it",
                role.opt()
            ),
        }
    }
}

/// A refused command line: its first defect and the options to be given.
///
/// Shown as the defect, then `missing option` and the options, parted by `; `.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refused {
    /// The first defect in the order of the arguments; `None` when options are missing and no
    /// argument is wrong.
    pub cause: Option<Refusal>,
    /// The options without a value, in the order of [`Opt::ALL`], but for the one `cause` names as
    /// such.
    pub missing: Vec<Opt>,
}

/// Implements: TOR-TXCAP-006
impl fmt::Display for Refused {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(cause) = self.cause {
            cause.fmt(f)?;
            if self.missing.is_empty() {
                return Ok(());
            }
            f.write_str("; ")?;
        }
        f.write_str("missing option")?;
        self.missing.iter().try_for_each(|o| write!(f, " {o}"))
    }
}

impl std::error::Error for Refused {}

/// The arguments as read: every option given with its value, and the first defect.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Parsed {
    /// Every occurrence of an option that has a value, in the order of the arguments.
    given: Vec<(Opt, OsString)>,
    /// The network, when `--net` names one a run can judge.
    net: Option<Net>,
    /// The first defect.
    refusal: Option<Refusal>,
}

/// Reads the arguments (without the program's name), every one of them.
///
/// Implements: TOR-TXCAP-002, TOR-TXCAP-011, TOR-TXCAP-013, TOR-TXCAP-113
#[must_use]
pub fn parse(args: &[OsString]) -> Parsed {
    let mut parsed = Parsed::default();
    let mut words = (1_usize..).zip(args);
    while let Some((arg, word)) = words.next() {
        let Some(opt) = Opt::from_word(word) else {
            parsed.refuse(Refusal::Unknown { arg });
            continue;
        };
        if parsed.values(opt).next().is_some() {
            parsed.refuse(Refusal::Twice(opt));
        }
        let Some((_, value)) = words.next() else {
            parsed.refuse(Refusal::NoValue(opt));
            break;
        };
        match opt {
            Opt::Table => parsed.path(Role::Table, value),
            Opt::Capture => parsed.path(Role::Capture, value),
            Opt::Net if value == Net::A.name() => parsed.net = Some(Net::A),
            Opt::Net => parsed.refuse(Refusal::Net),
        }
        parsed.given.push((opt, value.clone()));
    }
    parsed
}

impl Parsed {
    /// Keeps the first defect.
    fn refuse(&mut self, refusal: Refusal) {
        self.refusal.get_or_insert(refusal);
    }

    /// Refuses the path `value` of `role` when its line cannot show it as given. No other word
    /// needs this: one a line cannot show is no option and no network, so it is refused as such.
    ///
    /// Implements: TOR-TXCAP-113
    fn path(&mut self, role: Role, value: &OsStr) {
        if !word::shows_as_given(value) {
            self.refuse(Refusal::Path(role));
        } else if word::begins_unreadable(value) {
            self.refuse(Refusal::PathUnreadable(role));
        }
    }

    /// The values of `opt` as given, in the order of the arguments.
    fn values(&self, opt: Opt) -> impl Iterator<Item = &OsStr> {
        self.given
            .iter()
            .filter(move |(o, _)| *o == opt)
            .map(|(_, v)| v.as_os_str())
    }

    /// The options shown as `option` lines, name and value as given: each occurrence of `--net`,
    /// in the order of the arguments, also with a value outside its set.
    ///
    /// Implements: TOR-TXCAP-006
    #[must_use]
    pub fn options_given(&self) -> Vec<(&'static str, &OsStr)> {
        self.values(Opt::Net)
            .map(|v| (Opt::Net.name(), v))
            .collect()
    }

    /// The input files given, role and path as given: each occurrence of `--table`, then each of
    /// `--capture`.
    ///
    /// Implements: TOR-TXCAP-006
    #[must_use]
    pub fn files_given(&self) -> Vec<(Role, &OsStr)> {
        Role::ALL
            .into_iter()
            .flat_map(|role| self.values(role.opt()).map(move |path| (role, path)))
            .collect()
    }

    /// The options of the run, when each option is given once and has a value it takes.
    ///
    /// # Errors
    ///
    /// The first defect and the options without a value.
    ///
    /// Implements: TOR-TXCAP-002, TOR-TXCAP-006, TOR-TXCAP-011, TOR-TXCAP-013
    pub fn check(&self) -> Result<Options, Refused> {
        let missing: Vec<Opt> = Opt::ALL
            .into_iter()
            .filter(|&o| {
                self.values(o).next().is_none() && self.refusal != Some(Refusal::NoValue(o))
            })
            .collect();
        match self.net {
            Some(net) if self.refusal.is_none() && missing.is_empty() => Ok(Options { net }),
            _ => Err(Refused {
                cause: self.refusal,
                missing,
            }),
        }
    }
}

#[cfg(test)]
#[expect(
    clippy::arithmetic_side_effects,
    reason = "test arithmetic on the places of the test arguments"
)]
mod tests;
