// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The traffic of a bench run: whether the planned frames were sent, by the files that were sent and
//! the sender's record of each. The record says that the card counted every frame of the file as sent
//! and that each was with it in time. The time of a frame with a wrong FCS is not seen by itself, for no
//! recording has it: the card sends in order, so it left between its two neighbours.

use super::*;
use line_up::frame_text;
use scope_file::traffic::{self, hex, sha256};

/// Checks that the traffic files of both ports in the folder `dir` hold the frames `f` of scenario `e`,
/// and that the sender's record of each says that all of it was sent and nothing was wrong. With
/// [`Entry::swap_ports`] port A sends the frames of network B, and port B those of A.
///
/// # Errors
/// `ID vN: the traffic was not right: `, then the port, the file and what is wrong with it.
pub(super) fn traffic_was_right(e: &Entry, f: &Frames, dir: &Path) -> Result<(), String> {
    let nets = if e.swap_ports {
        [Net::B, Net::A]
    } else {
        [Net::A, Net::B]
    };
    for (port, net) in ["A", "B"].into_iter().zip(nets) {
        let planned: Vec<&Planned> = f.planned.iter().filter(|p| p.net == net).collect();
        let file = dir.join(format!("port-{port}.traffic.pcapng"));
        let record = dir.join(format!("port-{port}.sent.txt"));
        let wrong = |path: &Path, why: String| {
            let (id, version, path) = (&e.id, e.version, path.display());
            format!("{id} v{version}: the traffic was not right: port {port}: {path}: {why}")
        };
        let bytes = fs::read(&file).map_err(|err| wrong(&file, err.to_string()))?;
        holds_planned(&bytes, net, &planned).map_err(|why| wrong(&file, why))?;
        all_was_sent(&record, net, &bytes, planned.len()).map_err(|why| wrong(&record, why))?;
    }
    Ok(())
}

/// Checks that the traffic file `bytes` is of network `net` and holds the frames `planned` and no other:
/// their times, their bytes and which of them has a wrong FCS.
fn holds_planned(bytes: &[u8], net: Net, planned: &[&Planned]) -> Result<(), String> {
    let file = traffic::read(bytes).map_err(|err| err.to_string())?;
    if file.net != net {
        let (found, net) = (file.net.name(), net.name());
        return Err(format!("the file is of network {found}, not of {net}"));
    }
    let (found, want) = (file.frames.len(), planned.len());
    if found != want {
        return Err(format!("the file has {found} frames, planned are {want}"));
    }
    for (k, (x, p)) in file.frames.iter().zip(planned).enumerate() {
        let what = if i64::try_from(x.t_ns) != Ok(p.t_ns) {
            "another time"
        } else if x.bytes != p.bytes {
            "other bytes"
        } else if x.bad_fcs != p.bad_fcs {
            "another mark of a wrong FCS"
        } else {
            continue;
        };
        return Err(format!("frame {k} ({}) has {what}", frame_text(p)));
    }
    Ok(())
}

/// Checks that the sender's record `path` is of the traffic file `bytes` of network `net`, and says that
/// each of its `count` frames was sent, without a fault.
fn all_was_sent(path: &Path, net: Net, bytes: &[u8], count: usize) -> Result<(), String> {
    let record = fs::read_to_string(path).map_err(|err| err.to_string())?;
    let (net, sum) = (net.name(), hex(&sha256(bytes)));
    let begin = format!(
        "softes664-sent/2 network={net} file_sha256={sum} frames={count} sent={count} least_ahead_us="
    );
    let line = record.strip_suffix('\n').unwrap_or(&record);
    if line.contains('\n') || !line.starts_with(&begin) || !line.ends_with(" fault=none") {
        return Err(format!(
            "expected one line `{begin}... fault=none`, found {record:?}"
        ));
    }
    Ok(())
}
