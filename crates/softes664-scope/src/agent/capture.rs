// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! One running capture: a guarded recorder per port, whose file is the capture, and a reader thread per
//! port that follows that file and counts.

use std::collections::{BTreeMap, HashSet, VecDeque};
use std::fs::{self, File};
use std::path::PathBuf;
use std::sync::atomic::AtomicU64;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use scope_file::capture::Note;

use super::phc::PortClocks;
use super::port_lock::Watch;
use super::ports::Port;
use super::recorder;
use super::{Config, Msg, store};
use crate::remote::proto::{self, RefusedPort, Running, recording_name, utc_time};

mod ends;
mod files;
mod port;
mod recording;

use self::ends::POLL;
pub(super) use self::files::Left;
use self::files::Recording;
use self::port::{ErrLog, Failure, Live, When, lock, read_stderr};
pub(crate) use self::recording::FileEnd;
use self::recording::Reader;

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
    /// What the agent notes of the capture, without its ports and what comes later.
    pub note: Box<Note>,
    /// The maximum size of the capture, MB.
    pub max_mb: u32,
    /// The lock file of each port (same order as `ports`), taken for its recorder, and the look at it.
    pub locks: Vec<(File, Watch)>,
}

/// The running capture.
pub struct Capture {
    pub run_id: u64,
    /// The names of its files begin with it.
    pub name: String,
    /// The End System of its ports.
    pub end_system: String,
    /// The folder of its files.
    dir: PathBuf,
    ports: Vec<Live>,
    /// As in [`Plan::note`].
    note: Box<Note>,
    /// As in [`Plan::max_mb`].
    max_mb: u32,
    /// The port clocks, whose first reading is made once every port has had a frame; read again by
    /// [`Capture::stop`]. `None` when there are no offsets to record.
    clocks: Option<PortClocks>,
    /// When every port had started.
    started: Instant,
    /// What went wrong at its ports so far, in order (`status`).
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
    /// The cards that were not put back.
    pub cards: Option<String>,
    /// What is still to do for the capture before its cards are put back.
    pub left: Box<Left>,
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
    /// Opens the port clocks and starts the recorder of every port (`cfg.file.recorder` under the guard
    /// `cfg.guard`, our own binary) on its hidden file in the agent's `captures/`; returns when all
    /// record. On failure, and when a [`Msg::Shutdown`] comes meanwhile, the recorders are stopped; their
    /// files are for the caller to remove ([`Left::settle`]). Other messages that arrive meanwhile, also those of other captures, go
    /// to `pending`. The capture gets none of the names `given` before.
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
        let dir = cfg.captures();
        fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        let stamp = proto::utc_stamp(now_ns().div_euclid(1_000_000_000));
        let mut cap = Capture {
            run_id,
            name: store::free_name(&dir, &format!("{stamp}-{}", plan.note.end_system), given)?,
            end_system: plan.note.end_system.clone(),
            dir,
            ports: Vec::new(),
            note: plan.note,
            max_mb: plan.max_mb,
            clocks,
            started: Instant::now(),
            errors: Vec::new(),
        };
        let ports = plan.ports.iter().zip(plan.locks);
        let result = cap
            .spawn_ports(ports, cfg, first_frame.as_ref(), tx)
            .and_then(|()| cap.wait_started(rx, pending));
        match result {
            Ok(()) => {
                cap.started = Instant::now();
                Ok(cap)
            }
            Err(failed) => Err(NotStarted {
                left: Box::new(cap.abort(rx, pending)),
                ..failed
            }),
        }
    }

    /// Starts the recorder of each of `ports`, with the lock file taken for it and the look at it.
    fn spawn_ports<'a>(
        &mut self,
        ports: impl Iterator<Item = (&'a Port, (File, Watch))>,
        cfg: &Config,
        first_frame: Option<&Sender<usize>>,
        tx: &Sender<Msg>,
    ) -> Result<(), NotStarted> {
        // Spawned from the main thread on purpose: Linux sends the guard's parent death signal when
        // the spawning thread ends, and the main thread lives as long as the agent. And until a
        // child runs its program it holds a copy of every locked file. `fetch` and `delete` take
        // their locks on this thread too, after a start has seen its children run or end, so such
        // a copy never makes a file "in use".
        for (i, (p, (port_lock, watch))) in ports.enumerate() {
            let recording = store::hidden_name(&self.name, p.network);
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
            let frames = Arc::new(AtomicU64::new(0));
            let reader = Reader {
                run_id: self.run_id,
                port: i,
                path: self.dir.join(&recording),
                lock: Arc::clone(&lock),
                first_frame: first_frame.cloned(),
                frames: Arc::clone(&frames),
                main: tx.clone(),
            };
            // its last act is to tell the end of the port
            thread::spawn(move || reader.run(errs));
            self.ports.push(Live {
                name: p.name.clone(),
                guard,
                log,
                lock,
                network: p.network,
                recording,
                frames,
                uncounted: false,
                started: None,
                ended_at: None,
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
            for p in self.ports.iter().filter(|p| p.started.is_none()) {
                if let Some(Failure { when, why }) = &p.failed {
                    return Err(NotStarted {
                        why: format!("port {}: {why}", p.name),
                        refused: (*when == When::Refused).then(|| RefusedPort {
                            port: p.name.clone(),
                            gone: false,
                        }),
                        ..NotStarted::default()
                    });
                }
            }
            let Some(waiting) = self.ports.iter().find(|p| p.started.is_none()) else {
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
                p.started = Some(utc_time(at_ns));
                elog!("agent: port {}: records", p.name);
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
                self.ports[port].ended_at = Some(utc_time(at_ns));
                self.port_ended(port, end);
            }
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

    /// The recorders' files, each with the name that the end of its recorder gives it: a recorder that
    /// may still run has not ended well.
    fn recordings(&self) -> Vec<Recording> {
        let ports = self.ports.iter();
        ports
            .map(|p| Recording {
                port: p.name.clone(),
                hidden: p.recording.clone(),
                to: recording_name(&self.name, p.network, p.ended_with_0()),
            })
            .collect()
    }

    /// The capture as `status` shows it.
    #[must_use]
    pub fn running(&self) -> Running {
        Running {
            capture: self.name.clone(),
            end_system: self.end_system.clone(),
            ports: self.ports.iter().map(|p| p.name.clone()).collect(),
            elapsed_ms: u64::try_from(self.started.elapsed().as_millis()).unwrap_or(u64::MAX),
            frames: self.frames_now(),
            size: self.size_now(),
            max_mb: self.max_mb,
            errors: self.errors.clone(),
        }
    }

    /// Bytes of the recorders' files so far.
    fn size_now(&self) -> u64 {
        let files = self.ports.iter().map(|p| self.dir.join(&p.recording));
        files
            .filter_map(|f| Some(fs::metadata(f).ok()?.len()))
            .sum()
    }

    /// Its recordings together have reached its maximum size.
    pub fn is_full(&self) -> bool {
        self.size_now() >= u64::from(self.max_mb) * 1_000_000
    }

    /// Notes that it is stopped because it [is full](Capture::is_full); gives its maximum size, MB.
    pub fn note_full(&mut self) -> u32 {
        self.note.reached_max_mb = Some(self.max_mb);
        self.max_mb
    }

    fn frames_now(&self) -> BTreeMap<String, Option<u64>> {
        let ports = self.ports.iter();
        ports.map(|p| (p.name.clone(), p.counted())).collect()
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
        if let Some(Failure { why, .. }) = told.filter(|_| p.started.is_some()) {
            let msg = format!("port {}: {why}", p.name);
            self.failed(msg);
        }
    }

    /// The file of `port` cannot be read any more, because of `why`; its recorder goes on. Before it was
    /// seen to record nobody could say that it does: the port has failed then.
    fn unread(&mut self, port: usize, why: &str) {
        let p = &mut self.ports[port];
        p.uncounted = true;
        let why = format!(
            "the recorder's file cannot be read any more, its frames are not counted: {why}"
        );
        if p.started.is_none() {
            let when = When::Early;
            p.failed = Some(Failure { when, why });
        } else {
            let msg = format!("port {}: {why}", p.name);
            self.failed(msg);
        }
    }

    /// Something went wrong while the capture runs: kept in `errors`, and said on stderr, as the
    /// capture may end before a client asks for its status.
    fn failed(&mut self, msg: String) {
        elog!("agent: {msg}");
        self.errors.push(msg);
    }
}

#[cfg(test)]
mod tests;
