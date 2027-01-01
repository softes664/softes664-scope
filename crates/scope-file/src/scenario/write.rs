// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! Writers of a scenario's frames: the sender's schedule file, one per network
//! ([`write_schedule`]), both with the table as files ([`write_files`]), and the traffic files of the
//! two ports that send ([`port_traffic`]).

use std::fs;
use std::io::{self, Write};
use std::path::Path;

use scope_core::frame::Net;

use super::{Entry, Frames, Planned};
use crate::pcapng::invalid;
use crate::traffic::{self, Frame, Traffic, sha256, wrong_fcs};

/// First bytes of a schedule file.
pub(crate) const SCHEDULE_MAGIC: &[u8; 8] = b"SCOPESCH";
/// Version of the schedule file format [`write_schedule`] writes.
pub(crate) const SCHEDULE_VERSION: u16 = 1;
/// Record flag of the schedule file: the bytes end with their own (wrong) FCS.
pub(crate) const FLAG_OWN_FCS: u8 = 1;
/// Bytes of the FCS.
const FCS_LEN: usize = 4;
/// The program that the traffic files name: a reader takes no other than `scope-traffic WORD`.
const TOOL: &str = "scope-traffic gen_scenario";

/// Writes the schedule file of network `net` to `out`: the frames of `frames` that `net` carries,
/// in slice order (planned order, as [`Frames::planned`] holds them). Returns the records written.
///
/// Little endian. Header: `SCOPESCH`, `u16` format version 1, `u16` network (0 A, 1 B). One
/// record per frame: `u64` planned time from T0 (ns), `u16` length, `u8` flags (bit 0: the bytes
/// end with their own FCS, a wrong one for a frame [`Planned::bad_fcs`], which the length counts),
/// then the bytes.
///
/// Every frame is checked before the first byte is written.
///
/// # Errors
/// `InvalidInput` for a frame planned before T0 or longer than 65,535 bytes (its own FCS
/// counted); I/O errors of `out`.
pub fn write_schedule<W: Write>(mut out: W, net: Net, frames: &[Planned]) -> io::Result<u64> {
    let mut records = Vec::new();
    for p in frames.iter().filter(|p| p.net == net) {
        let t = u64::try_from(p.t_ns).map_err(|_| invalid(format!("frame at {} ns", p.t_ns)))?;
        let full = p.bytes.len() + if p.bad_fcs { FCS_LEN } else { 0 };
        let len = u16::try_from(full).map_err(|_| invalid(format!("frame of {full} bytes")))?;
        records.push((t, len, p));
    }
    out.write_all(SCHEDULE_MAGIC)?;
    out.write_all(&SCHEDULE_VERSION.to_le_bytes())?;
    out.write_all(&net_code(net).to_le_bytes())?;
    for &(t, len, p) in &records {
        out.write_all(&t.to_le_bytes())?;
        out.write_all(&len.to_le_bytes())?;
        if p.bad_fcs {
            out.write_all(&[FLAG_OWN_FCS])?;
            out.write_all(&p.bytes)?;
            out.write_all(&wrong_fcs(&p.bytes))?;
        } else {
            out.write_all(&[0])?;
            out.write_all(&p.bytes)?;
        }
    }
    out.flush()?;
    Ok(records.len() as u64)
}

/// Writes what the sender of scenario `e` needs, with its frames `f`, into folder `dir`, made when missing:
/// `ID.A.sch` and `ID.B.sch` ([`write_schedule`]) and `ID.table.bin` ([`Frames::table`]). Returns the
/// records of A's and B's schedule files.
///
/// Every file is made in memory first, so a frame the schedule file cannot hold leaves no file.
///
/// # Errors
/// As [`write_schedule`]; I/O errors of making `dir` or writing a file, naming the path.
pub fn write_files(dir: &Path, e: &Entry, f: &Frames) -> io::Result<[u64; 2]> {
    let (mut a, mut b) = (Vec::new(), Vec::new());
    let counts = [
        write_schedule(&mut a, Net::A, &f.planned)?,
        write_schedule(&mut b, Net::B, &f.planned)?,
    ];
    at(dir, fs::create_dir_all(dir))?;
    let id = &e.id;
    for (name, bytes) in [
        (format!("{id}.A.sch"), &a),
        (format!("{id}.B.sch"), &b),
        (format!("{id}.table.bin"), &f.table),
    ] {
        let p = dir.join(name);
        at(&p, fs::write(&p, bytes))?;
    }
    Ok(counts)
}

/// The traffic files of scenario `e`, with its frames `f`, for the ports joined to the recording
/// ports A and B; `scenario_sha256` is that of the scenario file. With [`Entry::swap_ports`] port A
/// has the frames of network B, and port B those of A.
///
/// # Errors
/// The port and its first frame that no traffic file can hold.
pub fn port_traffic(
    e: &Entry,
    f: &Frames,
    scenario_sha256: [u8; 32],
) -> Result<[Vec<u8>; 2], String> {
    let file = |port: &str, net| {
        let of_net = f.planned.iter().filter(|p| p.net == net).cloned();
        let frames = of_net.map(Frame::planned).collect::<Result<_, _>>();
        let traffic = Traffic {
            net,
            speed_mbps: f.speed_mbps,
            periods: e.scenario.periods.into(),
            tool: TOOL.to_owned(),
            table_sha256: sha256(&f.table),
            scenario_sha256: Some(scenario_sha256),
            frames: frames.map_err(|err| format!("port {port}: {err}"))?,
        };
        traffic::write(&traffic).map_err(|err| format!("port {port}: {err}"))
    };
    let [a, b] = if e.swap_ports {
        [Net::B, Net::A]
    } else {
        [Net::A, Net::B]
    };
    Ok([file("A", a)?, file("B", b)?])
}

/// Code of network `net` in a schedule file's header.
fn net_code(net: Net) -> u16 {
    match net {
        Net::A => 0,
        Net::B => 1,
    }
}

/// `r` with its error naming the path `p`.
fn at<T>(p: &Path, r: io::Result<T>) -> io::Result<T> {
    r.map_err(|e| io::Error::new(e.kind(), format!("{}: {e}", p.display())))
}

#[cfg(test)]
mod tests;
