// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The first questions of a session: [`greet`] asks what the capture machine has and takes up the
//! own capture there, the one this run of the viewer remembers or one that a former run lost.

use std::path::Path;
use std::sync::atomic::AtomicBool;

use super::{Copying, Ending, Followee, Out, Sought, ending, is_loss, look_up};
use crate::gui::capture::machine::Line;
use crate::gui::capture::own::{Back, Found, Own, WHY, in_use};
use crate::gui::capture::steady::Steady;
use crate::gui::capture::{Report, words};
use crate::remote::client::{self, Error, Session, Status};
use crate::remote::proto::Running;

/// What a session does after its first report.
pub(super) enum Next {
    /// Run jobs, and follow this capture; with `stop`, stop it first.
    Serve {
        followed: Option<Followee>,
        stop: bool,
    },
    /// Copy the file of the own capture, which has ended.
    Copy(Copying),
}

/// Asks what the agent has and what became of the own capture in `back`; gives the report on it and
/// what comes next. What the agent said of `own` before that goes to `out` at once: the connection
/// may not outlive the next question. `cancel` ends each wait but that for the list of the files.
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
    let tables = s.tables(Some(cancel))?;
    let sent = Steady::now();
    let status = s.status(Some(cancel))?;
    let mut mine = Vec::new();
    let (found, next) = match (&back.dir, &back.own) {
        (None, _) => form(Vec::new()),
        (Some(dir), None) => lost_by_a_former_run(s, &status, dir, back, &mut mine, cancel)?,
        (Some(dir), Some(own)) => {
            mine.push(own.id.clone());
            // without the reservation it is somebody else's
            if let Some(running) = running(own, &status).filter(|_| held) {
                found_running(&own.id, running, dir, sent, back)
            } else {
                if held {
                    let_go(s, own, out, cancel)?;
                }
                let line = Line::good(if held || back.end_expected {
                    words::ENDED
                } else {
                    words::ENDED_AWAY
                });
                match &own.file {
                    Some(file) => ended(s, file, line, &status, dir, back.copy_failed, cancel)?,
                    None if held => form(Vec::new()),
                    None => form(words::may_be_recorded()),
                }
            }
        }
    };
    let report = Report::Connected {
        ports,
        tables,
        taken: in_use(&status, &mine),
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

/// The own capture `running` in the reservation `id`, whose file will go to `dir`; the agent has
/// answered a command sent at `heard` in it. A Stop of it that had no answer is carried out.
fn found_running(
    id: &str,
    running: &Running,
    dir: &Path,
    heard: Steady,
    back: &Back,
) -> (Found, Next) {
    let stop = back.stopping.iter().any(|s| s == id);
    let followee = Followee {
        file: running.file.clone(),
        id: id.into(),
        dir: dir.into(),
    };
    let found = Found::Running {
        id: id.into(),
        running: running.clone(),
        heard,
        stopping: stop,
    };
    let next = Next::Serve {
        followed: Some(followee),
        stop,
    };
    (found, next)
}

/// The capture `own`, whose reservation is held, as `status` shows it running.
fn running<'a>(own: &Own, status: &'a Status) -> Option<&'a Running> {
    status.captures.iter().find(|c| match &own.file {
        Some(file) => &c.file == file,
        None => c.end_system == own.end_system,
    })
}

/// Lets go of the reservation of `own`, which is held and whose capture does not run. While it is
/// held no capture has ended in it: without a file none was started.
fn let_go(s: &mut Session, own: &Own, out: &Out, cancel: &AtomicBool) -> Result<(), Error> {
    out.send(if own.file.is_some() {
        Report::Ended
    } else {
        Report::Over
    });
    s.end_reservation(&own.id, Some(cancel))
}

/// The own capture has ended, as `line` says: copies its `file` to `dir`, or gives the form when
/// there is none to copy. `failed_before`: an earlier copy failed although the connection held. One
/// that fails here so is reported by the copy, which counts it.
fn ended(
    s: &mut Session,
    file: &str,
    line: Line,
    status: &Status,
    dir: &Path,
    failed_before: bool,
    cancel: &AtomicBool,
) -> Result<(Found, Next), Error> {
    let last = status.last.iter().find(|l| l.file == file);
    let Ending { totals, card } = match ending(file, last.map(|l| &l.outcome)) {
        Ok(ending) => ending,
        Err(why) => return Ok(form([vec![line], why].concat())),
    };
    let dest = client::free_set(dir, file, &[]);
    let (size, fetched) = match look_up(s, file, &dest, cancel) {
        Sought::Listed(size) => (size, None),
        Sought::Fetched(Err(Error::Gone(_))) => {
            return Ok(form(vec![line, Line::error(words::FILE_GONE)]));
        }
        Sought::Fetched(Err(e)) if is_loss(&e) => return Err(e),
        Sought::Fetched(fetched) => (fetched.as_ref().map_or(0, |f| f.size), Some(fetched)),
    };
    let copying = Copying {
        file: file.into(),
        dest: dest.clone(),
        card,
        failed_before,
        fetched,
    };
    let found = Found::Ended {
        line,
        size,
        dest,
        frames: totals.map(|t| t.frames),
    };
    Ok((found, Next::Copy(copying)))
}

/// Takes up the capture that a former run of the viewer lost: its reservation has lost its
/// connection and has this user's name and the dialog's reason. One without a capture is let go.
/// The reservations dealt with go into `mine`.
fn lost_by_a_former_run(
    s: &mut Session,
    status: &Status,
    dir: &Path,
    back: &Back,
    mine: &mut Vec<String>,
    cancel: &AtomicBool,
) -> Result<(Found, Next), Error> {
    let who = client::default_who();
    let lost = status.reservations.iter();
    for r in lost.filter(|r| r.lost && r.who == who && r.why == WHY) {
        let heard = Steady::now();
        if !resume(s, &r.id, cancel)? {
            continue;
        }
        mine.push(r.id.clone());
        let mut captures = status.captures.iter();
        if let Some(running) = captures.find(|c| r.end_systems.contains(&c.end_system)) {
            return Ok(found_running(&r.id, running, dir, heard, back));
        }
        s.end_reservation(&r.id, Some(cancel))?;
    }
    Ok(form(Vec::new()))
}
