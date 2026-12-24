// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The sender's log of a bench run: proof that a frame the capture cannot show was sent. The
//! capture port drops a frame with a wrong FCS, so a capture without it is the same whether the
//! frame was sent or not.

use super::line_up::{ns, planned};
use super::*;

/// Most a frame's hardware stamp may lie after its launch time, ns; before it, it may not lie at
/// all. Twice the latest of the 18 792 stamps of the measured bench runs (2.2 to 2.5 us after), and
/// twenty times under the smallest time a fault sets (100 us).
const MAX_STAMP_AFTER_NS: i64 = 5_000;

/// Checks that each frame of scenario `e` planned with a wrong FCS ([`Planned::bad_fcs`]) left the
/// sender's port at its launch time, by the hardware stamp `txs` logged for it beside the bench
/// capture `capture`.
/// `ID.A.txs.log` is the log of A's schedule file and `ID.B.txs.log` of B's, whatever ports they
/// went out of. Any other frame may lack its stamp (the card stamps one frame at a time): the
/// capture shows it.
///
/// # Errors
/// The first such frame without a stamp or with one off its launch time ([`MAX_STAMP_AFTER_NS`]),
/// with its log and what the log has for it.
pub(super) fn bad_fcs_frames_sent(e: &Entry, capture: &Path) -> Result<(), String> {
    let at = format!("{} v{}", e.id, e.version);
    let f = e.scenario.frames().map_err(|err| format!("{at}: {err}"))?;
    for net in [Net::A, Net::B] {
        let path = capture.with_file_name(format!("{}.{}.txs.log", e.id, net.name()));
        // A frame's record number in its schedule file, as write_schedule orders them.
        let records = f.planned.iter().filter(|p| p.net == net).enumerate();
        for (k, p) in records.filter(|(_, p)| p.bad_fcs) {
            stamped_on_time(&path, k).map_err(|why| {
                format!(
                    "{at}: network {}, {} is planned with a wrong FCS, so only the sender's log \
                     can show that it was sent on time: {}: {why}",
                    net.name(),
                    planned(p),
                    path.display()
                )
            })?;
        }
    }
    Ok(())
}

/// Checks that the txs log `path` has a hardware stamp for record `k`, at most
/// [`MAX_STAMP_AFTER_NS`] after its launch time: line `k` is `k LAUNCH_NS STAMP_NS`.
fn stamped_on_time(path: &Path, k: usize) -> Result<(), String> {
    let log = fs::read_to_string(path).map_err(|err| err.to_string())?;
    let line = log.lines().nth(k).unwrap_or_default();
    let fields: Vec<&str> = line.split_whitespace().collect();
    let time = |field: &str| field.parse::<i64>().ok().filter(|&t| t > 0);
    let times = match fields[..] {
        [index, launch, stamp] if index.parse() == Ok(k) => time(launch).zip(time(stamp)),
        _ => None,
    };
    let Some((launch, stamp)) = times else {
        return Err(format!(
            "no hardware stamp for frame {k} (its line: {line:?})"
        ));
    };
    let after = stamp - launch;
    if !(0..=MAX_STAMP_AFTER_NS).contains(&after) {
        return Err(format!(
            "the hardware stamp of frame {k} is {} from its launch time, not 0 to \
             {MAX_STAMP_AFTER_NS} ns after it (its line: {line:?})",
            ns(after as f64)
        ));
    }
    Ok(())
}
