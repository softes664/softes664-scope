// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! One running capture: a guarded recorder per port, a reader thread per port that follows the
//! recorder's file, and one writer thread for the `.scope.pcapng` (one interface per port) and, when
//! asked for, a pcap of each port beside it.

use std::collections::{BTreeMap, HashSet, VecDeque};
use std::fs::{self, File};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, SyncSender};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use scope_core::model::{Meta, Net};
use scope_file::pcapng::Writer;

use super::phc::PortClocks;
use super::port_lock::Watch;
use super::ports::{Network, Port};
use super::recorder;
use super::{Config, Msg, store};
use crate::remote::proto::{self, Recorded, RefusedPort, Running, utc_time};

mod ends;
mod files;
mod port;
mod recording;
mod writer;

use self::ends::POLL;
pub(super) use self::ends::StopFail;
pub(super) use self::files::Left;
use self::files::Recording;
use self::port::{ErrLog, Failure, Live, When, lock, read_stderr};
pub(crate) use self::recording::FileEnd;
use self::recording::Reader;
use self::writer::{Output, ToWriter, frame_queue, write_loop};

/// Every recorder must have begun its recording within this time: the first change of a card's
/// queues starts its port anew, and a recorder waits up to 4 s for its link. `SCOPE_TEST_START_MS` shortens it.
const START_LIMIT: Duration = Duration::from_secs(10);

/// The variable that shortens [`START_LIMIT`] in tests.
const START_LIMIT_ENV: &str = "SCOPE_TEST_START_MS";

/// How long a guard may take to exit once it has let go of the lock of its port.
const REAP_LIMIT: Duration = Duration::from_secs(2);

/// What a capture is started with (all checked).
pub struct Plan {
    pub ports: Vec<Port>,
    /// MAC of each port (same order as `ports`), written as `if_MACaddr`; `None` when unknown.
    pub macs: Vec<Option<[u8; 6]>>,
    pub end_system: String,
    pub meta: Meta,
    /// The configuration table's bytes; `None` for a capture without one.
    pub table: Option<Vec<u8>>,
    /// Also keep a pcap of each port.
    pub pcap: bool,
    /// Also keep the recorder's own file of each port; with what the agent knows of the capture by now.
    pub recorded: Option<Box<Recorded>>,
    /// The lock file of each port (same order as `ports`), taken for its recorder, and the look at it.
    pub locks: Vec<(File, Watch)>,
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
    /// The pcap of each port, bare names beside `file`; none without them.
    pcaps: Vec<String>,
    ports: Vec<Live>,
    /// What its result says of the recorders' files, which are all kept then; `None`: nobody asked for
    /// them.
    recorded: Option<Box<Recorded>>,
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
    /// Sets a failed set aside: [`files::move_aside`] (a test may make it stall, see `aside_op`).
    #[cfg(test)]
    aside: files::SetOp,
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
pub(super) fn now_ns() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_nanos()).unwrap_or(i64::MAX))
}

/// Why a capture did not start.
#[derive(Debug, Default)]
pub struct NotStarted {
    /// For the user.
    pub why: String,
    /// The port that the recorder refused, by its exit status, or that is no longer on the machine.
    pub refused: Option<RefusedPort>,
    /// What is still to do for the capture, when a recorder of it may still run. Until then its
    /// cards must not be put back either.
    pub left: Option<Box<Left>>,
}

impl From<String> for NotStarted {
    fn from(why: String) -> Self {
        Self {
            why,
            ..Self::default()
        }
    }
}

impl From<&str> for NotStarted {
    fn from(why: &str) -> Self {
        why.to_owned().into()
    }
}

impl Capture {
    /// Opens the port clocks, creates the file in the agent's `captures/` (and the pcaps the plan
    /// asks for) and starts the recorder of every port (`cfg.file.recorder` under the guard
    /// `cfg.guard`, our own binary); returns when all record. On failure, and when a
    /// [`Msg::Shutdown`] comes meanwhile, the recorders are stopped and the files are removed. Other
    /// messages that arrive meanwhile, also those of other captures, go to `pending`. The file gets
    /// none of the names `given` before.
    ///
    /// # Errors
    /// Why it did not start.
    pub fn start(
        plan: Plan,
        run_id: u64,
        cfg: &Config,
        given: &HashSet<String>,
        tx: &Sender<Msg>,
        rx: &Receiver<Msg>,
        pending: &mut VecDeque<Msg>,
    ) -> Result<Capture, NotStarted> {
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
                files::remove(captures, &set, &[]);
                return Err(format!("{file}: {e}").into());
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
        let writer = writer.map_err(|e| (file.clone(), e)).and_then(|w| {
            let mut out = Output {
                file: w,
                pcaps: made.pcaps,
            };
            out.start_pcaps().map(|()| out)
        });
        let writer = match writer {
            Ok(out) => out,
            Err((name, e)) => {
                files::remove(captures, &set, &locks);
                return Err(format!("writing {name}: {e}").into());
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
            recorded: plan.recorded.clone(),
            to_writer: Some(to_writer),
            writer: Some(writer),
            abandon,
            locks,
            #[cfg(test)]
            aside: files::move_aside,
            counts,
            clocks,
            started: t0,
            errors: Vec::new(),
        };
        let result = cap
            .spawn_ports(plan, cfg, first_frame.as_ref(), tx)
            .and_then(|()| cap.wait_started(rx, pending));
        match result {
            Ok(()) => {
                cap.started = Instant::now();
                Ok(cap)
            }
            Err(failed) => Err(NotStarted {
                left: cap.abort(rx, pending),
                ..failed
            }),
        }
    }

    fn spawn_ports(
        &mut self,
        plan: Plan,
        cfg: &Config,
        first_frame: Option<&Sender<usize>>,
        tx: &Sender<Msg>,
    ) -> Result<(), NotStarted> {
        // Spawned from the main thread on purpose: Linux sends the guard's parent death signal when
        // the spawning thread ends, and the main thread lives as long as the agent. And until a
        // child runs its program it holds a copy of every locked file. `fetch` and `delete` take
        // their locks on this thread too, after a start has seen its children run or end, so such
        // a copy never makes a file "in use".
        for (i, (p, (port_lock, watch))) in plan.ports.iter().zip(plan.locks).enumerate() {
            let recording = store::hidden_name(&self.file, p.network);
            let run = recorder::Run {
                guard: &cfg.guard,
                program: &cfg.file.recorder,
                config: &cfg.file.recorder_config,
                port: &p.name,
                output: &self.dir.join(&recording),
            };
            // the command goes with this statement, and our copy of the lock with it
            let spawned = run.command(port_lock).spawn();
            let mut guard = spawned.map_err(|e| {
                format!("port {}: cannot run the guard of its recorder: {e}", p.name)
            })?;
            // Always there: `Run::command` pipes it.
            let err = guard.stderr.take();
            let log = Arc::new(Mutex::new(ErrLog::default()));
            let errs = {
                let log = Arc::clone(&log);
                let name = p.name.clone();
                thread::spawn(move || {
                    if let Some(err) = err {
                        read_stderr(err, &name, &log);
                    }
                })
            };
            let lock = Arc::new(watch);
            let reader = Reader {
                run_id: self.run_id,
                port: i,
                path: self.dir.join(&recording),
                lock: Arc::clone(&lock),
                first_frame: first_frame.cloned(),
                frames: self.to_writer.clone().expect("writer open while starting"),
                main: tx.clone(),
            };
            self.ports.push(Live {
                name: p.name.clone(),
                guard,
                log,
                reader: Some(thread::spawn(move || reader.run(errs))),
                lock,
                network: p.network,
                recording,
                started: false,
                asked: false,
                interrupted: false,
                end: None,
                status: None,
                failed: None,
            });
        }
        Ok(())
    }

    /// Waits until every port records, or one has failed before it did, or [`START_LIMIT`] passes.
    /// A port that ends after it began does not fail the start: it is an error of the capture. A
    /// [`Msg::Shutdown`] ends the start and stays for the main loop, as does all that comes of
    /// other captures.
    fn wait_started(
        &mut self,
        rx: &Receiver<Msg>,
        pending: &mut VecDeque<Msg>,
    ) -> Result<(), NotStarted> {
        let limit = crate::remote::test_ms(START_LIMIT_ENV, START_LIMIT);
        let deadline = Instant::now() + limit;
        loop {
            for p in self.ports.iter().filter(|p| !p.started) {
                if let Some(Failure { when, why }) = &p.failed {
                    return Err(NotStarted {
                        why: format!("port {}: {why}", p.name),
                        refused: (*when == When::Refused).then(|| RefusedPort {
                            port: p.name.clone(),
                            gone: false,
                        }),
                        left: None,
                    });
                }
            }
            let Some(waiting) = self.ports.iter().find(|p| !p.started) else {
                return Ok(());
            };
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                let said = lock(&waiting.log).tail().join(" | ");
                return Err(format!(
                    "port {}: the recorder did not begin to record within {} s{}{said}",
                    waiting.name,
                    limit.as_secs_f64(),
                    if said.is_empty() { "" } else { ": " },
                )
                .into());
            }
            match rx.recv_timeout(left.min(POLL)) {
                Ok(Msg::WriteFailed { run_id, msg }) if run_id == self.run_id => {
                    return Err(msg.into());
                }
                Ok(Msg::Shutdown) => {
                    pending.push_back(Msg::Shutdown);
                    return Err("the agent is ending, the start was given up".into());
                }
                Ok(msg) => pending.extend(self.news(msg)),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => {
                    return Err("internal: message channel closed".into());
                }
            }
        }
    }

    /// Applies `msg` when it is news of this capture; gives every other message back.
    pub fn news(&mut self, msg: Msg) -> Option<Msg> {
        match msg {
            Msg::Started {
                run_id,
                port,
                at_ns,
            } if run_id == self.run_id => {
                let p = &mut self.ports[port];
                p.started = true;
                elog!("agent: port {}: records", p.name);
                if let Some(r) = &mut self.recorded {
                    r.steps.started.insert(p.name.clone(), utc_time(at_ns));
                }
            }
            Msg::ReadFailed { run_id, port, why } if run_id == self.run_id => {
                self.unread(port, &why);
            }
            Msg::PortEnded {
                run_id,
                port,
                at_ns,
                end,
            } if run_id == self.run_id => {
                if let Some(r) = &mut self.recorded {
                    let name = self.ports[port].name.clone();
                    r.steps.ended.insert(name, utc_time(at_ns));
                }
                self.port_ended(port, end);
            }
            Msg::WriteFailed { run_id, msg } if run_id == self.run_id => self.failed(msg),
            other => return Some(other),
        }
        None
    }

    /// Its recorders count as asked to end, whoever asked them.
    pub fn asked_to_end(&mut self) {
        for p in &mut self.ports {
            p.asked = true;
        }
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

    /// The recorders' files, each with the name that the end of its recorder gives it: a recorder that
    /// may still run has not ended well. Kept are `all`, or those that hold frames the capture file
    /// misses.
    fn recordings(&self, all: bool) -> Vec<Recording> {
        let ports = self.ports.iter();
        ports
            .map(|p| Recording {
                port: p.name.clone(),
                hidden: p.recording.clone(),
                to: store::final_name(&self.file, p.network, p.ended_with_0()),
                keep: all || p.lost_frames(),
            })
            .collect()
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

    /// The recorder of `port` is gone and its file is read. One that ended before it was asked to is
    /// an error of the capture, once it had begun to record; the other ports go on.
    fn port_ended(&mut self, port: usize, end: FileEnd) {
        let p = &mut self.ports[port];
        p.end = Some(end);
        // The guard let go of the lock, so it is at its very end.
        let t0 = Instant::now();
        while !p.exited() && t0.elapsed() < REAP_LIMIT {
            thread::sleep(Duration::from_millis(1));
        }
        p.judge();
        elog!("agent: port {}: the end of its recording", p.name);
        let told = p.failed.as_ref().filter(|f| f.when == When::Early);
        if let Some(Failure { why, .. }) = told.filter(|_| p.started) {
            let msg = format!("port {}: {why}", p.name);
            self.failed(msg);
        }
    }

    /// The file of `port` cannot be read any more, because of `why`; its recorder goes on.
    fn unread(&mut self, port: usize, why: &str) {
        let p = &mut self.ports[port];
        let why =
            format!("the recorder's file cannot be read any more, later frames are lost: {why}");
        let msg = format!("port {}: {why}", p.name);
        p.failed = Some(Failure {
            when: When::Unread,
            why,
        });
        self.failed(msg);
    }

    /// Something went wrong while the capture runs: kept in `errors`, and said on stderr, as the
    /// capture may end before a client asks for its status.
    fn failed(&mut self, msg: String) {
        elog!("agent: {msg}");
        self.errors.push(msg);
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

#[cfg(test)]
mod tests;
