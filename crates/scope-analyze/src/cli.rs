// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The analyzer's command line (TOR-TXCAP-002, 006, 011, 013, 113, 115), of a run on one capture:
//! `--table <file> --capture <file> --net <A|B>`, and of the comparison:
//! `--table <file> --capture-a <file> --capture-b <file>`, each option exactly once, in any order.
//! Both take `--result <file>` once at most (TOR-TXCAP-134), the path of the result file.
//!
//! [`parse`] goes through every argument. The one after an option is its value, whatever it holds;
//! any other word is an unknown option, and the next word is read as if it was not there. An
//! option of the comparison alone makes the command line one of the comparison. Every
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
    /// `--capture-a`: the capture file of network A in a comparison.
    CaptureA,
    /// `--capture-b`: that of network B.
    CaptureB,
    /// `--result`: the result file, of either kind of run, at most once.
    Result,
}

impl Opt {
    /// Every option, of either kind of run.
    pub const ALL: [Opt; 6] = [
        Opt::Table,
        Opt::Capture,
        Opt::Net,
        Opt::CaptureA,
        Opt::CaptureB,
        Opt::Result,
    ];

    /// Its name without the leading `--`.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Opt::Table => "table",
            Opt::Capture => "capture",
            Opt::Net => "net",
            Opt::CaptureA => "capture-a",
            Opt::CaptureB => "capture-b",
            Opt::Result => "result",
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

/// A kind of run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// The run on one capture.
    One,
    /// The comparison of the captures of networks A and B.
    Comparison,
}

impl Kind {
    /// The options of the run, each given once, in the order of its synopsis, which is the order
    /// missing options are named in. `--result` is none of them: no run needs it.
    ///
    /// Implements: TOR-TXCAP-002, TOR-TXCAP-013, TOR-TXCAP-115
    #[must_use]
    pub fn options(self) -> [Opt; 3] {
        match self {
            Kind::One => [Opt::Table, Opt::Capture, Opt::Net],
            Kind::Comparison => [Opt::Table, Opt::CaptureA, Opt::CaptureB],
        }
    }
}

/// The role of an input file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Role {
    /// The configuration table.
    Table,
    /// The capture of a run on one.
    Capture,
    /// The capture of network A in a comparison.
    CaptureA,
    /// The capture of network B in a comparison.
    CaptureB,
}

impl Role {
    /// Every role, in the order of the `input` lines.
    pub const ALL: [Role; 4] = [Role::Table, Role::Capture, Role::CaptureA, Role::CaptureB];

    /// Its name on an `input` line: that of its option.
    #[must_use]
    pub fn name(self) -> &'static str {
        self.opt().name()
    }

    /// The role of the capture of network `net` in a comparison.
    #[must_use]
    pub fn compared(net: Net) -> Role {
        match net {
            Net::A => Role::CaptureA,
            Net::B => Role::CaptureB,
        }
    }

    /// The option that names its file.
    #[must_use]
    pub fn opt(self) -> Opt {
        match self {
            Role::Table => Opt::Table,
            Role::Capture => Opt::Capture,
            Role::CaptureA => Opt::CaptureA,
            Role::CaptureB => Opt::CaptureB,
        }
    }
}

/// A network of the End System.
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

/// The option values of a run on one capture beside its files, each within its set.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Options {
    /// The network.
    pub net: Net,
}

/// The run a command line asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Run {
    /// The run on one capture.
    One(Options),
    /// The comparison of the captures of networks A and B.
    Comparison,
}

/// Why an argument is refused: an input error.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    /// A word that is no option, where one is expected.
    Unknown {
        /// Its place among the arguments but `--result` and its value, from 1.
        arg: usize,
    },
    /// An option of the run on one capture beside one of the comparison.
    NotInComparison(Opt),
    /// An option given before.
    Twice(Opt),
    /// An option at the end of the arguments, without its value.
    NoValue(Opt),
    /// A `--net` other than `A` or `B`.
    Net,
    /// A path that is not UTF-8 or holds a backslash or a control character: its `input` line
    /// cannot show it as given.
    Path(Role),
    /// A path that begins with `unreadable` and a blank: its `input` line would be that of a file
    /// that cannot be read.
    PathUnreadable(Role),
    /// A path of `--result` that is not UTF-8 or holds a backslash or a control character.
    ResultPath,
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Refusal::Unknown { arg } => write!(f, "argument {arg} is an unknown option"),
            Refusal::NotInComparison(opt) => {
                write!(f, "option {opt} is none of the comparison")
            }
            Refusal::Twice(opt) => write!(f, "option {opt} given twice"),
            Refusal::NoValue(opt) => write!(f, "option {opt} without its value"),
            Refusal::Net => write!(f, "option {} value outside its set: A or B", Opt::Net),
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
            Refusal::ResultPath => write!(
                f,
                "option {} path not UTF-8 or with a backslash or a control character",
                Opt::Result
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
    /// The options of the run without a value, in the order of [`Kind::options`], but for the one
    /// `cause` names as such.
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
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Parsed {
    /// The kind of run.
    kind: Kind,
    /// Every occurrence of an option that has a value, in the order of the arguments.
    given: Vec<(Opt, OsString)>,
    /// The network, when `--net` names one.
    net: Option<Net>,
    /// The first defect.
    refusal: Option<Refusal>,
}

/// A word of the command line where an option is expected.
struct Word<'a> {
    /// Its place among the arguments but `--result` and its value, from 1: a line that names the
    /// place is the one of the command line without them.
    arg: usize,
    /// The option it is, if it is one.
    opt: Option<Opt>,
    /// The value of that option; `None` at the end of the arguments.
    value: Option<&'a OsString>,
}

/// The arguments cut into options with their values and other words.
///
/// Implements: TOR-TXCAP-002, TOR-TXCAP-115, TOR-TXCAP-134
fn words(args: &[OsString]) -> impl Iterator<Item = Word<'_>> {
    let mut args = args.iter();
    let mut places = 1_usize..;
    std::iter::from_fn(move || {
        let word = args.next()?;
        let opt = Opt::from_word(word);
        let value = opt.and_then(|_| args.next());
        let arg = places.start;
        if opt != Some(Opt::Result) {
            // The word, and its value where there is one.
            places.nth(usize::from(value.is_some()));
        }
        Some(Word { arg, opt, value })
    })
}

/// Reads the arguments (without the program's name), every one of them.
///
/// Implements: TOR-TXCAP-002, TOR-TXCAP-011, TOR-TXCAP-013, TOR-TXCAP-113, TOR-TXCAP-115,
/// TOR-TXCAP-134
#[must_use]
pub fn parse(args: &[OsString]) -> Parsed {
    let of_comparison = |word: Word<'_>| matches!(word.opt, Some(Opt::CaptureA | Opt::CaptureB));
    let is_comparison = words(args).any(of_comparison);
    let mut parsed = Parsed {
        kind: if is_comparison {
            Kind::Comparison
        } else {
            Kind::One
        },
        given: Vec::new(),
        net: None,
        refusal: None,
    };
    for Word { arg, opt, value } in words(args) {
        let Some(opt) = opt else {
            parsed.refuse(Refusal::Unknown { arg });
            continue;
        };
        parsed.judge(opt, value);
        parsed.given.extend(value.map(|v| (opt, v.clone())));
    }
    parsed
}

impl Parsed {
    /// Keeps the first defect.
    fn refuse(&mut self, refusal: Refusal) {
        self.refusal.get_or_insert(refusal);
    }

    /// Takes the next occurrence of `opt`, with its `value` if one follows it. The value of an
    /// option that is none of the run is not judged.
    ///
    /// Implements: TOR-TXCAP-011, TOR-TXCAP-013, TOR-TXCAP-115, TOR-TXCAP-134
    fn judge(&mut self, opt: Opt, value: Option<&OsString>) {
        // Only the comparison has options that are not its own: one of them makes a comparison.
        if opt != Opt::Result && !self.kind.options().contains(&opt) {
            self.refuse(Refusal::NotInComparison(opt));
            return;
        }
        if self.values(opt).next().is_some() {
            self.refuse(Refusal::Twice(opt));
        }
        let Some(value) = value else {
            self.refuse(Refusal::NoValue(opt));
            return;
        };
        match opt {
            Opt::Table => self.path(Role::Table, value),
            Opt::Capture => self.path(Role::Capture, value),
            Opt::CaptureA => self.path(Role::CaptureA, value),
            Opt::CaptureB => self.path(Role::CaptureB, value),
            Opt::Net => match Net::ALL.into_iter().find(|net| value == net.name()) {
                Some(net) => self.net = Some(net),
                None => self.refuse(Refusal::Net),
            },
            // No line shows this path, so it may begin with `unreadable` and a blank.
            Opt::Result if word::shows_as_given(value) => {}
            Opt::Result => self.refuse(Refusal::ResultPath),
        }
    }

    /// Refuses the path `value` of `role` when its line cannot show it as given. No other word
    /// needs this: one a line cannot show is no option and no network, so it is refused as such,
    /// but for the path of `--result`, which no line shows.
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
    /// `--capture`, of `--capture-a` and of `--capture-b`.
    ///
    /// Implements: TOR-TXCAP-006
    #[must_use]
    pub fn files_given(&self) -> Vec<(Role, &OsStr)> {
        Role::ALL
            .into_iter()
            .flat_map(|role| self.values(role.opt()).map(move |path| (role, path)))
            .collect()
    }

    /// The path of the result file, when one is asked for.
    ///
    /// Implements: TOR-TXCAP-134
    #[must_use]
    pub fn result_file(&self) -> Option<&OsStr> {
        self.values(Opt::Result).next()
    }

    /// The run asked for, when each of its options is given once and has a value it takes, and no
    /// other word is there.
    ///
    /// # Errors
    ///
    /// The first defect and the options without a value.
    ///
    /// Implements: TOR-TXCAP-002, TOR-TXCAP-006, TOR-TXCAP-011, TOR-TXCAP-013, TOR-TXCAP-115
    pub fn check(&self) -> Result<Run, Refused> {
        let mut missing = self.kind.options().to_vec();
        missing.retain(|&o| {
            self.values(o).next().is_none() && self.refusal != Some(Refusal::NoValue(o))
        });
        let run = match self.kind {
            Kind::One => self.net.map(|net| Run::One(Options { net })),
            Kind::Comparison => Some(Run::Comparison),
        };
        match run {
            Some(run) if self.refusal.is_none() && missing.is_empty() => Ok(run),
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
