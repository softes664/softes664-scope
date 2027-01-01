// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The settings of a port for a sending (TOR-CAPAG-041, TOR-CAPAG-042): room in the card for the frames
//! that wait there for their times, its speed fixed, no pause frames, no EEE, and the qdiscs that let
//! nothing out, past which the frames of the file go.
//!
//! They are made while the port is switched off, because the card takes some of them only at a
//! restart: so there is one, at a known moment, and none later.

use std::time::Duration;

use softes664_capture_agent::ends::OsError;

use crate::host::{Host, Qdisc};
use crate::kernel::{self, Part};
use crate::locks::RunFolder;
use crate::notes::{Note, Notes, Was};
use crate::refuse::{self, PortRefusal};

/// How long the link may take to come at the speed asked for.
const LINK_WITHIN: Duration = Duration::from_secs(15);
/// The time between two looks for it.
pub(crate) const LOOK_EVERY: Duration = Duration::from_millis(100);

/// Makes the settings of `port` for a sending at `speed_mbps` and waits for its link. The port is
/// marked in `run` first, and everything of it is in `notes` before the first change. A setting that
/// is right already is not touched.
///
/// # Errors
/// What was in the way. The port stays as it is then: the caller has
/// [`put_back`](crate::put_back::put_back) called, as at the end of a sending.
///
/// Implements: TOR-CAPAG-039, TOR-CAPAG-041, TOR-CAPAG-042
pub fn set(
    port: &str,
    speed_mbps: u32,
    host: &mut impl Host,
    run: &RunFolder,
    notes: &mut Notes,
) -> Result<(), PortRefusal> {
    // The agent takes its lock and then looks for the mark: of two that begin at once one refuses.
    run.mark(port).map_err(PortRefusal::NotNoted)?;
    if host.is_recorded(port).map_err(PortRefusal::Unread)? {
        return Err(PortRefusal::Recorded);
    }
    let was = look(port, speed_mbps, host)?;
    for was in &was {
        let note = Note {
            port: port.to_owned(),
            was: was.clone(),
        };
        notes.add(&note).map_err(PortRefusal::NotNoted)?;
    }

    let not_set = PortRefusal::NotSet;
    let (queues, others): (Vec<_>, Vec<_>) = was
        .iter()
        .filter_map(|was| match was {
            Was::Ethtool { part, words } => Some((*part, &words[..])),
            _ => None,
        })
        .partition(|(part, _)| *part == Part::Channels);
    if let [(part, words)] = queues[..] {
        // igb tells the kernel of more queues only as it opens the port, and the qdiscs need them.
        host.set_on(port, true).map_err(not_set)?;
        set_part(port, part, words, speed_mbps, host)?;
    }
    host.set_on(port, false).map_err(not_set)?;
    for (part, words) in others {
        set_part(port, part, words, speed_mbps, host)?;
    }
    host.set_qdiscs(port).map_err(not_set)?;
    if !has_our_qdisc(port, host).map_err(PortRefusal::Unread)? {
        return Err(PortRefusal::NotTaken("qdiscs"));
    }
    host.set_on(port, true).map_err(not_set)?;
    wait_for_link(port, speed_mbps, host)
}

/// What will be changed of `port`, as it is, in the order of the changes, and the rate of its clock at the
/// end, by which [`put_back`](crate::put_back::put_back) knows that the notes are whole. Its qdiscs are
/// those of the kernel: another one refuses the sending ([`crate::refuse::look`]).
fn look(port: &str, speed_mbps: u32, host: &mut impl Host) -> Result<Vec<Was>, PortRefusal> {
    let unread = PortRefusal::Unread;
    let mut was = vec![Was::On(host.is_on(port).map_err(unread)?)];
    for part in Part::ALL {
        let words = match part {
            // Once more: the link can have gone since the ports were looked at.
            Part::Link => refuse::told_link(port, host)?,
            _ => host.ethtool(port, part).map_err(unread)?,
        };
        if kernel::wanted(part, &words, speed_mbps) != words {
            was.push(Was::Ethtool { part, words });
        }
    }
    was.push(Was::Qdiscs {});
    // Not changed here, but lost with a restart.
    was.push(Was::Rate(host.clock_rate(port).map_err(unread)?));
    Ok(was)
}

/// Sets `part` of `port`, which was `was`, and reads it back. The speed is told only with a link
/// ([`wait_for_link`]).
fn set_part(
    port: &str,
    part: Part,
    was: &[u32],
    speed_mbps: u32,
    host: &mut impl Host,
) -> Result<(), PortRefusal> {
    let wanted = kernel::wanted(part, was, speed_mbps);
    host.set_ethtool(port, part, &wanted)
        .map_err(PortRefusal::NotSet)?;
    let now = host.ethtool(port, part).map_err(PortRefusal::Unread)?;
    if part != Part::Link && kernel::wanted(part, &now, speed_mbps) != now {
        return Err(PortRefusal::NotTaken(part.name()));
    }
    Ok(())
}

/// Whether the qdisc at the root of `port` is the one of [`Host::set_qdiscs`].
///
/// # Errors
/// It cannot be read.
pub fn has_our_qdisc(port: &str, host: &mut impl Host) -> Result<bool, OsError> {
    let is_ours = |qdisc: &Qdisc| qdisc.kind == "mqprio" && qdisc.handle == kernel::OUR_QDISC;
    Ok(host.qdiscs(port)?.iter().any(is_ours))
}

/// Waits until `port` has a link at `speed_mbps`, full duplex.
///
/// Implements: TOR-CAPAG-039
fn wait_for_link(port: &str, speed_mbps: u32, host: &mut impl Host) -> Result<(), PortRefusal> {
    let mut waited = Duration::ZERO;
    loop {
        if host.has_link(port).map_err(PortRefusal::Unread)? {
            let link = host.link_settings(port).map_err(PortRefusal::Unread)?;
            if link.fixed && link.full_duplex && link.speed_mbps == Some(speed_mbps) {
                return Ok(());
            }
        }
        if waited >= LINK_WITHIN {
            return Err(PortRefusal::NoLink(speed_mbps));
        }
        host.wait(LOOK_EVERY);
        waited += LOOK_EVERY;
    }
}

#[cfg(test)]
mod tests;
