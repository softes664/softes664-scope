// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! What the dialog says of a failure and of a capture without a connection, in plain words. A line
//! has at most some ten words, the important ones first. The words of the agent or the system stand
//! as they come, after it in a weak line of their own. Only a refused start and a failure during
//! the capture are the agent's own sentence, as an error.

use std::time::Duration;

use scope_core::table::TableError;

use super::fmt_elapsed;
use super::machine::Line;
use super::own::{Known, Taken};
use crate::command;
use crate::remote::client::{BadTable, Error, Unreached};
use crate::remote::proto::{self, CardFault, CardLeft, Finished, Network, PortInfo, RefusedPort};

/// Said after a Connect of the own capture whose minute was over.
pub const ENDED_AWAY: &str = "The capture ended while this program was not connected.";

/// Said after a Connect of the own capture that was stopped before.
pub const ENDED: &str = "The capture has ended.";

/// Said of an agent that does not know what this version asks for.
const OTHER_VERSION: &str = "The capture machine runs another version of softes664-scope.";

/// Said of a capture without a result whose agent was killed or crashed.
pub const CUT_SHORT: &str = "Capture ended early: softes664-scope on the capture machine stopped.";

/// Said when it is not known which card was not put back.
pub const CARD_LEFT: &str = "A card of the capture machine was not put back.";

/// Said when Cancel ended the copying of the file.
pub const COPY_CANCELLED: &str = "Cancelled. The file stays on the capture machine.";

/// Said after [`at_maximum`], [`stopped_early`] and [`card_left`] when the file is here all the same.
pub const SAVED: &str = "The capture was saved to this computer.";

/// The session's thread ended without a word.
pub const CONNECTION_LOST: &str = "The connection was lost.";

/// Under a command whose program is given by a relative path.
pub const FULL_PATH: &str = "Give the full path of the script.";

/// Under a configuration table given by a relative path.
pub const FULL_PATH_TABLE: &str = "Give the full path of the file.";

/// The viewer was to be closed while a command was still to run or to end.
pub const STAYS_OPEN: &str = "The viewer stays open until the scripts have ended.";

/// What the two commands as typed will do, `None` without one.
pub fn will_run(before: &str, after: &str) -> Option<String> {
    match (before.trim(), after.trim()) {
        ("", "") => None,
        (before, "") => Some(format!("Runs {before} before the capture.")),
        ("", after) => Some(format!("Runs {after} after the capture.")),
        (before, after) => Some(format!(
            "Runs {before} before the capture, {after} after it."
        )),
    }
}

/// `text` as a sentence: a capital first, a full stop last.
pub fn sentence(text: &str) -> String {
    let text = text.trim();
    let mut chars = text.chars();
    let first = chars.next().map(|c| c.to_ascii_uppercase());
    ended(first.into_iter().chain(chars).collect())
}

/// `text` with a full stop, unless it ends a sentence already.
fn ended(mut text: String) -> String {
    if !text.ends_with(['.', '!', '?']) {
        text.push('.');
    }
    text
}

/// Why the typed text is no address, from the reason of `Address::parse`.
pub fn bad_address(text: &str, why: &str) -> String {
    if text.starts_with("ssh://") || text.starts_with("unix://") {
        sentence(why)
    } else {
        "An address looks like ssh://user@host or unix:///path/agent.sock.".to_owned()
    }
}

/// `message` without the system's error number at its end.
fn plain(message: &str) -> &str {
    let why = match message.rfind(" (os error ") {
        Some(at) if message.ends_with(')') => &message[..at],
        _ => message,
    };
    why.trim()
}

/// What went wrong with the connection or here, without the address; nothing when all that is
/// known is that the connection ended.
fn reason(e: &Error) -> Option<&str> {
    let why = match e {
        Error::Unreachable { why, .. } => match why {
            Unreached::SshEnded(said) if said.is_empty() => "ssh ended",
            // that it was ssh does not matter when ssh says why
            Unreached::SshEnded(m)
            | Unreached::NothingThere(m)
            | Unreached::Silent(m)
            | Unreached::Other(m) => m,
        },
        Error::Closed { said, .. } => said,
        Error::Io(m) => m,
        _ => return None,
    };
    Some(plain(why)).filter(|w| !w.is_empty())
}

/// `text` and after it, weak, the technical reason `why`, which keeps its first letter: it may
/// begin with a name.
fn because(text: &str, why: &str) -> Vec<Line> {
    vec![Line::error(text), Line::note(ended(why.trim().to_owned()))]
}

/// No session: the failure of a Connect. Empty when it was cancelled.
pub fn not_connected(e: &Error) -> Vec<Line> {
    let why = match e {
        Error::Aborted => return Vec::new(),
        Error::Protocol(_) => {
            return vec![Line::error("Cannot connect."), Line::error(OTHER_VERSION)];
        }
        Error::Timeout(_) => "the capture machine does not answer",
        Error::Unreachable {
            why: Unreached::NothingThere(_),
            ..
        } => "nothing is running at this address",
        Error::Agent { msg, .. } => return because("Cannot connect.", msg),
        Error::Unreachable {
            why: Unreached::Silent(m),
            ..
        } => return because("Cannot connect.", &sentence(m)),
        Error::Unreachable { .. } | Error::Closed { .. } | Error::Io(_) => match reason(e) {
            Some(why) => return because("Cannot connect.", why),
            None => "the capture machine closed the connection",
        },
        e => return because("Cannot connect.", &e.to_string()),
    };
    vec![Line::error(format!("Cannot connect: {why}."))]
}

/// The Connect that would come back to a capture.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Connect<'a> {
    /// It is under way.
    Now,
    /// To the address in the field.
    Here,
    /// To this one, while the field has another.
    To(&'a str),
}

/// What becomes of the own capture, as far as it is `known`, that the agent ends when the time
/// `left` is over (`None`: it is), and what `connect` is good for.
pub fn away(known: Known, left: Option<Duration>, connect: Connect) -> String {
    let what = match (known, left.map(fmt_elapsed)) {
        (Known::Runs, Some(t)) => format!("Capture stops in {t}."),
        (Known::StartAsked, Some(t)) => format!("If started, capture stops in {t}."),
        (Known::StopAsked, Some(t)) => format!("If running, capture stops in {t}."),
        (Known::StartAsked, None) => "If started, capture stopped.".to_owned(),
        (Known::Runs | Known::StopAsked, None) => "Capture stopped.".to_owned(),
    };
    let (to, on) = match connect {
        Connect::Now => return what,
        Connect::Here => (String::new(), "the capture machine"),
        Connect::To(address) => (format!(" to {address}"), address),
    };
    match (known, left) {
        (Known::StartAsked, None) => format!("{what} Its file is on {on}."),
        (Known::Runs | Known::StartAsked, Some(_)) => format!("{what} Connect{to} to keep it."),
        (Known::StopAsked, _) | (Known::Runs, None) => {
            format!("{what} Connect{to} to get its file.")
        }
    }
}

/// The session is gone because of `e`.
pub fn lost(e: &Error) -> Vec<Line> {
    let why = match e {
        Error::Timeout(_) => Some("The capture machine does not answer"),
        Error::Agent { msg, .. } => Some(msg.as_str()),
        e => reason(e),
    };
    match why {
        Some(why) => because(CONNECTION_LOST, why),
        None => vec![Line::error(CONNECTION_LOST)],
    }
}

/// Said after a Connect of a capture whose name is not known here: the minute of a Start without an answer
/// is over, or the capture may have reached its maximum size.
pub fn may_be_recorded() -> Vec<Line> {
    vec![
        Line::error("A capture may have been recorded."),
        Line::error("If so, its file is on the capture machine."),
    ]
}

/// Who uses the End System of `t` and why, or only that it is being captured.
pub fn taken(t: &Taken) -> String {
    let es = &t.end_system;
    match &t.by {
        Some((who, why)) => ended(format!("{es} is in use by {who}: {why}")),
        None => format!("{es} is being captured by another program."),
    }
}

/// The agent refused to reserve the End System because of `msg`. When somebody uses it (`in_use`),
/// the line under the End System says who ([`taken`]).
pub fn not_reserved(msg: &str, in_use: bool) -> Vec<Line> {
    const NOT_STARTED: &str = "The capture was not started.";
    if msg.starts_with("bad `reserve`") || msg.starts_with("unknown command") {
        return vec![Line::error(OTHER_VERSION)];
    }
    if in_use {
        vec![Line::error(NOT_STARTED)]
    } else {
        because(NOT_STARTED, msg)
    }
}

/// The start was refused because of the port `refused`, that of `channel`; `why` is the agent's
/// reason. What to do comes after it: [`after_refusal`].
pub fn port_refused(channel: Network, refused: &RefusedPort, why: &str) -> Vec<Line> {
    let what = if refused.gone {
        format!("the network card of Channel {channel} is missing")
    } else {
        format!("the recorder refused Channel {channel}")
    };
    let own = why.strip_prefix(&format!("port {}: ", refused.port));
    let text = format!("The capture was not started: {what}.");
    because(&text, &cause(own.unwrap_or(why)))
}

/// What to do after [`port_refused`]: record without `channel`, the refused one, or, when that leaves
/// nothing to record, mend it.
pub fn after_refusal(channel: Option<Network>) -> Line {
    Line::good(channel.map_or_else(
        || "Fix it on the capture machine, then connect again.".to_owned(),
        |channel| format!("Untick Channel {channel}, or fix it and connect again."),
    ))
}

/// The agent stopped the capture because its recordings had reached the maximum size, `mb`, and how to get a
/// larger one. That is no fault.
pub fn at_maximum(mb: u32) -> Vec<Line> {
    vec![
        Line::good(format!(
            "Capture stopped: it reached the size limit set for it, {mb} MB."
        )),
        Line::note("To record more, set a larger maximum size under More options."),
    ]
}

/// The recording of `port` ended before the capture did, because of `why`. `channel`: its network,
/// when the agent still has the port.
pub fn stopped_early(channel: Option<Network>, port: &str, why: &str) -> Vec<Line> {
    let name = channel_name(channel, port);
    let text = format!("{name} stopped recording early: later frames are missing.");
    because(&text, &cause(why))
}

/// `port` recorded until the stop, but not how many frames were lost, because of `why`. `channel`
/// as for [`stopped_early`].
pub fn losses_unknown(channel: Option<Network>, port: &str, why: &str) -> Vec<Line> {
    let mut lines = vec![not_counted(channel, port)];
    lines.push(Line::note(cause(why)));
    lines
}

/// `port` did not fail, but how many frames were lost is not known. `channel` as for [`stopped_early`].
pub fn not_counted(channel: Option<Network>, port: &str) -> Line {
    let name = channel_name(channel, port);
    Line::error(format!("{name}: lost frames are not known."))
}

/// The ports that have no recording by the result `finished`, each with the reason; `ports` are those of
/// the agent.
pub fn not_recorded(finished: &Finished, ports: &[PortInfo]) -> Vec<Line> {
    let told = finished.without_recording().flat_map(|(port, why)| {
        let channel = ports.iter().find(|p| &p.name == port).map(|p| p.network);
        let name = channel_name(channel, port);
        because(&format!("{name} has no recording."), &cause(why))
    });
    told.collect()
}

/// The recording of `channel` is not on the capture machine, and the result of the capture does not say why:
/// somebody else took it, or nobody knows the result.
pub fn channel_missing(channel: Network) -> Line {
    let text = format!("The capture machine lists no recording of Channel {channel}.");
    Line::error(text)
}

/// As [`channel_missing`], of any channel: nothing was copied.
pub fn not_listed() -> Vec<Line> {
    because(
        "The file was not copied.",
        "The capture machine lists no recording of it",
    )
}

/// How the dialog calls `port`: by its `channel`, or by its name when the agent has it no more.
fn channel_name(channel: Option<Network>, port: &str) -> String {
    channel.map_or_else(|| format!("Port {port}"), |n| format!("Channel {n}"))
}

/// The recorder's own words in `why`, or all of it when it has none, as a sentence.
fn cause(why: &str) -> String {
    let own = [proto::REFUSED, proto::STOPPED];
    let own = own.iter().find_map(|before| why.strip_prefix(before));
    sentence(plain(own.unwrap_or(why)))
}

/// The agent refused the Stop because of `msg`; the capture runs on.
pub fn not_stopped(msg: &str) -> Vec<Line> {
    because("The capture was not stopped.", msg)
}

/// The capture cannot be finished yet because of `why`, which says what is still to come.
pub fn capture_failed(why: &str) -> Vec<Line> {
    because("The capture failed.", why)
}

/// The `cards` that were not put back, as [`proto::cards_left`] names them: one line for each fault and one
/// for its system errors; another text is shown as it came.
pub fn card_left(cards: &str) -> Vec<Line> {
    match proto::read_cards_left(cards) {
        Some(cards) => cards_told(&cards),
        None => because(CARD_LEFT, cards),
    }
}

/// What failed of the `cards`: a line for each fault and one for its system errors.
fn cards_told(cards: &[CardLeft]) -> Vec<Line> {
    let told = CardFault::ALL.into_iter().flat_map(|fault| {
        let of_fault: Vec<&CardLeft> = cards.iter().filter(|c| c.fault == fault).collect();
        if of_fault.is_empty() {
            Vec::new()
        } else {
            fault_told(fault, &of_fault)
        }
    });
    told.collect()
}

/// The lines of the `cards` with one `fault`, at least one. A system error they share stands alone,
/// different ones each after its port.
fn fault_told(fault: CardFault, cards: &[&CardLeft]) -> Vec<Line> {
    let names: Vec<&str> = cards.iter().map(|c| c.port.as_str()).collect();
    let names = match names.as_slice() {
        [first @ .., last] if !first.is_empty() => {
            format!("cards {} and {last}", first.join(", "))
        }
        names => format!("card {}", names.concat()),
    };
    let what = match fault {
        CardFault::Restore => format!("could not restore network {names}"),
        CardFault::SwitchOff => format!("could not switch off network {names}"),
        CardFault::Read => format!("could not check network {names}"),
    };
    let first = plain(&cards[0].error);
    let why = if cards.iter().all(|c| plain(&c.error) == first) {
        first.to_owned()
    } else {
        let each = cards
            .iter()
            .map(|c| format!("{}: {}", c.port, plain(&c.error)));
        // a port's name keeps its letters
        let each = each.collect::<Vec<_>>().join(", ");
        format!("Port {each}")
    };
    because(&format!("The capture machine {what}."), &why)
}

/// What there is to tell of the capture (`beside`), and after that that it was not copied to this
/// computer. `again`: the next Connect tries once more, and the line on the own capture says so.
pub fn not_copied(e: &Error, beside: Vec<Line>, again: bool) -> Vec<Line> {
    let mut lines = beside;
    lines.extend(file_stays(e, again));
    lines
}

/// The file was not copied, where it is, and why.
fn file_stays(e: &Error, again: bool) -> Vec<Line> {
    let text = match e {
        Error::Aborted => return vec![Line::error(COPY_CANCELLED)],
        Error::Gone(_) => {
            return vec![Line::error("The file is no longer on the capture machine.")];
        }
        _ if again => "The file was not copied.",
        _ => "The file was not copied. It stays on the capture machine.",
    };
    because(text, &failure(e))
}

/// Why a copy or its deletion on the capture machine failed.
fn failure(e: &Error) -> String {
    match e {
        Error::Timeout(_) => "The capture machine does not answer".to_owned(),
        Error::Checksum { .. } => "It arrived damaged".to_owned(),
        Error::Agent { msg, .. } => msg.clone(),
        Error::Closed { .. } | Error::Io(_) => {
            reason(e).unwrap_or("The connection was lost").to_owned()
        }
        e => e.to_string(),
    }
}

/// The files that are here and were not deleted on the capture machine, with why the first was not.
pub fn not_deleted(left: &[(String, Error)]) -> Option<Line> {
    let (_, e) = left.first()?;
    let names: Vec<&str> = left.iter().map(|(name, _)| name.as_str()).collect();
    let text = format!(
        "Deleting {} on the capture machine: {}",
        names.join(", "),
        failure(e)
    );
    Some(Line::error(ended(text)))
}

/// No capture can run with this table.
pub fn bad_table(e: BadTable) -> Vec<Line> {
    let text = match e {
        BadTable::Format(TableError::NotTable) => {
            "This file is not a configuration table.".to_owned()
        }
        BadTable::Format(e) => {
            return because("This table cannot be used.", &sentence(&e.to_string()));
        }
        BadTable::NoSpeed => "This table names no link speed.".to_owned(),
        BadTable::Speed(_) => e.to_string(),
    };
    vec![Line::error(text)]
}

/// The file of a table cannot be read.
pub fn unreadable(why: &str) -> Vec<Line> {
    because("This file cannot be read.", plain(why))
}

/// How a script failed: `how` is its exit status, or why `sh` was not started.
pub fn script_failed(how: &Result<u8, String>) -> String {
    let why = match how {
        Ok(127) => "command not found".to_owned(),
        Ok(status) => match command::signal_of(*status) {
            Some(signal) => format!("ended by signal {signal}"),
            None => format!("exit status {status}"),
        },
        Err(why) => format!("sh could not be started: {}", plain(why)),
    };
    format!("failed: {why}")
}
