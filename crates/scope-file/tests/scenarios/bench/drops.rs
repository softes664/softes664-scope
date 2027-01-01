// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The drops of a bench capture: the port that got a frame planned with a wrong FCS
//! ([`Planned::bad_fcs`]) has to count at least one, for the recorder counts a damaged frame as
//! dropped, and the other port none.

use super::*;

/// Whether the recording of `file` lacks a frame that was sent with a wrong FCS on the network it
/// carries, whatever network its port is set as.
pub(super) fn damaged(lined: &Lined<'_>, file: Net) -> bool {
    let net = lined.carried(file);
    let mut planned = lined.frames.planned.iter();
    planned.any(|p| p.net == net && p.bad_fcs)
}

/// Checks the count of each port. How many drops a damaged frame gives is not known, so any count of 1
/// or more is taken for one.
///
/// # Errors
/// The first port with another count, or with none.
pub(super) fn check(lined: &Lined<'_>) -> Result<(), String> {
    for file in [Net::A, Net::B] {
        let channel = line_up::channel_of(&lined.run, file).expect("both recordings are there");
        let iface = &lined.run.channels[channel].iface;
        let mut ports = lined.run.stats.iter().flat_map(|s| &s.ifaces);
        let drops = ports.find(|p| p.iface == *iface).and_then(|p| p.drops);
        let net = lined.carried(file).name();
        match drops {
            None => return Err(format!("{iface}: the count of its drops is not known")),
            Some(0) if damaged(lined, file) => {
                return Err(format!(
                    "{iface} counted no drop, but a frame with a wrong FCS was sent on network {net}"
                ));
            }
            Some(n) if n > 0 && !damaged(lined, file) => {
                return Err(format!(
                    "{iface} counted {n} drops, but no frame with a wrong FCS was sent on network {net}"
                ));
            }
            Some(_) => {}
        }
    }
    Ok(())
}
