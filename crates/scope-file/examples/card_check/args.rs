// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The command line.

use std::ffi::OsString;
use std::path::PathBuf;
use std::slice::Iter;
use std::str::FromStr;

/// What is asked for.
#[derive(Debug)]
pub enum Command {
    /// Check a recording.
    Run(Box<Options>),
    /// Measure the rates of clocks.
    Rate {
        /// The readings of the clocks.
        clocks: PathBuf,
        /// The log of the time service.
        ntp: PathBuf,
        /// The clocks that must have readings.
        wanted: Vec<String>,
    },
}

/// The options of `run`; the module comment of the program says what each means.
#[derive(Debug, Default)]
pub struct Options {
    pub recording: PathBuf,
    pub status: i32,
    pub want_status: i32,
    /// Schedule file and log of each sending.
    pub sent: Vec<(PathBuf, PathBuf)>,
    pub config: Option<PathBuf>,
    pub from: Option<i64>,
    pub until: Option<i64>,
    pub losses: u64,
    /// Number of the sending, from 1.
    pub mark: Option<usize>,
    pub clocks: Option<Clocks>,
}

/// The readings of the clocks, and which of them are of the two ports.
#[derive(Debug)]
pub struct Clocks {
    pub file: PathBuf,
    pub tx: String,
    pub rx: String,
}

/// Reads the arguments; the error says what is wrong with them.
pub fn parse(args: &[OsString]) -> Result<Command, String> {
    let mut args = args.iter();
    match args.next().and_then(|a| a.to_str()) {
        Some("run") => run(args).map(|o| Command::Run(Box::new(o))),
        Some("rate") => rate(args),
        _ => Err("the first argument is run or rate".into()),
    }
}

fn run(mut args: Iter<'_, OsString>) -> Result<Options, String> {
    let (mut recording, mut status, mut want_status) = (None, None, None);
    let (mut config, mut from, mut until) = (None, None, None);
    let (mut losses, mut mark) = (None, None);
    let (mut clocks, mut tx, mut rx) = (None, None, None);
    let mut sent = Vec::new();
    while let Some(opt) = args.next() {
        let opt = opt.to_string_lossy();
        let args = &mut args;
        match &*opt {
            "--recording" => once(&opt, &mut recording, path(&opt, args)?)?,
            "--status" => once(&opt, &mut status, number(&opt, args)?)?,
            "--want-status" => once(&opt, &mut want_status, number(&opt, args)?)?,
            "--sent" => sent.push((path(&opt, args)?, path(&opt, args)?)),
            "--config" => once(&opt, &mut config, path(&opt, args)?)?,
            "--from" => once(&opt, &mut from, number(&opt, args)?)?,
            "--until" => once(&opt, &mut until, number(&opt, args)?)?,
            "--losses" => once(&opt, &mut losses, number(&opt, args)?)?,
            "--mark" => once(&opt, &mut mark, number(&opt, args)?)?,
            "--clocks" => once(&opt, &mut clocks, path(&opt, args)?)?,
            "--tx-clock" => once(&opt, &mut tx, word(&opt, args)?)?,
            "--rx-clock" => once(&opt, &mut rx, word(&opt, args)?)?,
            _ => return Err(format!("{opt} is no option of run")),
        }
    }
    let clocks = match (clocks, tx, rx) {
        (None, None, None) => None,
        (Some(file), Some(tx), Some(rx)) => Some(Clocks { file, tx, rx }),
        _ => return Err("--clocks, --tx-clock and --rx-clock go together".into()),
    };
    let options = Options {
        recording: recording.ok_or("--recording is missing")?,
        status: status.ok_or("--status is missing")?,
        want_status: want_status.unwrap_or(0),
        sent,
        config,
        from,
        until,
        losses: losses.unwrap_or(0),
        mark,
        clocks,
    };
    if options.sent.is_empty() {
        return Err("--sent is missing".into());
    }
    if !(0..=1).contains(&options.want_status) {
        return Err("--want-status is 0 or 1: after a refusal there is no file".into());
    }
    if let Some(k) = options.mark {
        if !(1..=options.sent.len()).contains(&k) {
            return Err(format!("--mark {k}: there is no such --sent"));
        }
        if options.losses == 0 {
            return Err("--mark needs --losses".into());
        }
    }
    Ok(options)
}

fn rate(mut args: Iter<'_, OsString>) -> Result<Command, String> {
    let (mut clocks, mut ntp) = (None, None);
    let mut wanted = Vec::new();
    while let Some(opt) = args.next() {
        let opt = opt.to_string_lossy();
        match &*opt {
            "--clocks" => once(&opt, &mut clocks, path(&opt, &mut args)?)?,
            "--ntp" => once(&opt, &mut ntp, path(&opt, &mut args)?)?,
            "--clock" => wanted.push(word(&opt, &mut args)?),
            _ => return Err(format!("{opt} is no option of rate")),
        }
    }
    Ok(Command::Rate {
        clocks: clocks.ok_or("--clocks is missing")?,
        ntp: ntp.ok_or("--ntp is missing")?,
        wanted,
    })
}

/// Puts `value` into `place`, which must be empty.
fn once<T>(opt: &str, place: &mut Option<T>, value: T) -> Result<(), String> {
    match place.replace(value) {
        None => Ok(()),
        Some(_) => Err(format!("{opt} is given twice")),
    }
}

fn value<'a>(opt: &str, args: &mut Iter<'a, OsString>) -> Result<&'a OsString, String> {
    args.next()
        .ok_or_else(|| format!("{opt} is missing a value"))
}

fn path(opt: &str, args: &mut Iter<'_, OsString>) -> Result<PathBuf, String> {
    value(opt, args).map(PathBuf::from)
}

fn word(opt: &str, args: &mut Iter<'_, OsString>) -> Result<String, String> {
    let v = value(opt, args)?;
    v.to_str()
        .map(str::to_owned)
        .ok_or_else(|| format!("{opt}: {} is no text", v.display()))
}

fn number<T: FromStr>(opt: &str, args: &mut Iter<'_, OsString>) -> Result<T, String> {
    let v = word(opt, args)?;
    v.parse()
        .map_err(|_| format!("{opt}: {v:?} is no number it can have"))
}
