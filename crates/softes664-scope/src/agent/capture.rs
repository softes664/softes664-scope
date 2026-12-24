// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! One running capture: a guarded tcpdump per port, a reader thread per port parsing its pcap
//! stream, and one writer thread for the `.scope.pcapng` (one interface per port) and, when asked
//! for, tcpdump's own pcap of each port beside it.

use std::collections::{BTreeMap, HashSet, VecDeque};
use std::fs::{self, File};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::process::{Child, ExitStatus};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, SyncSender};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use scope_core::model::{Meta, Net};
use scope_file::blocks::ClockOffsets;
use scope_file::pcapng::Writer;

use super::guard::KILL_AFTER;
use super::phc::PortClocks;
use super::ports::{Network, Port};
use super::store::{self, FAILED_SUFFIX};
use super::tcpdump;
use super::{Config, Msg};
use crate::remote::proto::{self, FileInfo, Running, Stopped, Totals};

mod port;
mod writer;

use self::port::{ErrLog, Pump, lock, pump, read_stderr, reap};
use self::writer::{Output, ToWriter, Written, frame_queue, write_loop};

/// Every port must have started within this time.
const START_TIMEOUT: Duration = Duration::from_secs(3);

/// After its pcap header, how long a port waits for tcpdump's `listening on` line before it
/// counts as started anyway (a timestamp fallback warning comes before that line). A header that
/// comes late gets this wait beyond [`START_TIMEOUT`].
const LISTEN_GRACE: Duration = Duration::from_millis(500);

/// How long a stop waits for the ports' streams to end (the guard kills tcpdump after 5 s).
const STOP_LIMIT: Duration = Duration::from_secs(KILL_AFTER.as_secs() + 3);

/// How long a stop waits for the writer to write what is queued, the stats block and sync the
/// file, once every stream has ended. A writer stuck longer (a stalled disk) is given up: the stop
/// fails and the file is set aside.
const FINISH_LIMIT: Duration = STOP_LIMIT;

/// How long a guard may take to exit once its stream has ended.
const REAP_LIMIT: Duration = Duration::from_secs(2);

/// How long a stop waits for a failed file to be set aside (a rename, or an unlink); one stuck
/// longer on a stalled disk goes on in its own thread, which keeps the file's lock until it is
/// done.
const ASIDE_LIMIT: Duration = Duration::from_secs(2);

/// Poll step of the start and the guard waits.
const POLL: Duration = Duration::from_millis(20);

/// What a capture is started with (all checked).
pub struct Plan {
    pub ports: Vec<Port>,
    /// MAC of each port (same order as `ports`), written as `if_MACaddr`; `None` when unknown.
    pub macs: Vec<Option<[u8; 6]>>,
    pub filter: String,
    pub end_system: String,
    pub meta: Meta,
    /// The configuration table's bytes; `None` for a capture without one.
    pub table: Option<Vec<u8>>,
    /// Also keep tcpdump's own pcap of each port.
    pub pcap: bool,
}

/// Runs on the files of a capture (its directory and their names, the capture file first) off the
/// command loop ([`Capture::off_the_loop`]); says what was done.
type SetOp = fn(&Path, &[String]) -> String;

/// One capture port.
struct Live {
    name: String,
    /// The guard running tcpdump.
    guard: Child,
    log: Arc<Mutex<ErrLog>>,
    pump: Option<JoinHandle<()>>,
    /// When its pcap header was accepted.
    header_at: Option<Instant>,
    /// Its stream has ended (the reader thread said so).
    ended: bool,
    /// The guard's status once reaped.
    status: Option<ExitStatus>,
    /// Why the port failed: its stream ended with an error or before the stop, or its tcpdump did
    /// not end well.
    failed: Option<String>,
}

/// The running capture.
pub struct Capture {
    pub run_id: u64,
    /// Bare name in `captures/`.
    pub file: String,
    /// The End System of its ports.
    pub end_system: String,
    /// The folder of its files.
    dir: PathBuf,
    /// tcpdump's own pcap of each port, bare names beside `file`; none without them.
    pcaps: Vec<String>,
    ports: Vec<Live>,
    to_writer: Option<SyncSender<ToWriter>>,
    writer: Option<JoinHandle<()>>,
    /// Set when a stop or a failed start gives up on the file: the writer then ends at its next
    /// frame or within [`writer::WRITER_POLL`].
    abandon: Arc<AtomicBool>,
    /// A second descriptor of each file, the capture file first (the same open file, so the same
    /// `flock`): keeps its exclusive lock until the capture is dropped, after a failed set is set
    /// aside, even when the writer thread has already closed its own; a set-aside that outlives
    /// the capture keeps a copy of them.
    locks: Vec<File>,
    /// Sets a failed set aside: [`move_aside`] (a test may make it stall, see `aside_op`).
    #[cfg(test)]
    aside: SetOp,
    counts: Arc<Vec<AtomicU64>>,
    /// The port clocks, whose first reading is made once every port has had a frame; read again by
    /// [`Capture::stop`]. `None` when there are no offsets to record.
    clocks: Option<PortClocks>,
    /// When every port had started.
    started: Instant,
    /// Ports that failed and the failed file write so far, in order (`status`).
    pub errors: Vec<String>,
}

/// Now, ns since the Unix epoch.
#[must_use]
fn now_ns() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_nanos()).unwrap_or(i64::MAX))
}

/// Why a start failed: the port (if one) and the message.
type StartFail = (Option<usize>, String);

impl Capture {
    /// Opens the port clocks, creates the file in the agent's `captures/` (and the pcaps the plan
    /// asks for) and starts every port (`cfg.file.tcpdump` under the guard `cfg.guard`, our own
    /// binary); returns when all run. On failure the children are stopped, the files are removed,
    /// and the message names the port and quotes its stderr. Other messages that arrive meanwhile, also those of other captures, go to
    /// `pending`. The file
    /// gets none of the names `given` before.
    ///
    /// # Errors
    /// The message of a failed start.
    pub fn start(
        plan: &Plan,
        run_id: u64,
        cfg: &Config,
        given: &HashSet<String>,
        tx: &Sender<Msg>,
        rx: &Receiver<Msg>,
        pending: &mut VecDeque<Msg>,
    ) -> Result<Capture, String> {
        let clocks = PortClocks::open(&cfg.file.sysfs, &plan.ports, cfg.fake_phc.as_deref());
        let (clocks, first_frame) = clocks.unzip();
        let captures = &cfg.captures();
        let t0 = Instant::now();
        let mut meta = plan.meta.clone();
        let start_ns = now_ns();
        meta.start_utc_ns = Some(start_ns);
        fs::create_dir_all(captures).map_err(|e| format!("{}: {e}", captures.display()))?;
        let stamp = proto::utc_stamp(start_ns.div_euclid(1_000_000_000));
        let networks: Vec<Network> = plan.ports.iter().map(|p| p.network).collect();
        let pcaps = if plan.pcap { &networks[..] } else { &[] };
        let made = store::create_capture(captures, &stamp, &plan.end_system, given, pcaps)
            .map_err(|e| format!("creating the capture file in {}: {e}", captures.display()))?;
        let file = made.name.clone();
        let mut set = vec![file.clone()];
        set.extend(made.pcaps.iter().map(|(name, _)| name.clone()));
        let locks = std::iter::once(&made.file)
            .chain(made.pcaps.iter().map(|(_, f)| f))
            .map(File::try_clone)
            .collect::<std::io::Result<Vec<File>>>();
        let locks = match locks {
            Ok(l) => l,
            Err(e) => {
                remove_capture(captures, &set);
                return Err(format!("{file}: {e}"));
            }
        };
        let nets: Vec<Option<Net>> = networks.into_iter().map(|n| Some(n.into())).collect();
        let writer =
            Writer::new(made.file, &meta, &nets, plan.table.as_deref()).and_then(|mut w| {
                for (p, mac) in plan.ports.iter().zip(&plan.macs) {
                    w.add_interface_with_mac(&p.name, *mac)?;
                }
                Ok(w)
            });
        let writer = match writer {
            Ok(w) => Output {
                file: w,
                pcaps: made.pcaps,
            },
            Err(e) => {
                remove_capture(captures, &set);
                return Err(format!("writing {file}: {e}"));
            }
        };
        let counts: Arc<Vec<AtomicU64>> =
            Arc::new(plan.ports.iter().map(|_| AtomicU64::new(0)).collect());
        let (to_writer, from_main) = frame_queue();
        let abandon = Arc::new(AtomicBool::new(false));
        let writer = {
            let counts = Arc::clone(&counts);
            let main = tx.clone();
            let file = file.clone();
            let abandon = Arc::clone(&abandon);
            thread::spawn(move || {
                write_loop(writer, &from_main, &counts, &abandon, run_id, &file, &main);
            })
        };
        let mut cap = Capture {
            run_id,
            file,
            end_system: plan.end_system.clone(),
            dir: captures.clone(),
            pcaps: set.split_off(1),
            ports: Vec::new(),
            to_writer: Some(to_writer),
            writer: Some(writer),
            abandon,
            locks,
            #[cfg(test)]
            aside: move_aside,
            counts,
            clocks,
            started: t0,
            errors: Vec::new(),
        };
        let result = cap
            .spawn_ports(plan, cfg, first_frame.as_ref(), tx)
            .and_then(|()| cap.wait_started(t0, rx, pending));
        match result {
            Ok(()) => {
                cap.started = Instant::now();
                Ok(cap)
            }
            Err((port, msg)) => {
                cap.abort(rx, pending);
                Err(match port {
                    Some(i) => {
                        let p = &cap.ports[i];
                        format!("port {}: {msg}; tcpdump: {}", p.name, lock(&p.log).tail())
                    }
                    None => msg,
                })
            }
        }
    }

    fn spawn_ports(
        &mut self,
        plan: &Plan,
        cfg: &Config,
        first_frame: Option<&Sender<usize>>,
        tx: &Sender<Msg>,
    ) -> Result<(), StartFail> {
        // Spawned from the main thread on purpose: Linux sends the guard's parent death signal when
        // the spawning thread ends, and the main thread lives as long as the agent. And until a
        // child runs its program it holds a copy of every locked file. `fetch` and `delete` take
        // their locks on this thread too, after a start has seen its children run or end, so such
        // a copy never makes a file "in use".
        for (i, p) in plan.ports.iter().enumerate() {
            let tcpdump = &cfg.file.tcpdump;
            let mut child = tcpdump::guard_command(&cfg.guard, tcpdump, &p.name, &plan.filter)
                .spawn()
                .map_err(|e| (None, format!("port {}: cannot run tcpdump: {e}", p.name)))?;
            let (Some(out), Some(err)) = (child.stdout.take(), child.stderr.take()) else {
                // Not reachable: both are piped by `guard_command`.
                let _ = child.kill();
                let _ = child.wait();
                return Err((None, format!("port {}: tcpdump without pipes", p.name)));
            };
            let log = Arc::new(Mutex::new(ErrLog::default()));
            let errs = {
                let log = Arc::clone(&log);
                let name = p.name.clone();
                thread::spawn(move || read_stderr(err, &name, &log))
            };
            let pump = {
                let main = tx.clone();
                let frames = self.to_writer.clone().expect("writer open while starting");
                let p = Pump {
                    run_id: self.run_id,
                    port: i,
                    first_frame: first_frame.cloned(),
                    raw: !self.pcaps.is_empty(),
                };
                thread::spawn(move || pump(out, errs, p, &frames, &main))
            };
            self.ports.push(Live {
                name: p.name.clone(),
                guard: child,
                log,
                pump: Some(pump),
                header_at: None,
                ended: false,
                status: None,
                failed: None,
            });
        }
        Ok(())
    }

    /// Waits until every port has its pcap header (ns magic, Ethernet) and no time stamp warning
    /// on its stderr, or a port fails, or [`START_TIMEOUT`] passes (once every header is in, the
    /// last one still gets its [`LISTEN_GRACE`]). A port whose stream ends after its header does
    /// not fail the start; its `PortEnded` goes to `pending` for the main loop, as does all that
    /// comes of other captures.
    fn wait_started(
        &mut self,
        t0: Instant,
        rx: &Receiver<Msg>,
        pending: &mut VecDeque<Msg>,
    ) -> Result<(), StartFail> {
        let deadline = t0 + START_TIMEOUT;
        loop {
            let mut all = true;
            for (i, p) in self.ports.iter().enumerate() {
                let log = lock(&p.log);
                if let Some(w) = &log.warning {
                    return Err((
                        Some(i),
                        format!(
                            "tcpdump printed a warning (are the time stamps from the adapter?): \
                             {w}"
                        ),
                    ));
                }
                // A port that ended after its header counts as started: its stderr is read to
                // the end (no warning), and its end is reported once the capture runs.
                all &= p
                    .header_at
                    .is_some_and(|t| p.ended || log.listening || t.elapsed() >= LISTEN_GRACE);
            }
            if all {
                return Ok(());
            }
            // Every header in: the last one may still wait for its `listening on` line.
            let limit = self
                .ports
                .iter()
                .map(|p| p.header_at.map(|t| t + LISTEN_GRACE))
                .collect::<Option<Vec<_>>>()
                .and_then(|ts| ts.into_iter().max())
                .map_or(deadline, |t| t.max(deadline));
            let now = Instant::now();
            if now >= limit {
                let i = self.ports.iter().position(|p| p.header_at.is_none());
                let what = if i.is_some() {
                    "no pcap header"
                } else {
                    "not started"
                };
                let s = START_TIMEOUT.as_secs();
                return Err((i.or(Some(0)), format!("{what} within {s} s")));
            }
            match rx.recv_timeout((limit - now).min(POLL)) {
                Ok(Msg::Header {
                    run_id,
                    port,
                    result,
                }) if run_id == self.run_id => match result {
                    Ok(()) => self.ports[port].header_at = Some(Instant::now()),
                    Err(msg) => return Err((Some(port), msg)),
                },
                Ok(Msg::PortEnded { run_id, port, why }) if run_id == self.run_id => {
                    self.ports[port].ended = true;
                    if self.ports[port].header_at.is_some() {
                        // Ended right after its header while another port is still starting:
                        // not a start failure. The main loop reports it after `started`.
                        pending.push_back(Msg::PortEnded { run_id, port, why });
                        continue;
                    }
                    let why = why.map_or(String::new(), |w| format!(" ({w})"));
                    return Err((
                        Some(port),
                        format!("tcpdump exited before the capture started{why}"),
                    ));
                }
                Ok(Msg::WriteFailed { run_id, msg }) if run_id == self.run_id => {
                    return Err((None, msg));
                }
                Err(RecvTimeoutError::Timeout) => {}
                // Also the news of another capture: the main loop applies it.
                Ok(other) => pending.push_back(other),
                Err(RecvTimeoutError::Disconnected) => {
                    return Err((None, "internal: message channel closed".into()));
                }
            }
        }
    }

    /// Stops a capture that failed to start and removes its files. The writer is given up, not
    /// waited for: a stream still open after [`STOP_LIMIT`] keeps its reader's end of the queue,
    /// so the writer would not end, and a stalled disk could hold it; it ends by itself once
    /// `abandon` is set. The removal waits at most [`ASIDE_LIMIT`] (it may hang on the disk too).
    fn abort(&mut self, rx: &Receiver<Msg>, pending: &mut VecDeque<Msg>) {
        self.to_writer = None;
        self.end_ports(rx, pending);
        self.abandon.store(true, Ordering::SeqCst);
        self.writer = None;
        if self.off_the_loop(remove_capture).is_none() {
            elog!(
                "agent: removing {} did not end within {} s",
                self.path().display(),
                ASIDE_LIMIT.as_secs()
            );
        }
    }

    /// Applies the news of this capture that waits in `pending` (it came while another capture
    /// was started or stopped), so a port that ended then is not waited for.
    fn take_own_news(&mut self, pending: &mut VecDeque<Msg>) {
        let (mine, others): (VecDeque<Msg>, _) =
            std::mem::take(pending).into_iter().partition(|m| {
                matches!(m, Msg::PortEnded { run_id, .. } | Msg::WriteFailed { run_id, .. }
                if *run_id == self.run_id)
            });
        *pending = others;
        for msg in mine {
            match msg {
                Msg::PortEnded { port, why, .. } => self.port_ended(port, why),
                Msg::WriteFailed { msg, .. } => self.failed(msg),
                _ => {}
            }
        }
    }

    /// Signals every port still running, waits for the streams to end ([`STOP_LIMIT`]), reaps
    /// the guards (killing one that does not end) and joins the reader threads that ended; a stream
    /// that ended with an error or a guard that did not end well makes its port failed. What comes
    /// of other captures meanwhile goes to `pending`.
    fn end_ports(&mut self, rx: &Receiver<Msg>, pending: &mut VecDeque<Msg>) {
        self.take_own_news(pending);
        for p in self.ports.iter_mut().filter(|p| !p.ended) {
            if let Err(e) = tcpdump::stop_guard(&mut p.guard) {
                elog!("agent: stopping {}: {e}", p.name);
            }
        }
        let deadline = Instant::now() + STOP_LIMIT;
        while self.ports.iter().any(|p| !p.ended) {
            let now = Instant::now();
            if now >= deadline {
                break;
            }
            match rx.recv_timeout(deadline - now) {
                Ok(Msg::PortEnded { run_id, port, why }) if run_id == self.run_id => {
                    let p = &mut self.ports[port];
                    p.ended = true;
                    if p.failed.is_none() {
                        p.failed = why;
                    }
                }
                Ok(Msg::WriteFailed { run_id, msg }) if run_id == self.run_id => self.failed(msg),
                // Also the news of another capture: the main loop applies it.
                Ok(other) => pending.push_back(other),
                Err(_) => break,
            }
        }
        for p in &mut self.ports {
            if p.status.is_none() {
                let limit = if p.ended { REAP_LIMIT } else { POLL };
                p.status = reap(&mut p.guard, &p.name, &p.log, limit);
            }
            if p.failed.is_none() && !p.status.is_some_and(|s| s.success()) {
                p.failed = Some(p.status.map_or_else(
                    || "tcpdump's end is not known".to_owned(),
                    |s| format!("tcpdump ended with {s}"),
                ));
            }
            if p.ended
                && let Some(h) = p.pump.take()
            {
                let _ = h.join();
            } else if !p.ended {
                elog!("agent: {}: stream still open after the stop", p.name);
            }
        }
    }

    /// Sets the files of a capture that could not be written in full aside ([`move_aside`]) while
    /// the capture still holds their exclusive locks, so no `fetch` opens one meanwhile; says what
    /// was done.
    fn set_aside(&self) -> String {
        self.off_the_loop(self.aside_op()).unwrap_or_else(|| {
            format!(
                "setting it aside as captures/{}{FAILED_SUFFIX} did not end within {} s (a \
                 stalled disk?); it stays locked until then",
                self.file,
                ASIDE_LIMIT.as_secs()
            )
        })
    }

    /// The set-aside operation of this capture: [`move_aside`], or the test's stand-in.
    #[cfg(test)]
    fn aside_op(&self) -> SetOp {
        self.aside
    }

    #[expect(
        clippy::unused_self,
        reason = "same signature as the test variant, which reads `self.aside`"
    )]
    #[cfg(not(test))]
    fn aside_op(&self) -> SetOp {
        move_aside
    }

    /// The capture file.
    fn path(&self) -> PathBuf {
        self.dir.join(&self.file)
    }

    /// The names of its files: the capture file, then the pcaps.
    fn set(&self) -> Vec<String> {
        std::iter::once(&self.file)
            .chain(&self.pcaps)
            .cloned()
            .collect()
    }

    /// Runs `op` on the files in its own thread with descriptors that keep their locks until `op`
    /// is done, and waits [`ASIDE_LIMIT`] for its message: a rename or unlink stuck on a stalled
    /// disk does not hold the command loop. `None` when `op` did not end in time.
    fn off_the_loop(&self, op: SetOp) -> Option<String> {
        let (dir, set) = (self.dir.clone(), self.set());
        let locks = self.locks.iter().map(File::try_clone);
        let Ok(locks) = locks.collect::<std::io::Result<Vec<File>>>() else {
            // No descriptors to keep the locks (out of descriptors): `op` here, holding them.
            return Some(op(&dir, &set));
        };
        let (done, said) = mpsc::channel();
        let spawned = thread::Builder::new().spawn(move || {
            let _ = done.send(op(&dir, &set));
            drop(locks);
        });
        match spawned {
            Ok(_) => said.recv_timeout(ASIDE_LIMIT).ok(),
            Err(_) => Some(op(&self.dir, &self.set())),
        }
    }

    /// The capture as `status` shows it.
    #[must_use]
    pub fn running(&self) -> Running {
        Running {
            file: self.file.clone(),
            end_system: self.end_system.clone(),
            ports: self.ports.iter().map(|p| p.name.clone()).collect(),
            elapsed_ms: u64::try_from(self.started.elapsed().as_millis()).unwrap_or(u64::MAX),
            frames: self.frames_now(),
            bytes: self.bytes_now(),
            errors: self.errors.clone(),
        }
    }

    fn bytes_now(&self) -> u64 {
        fs::metadata(self.path()).map_or(0, |m| m.len())
    }

    fn frames_now(&self) -> BTreeMap<String, u64> {
        self.ports
            .iter()
            .zip(self.counts.iter())
            .map(|(p, n)| (p.name.clone(), n.load(Ordering::Relaxed)))
            .collect()
    }

    /// A port's stream ended while the capture runs: reaps it, keeps the message in `errors`; the
    /// other ports go on.
    pub fn port_ended(&mut self, port: usize, why: Option<String>) {
        let p = &mut self.ports[port];
        p.ended = true;
        p.status = reap(&mut p.guard, &p.name, &p.log, REAP_LIMIT);
        if let Some(h) = p.pump.take() {
            let _ = h.join();
        }
        let status = p
            .status
            .map_or_else(|| "still running".to_string(), |s| s.to_string());
        let why = why.map_or(String::new(), |w| format!("; {w}"));
        let ended = format!("tcpdump ended during the capture ({status}{why})");
        let msg = format!("port {}: {ended}; tcpdump: {}", p.name, lock(&p.log).tail());
        p.failed = Some(ended);
        self.failed(msg);
    }

    /// Something went wrong while the capture runs: kept in `errors`, and said on stderr, as the
    /// capture may end before a client asks for its status.
    pub fn failed(&mut self, msg: String) {
        elog!("agent: {msg}");
        self.errors.push(msg);
    }

    /// Stops every port, finishes the files (the capture file with the stats) and gives the result.
    ///
    /// # Errors
    /// Finishing a file, or a port whose stream did not end; the files are then set aside (while
    /// still locked).
    pub fn stop(
        mut self,
        rx: &Receiver<Msg>,
        pending: &mut VecDeque<Msg>,
    ) -> Result<Stopped, String> {
        self.end_ports(rx, pending);
        let clocks = self.clocks.take().and_then(PortClocks::into_offsets);
        let drops: Vec<Option<u64>> = self
            .ports
            .iter()
            .map(|p| tcpdump::parse_drops(&lock(&p.log).text()))
            .collect();
        // The drops tag is positional: written only when every port's drops are known.
        let known: Option<Vec<u64>> = drops.iter().copied().collect();
        let written = self
            .finish(known.unwrap_or_default(), clocks, FINISH_LIMIT)
            .map_err(|e| format!("finishing {}: {e}; {}", self.file, self.set_aside()))?;
        let names = self.ports.iter().map(|p| p.name.clone());
        let pcap = self.pcaps.iter().zip(written.pcap_sizes);
        let failed = self
            .ports
            .iter()
            .filter_map(|p| Some((p.name.clone(), p.failed.clone()?)));
        Ok(Stopped {
            file: self.file.clone(),
            totals: Totals {
                frames: names.clone().zip(written.frames).collect(),
                drops: names.zip(drops).collect(),
                size: written.size,
                pcap: pcap
                    .map(|(name, size)| FileInfo {
                        name: name.clone(),
                        size,
                    })
                    .collect(),
                failed: failed.collect(),
            },
        })
    }

    /// Ends the writer thread. `Finish` goes only after every port's reader has sent its last
    /// frame (its stream ended): the queue is in order, so then every frame is written before the
    /// stats block. When a stream is still open (a stalled disk holds its reader, or something
    /// holds tcpdump's pipe), its last frames could come after `Finish` and be lost: the file is
    /// given up instead, and the writer drops what comes and ends (not waited for, it may hang on
    /// the disk). The writer gets `limit` to queue `Finish` and answer it; a writer that does not
    /// (stuck on a stalled disk) is given up the same way. Replies what was written.
    fn finish(
        &mut self,
        drops: Vec<u64>,
        clocks: Option<ClockOffsets>,
        limit: Duration,
    ) -> std::io::Result<Written> {
        let to_writer = self.to_writer.take();
        let open: Vec<&str> = self
            .ports
            .iter()
            .filter(|p| !p.ended)
            .map(|p| p.name.as_str())
            .collect();
        if !open.is_empty() {
            self.abandon.store(true, Ordering::SeqCst);
            drop(to_writer);
            self.writer = None;
            return Err(std::io::Error::new(
                ErrorKind::TimedOut,
                format!(
                    "the stream of port {} did not end within {} s of the stop, so its last \
                     frames cannot be written",
                    open.join(", "),
                    STOP_LIMIT.as_secs()
                ),
            ));
        }
        let deadline = Instant::now() + limit;
        let (reply, answer) = mpsc::channel();
        let Some(to_writer) = to_writer else {
            return Err(ErrorKind::BrokenPipe.into());
        };
        let mut finish = ToWriter::Finish {
            drops,
            clocks,
            stop_utc_ns: now_ns(),
            reply,
        };
        // The queue may be full behind a stalled writer: no blocking send.
        loop {
            match to_writer.try_send(finish) {
                Ok(()) => break,
                Err(mpsc::TrySendError::Full(m)) if Instant::now() < deadline => {
                    finish = m;
                    thread::sleep(POLL);
                }
                Err(mpsc::TrySendError::Full(_)) => return Err(self.give_up_writer(limit)),
                Err(mpsc::TrySendError::Disconnected(_)) => {
                    return Err(ErrorKind::BrokenPipe.into());
                }
            }
        }
        drop(to_writer);
        let left = deadline.saturating_duration_since(Instant::now());
        let result = match answer.recv_timeout(left) {
            Ok(r) => r,
            Err(RecvTimeoutError::Timeout) => return Err(self.give_up_writer(limit)),
            Err(RecvTimeoutError::Disconnected) => Err(ErrorKind::BrokenPipe.into()),
        };
        if let Some(w) = self.writer.take() {
            let _ = w.join();
        }
        result
    }

    /// Gives up a writer that did not finish within `limit`: not joined (it may hang on the
    /// disk); it ends at its next message, or after it is done with the file, which by then is
    /// set aside. Its descriptor keeps the file's lock until then.
    fn give_up_writer(&mut self, limit: Duration) -> std::io::Error {
        self.abandon.store(true, Ordering::SeqCst);
        self.writer = None;
        std::io::Error::new(
            ErrorKind::TimedOut,
            format!(
                "the files were not written and synced within {} s of the stop (a stalled disk?)",
                limit.as_secs()
            ),
        )
    }
}

/// The model's network of a port's network.
impl From<Network> for Net {
    fn from(n: Network) -> Self {
        match n {
            Network::A => Self::A,
            Network::B => Self::B,
        }
    }
}

/// Removes the files `set` in `dir` of a capture that failed to start; logs a failure.
fn remove_capture(dir: &Path, set: &[String]) -> String {
    for name in set {
        let path = dir.join(name);
        if let Err(e) = fs::remove_file(&path) {
            elog!("agent: removing {}: {e}", path.display());
        }
    }
    String::new()
}

/// Renames each file of `set` in `dir` (a capture file and its pcaps) to `<name>.failed` (removes
/// it when that fails), so none is fetched as a good capture; says what was done.
fn move_aside(dir: &Path, set: &[String]) -> String {
    let mut kept = Vec::new();
    let mut other = Vec::new();
    for name in set {
        let path = dir.join(name);
        let mut failed = path.as_os_str().to_owned();
        failed.push(FAILED_SUFFIX);
        match fs::rename(&path, &failed) {
            Ok(()) => kept.push(format!("captures/{name}{FAILED_SUFFIX}")),
            Err(e) => {
                elog!("agent: renaming {}: {e}", path.display());
                other.push(match fs::remove_file(&path) {
                    Ok(()) => format!("{name} is removed"),
                    Err(e) => format!("cannot set {name} aside: {e}"),
                });
            }
        }
    }
    if !kept.is_empty() {
        other.insert(0, format!("kept on the host as {}", kept.join(" and ")));
    }
    other.join("; ")
}

#[cfg(test)]
mod tests;
