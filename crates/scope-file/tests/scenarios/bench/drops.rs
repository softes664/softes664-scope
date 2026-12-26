// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The drops of a bench capture: the port that carries a network with a frame planned with a wrong
//! FCS ([`Planned::bad_fcs`]) has to count at least one, for the recorder counts a damaged frame as
//! dropped, and every other port none.

use super::line_up::by_content;
use super::*;

/// Whether `net` has a frame in `frames` planned with a wrong FCS.
fn damaged(frames: &[Planned], net: Net) -> bool {
    frames.iter().any(|p| p.net == net && p.bad_fcs)
}

/// Takes the `drops` warnings that damaged frames among `frames` explain out of `warnings`, those
/// of bench run `bench` in its order, and returns a line for each port that carries such a frame and
/// counted no drop. A port carries the network whose frames it has, whatever network it is set as.
/// How many drops a damaged frame gives is not known, so any count of 1 or more is taken; a port
/// without a count keeps its `drops_unknown`.
///
/// # Errors
/// A channel whose frames are no network's.
pub(super) fn take_planned(
    bench: &Run,
    frames: &[Planned],
    warnings: &mut Vec<(Identity, String)>,
) -> Result<Vec<String>, String> {
    let mut none = Vec::new();
    let mut explained = Vec::new();
    for port in bench.stats.iter().flat_map(|s| &s.ifaces) {
        let Some(ch) = bench.channels.iter().find(|c| c.iface == port.iface) else {
            continue;
        };
        let (net, _) = by_content(ch, frames)?;
        match port.drops {
            Some(0) if damaged(frames, net) => none.push(format!(
                "{} counted no drop, but a frame with a wrong FCS was sent on network {}",
                port.iface,
                net.name()
            )),
            Some(n) if damaged(frames, net) => explained.push((WarningKind::Drops { n }, port.net)),
            _ => {}
        }
    }
    let mut of_run = bench.warnings.iter();
    warnings.retain(|_| {
        let at = of_run
            .next()
            .and_then(|w| explained.iter().position(|e| *e == (w.kind, w.net)));
        at.map(|k| explained.swap_remove(k)).is_none()
    });
    Ok(none)
}
