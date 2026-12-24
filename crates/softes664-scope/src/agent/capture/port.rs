// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! One port of a capture: tcpdump's stderr kept as a log, its pcap stream read into the writer's
//! queue, and the guard reaped.

use std::collections::VecDeque;
use std::io::{BufRead, BufReader};
use std::process::{Child, ChildStderr, ChildStdout, ExitStatus};
use std::sync::mpsc::{Sender, SyncSender};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use scope_file::pcap::LINKTYPE_ETHERNET;
use scope_file::pcap::stream::{Reader, StreamError};

use super::POLL;
use super::writer::ToWriter;
use crate::agent::guard::PID_LINE;
use crate::agent::raw;
use crate::agent::{Msg, PIPE_BUF};

/// tcpdump stderr lines kept per port.
const LOG_LINES: usize = 200;

/// stderr lines quoted in an error.
const TAIL_LINES: usize = 4;

/// tcpdump's stderr of one port, as far as read.
#[derive(Debug, Default)]
pub(super) struct ErrLog {
    lines: VecDeque<String>,
    /// A `listening on` line came.
    pub listening: bool,
    /// The first time stamp warning: a line with `warning` and `time stamp`, `timestamp` or
    /// `tstamp` (any case), e.g. libpcap falling back from `adapter_unsynced`. Other warnings
    /// (no IPv4 address, snap length) do not refuse a start.
    pub warning: Option<String>,
    /// tcpdump's pid, from the guard's [`PID_LINE`] (not kept in `lines`).
    pub tcpdump_pid: Option<libc::pid_t>,
}

/// `line` warns about the time stamps.
fn stamp_warning(line: &str) -> bool {
    let l = line.to_ascii_lowercase();
    l.contains("warning")
        && ["time stamp", "timestamp", "tstamp"]
            .iter()
            .any(|w| l.contains(w))
}

impl ErrLog {
    pub fn push(&mut self, line: String) {
        if let Some(pid) = line.strip_prefix(PID_LINE) {
            self.tcpdump_pid = pid.trim().parse().ok().filter(|p| *p > 1);
            return;
        }
        if line.contains("listening on") {
            self.listening = true;
        }
        if self.warning.is_none() && stamp_warning(&line) {
            self.warning = Some(line.clone());
        }
        if self.lines.len() == LOG_LINES {
            self.lines.pop_front();
        }
        self.lines.push_back(line);
    }

    pub fn text(&self) -> String {
        self.lines.iter().flat_map(|l| [l.as_str(), "\n"]).collect()
    }

    /// The last lines, for an error message.
    pub fn tail(&self) -> String {
        let skip = self.lines.len().saturating_sub(TAIL_LINES);
        let tail: Vec<&str> = self.lines.iter().skip(skip).map(String::as_str).collect();
        if tail.is_empty() {
            "no output".into()
        } else {
            tail.join(" | ")
        }
    }
}

/// Locks `m`; a poisoned lock still gives its data (the log is plain text).
pub(super) fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Waits up to `limit` for the guard to exit, then kills it: tcpdump first (its pid from the
/// guard's stderr), as it does not die with a killed guard (Linux clears its parent death signal,
/// and on an idle port it never gets SIGPIPE).
#[expect(
    unsafe_code,
    reason = "libc FFI (kill), each block with its SAFETY comment"
)]
pub(super) fn reap(
    guard: &mut Child,
    name: &str,
    log: &Mutex<ErrLog>,
    limit: Duration,
) -> Option<ExitStatus> {
    let deadline = Instant::now() + limit;
    loop {
        match guard.try_wait() {
            Ok(Some(s)) => return Some(s),
            Ok(None) if Instant::now() < deadline => thread::sleep(POLL),
            Ok(None) => {
                elog!("agent: {name}: guard did not exit, killing it and tcpdump");
                // The guard is alive, so it has not reaped tcpdump: the pid is still tcpdump's.
                if let Some(pid) = lock(log).tcpdump_pid {
                    // SAFETY: kill(2) on the guard's unreaped child.
                    unsafe { libc::kill(pid, libc::SIGKILL) };
                }
                let _ = guard.kill();
                return guard.wait().ok();
            }
            Err(e) => {
                elog!("agent: {name}: wait: {e}");
                return None;
            }
        }
    }
}

/// Reads tcpdump's stderr line by line into `log`, then echoes it to the agent's own stderr (a
/// closed stderr loses only the echo).
pub(super) fn read_stderr(err: ChildStderr, name: &str, log: &Mutex<ErrLog>) {
    let mut r = BufReader::new(err);
    let mut buf = Vec::new();
    loop {
        buf.clear();
        match r.read_until(b'\n', &mut buf) {
            Ok(0) | Err(_) => return,
            Ok(_) => {}
        }
        let line = String::from_utf8_lossy(&buf).trim_end().to_string();
        lock(log).push(line.clone());
        elog!("{name}: {line}");
    }
}

/// What the reader thread of a port reads for.
pub(super) struct Pump {
    pub run_id: u64,
    pub port: usize,
    /// Told the port at its first record.
    pub first_frame: Option<Sender<usize>>,
    /// Also hand on the bytes as tcpdump wrote them, for its own pcap.
    pub raw: bool,
}

/// Reads one port's pcap stream: checks the header, sends every record to the writer (`port` to
/// `first_frame` at the first one), and at the end (after its stderr is read to the end) sends
/// `PortEnded`. With `raw` the writer gets every byte read as well: the header first, each record
/// with its frame, and at the end what is left (a last record that was cut).
pub(super) fn pump(
    out: ChildStdout,
    errs: JoinHandle<()>,
    mut p: Pump,
    frames: &SyncSender<ToWriter>,
    main: &Sender<Msg>,
) {
    let (input, kept) = raw::keep(BufReader::with_capacity(PIPE_BUF, out), p.raw);
    let iface = u32::try_from(p.port).unwrap_or(u32::MAX);
    let checked = Reader::new(input)
        .map_err(|e| header_error(&e))
        .and_then(|r| {
            let h = r.header();
            if !h.nanos {
                Err("pcap stream with us time stamps, not ns".to_string())
            } else if h.linktype != LINKTYPE_ETHERNET {
                Err(format!("pcap link type {}, not Ethernet (1)", h.linktype))
            } else {
                Ok(r)
            }
        });
    let (result, reader) = match checked {
        Ok(r) => (Ok(()), Some(r)),
        Err(e) => (Err(e), None),
    };
    let header = kept.take();
    if reader.is_some() && !header.is_empty() {
        let _ = frames.send(ToWriter::Raw {
            iface,
            bytes: header,
        });
    }
    let (run_id, port) = (p.run_id, p.port);
    let _ = main.send(Msg::Header {
        run_id,
        port,
        result,
    });
    let why = reader.and_then(|mut r| {
        loop {
            match r.next_record() {
                Ok(Some(rec)) => {
                    if let Some(first) = p.first_frame.take() {
                        let _ = first.send(port);
                    }
                    let frame = ToWriter::Frame {
                        iface,
                        stamp_ns: rec.stamp_ns,
                        data: rec.data,
                        raw: kept.take(),
                    };
                    if frames.send(frame).is_err() {
                        break None;
                    }
                }
                Ok(None) => break None,
                Err(e) => break Some(e.to_string()),
            }
        }
    });
    // Dropping the reader has closed our end of the pipe: a refused or abandoned tcpdump cannot
    // block.
    let rest = kept.take();
    if !rest.is_empty() {
        let _ = frames.send(ToWriter::Raw { iface, bytes: rest });
    }
    let _ = errs.join();
    let _ = main.send(Msg::PortEnded { run_id, port, why });
}

fn header_error(e: &StreamError) -> String {
    match e {
        StreamError::Short => "tcpdump exited before writing its pcap header".into(),
        other => other.to_string(),
    }
}
