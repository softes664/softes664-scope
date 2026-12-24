// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! Writers of a scenario's frames: the sender's schedule file, one per network
//! ([`write_schedule`]), a synthetic capture as our pcapng ([`write_capture`]), and the files of
//! one scenario together ([`write_files`]).

use std::fs;
use std::io::{self, Write};
use std::path::Path;

use scope_core::frame::Net;
use scope_core::model::Meta;
use scope_decode::crc::crc32;

use super::{Entry, Frames, Planned};
use crate::blocks::{ClockOffsets, Stats};
use crate::pcapng::{Writer, invalid};
use crate::synth::{CLOCK_ERROR_NS, START_UTC_NS};

/// First bytes of a schedule file.
pub(crate) const SCHEDULE_MAGIC: &[u8; 8] = b"SCOPESCH";
/// Version of the schedule file format [`write_schedule`] writes.
pub(crate) const SCHEDULE_VERSION: u16 = 1;
/// Record flag of the schedule file: the bytes end with their own (wrong) FCS.
pub(crate) const FLAG_OWN_FCS: u8 = 1;
/// Bytes of the FCS.
const FCS_LEN: usize = 4;
/// Time from a frame's planned start to its capture stamp in a synthetic capture, ns.
pub(crate) const CAPTURE_DELAY_NS: i64 = 10_000;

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
            out.write_all(&(!crc32(&p.bytes)).to_le_bytes())?;
        } else {
            out.write_all(&[0])?;
            out.write_all(&p.bytes)?;
        }
    }
    out.flush()?;
    Ok(records.len() as u64)
}

/// Writes the synthetic capture of scenario `e` with its frames `f` to `out` (our pcapng) and
/// returns `out`.
///
/// Interface 0 carries network A's frames and is set as A, interface 1 B's set as B; with
/// [`Entry::swap_ports`] interface 0 is set as B and interface 1 as A. Each frame is stamped a
/// fixed delay after its planned time, T0 being the UTC start every synthetic run shares, and
/// written without FCS; a frame [`Planned::bad_fcs`] is left out, as a port drops a frame with a
/// bad FCS. The meta block gives the table's speed and the scenario's periods (those of one run of
/// the End System when it restarts), and no Lb; the table is [`Frames::table`]; the stats block
/// records no drops and zero clock offsets read with a small error, so the copy skew is measured.
///
/// Every stamp is checked before the first byte is written.
///
/// # Errors
/// `InvalidInput` for a frame whose stamp does not fit an `i64` of ns or falls before the UTC
/// epoch; I/O errors of `out`.
pub fn write_capture<W: Write>(out: W, e: &Entry, f: &Frames) -> io::Result<W> {
    let mut sent = Vec::new();
    for p in f.planned.iter().filter(|p| !p.bad_fcs) {
        let stamp = START_UTC_NS
            .checked_add(p.t_ns)
            .and_then(|t| t.checked_add(CAPTURE_DELAY_NS))
            .filter(|&t| t >= 0)
            .ok_or_else(|| invalid(format!("frame at {} ns", p.t_ns)))?;
        sent.push((stamp, p));
    }
    sent.sort_by_key(|&(_, p)| (p.t_ns, p.net));
    let meta = Meta {
        start_utc_ns: Some(START_UTC_NS),
        board: Some("synthetic scenario".into()),
        note: Some(format!("{} v{}: {}", e.id, e.version, e.title)),
        periods: Some(e.scenario.periods),
        speed_mbps: Some(f.speed_mbps),
        ..Meta::default()
    };
    let nets = if e.swap_ports {
        [Some(Net::B), Some(Net::A)]
    } else {
        [Some(Net::A), Some(Net::B)]
    };
    let mut w = Writer::new(out, &meta, &nets, Some(&f.table))?;
    w.add_interface("synth-a")?;
    w.add_interface("synth-b")?;
    for (stamp, p) in sent {
        w.write_frame(u32::from(net_code(p.net)), stamp, &p.bytes)?;
    }
    let stats = Stats {
        frames: w.frames().to_vec(),
        drops: vec![0, 0],
        clocks: Some(ClockOffsets {
            start: vec![0, 0],
            stop: vec![0, 0],
            error_ns: CLOCK_ERROR_NS,
        }),
        ..Stats::default()
    };
    w.finish(&stats)
}

/// Writes the files of scenario `e` with its frames `f` into folder `dir`, made when missing:
/// `ID.A.sch` and `ID.B.sch` ([`write_schedule`]), `ID.table.bin` ([`Frames::table`]) and
/// `ID.scope.pcapng` ([`write_capture`]). Returns the records of A's and B's schedule files.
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
    let capture = write_capture(Vec::new(), e, f)?;
    at(dir, fs::create_dir_all(dir))?;
    let id = &e.id;
    for (name, bytes) in [
        (format!("{id}.A.sch"), &a),
        (format!("{id}.B.sch"), &b),
        (format!("{id}.table.bin"), &f.table),
        (format!("{id}.scope.pcapng"), &capture),
    ] {
        let p = dir.join(name);
        at(&p, fs::write(&p, bytes))?;
    }
    Ok(counts)
}

/// Code of network `net`: in a schedule file's header, and the capture interface carrying it.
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
