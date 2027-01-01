// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The analyzer's output: the identification, the failure and value lines and the verdict, or one
//! `ERROR` line, in the forms a machine reads them in (TOR-TXCAP-006 to 008, 010, 012, 107, 113).
//!
//! [`Report::write`] writes the lines one by one, so no second copy of them is held (012), in a
//! fixed order whatever order they were added in: failures by UID, then by place (the run, then
//! the frames by record, in a comparison those of network A first). The value lines follow them in
//! the order of [`Results::values`]. Numbers are formed from integers only, stamps in s with 6 or 9
//! decimals. The output is UTF-8 and only a line feed ends a line: a word of the command line is
//! shown by [`word`], and every other text is formed here or in a check, but for the set-up fields,
//! which the decoder takes in printable ASCII only.

use std::ffi::OsString;
use std::fmt;
use std::io::{self, Write};

use crate::NS_PER_US;
use crate::cli::{Net, Role};
use crate::pcapng::{Record, Resolution};
use crate::result::reasons::Reasons;
use crate::word::{self, UNREADABLE};

/// Nanoseconds in a second.
const NS_PER_S: i64 = 1_000_000_000;

/// The version on the `tool` line: the crate's.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// The first lines of the output: the tool, the options and the input files given.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Identification {
    /// The options shown as `option` lines: name and value as given, in the order shown.
    pub options: Vec<(&'static str, OsString)>,
    /// The input files given, in the order shown.
    pub inputs: Vec<Input>,
}

/// An input file given.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Input {
    /// Its role.
    pub role: Role,
    /// Its path as given.
    pub path: OsString,
    /// It could be read.
    pub readable: bool,
}

/// The stamp of a capture record, shown in s at the file's resolution.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Stamp {
    /// The stamp in ns, 0 or more, as the decoder computes it.
    pub ns: i64,
    /// The resolution of the file's stamps: ns (9 decimals) or us (6 decimals).
    pub resolution: Resolution,
}

impl Stamp {
    /// That of `record` of a capture whose stamps are written in `resolution`.
    fn of(resolution: Resolution, record: &Record<'_>) -> Stamp {
        Stamp {
            ns: record.stamp_ns,
            resolution,
        }
    }
}

impl fmt::Display for Stamp {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // The decoder gives no stamp below 0.
        let whole_s = self.ns.wrapping_div(NS_PER_S);
        let rest_ns = self.ns.wrapping_rem(NS_PER_S);
        match self.resolution {
            Resolution::Micros => write!(f, "{whole_s}.{:06}", rest_ns.wrapping_div(NS_PER_US)),
            Resolution::Nanos => write!(f, "{whole_s}.{rest_ns:09}"),
        }
    }
}

/// Where a failure lies. The order of the variants is the order of the failure lines.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Place {
    /// The run: no frame concerned.
    Run,
    /// A record of the capture.
    Frame {
        /// The record's number in the file, from 1.
        record: u64,
        /// Its stamp.
        stamp: Stamp,
    },
    /// A record of one of the two captures of a comparison.
    Compared {
        /// The network of the capture.
        net: Net,
        /// The record's number in the file of that network, from 1.
        record: u64,
        /// Its stamp.
        stamp: Stamp,
    },
}

impl Place {
    /// The place of `record` of a capture whose stamps are written in `resolution`.
    #[must_use]
    pub fn frame(resolution: Resolution, record: &Record<'_>) -> Place {
        Place::Frame {
            record: record.number,
            stamp: Stamp::of(resolution, record),
        }
    }

    /// The place of `record` of the capture of network `net` in a comparison, whose stamps are
    /// written in `resolution`.
    #[must_use]
    pub fn compared(net: Net, resolution: Resolution, record: &Record<'_>) -> Place {
        Place::Compared {
            net,
            record: record.number,
            stamp: Stamp::of(resolution, record),
        }
    }
}

impl fmt::Display for Place {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Place::Run => f.write_str("run"),
            Place::Frame { record, stamp } => write!(f, "frame {record} {stamp}"),
            Place::Compared { net, record, stamp } => {
                write!(f, "frame {} {record} {stamp}", net.name())
            }
        }
    }
}

/// A failed check at one place. The order of the fields is the order of the failure lines.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Failure {
    /// The number of the requirement the check implements (`nnn` of `TOR-TXCAP-nnn`).
    pub uid: u16,
    /// Where it failed.
    pub place: Place,
    /// What failed, one line.
    pub text: String,
}

impl Failure {
    /// The line of check `uid` that lost its input by the failure of check `by`.
    #[must_use]
    pub fn blocked(uid: u16, by: u16) -> Failure {
        Failure {
            uid,
            place: Place::Run,
            text: format!("not judged: {} failed", Uid(by)),
        }
    }

    /// The line of check `uid` that says it was blocked by check `by`, which has no failure line
    /// of its own or is the check itself: the check fails.
    #[must_use]
    pub fn false_block(uid: u16, by: u16) -> Failure {
        Failure {
            uid,
            place: Place::Run,
            text: format!(
                "blocked by {}, which has no failure line of its own",
                Uid(by)
            ),
        }
    }

    /// The line of check `uid`, which a run judges and this version does not have.
    #[must_use]
    pub fn not_built(uid: u16) -> Failure {
        Failure {
            uid,
            place: Place::Run,
            text: "not built".to_owned(),
        }
    }
}

impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "FAIL {} {} {}", Uid(self.uid), self.place, self.text)
    }
}

/// A requirement's name, `TOR-TXCAP-` and three digits.
struct Uid(u16);

impl fmt::Display for Uid {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "TOR-TXCAP-{:03}", self.0)
    }
}

/// A value for the run record, one `value` line. The order of the variants is that of the lines of
/// a run on one capture, then that of the lines of a comparison.
///
/// Implements: TOR-TXCAP-010, TOR-TXCAP-107, TOR-TXCAP-126
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Value {
    /// The records of the capture that are no ES frames.
    Skipped {
        /// Their number.
        records: usize,
    },
    /// The set-up of the capture.
    Setup {
        /// The seven `key=value` fields of the set-up line, as the capture gives them.
        fields: String,
    },
    /// The entry of the first ES frame.
    Opening {
        /// Its index in the table's entries and its time, us; `None` without a placement.
        entry: Option<(usize, u32)>,
    },
    /// The losses of the link.
    Losses {
        /// Those of the whole capture.
        total: u32,
        /// Those before the first ES frame.
        first: u32,
        /// Those after the last ES frame.
        last: u32,
        /// The damaged frames counted while the link was lost.
        damaged: u32,
    },
    /// A pause: losses between two consecutive ES frames.
    Pause {
        /// The record number of the ES frame before it.
        before: u64,
        /// The record number of the ES frame after it.
        after: u64,
        /// The losses in it.
        losses: u64,
        /// The later stamp less the earlier one, ns.
        step_ns: i64,
        /// The TX entries that went by in it; `None` without a placement.
        entries: Option<u64>,
    },
    /// A transmit VL of the network.
    Vl {
        /// Its id.
        vl_id: u16,
        /// The ES frames with its destination address.
        frames: usize,
        /// Its TX entries from the first to the last placed entry; `None` without a placement.
        entries: Option<u64>,
        /// The spread of the ES frames on its entries, ns, rounded up; `None` without one.
        spread_ns: Option<i128>,
    },
    /// The rate of the clock map.
    Rate {
        /// In hundredths of ppb; `None` without a placement.
        hundredths: Option<i128>,
    },
    /// The limits of the run.
    Limits {
        /// J, the transmit lateness bound, ns.
        j_ns: i64,
        /// Ls, the spread limit, ns.
        ls_ns: i64,
    },
    /// The spread of all ES frames.
    Spread {
        /// In ns, rounded up; `None` without a placement.
        spread_ns: Option<i128>,
    },
    /// The set-up of one capture of a comparison.
    SetupOf {
        /// The network of the capture.
        net: Net,
        /// The seven `key=value` fields of its set-up line, as the capture gives them.
        fields: String,
    },
    /// What one capture of a comparison holds.
    File {
        /// The network of the capture.
        net: Net,
        /// Its records that are no ES frames of this network.
        skipped: usize,
        /// Its frames to compare.
        frames: usize,
        /// Those of them that are judged.
        judged: usize,
        /// Its clock blocks.
        readings: usize,
        /// The losses of the link.
        losses: u32,
        /// The damaged frames counted while the link was lost.
        damaged: u32,
    },
    /// The time both captures of a comparison cover.
    CommonTime {
        /// Its length in host time, ns.
        length_ns: i128,
    },
    /// A gap of one capture of a comparison with its link lost.
    Gap {
        /// The network of the capture.
        net: Net,
        /// The record number of the ES frame before it; `None` at the start.
        before: Option<u64>,
        /// The record number of the ES frame after it; `None` at the end.
        after: Option<u64>,
        /// The losses in it.
        losses: u64,
        /// Its length in host time, ns.
        length_ns: i128,
        /// The judged frames of the other capture without a copy that it excuses.
        no_copy: usize,
    },
    /// The copies of a transmit VL of both networks.
    Copies {
        /// Its id.
        vl_id: u16,
        /// The pairs of a frame and its copy of which one at least is judged.
        pairs: usize,
        /// The least and the greatest time from a frame of network A to its copy on B that the
        /// host times of the pairs allow, ns; `None` without a pair.
        skew_ns: Option<(i128, i128)>,
    },
}

impl fmt::Display for Value {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Value::Skipped { records } => write!(f, "value skipped={records}"),
            Value::Setup { fields } => write!(f, "value setup {fields}"),
            Value::Opening { entry: None } => f.write_str("value opening none"),
            Value::Opening {
                entry: Some((index, time_us)),
            } => write!(f, "value opening entry={index} time_us={time_us}"),
            Value::Losses {
                total,
                first,
                last,
                damaged,
            } => write!(
                f,
                "value losses={total} first={first} last={last} damaged={damaged}"
            ),
            Value::Pause {
                before,
                after,
                losses,
                step_ns,
                entries,
            } => write!(
                f,
                "value pause before={before} after={after} losses={losses} pause_ns={step_ns} \
                 entries={}",
                or_none(entries.as_ref())
            ),
            Value::Vl {
                vl_id,
                frames,
                entries,
                spread_ns,
            } => write!(
                f,
                "value vl vl_id={} frames={frames} entries={} spread_ns={}",
                vl_hex(*vl_id),
                or_none(entries.as_ref()),
                or_none(spread_ns.as_ref())
            ),
            Value::Rate { hundredths } => {
                let rate = hundredths.map(Hundredths);
                write!(f, "value rate_ppb={}", or_none(rate.as_ref()))
            }
            Value::Limits { j_ns, ls_ns } => write!(f, "value j_ns={j_ns} limit_ns={ls_ns}"),
            Value::Spread { spread_ns } => {
                write!(f, "value spread_ns={}", or_none(spread_ns.as_ref()))
            }
            Value::SetupOf { net, fields } => {
                write!(f, "value setup net={} {fields}", net.name())
            }
            Value::File {
                net,
                skipped,
                frames,
                judged,
                readings,
                losses,
                damaged,
            } => write!(
                f,
                "value file net={} skipped={skipped} frames={frames} judged={judged} \
                 readings={readings} losses={losses} damaged={damaged}",
                net.name()
            ),
            Value::CommonTime { length_ns } => write!(f, "value common_ns={length_ns}"),
            Value::Gap {
                net,
                before,
                after,
                losses,
                length_ns,
                no_copy,
            } => write!(
                f,
                "value gap net={} before={} after={} losses={losses} length_ns={length_ns} \
                 no_copy={no_copy}",
                net.name(),
                Or(before.as_ref(), "start"),
                Or(after.as_ref(), "end")
            ),
            Value::Copies {
                vl_id,
                pairs,
                skew_ns,
            } => {
                let (least, most) = skew_ns.unzip();
                write!(
                    f,
                    "value copy vl_id={} pairs={pairs} skew_min_ns={} skew_max_ns={}",
                    vl_hex(*vl_id),
                    or_none(least.as_ref()),
                    or_none(most.as_ref())
                )
            }
        }
    }
}

/// `value`, or the word `none` for one the capture leaves undefined.
pub(crate) fn or_none<T>(value: Option<&T>) -> Or<'_, T> {
    Or(value, "none")
}

/// A value, or the word that stands for a missing one.
pub(crate) struct Or<'a, T>(Option<&'a T>, &'static str);

impl<T: fmt::Display> fmt::Display for Or<'_, T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.0 {
            Some(value) => value.fmt(f),
            None => f.write_str(self.1),
        }
    }
}

/// A number of hundredths with two decimals, `-` before one below 0.
pub(crate) struct Hundredths(pub(crate) i128);

impl fmt::Display for Hundredths {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let sign = if self.0 < 0 { "-" } else { "" };
        let whole = self.0.unsigned_abs().wrapping_div(100);
        let rest = self.0.unsigned_abs().wrapping_rem(100);
        write!(f, "{sign}{whole}.{rest:02}")
    }
}

/// What the checks found and the values for the run record.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Results {
    /// The failure lines, blocked and not built checks included, in any order.
    pub failures: Vec<Failure>,
    /// The value lines, in their order.
    pub values: Vec<Value>,
    /// The reasons for the result file, none without one.
    pub reasons: Reasons,
}

impl Results {
    /// Whether the run passed: no failure line, blocked and not built checks included.
    #[must_use]
    pub fn passed(&self) -> bool {
        self.failures.is_empty()
    }
}

/// How a run ends.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Ending {
    /// The checks ran: `PASS` when they passed, else `FAIL`. Its failures are in their order.
    Checked(Results),
    /// An input error, its cause.
    Error(String),
}

/// The whole output of a run: [`Report::checked`] or [`Report::error`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Report {
    /// The first lines.
    identification: Identification,
    /// The rest.
    ending: Ending,
}

impl Report {
    /// A run whose checks ran.
    #[must_use]
    pub fn checked(identification: Identification, mut results: Results) -> Report {
        // In place: equal failure lines are the same line, so their order does not show.
        results.failures.sort_unstable();
        Report {
            identification,
            ending: Ending::Checked(results),
        }
    }

    /// A run ended by an input error of `cause`.
    #[must_use]
    pub fn error(identification: Identification, cause: String) -> Report {
        Report {
            identification,
            ending: Ending::Error(cause),
        }
    }

    /// The exit status: 0 after `PASS`, 1 after `FAIL`, 2 after an input error.
    ///
    /// Implements: TOR-TXCAP-008
    #[must_use]
    pub fn status(&self) -> u8 {
        match &self.ending {
            Ending::Checked(r) if r.passed() => 0,
            Ending::Checked(_) => 1,
            Ending::Error(_) => 2,
        }
    }

    /// Writes the output's lines to `out`, each ended by a line feed and written by itself: `out`
    /// has to be buffered, and flushed after it.
    ///
    /// # Errors
    /// The first error of `out`; what was written before it stays.
    ///
    /// Implements: TOR-TXCAP-006, TOR-TXCAP-007, TOR-TXCAP-008, TOR-TXCAP-009, TOR-TXCAP-010
    pub fn write(&self, out: &mut impl Write) -> io::Result<()> {
        self.write_body(out)?;
        writeln!(out, "{}", self.last_line())
    }

    /// The last line of the output.
    ///
    /// Implements: TOR-TXCAP-008, TOR-TXCAP-011
    pub(crate) fn last_line(&self) -> String {
        match &self.ending {
            Ending::Checked(r) if r.passed() => "PASS".to_owned(),
            Ending::Checked(_) => "FAIL".to_owned(),
            Ending::Error(cause) => format!("ERROR {cause}"),
        }
    }

    /// Writes the output but its last line.
    ///
    /// # Errors
    /// Those of `out`.
    pub(crate) fn write_body(&self, out: &mut impl Write) -> io::Result<()> {
        writeln!(out, "tool {VERSION}")?;
        for (name, value) in &self.identification.options {
            writeln!(out, "option {name}={}", word::escaped(value))?;
        }
        for i in &self.identification.inputs {
            let role = i.role.name();
            let path = word::escaped_path(&i.path);
            if i.readable {
                writeln!(out, "input {role} {path}")?;
            } else {
                writeln!(out, "input {role} {UNREADABLE} {path}")?;
            }
        }
        if let Ending::Checked(r) = &self.ending {
            for f in &r.failures {
                writeln!(out, "{f}")?;
            }
            for v in &r.values {
                writeln!(out, "{v}")?;
            }
        }
        Ok(())
    }

    /// The report of a run that ends in the input error `cause` in place of this one's end.
    pub(crate) fn ended_by(self, cause: String) -> Report {
        Report::error(self.identification, cause)
    }
}

/// A VL id as `0x` and 4 lower-case hex digits, its form in the value lines and in those of 050,
/// 077, 091 and 094.
pub(crate) fn vl_hex(vl_id: u16) -> String {
    format!("0x{vl_id:04x}")
}

#[cfg(test)]
mod tests;
