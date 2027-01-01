// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The run of an accepted request in its order (TOR-CAPAG-042): the settings, `ready`, `begin`, the
//! sending, `sent`, `end`, and everything put back.
//!
//! It is over early when the caller says `end` or is gone, when it says nothing for 10 min, when the
//! program is told to end, and when something goes wrong, this program itself included. However it
//! ends, [`run`] puts back what was changed.

use std::io::Write;
use std::thread;
use std::time::Duration;

use crate::clocks::{Clocks, LOOK_EVERY};
use crate::host::Host;
use crate::locks::RunFolder;
use crate::notes::Notes;
use crate::port;
use crate::proto::{self, Answer, Command};
use crate::put_back::put_back;
use crate::refuse::{PortRefusal, Refusal};
use crate::request::{BadRequest, Input};
use crate::send::{Look, Outgoing, Sending};

/// How long the links and clocks may take, before `ready` and once more at `begin`: a recording that is
/// started in between cuts the link.
const RIGHT_WITHIN: Duration = Duration::from_secs(30);
/// How long a caller may say nothing after `ready` and after `sent`.
const SILENT_AT_MOST: Duration = Duration::from_mins(10);

/// The machine of a run: beside what a [`Host`] does, what goes on by itself and what comes from
/// outside.
pub trait Machine: Host {
    /// Begins to look at the clocks and links of `ports` ([`Clocks::start`]).
    fn keep_clocks(&mut self, ports: &[&str]) -> Clocks;

    /// Whether the system has told the program to end.
    fn is_told_to_end(&mut self) -> bool;

    /// Says `what` to the people who keep the machine, not to the caller.
    fn say(&mut self, what: &str);
}

/// An accepted request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Job {
    /// The speed of the links in Mb/s.
    pub speed_mbps: u32,
    /// The files, each with its port.
    pub files: Vec<Outgoing>,
}

/// How a request has ended, everything put back that could be.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct End {
    /// The caller was told `begun`: frames may have gone out.
    pub begun: bool,
    /// What it was that ended it; `None` when the caller did.
    pub why: Option<Refusal>,
    /// What was not put back, for people.
    pub left: Vec<String>,
}

impl End {
    /// The end of a request that is refused before anything was changed.
    #[must_use]
    pub fn refused(why: Refusal) -> End {
        End {
            begun: false,
            why: Some(why),
            left: Vec::new(),
        }
    }

    /// The last line for the caller. A refusal names what was not put back as well.
    #[must_use]
    pub fn answer(&self) -> Answer {
        match &self.why {
            Some(why) if !self.begun => {
                let mut cause = why.to_string();
                if !self.left.is_empty() {
                    cause = format!("{cause}; not put back: {}", self.left.join("; "));
                }
                Answer::Refused { cause }
            }
            _ => Answer::Ended {
                left: self.left.clone(),
            },
        }
    }
}

/// Why a run goes no further.
#[derive(Debug, Clone)]
enum Stop {
    /// The caller has said `end`, or is gone.
    End,
    /// This has happened. Before `begun` it is what the caller is told.
    Because(Refusal),
}

impl From<Refusal> for Stop {
    fn from(why: Refusal) -> Stop {
        Stop::Because(why)
    }
}

/// Does `job` on `host` for the caller behind `input` and `output`, and puts everything back, noted in
/// `run`, whose lock the caller of this holds and which has no notes. The last line,
/// [`End::answer`], is left to say.
///
/// Implements: TOR-CAPAG-042
pub fn run(
    job: Job,
    input: &mut Input,
    output: &mut (impl Write + Send),
    run: &RunFolder,
    host: &mut (impl Machine + Send),
) -> End {
    let mut caller = Caller {
        input,
        output,
        ready: false,
        begin: false,
        begun: false,
        stop: None,
    };
    // In a thread of its own, so that a failure of this program ends in the put-back too, and the
    // real-time priority with the sending.
    let done = thread::scope(|scope| {
        let work = || work(job, &mut caller, run, host);
        let work = thread::Builder::new().spawn_scoped(scope, work);
        let work = work.map_err(|error| Refusal::Failed(error.to_string()))?;
        let failed = |_| Refusal::Failed("its journal tells where".to_owned());
        work.join().map_err(failed)?
    });
    let begun = caller.begun;
    let why = match done {
        Ok(()) | Err(Stop::End) => None,
        Err(Stop::Because(why)) => Some(why),
    };
    let left = match put_back(run, host) {
        Ok(outcome) => {
            for port in outcome.gone {
                host.say(&format!("port {port} is no longer there"));
            }
            outcome.left
        }
        Err(why) => vec![why.to_string()],
    };
    End { begun, why, left }
}

/// The run up to its end, without the put-back.
fn work<H: Machine>(
    job: Job,
    caller: &mut Caller<'_, impl Write>,
    run: &RunFolder,
    host: &mut H,
) -> Result<(), Stop> {
    caller.heed(host)?;
    let Job { speed_mbps, files } = job;
    let ports: Vec<String> = files.iter().map(|file| file.port.clone()).collect();
    let ports: Vec<&str> = ports.iter().map(String::as_str).collect();
    let mut notes = Notes::begin(run.notes()).map_err(Refusal::RunFolder)?;
    for &port in &ports {
        port::set(port, speed_mbps, host, run, &mut notes)
            .map_err(|why| Refusal::of_port(port, why))?;
        caller.heed(host)?;
    }
    let clocks = host.keep_clocks(&ports);
    let wait_for_clocks = |caller: &mut Caller<'_, _>, host: &mut H, is_so: IsSo| {
        wait_for_clocks(&clocks, is_so, &ports, speed_mbps, caller, host)
    };

    wait_for_clocks(caller, host, |clocks| clocks.state().is_right)?;
    let sending = Sending::prepare(files, host)?;
    caller.ready = true;
    caller.tell(&Answer::Ready {}, host);
    if !caller.wait_until(SILENT_AT_MOST, host, |caller| Ok(caller.begin))? {
        return Err(Refusal::Silence(SILENT_AT_MOST).into());
    }
    wait_for_clocks(caller, host, Clocks::begin)?;
    send(sending, &clocks, caller, host)?;

    // Nobody looks at clocks and links any more: nobody can use what is recorded from here on.
    if clocks.state().end_now {
        return Ok(());
    }
    if !caller.wait_until(SILENT_AT_MOST, host, |_| Ok(false))? {
        host.say("the caller has said nothing since the end of the sending");
    }
    Ok(())
}

/// Does the `sending`, for which everything is made, by `clocks` from `begun` to `sent`. A stop on the way
/// ends it early, and `sent` is said all the same.
///
/// The time from which the frames go is read by the first turn, when the thread has its real-time priority:
/// however long it waits for that, no frame gets late by it.
///
/// # Errors
/// It could not begin, and `begun` was not said.
///
/// Implements: TOR-CAPAG-040, TOR-CAPAG-043
fn send(
    mut sending: Sending,
    clocks: &Clocks,
    caller: &mut Caller<'_, impl Write>,
    host: &mut impl Machine,
) -> Result<(), Stop> {
    sending.begin(&clocks.state());
    // A sending is judged by its times, wherever it ran.
    if let Err(why) = host.keep_to_one_core() {
        host.say(&format!("the sending thread runs on any processor: {why}"));
    }
    host.take_real_time().map_err(Refusal::NoRealTime)?;
    caller.begun = true;
    // Before the first frame: a caller that has not heard it knows that none was sent.
    caller.tell(&Answer::Begun {}, host);
    loop {
        caller.listen(host);
        let look = Look {
            stop: caller.stop.is_some(),
            state: clocks.state(),
        };
        let Some(time) = sending.turn(&look, host) else {
            break;
        };
        host.wait(time);
    }
    for told in sending.troubles() {
        host.say(&told);
    }
    let sent = Answer::Sent {
        begin_raw_ns: sending.begin_ns(),
        ports: sending.into_sent(),
    };
    caller.tell(&sent, host);
    Ok(())
}

/// What is awaited of the clocks.
type IsSo = fn(&Clocks) -> bool;

/// Waits until `is_so`.
///
/// # Errors
/// It is not so in time, or cannot become so any more; or the run is over.
///
/// Implements: TOR-CAPAG-039
fn wait_for_clocks(
    clocks: &Clocks,
    is_so: IsSo,
    ports: &[&str],
    speed_mbps: u32,
    caller: &mut Caller<'_, impl Write>,
    host: &mut impl Machine,
) -> Result<(), Stop> {
    let look = |_: &Caller<'_, _>| {
        let state = clocks.state();
        if state.end_now {
            return Err(Refusal::Failed("nobody looks at the clocks".to_owned()));
        }
        state.unread.map_or_else(|| Ok(is_so(clocks)), Err)
    };
    if caller.wait_until(RIGHT_WITHIN, host, look)? {
        return Ok(());
    }
    for port in ports {
        if host.has_link(port) != Ok(true) {
            return Err(Refusal::of_port(port, PortRefusal::NoLink(speed_mbps)).into());
        }
    }
    Err(Refusal::UnevenClocks(RIGHT_WITHIN).into())
}

/// The caller, and what it has been told and has said.
struct Caller<'a, W> {
    input: &'a mut Input,
    output: &'a mut W,
    /// It was told `ready`.
    ready: bool,
    /// It has said `begin`.
    begin: bool,
    /// It was told `begun`.
    begun: bool,
    /// What ends the run, once something does.
    stop: Option<Stop>,
}

impl<W: Write> Caller<'_, W> {
    /// Hears what has come from the caller and the system, without waiting.
    fn listen(&mut self, host: &mut impl Machine) {
        let because = |why| Some(Stop::Because(Refusal::Request(why)));
        if self.stop.is_none() && host.is_told_to_end() {
            self.stop = because(BadRequest::ToldToEnd);
        }
        while self.stop.is_none() {
            match self.input.command() {
                Ok(None) => return,
                Ok(Some(Command::Begin {})) if self.ready && !self.begin => self.begin = true,
                Ok(Some(Command::End {})) | Err(BadRequest::Cut) => self.stop = Some(Stop::End),
                Ok(Some(_)) => self.stop = because(BadRequest::OutOfTurn),
                Err(why) => self.stop = because(why),
            }
        }
    }

    /// The same; an error when the run is over.
    fn heed(&mut self, host: &mut impl Machine) -> Result<(), Stop> {
        self.listen(host);
        self.stop.clone().map_or(Ok(()), Err)
    }

    /// Tells it `answer`. One that cannot be told is gone.
    fn tell(&mut self, answer: &Answer, host: &mut impl Machine) {
        if let Err(error) = proto::write_line(self.output, answer) {
            host.say(&format!("the caller is gone: {error}"));
            self.stop.get_or_insert(Stop::End);
        }
    }

    /// Waits until `is_so`, but not longer than `within`; gives whether it is.
    fn wait_until(
        &mut self,
        within: Duration,
        host: &mut impl Machine,
        mut is_so: impl FnMut(&Self) -> Result<bool, Refusal>,
    ) -> Result<bool, Stop> {
        let mut waited = Duration::ZERO;
        loop {
            self.heed(host)?;
            if is_so(self)? {
                return Ok(true);
            }
            if waited >= within {
                return Ok(false);
            }
            host.wait(LOOK_EVERY);
            waited += LOOK_EVERY;
        }
    }
}

#[cfg(test)]
mod tests;
