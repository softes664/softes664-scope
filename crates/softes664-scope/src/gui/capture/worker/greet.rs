// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The first questions of a session: [`greet`] asks what the capture machine has and takes up the
//! own capture there, the one this run of the viewer remembers or one that a former run lost.

use std::path::Path;
use std::sync::atomic::AtomicBool;

use super::{Ended, Followee, Out, faults, is_empty};
use crate::gui::capture::machine::Line;
use crate::gui::capture::own::{Back, Found, Own, WHY, in_use};
use crate::gui::capture::steady::Steady;
use crate::gui::capture::{Report, words};
use crate::remote::client::{self, Error, Place, Session, Status};
use crate::remote::proto::{Finished, PortInfo, Running};

/// What a session does after its first report.
pub(super) enum Next {
    /// Run jobs, and follow this capture; with `stop`, stop it first.
    Serve {
        followed: Option<Followee>,
        stop: bool,
    },
    /// Bring the own capture, which has ended.
    Bring(Box<Ended>),
}

/// Asks what the agent has and what became of the own capture in `back`; gives the report on it and
/// what comes next. What the agent said of `own` before that goes to `out` at once: the connection
/// may not outlive the next question. `cancel` ends each wait.
///
/// # Errors
/// The connection is lost, an unexpected answer, or [`Error::Aborted`].
pub(super) fn greet(
    s: &mut Session,
    back: &Back,
    out: &Out,
    cancel: &AtomicBool,
) -> Result<(Report, Next), Error> {
    // before anything else: its minute runs
    let held = match &back.own {
        Some(own) => {
            let sent = Steady::now();
            let held = resume(s, &own.id, cancel)?;
            out.send(if held {
                Report::Heard(sent)
            } else {
                Report::Ended
            });
            held
        }
        None => false,
    };
    // these say nothing of the reservation
    let ports = s.list(Some(cancel))?;
    let sent = Steady::now();
    let status = s.status(Some(cancel))?;
    let mut mine = Vec::new();
    let (found, next) = match (&back.dir, &back.own) {
        (None, _) => form(Vec::new()),
        (Some(dir), None) => lost_by_a_former_run(s, &status, dir, back, &mut mine, out, cancel)?,
        (Some(dir), Some(own)) => {
            mine.push(own.id.clone());
            // without the reservation it is somebody else's
            if let Some(running) = running(own, &status).filter(|_| held) {
                found_running(&own.id, running, dir, sent, back, out)
            } else {
                if held {
                    let_go(s, own, out, cancel)?;
                }
                let line = Line::good(if held || back.end_expected {
                    words::ENDED
                } else {
                    words::ENDED_AWAY
                });
                match &own.capture {
                    Some(capture) => {
                        let place = place_of(&own.id, capture, dir, back, out);
                        ended(capture, line, &status, &ports, place, back.copy_failed)
                    }
                    None if held && reached_maximum(&own.end_system, &status) => {
                        form(words::may_be_recorded())
                    }
                    None if held => form(Vec::new()),
                    None => form(words::may_be_recorded()),
                }
            }
        }
    };
    let report = Report::Connected {
        ports,
        taken: in_use(&status, &mine),
        max_capture_mb: status.max_capture_mb,
        found,
    };
    Ok((report, next))
}

/// Takes up the reservation `id`; `false` when it has ended.
fn resume(s: &mut Session, id: &str, cancel: &AtomicBool) -> Result<bool, Error> {
    match s.resume(id, Some(cancel)) {
        Ok(()) => Ok(true),
        Err(Error::Agent { .. }) => Ok(false),
        Err(e) => Err(e),
    }
}

/// No own capture: the form with `lines` under the address.
fn form(lines: Vec<Line>) -> (Found, Next) {
    let next = Next::Serve {
        followed: None,
        stop: false,
    };
    (Found::Nothing(lines), next)
}

/// The own capture `running` in the reservation `id`, whose files will go to `dir`; the agent has
/// answered a command sent at `heard` in it. A Stop of it that had no answer is carried out.
fn found_running(
    id: &str,
    running: &Running,
    dir: &Path,
    heard: Steady,
    back: &Back,
    out: &Out,
) -> (Found, Next) {
    let stop = back.stopping.iter().any(|s| s == id);
    let place = place_of(id, &running.capture, dir, back, out);
    let followee = Followee {
        capture: running.capture.clone(),
        id: id.into(),
        place: place.clone(),
    };
    let found = Found::Running {
        id: id.into(),
        running: Box::new(running.clone()),
        heard,
        stopping: stop,
        place,
    };
    let next = Next::Serve {
        followed: Some(followee),
        stop,
    };
    (found, next)
}

/// The capture `own`, whose reservation is held, as `status` shows it running.
fn running<'a>(own: &Own, status: &'a Status) -> Option<&'a Running> {
    status.captures.iter().find(|c| match &own.capture {
        Some(capture) => &c.capture == capture,
        None => c.end_system == own.end_system,
    })
}

/// The last capture of `end_system` ended at its maximum size, with nobody stopping it. It may be the own one,
/// whose name is not known here, or an older one of somebody else.
fn reached_maximum(end_system: &str, status: &Status) -> bool {
    let mut last = status.last.iter();
    last.any(|l| l.end_system == end_system && l.reached_max_mb.is_some())
}

/// Lets go of the reservation of `own`, which is held and whose capture does not run. Without a name there
/// is nothing to come back to: none was started, or it has ended, by itself ([`reached_maximum`]) or by a stop
/// whose answer was lost, which is not told.
fn let_go(s: &mut Session, own: &Own, out: &Out, cancel: &AtomicBool) -> Result<(), Error> {
    out.send(if own.capture.is_some() {
        Report::Ended
    } else {
        Report::Over
    });
    s.end_reservation(&own.id, Some(cancel))
}

/// The own capture `capture` has ended, as `line` says: it is to be brought to `place`, or the form comes when
/// the agent has said that there is nothing of it. `failed_before`: an earlier copy failed although the
/// connection held.
fn ended(
    capture: &str,
    line: Line,
    status: &Status,
    ports: &[PortInfo],
    place: Place,
    failed_before: bool,
) -> (Found, Next) {
    let finished = status.last.iter().find(|l| l.capture == capture);
    if let Some(finished) = finished.filter(|f| is_empty(f)) {
        let mut lines = vec![line];
        lines.extend(
            finished
                .reached_max_mb
                .into_iter()
                .flat_map(words::at_maximum),
        );
        lines.extend(words::not_recorded(finished, ports));
        lines.extend(faults(Some(finished)));
        return form(lines);
    }
    let size = finished.map_or(0, Finished::size);
    let ended = Ended {
        capture: capture.into(),
        finished: finished.cloned(),
        place,
        failed_before,
    };
    (Found::Ended { line, size }, Next::Bring(Box::new(ended)))
}

/// Where the files of the capture `capture` in the reservation `id` go: the place that this run of the viewer
/// remembers, with the table and the note, which are written now if they were not yet; else what a former
/// run left in `dir`.
fn place_of(id: &str, capture: &str, dir: &Path, back: &Back, out: &Out) -> Place {
    let known = back.places.iter().find(|(of, _)| of == id);
    let Some((_, known)) = known else {
        return Place::again(dir, capture);
    };
    let mut place = known.clone();
    // a fault here is met again, and told, on the way home
    let _ = place.ready(capture);
    // a Cancel may end the session before the report on it
    out.send(Report::Kept(place.clone()));
    place
}

/// Takes up the capture that a former run of the viewer lost: its reservation has lost its
/// connection and has this user's name and the dialog's reason. One without a capture is let go, and
/// the form says so when that may have ended by itself ([`reached_maximum`]). The reservations dealt with
/// go into `mine`.
fn lost_by_a_former_run(
    s: &mut Session,
    status: &Status,
    dir: &Path,
    back: &Back,
    mine: &mut Vec<String>,
    out: &Out,
    cancel: &AtomicBool,
) -> Result<(Found, Next), Error> {
    let who = client::default_who();
    let mut said = Vec::new();
    let lost = status.reservations.iter();
    for r in lost.filter(|r| r.lost && r.who == who && r.why == WHY) {
        let heard = Steady::now();
        if !resume(s, &r.id, cancel)? {
            continue;
        }
        mine.push(r.id.clone());
        let mut captures = status.captures.iter();
        if let Some(running) = captures.find(|c| r.end_systems.contains(&c.end_system)) {
            return Ok(found_running(&r.id, running, dir, heard, back, out));
        }
        if r.end_systems.iter().any(|es| reached_maximum(es, status)) {
            said = words::may_be_recorded();
        }
        s.end_reservation(&r.id, Some(cancel))?;
    }
    Ok(form(said))
}
