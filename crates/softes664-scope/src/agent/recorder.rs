// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The capture recorder as the agent runs it: its command line under the guard, and what its end
//! means for the user. The exit status alone decides that; the text of its line may change.

use std::ffi::OsStr;
use std::fs::File;
use std::path::Path;
use std::process::{Command, ExitStatus, Stdio};

use softes664_capture_agent::request::{Mode, Opt};

use super::guard::{self, SUBCOMMAND};
use crate::remote::proto;

/// The exit statuses of the recorder other than 0, a whole recording.
const STOPPED: i32 = 1;
const REFUSED: i32 = 2;

/// What stands before the cause in the recorder's line.
const BEFORE_CAUSE: [&str; 2] = ["refused: ", "aborted: "];

/// One run of the recorder.
pub struct Run<'a> {
    /// Our own binary.
    pub guard: &'a Path,
    /// The recorder and its configuration file.
    pub program: &'a Path,
    pub config: &'a Path,
    /// The interface to record.
    pub port: &'a str,
    /// The file it makes, a name that is free.
    pub output: &'a Path,
}

impl Run<'_> {
    /// The command: the recorder under the guard, always in mode adapter; `lock`, the open lock file
    /// of the port, is the standard input of both, and their standard error is piped. The command
    /// holds `lock` until it is dropped.
    pub fn command(&self, lock: File) -> Command {
        let mut cmd = Command::new(self.guard);
        cmd.args([SUBCOMMAND, "--"]).arg(self.program);
        for (option, value) in [
            (Opt::Interface, OsStr::new(self.port)),
            (Opt::Config, self.config.as_os_str()),
            (Opt::Output, self.output.as_os_str()),
            (Opt::Mode, OsStr::new(Mode::Adapter.name())),
        ] {
            cmd.arg(option.word()).arg(value);
        }
        cmd.stdin(lock).stdout(Stdio::null()).stderr(Stdio::piped());
        cmd
    }
}

/// Why a recorder did not end well.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fault {
    /// It refused the port before it recorded.
    pub refused: bool,
    /// For the user, without the port.
    pub why: String,
}

/// The fault of a recorder that ended with `status` (`None`: not known), the one its guard gives on;
/// `stopped`: it was asked to. `lines` is its standard error. `None` when it ended well.
pub fn fault<S: AsRef<str>>(
    status: Option<ExitStatus>,
    stopped: bool,
    lines: &[S],
) -> Option<Fault> {
    let code = status.and_then(|s| s.code());
    let why = match code {
        Some(0) if stopped => return None,
        Some(REFUSED) => proto::REFUSED.to_owned() + &cause(lines),
        Some(STOPPED) => proto::STOPPED.to_owned() + &cause(lines),
        _ => {
            let status = match (code, status) {
                (Some(code), _) => guard::shown(code),
                (None, Some(status)) => format!("its guard's {status}"),
                (None, None) => "a status that is not known".into(),
            };
            format!("the recorder ended with {status}: {}", all(lines))
        }
    };
    Some(Fault {
        refused: code == Some(REFUSED),
        why,
    })
}

/// The cause in the recorder's line, the last of `lines` that has one; all of them when none has.
fn cause<S: AsRef<str>>(lines: &[S]) -> String {
    let cause_in = |line: &str| {
        let ends = BEFORE_CAUSE.iter();
        let first = ends
            .filter_map(|b| line.find(b).map(|at| at + b.len()))
            .min()?;
        Some(line[first..].to_owned())
    };
    let found = lines.iter().rev().find_map(|line| cause_in(line.as_ref()));
    found.unwrap_or_else(|| all(lines))
}

/// `lines` as one.
fn all<S: AsRef<str>>(lines: &[S]) -> String {
    let lines: Vec<&str> = lines.iter().map(AsRef::as_ref).collect();
    if lines.is_empty() {
        "it said nothing".into()
    } else {
        lines.join(" | ")
    }
}

#[cfg(test)]
mod tests;
