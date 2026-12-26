// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! Reservations of End Systems (`reserve`, `resume`, `release`): the table, which takes the time as
//! an [`Instant`] and does no I/O, and the agent's commands on it.
//!
//! A reservation is held by the connection that took it. It ends with `release`, with that
//! connection, after [`proto::SILENCE`] without a command on it, and with the agent; a capture
//! started in it is stopped then. A resumable one does not end with its connection: it is lost,
//! until a `resume` moves it to another connection or the silence ends it.

use std::fs::File;
use std::io::{self, Read};
use std::time::{Duration, Instant};

use super::{Agent, Msg, owed};
use crate::remote::proto::{self, Command, Event, MAX_RESERVE_TEXT, Reserve};

/// Environment variable with a shorter [`proto::SILENCE`] in ms (tests only).
pub(super) const SILENCE_ENV: &str = "SCOPE_TEST_SILENCE_MS";

/// The longest line that [`waiting_resume`] reads, in bytes; the client's has about 40.
const MAX_RESUME_LINE: usize = 256;

/// The id in the command line `line` when it is a `resume`. A longer line is taken for another
/// command, so that the table in a waiting `start` is not decoded for this.
fn waiting_resume(line: &str) -> Option<String> {
    if line.len() > MAX_RESUME_LINE {
        return None;
    }
    match proto::parse_command(line) {
        Ok(Command::Resume { id }) => Some(id),
        _ => None,
    }
}

/// 8 hex digits from `/dev/urandom`: the first part of this agent's reservation ids, so that an id
/// of an earlier agent matches none of this one.
///
/// # Errors
/// Reading `/dev/urandom`.
pub(super) fn id_prefix() -> io::Result<String> {
    let mut bytes = [0; 4];
    File::open("/dev/urandom")?.read_exact(&mut bytes)?;
    Ok(proto::hex(&bytes))
}

/// The refusal of `end_system` that `held` holds.
pub(super) fn reserved_by(end_system: &str, held: &Held) -> String {
    format!("{end_system} is reserved by {}: {}", held.who, held.why)
}

/// The refusal of a `release` or `resume` of the reservation `id`, which does not exist.
fn not_held(id: &str) -> String {
    format!("the reservation {id} is not held")
}

/// The refusal of a `start` in the reservation `id`, which no longer exists.
fn ended(id: &str) -> String {
    format!("the reservation {id} has ended")
}

/// A reservation that is held.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Held {
    pub id: String,
    /// The connection that holds it, or held it last when it is `lost`.
    pub conn: u64,
    /// Its End Systems, in the order of the `reserve`.
    pub end_systems: Vec<String>,
    pub who: String,
    pub why: String,
    /// It outlives its connection, and `resume` moves it.
    pub resumable: bool,
    /// Its connection has closed; only a resumable one is held then.
    pub lost: bool,
    /// When it was taken.
    pub since: Instant,
    /// The last command of its connection.
    heard: Instant,
}

/// The reservations of the agent.
#[derive(Debug)]
pub(super) struct Reservations {
    /// The first part of every id.
    prefix: String,
    /// The number of the last id.
    count: u64,
    /// Oldest first.
    held: Vec<Held>,
    silence: Duration,
}

impl Reservations {
    /// No reservation yet; ids start with `prefix`, a holder silent for `silence` loses its own.
    pub fn new(prefix: String, silence: Duration) -> Self {
        Self {
            prefix,
            count: 0,
            held: Vec::new(),
            silence,
        }
    }

    /// The reservation that holds `end_system`.
    pub fn of(&self, end_system: &str) -> Option<&Held> {
        self.held
            .iter()
            .find(|h| h.end_systems.iter().any(|e| e == end_system))
    }

    /// The reservation `id`.
    pub fn get(&self, id: &str) -> Option<&Held> {
        self.held.iter().find(|h| h.id == id)
    }

    /// Holds the End Systems of `r` for connection `conn` and gives the id: all of them or none.
    /// `free` refuses an End System for reasons outside this table (unknown, captured).
    ///
    /// # Errors
    /// Why the reservation is refused.
    pub fn take(
        &mut self,
        conn: u64,
        r: Reserve,
        now: Instant,
        free: impl Fn(&str) -> Result<(), String>,
    ) -> Result<String, String> {
        text("who", &r.who)?;
        text("why", &r.why)?;
        if r.end_systems.is_empty() {
            return Err("no End System given".into());
        }
        for (i, es) in r.end_systems.iter().enumerate() {
            if r.end_systems[..i].contains(es) {
                return Err(format!("End System {es} given twice"));
            }
            if let Some(held) = self.of(es) {
                return Err(reserved_by(es, held));
            }
            free(es)?;
        }
        self.count += 1;
        let id = format!("{}-{}", self.prefix, self.count);
        self.held.push(Held {
            id: id.clone(),
            conn,
            end_systems: r.end_systems,
            who: r.who,
            why: r.why,
            resumable: r.resumable,
            lost: false,
            since: now,
            heard: now,
        });
        Ok(id)
    }

    /// Ends the reservation `id`.
    pub fn release(&mut self, id: &str) -> Option<Held> {
        let at = self.held.iter().position(|h| h.id == id)?;
        Some(self.held.remove(at))
    }

    /// Moves the resumable reservation `id` to connection `conn`, whose command came at `now`.
    ///
    /// # Errors
    /// `id` is not held or not resumable.
    pub fn resume(&mut self, id: &str, conn: u64, now: Instant) -> Result<&Held, String> {
        let held = self.held.iter_mut().find(|h| h.id == id);
        let held = held.ok_or_else(|| not_held(id))?;
        if !held.resumable {
            return Err(format!("the reservation {id} is not resumable"));
        }
        held.conn = conn;
        held.lost = false;
        held.heard = now;
        Ok(held)
    }

    /// Connection `conn` has closed: ends its reservations, but marks the resumable ones as lost.
    pub fn closed(&mut self, conn: u64) -> Vec<Held> {
        for h in self.held.iter_mut().filter(|h| h.conn == conn) {
            h.lost = h.resumable;
        }
        self.end(|h| h.conn == conn && !h.resumable)
    }

    /// A command of connection `conn` came at `at` and has waited or run until `now`.
    pub fn heard(&mut self, conn: u64, at: Instant, now: Instant) {
        self.hear(|h| h.conn == conn, at, now);
    }

    /// A `resume` of the reservation `id` came at `at` and still waits at `now`.
    pub fn resume_waits(&mut self, id: &str, at: Instant, now: Instant) {
        self.hear(|h| h.id == id && h.resumable, at, now);
    }

    /// The silence of the reservations that `which` picks counts from `now` on, unless it was over
    /// at `at`: what comes later keeps nothing, also when the agent was too busy to end them.
    fn hear(&mut self, which: impl Fn(&Held) -> bool, at: Instant, now: Instant) {
        for h in self.held.iter_mut().filter(|h| which(h)) {
            if at.saturating_duration_since(h.heard) < self.silence {
                h.heard = h.heard.max(now);
            }
        }
    }

    /// Ends the reservations, lost ones among them, whose last command is the silence old by `now`.
    pub fn silent(&mut self, now: Instant) -> Vec<Held> {
        let silence = self.silence;
        self.end(|h| now.saturating_duration_since(h.heard) >= silence)
    }

    /// When the next holder could have been silent for too long; `None` without reservations.
    pub fn next_look(&self) -> Option<Instant> {
        self.held.iter().map(|h| h.heard + self.silence).min()
    }

    /// The reservations as `status` shows them at `now`.
    pub fn list(&self, now: Instant) -> Vec<proto::Reservation> {
        let ms = |h: &Held| {
            let held = now.saturating_duration_since(h.since).as_millis();
            u64::try_from(held).unwrap_or(u64::MAX)
        };
        self.held
            .iter()
            .map(|h| proto::Reservation {
                id: h.id.clone(),
                end_systems: h.end_systems.clone(),
                who: h.who.clone(),
                why: h.why.clone(),
                held_ms: ms(h),
                lost: h.lost,
            })
            .collect()
    }

    /// Takes the reservations out that `which` picks.
    fn end(&mut self, mut which: impl FnMut(&Held) -> bool) -> Vec<Held> {
        let (ended, kept) = std::mem::take(&mut self.held)
            .into_iter()
            .partition(|h| which(h));
        self.held = kept;
        ended
    }
}

/// Refuses a `who` or `why` (`field`) that is empty, longer than [`MAX_RESERVE_TEXT`] characters
/// or has a control character.
fn text(field: &str, value: &str) -> Result<(), String> {
    let n = value.chars().count();
    if n == 0 || n > MAX_RESERVE_TEXT {
        return Err(format!(
            "`{field}` must have 1 to {MAX_RESERVE_TEXT} characters, it has {n}"
        ));
    }
    if value.chars().any(char::is_control) {
        return Err(format!("`{field}` has a control character"));
    }
    Ok(())
}

impl Agent {
    /// Runs a `reserve` of connection `conn`. An End System that is being captured is refused, and
    /// one whose cards are still to be put back.
    pub(super) fn reserve(&mut self, conn: u64, r: Reserve) -> Result<Event, String> {
        let (ports, captures, owed) = (&self.cfg.file.ports, &self.captures, &self.owed);
        let free = |es: &str| {
            if !ports.iter().any(|p| p.end_system == es) {
                return Err(format!(
                    "End System {es} unknown (not in the agent's configuration)"
                ));
            }
            match captures.of(es) {
                Some(c) => Err(super::start::being_captured(es, &c.file)),
                None => owed::not_owed(owed, es),
            }
        };
        let id = self.reservations.take(conn, r, Instant::now(), free)?;
        Ok(Event::Reserved { id })
    }

    /// Runs a `resume` of connection `conn`: the reservation `id` is its own from now on.
    pub(super) fn resume(&mut self, conn: u64, id: &str) -> Result<Event, String> {
        let held = self.reservations.resume(id, conn, Instant::now())?;
        elog!("agent: reservation {id} of {} resumed", held.who);
        Ok(Event::Reserved { id: id.into() })
    }

    /// Runs a `release`: ends the reservation `id` and the captures started in it.
    pub(super) fn release(&mut self, id: &str) -> Result<Event, String> {
        let held = self.reservations.release(id).ok_or_else(|| not_held(id))?;
        self.ended(&held, "released");
        Ok(Event::Released { id: id.into() })
    }

    /// Refuses a `start` of `end_system` in the reservation `id` (`None`: in none).
    pub(super) fn may_start(&self, end_system: &str, id: Option<&str>) -> Result<(), String> {
        if self.reservations.of(end_system).is_some() {
            return self.may_stop(end_system, id);
        }
        match id {
            None => Ok(()),
            Some(id) if self.reservations.get(id).is_some() => {
                Err(format!("the reservation {id} does not hold {end_system}"))
            }
            Some(id) => Err(ended(id)),
        }
    }

    /// Refuses a `stop` of a capture of `end_system` by a client of the reservation `id` (`None`:
    /// of none) when another reservation holds the End System.
    pub(super) fn may_stop(&self, end_system: &str, id: Option<&str>) -> Result<(), String> {
        match self.reservations.of(end_system) {
            Some(held) if Some(held.id.as_str()) != id => Err(reserved_by(end_system, held)),
            _ => Ok(()),
        }
    }

    /// Ends the reservations of connection `conn`, which has closed, but for the resumable ones.
    pub(super) fn closed(&mut self, conn: u64) {
        let ended = self.reservations.closed(conn);
        let held = self.reservations.held.iter();
        for h in held.filter(|h| h.conn == conn && h.lost) {
            elog!(
                "agent: reservation {} of {} lost its connection",
                h.id,
                h.who
            );
        }
        for held in ended {
            self.ended(&held, "ended with its connection");
        }
    }

    /// Ends the reservations of silent holders. A connection whose command waits in `pending`
    /// is not silent, and a reservation whose `resume` waits there is kept for it, if they came in
    /// time. True when one ended (its captures are stopped, and messages may have come).
    pub(super) fn look(&mut self) -> bool {
        let now = Instant::now();
        for m in &self.pending {
            if let Msg::Line { conn, at, .. } | Msg::TooLong { conn, at } = m {
                self.reservations.heard(*conn, *at, now);
            }
            if let Msg::Line { at, line, .. } = m
                && let Some(id) = waiting_resume(line)
            {
                self.reservations.resume_waits(&id, *at, now);
            }
        }
        let silent = self.reservations.silent(now);
        for held in &silent {
            let how = if held.lost {
                "ended: its connection was lost and nobody resumed it"
            } else {
                "ended: its holder was silent"
            };
            self.ended(held, how);
        }
        !silent.is_empty()
    }

    /// Stops the captures started in the reservation `held`, which has ended (`how`).
    fn ended(&mut self, held: &Held, how: &str) {
        elog!("agent: reservation {} of {} {how}", held.id, held.who);
        for file in self.captures.started_in(&held.id) {
            if let Some(run) = self.captures.take(&file)
                && let Err(e) = self.finish(run)
            {
                elog!("agent: {e}");
            }
        }
    }
}

#[cfg(test)]
mod tests;
