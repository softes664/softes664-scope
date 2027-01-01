// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! `softes664-scope agent --config` as a child in a temp folder, which holds its socket, data
//! folder and sysfs, with the stand-in recorder (`tools/test-agent.sh --test agent` builds it first).

use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread;
use std::time::{Duration, Instant};

use scope_core::model::Run;
use scope_file::capture::Note;
use scope_file::pcapng;
use sha2::{Digest, Sha256};
use tempfile::TempDir;

mod cards;
mod clocks;
mod edge_cases;
mod errors;
mod killed_run;
mod lifecycle;
mod link;
mod locks;
mod max_size;
mod networks;
mod note;
mod recorder;
mod recordings;
mod reserve;
mod resume;
mod server;
mod several;
mod speed;
mod stand_in;
mod success;
mod two_ports;

// The binary crate has no library: the protocol module is compiled into this test from its source
// (its own unit tests then run here too).
#[path = "../../src/remote/proto.rs"]
#[allow(dead_code)]
mod proto;

// Shared with the unit tests in the same way.
#[path = "../../src/agent/test_group.rs"]
mod test_group;

#[path = "../../src/test_data.rs"]
#[expect(
    dead_code,
    reason = "these tests need the cards and the recorder's keys alone"
)]
mod test_data;

use proto::{Event, Finished, Running};
use test_data::{AUTO, fixed, recordable_card, recorder_keys};
use test_group::{ENDING, Group, start_with};

/// Longest wait for one answer. A connection that the agent waits for holds it up for longer: its
/// write timeout is 60 s.
const WAIT: Duration = Duration::from_secs(15);

/// Longest life of one agent: then the watchdog kills its process group and the test fails.
const WATCHDOG: Duration = Duration::from_secs(30);

/// How long a recorder gets to end once it was asked to, less than an agent gives it without tests.
const KILL: Duration = Duration::from_secs(5);

fn data(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/data")
        .join(name)
}

/// The program that the example `name` of this crate builds.
fn example(name: &str) -> PathBuf {
    let path = Path::new(env!("CARGO_BIN_EXE_softes664-scope"))
        .parent()
        .unwrap()
        .join("examples")
        .join(name);
    assert!(
        path.exists(),
        "{} not built: run tools/test-agent.sh",
        path.display()
    );
    path
}

/// The ports of the agent's configuration.
const AGENT_PORTS: &str = r#"
[[port]]
name = "cap0"
end_system = "es-1"
network = "A"

[[port]]
name = "pa"
end_system = "es-2"
network = "A"

[[port]]
name = "pb"
end_system = "es-2"
network = "B"

[[port]]
name = "down"
end_system = "spare-1"
network = "A"

[[port]]
name = "gone"
end_system = "spare-2"
network = "A"

[[port]]
name = "killp"
end_system = "spare-3"
network = "A"
"#;

/// A temp data folder and sysfs. Every card runs at the fixed 100 Mb/s of
/// [`start_line`], so a capture does not touch it.
struct Env {
    dir: TempDir,
    fake_modes: String,
    /// `SCOPE_FAKE_PHC`, the readings of the port clocks; empty = not set.
    fake_phc: String,
}

impl Env {
    fn new(fake_modes: &str) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("home");
        fs::create_dir_all(&home).unwrap();
        for (port, state) in [
            ("cap0", "up"),
            ("pa", "up"),
            ("pb", "up"),
            ("down", "down"),
            ("killp", "up"),
        ] {
            let p = dir.path().join("sys/class/net").join(port);
            fs::create_dir_all(&p).unwrap();
            fs::write(p.join("operstate"), format!("{state}\n")).unwrap();
            fs::write(p.join("card"), fixed(100)).unwrap();
            recordable_card(&p);
        }
        Self {
            dir,
            fake_modes: fake_modes.to_string(),
            fake_phc: String::new(),
        }
    }

    /// With the port clock readings `fake_phc`.
    fn with_clocks(fake_modes: &str, fake_phc: &str) -> Self {
        Self {
            fake_phc: fake_phc.to_string(),
            ..Self::new(fake_modes)
        }
    }

    /// The folder of the traffic sender, which is not there at first.
    fn sender_run(&self) -> PathBuf {
        self.dir.path().join("sender")
    }

    fn home(&self) -> PathBuf {
        self.dir.path().join("home")
    }

    /// Gives `file` of the port's folder in the fake sysfs the value `value`, in one step: a
    /// reader gets the former value or this one.
    fn set_sys(&self, port: &str, file: &str, value: &str) {
        let new = self.dir.path().join("new-value");
        fs::write(&new, format!("{value}\n")).unwrap();
        let path = self.dir.path().join("sys/class/net").join(port).join(file);
        fs::rename(new, path).unwrap();
    }

    /// `file` of the port's folder in the fake sysfs.
    fn sys(&self, port: &str, file: &str) -> String {
        let path = self.dir.path().join("sys/class/net").join(port).join(file);
        fs::read_to_string(path).unwrap()
    }

    /// The setting of the port's card.
    fn card(&self, port: &str) -> String {
        self.sys(port, "card").trim().to_owned()
    }

    /// The interface flags of the port, as sysfs shows them.
    fn flags(&self, port: &str) -> String {
        self.sys(port, "flags").trim().to_owned()
    }

    /// What the agent asked of the port's card, in order.
    fn card_log(&self, port: &str) -> Vec<String> {
        self.sys(port, "card.log")
            .lines()
            .map(str::to_owned)
            .collect()
    }

    /// The recording `name`.
    fn recording(&self, name: &str) -> pcapng::Capture {
        pcapng::read(&fs::read(self.captures().join(name)).unwrap()).unwrap()
    }

    /// The frames in the recording of the network `net` of the capture `capture`, whole or failed.
    #[track_caller]
    fn frames(&self, capture: &str, net: &str) -> Frames {
        let names = ["", ".failed"].map(|end| name_of(capture, net, end));
        let name = names
            .iter()
            .find(|name| self.captures().join(name).exists());
        channel(&self.recording(name.expect("a recording")).channels[0])
    }

    /// The agent's note of the capture `capture`.
    fn note(&self, capture: &str) -> Note {
        let name = proto::note_name(capture);
        Note::from_json(&fs::read(self.captures().join(name)).unwrap()).unwrap()
    }

    /// The run of the capture `capture`, read from its whole recording of the network `net`, what lies
    /// beside it and the table `table`.
    fn run(&self, capture: &str, net: &str, table: &[u8]) -> Run {
        let beside = self.captures().join(format!("{capture}.table.bin"));
        fs::write(beside, table).unwrap();
        scope_file::open(&self.captures().join(name_of(capture, net, ""))).unwrap()
    }

    fn captures(&self) -> PathBuf {
        self.home().join("captures")
    }

    /// The socket of [`Env::serve`].
    fn socket(&self) -> PathBuf {
        self.dir.path().join("agent.sock")
    }

    /// The recorder of this environment's agent: a link of its own to the stand-in, unless the test
    /// has put another program there.
    fn recorder_path(&self) -> PathBuf {
        self.dir.path().join("fake_recorder")
    }

    /// [`Env::recorder_path`] once a program is there. The guards and recorders have this path in
    /// their command lines.
    fn recorder(&self) -> PathBuf {
        let link = self.recorder_path();
        if !link.exists() {
            std::os::unix::fs::symlink(example("fake_recorder"), &link).unwrap();
        }
        link
    }

    /// The guards and recorders of this environment that run, by their process ids and command
    /// lines.
    fn recorders(&self) -> Vec<(libc::pid_t, String)> {
        let program = self.recorder().display().to_string();
        let ps = Command::new("ps")
            .args(["-axww", "-o", "pid=,command="])
            .output()
            .expect("ps");
        String::from_utf8_lossy(&ps.stdout)
            .lines()
            .filter(|l| l.contains(&program))
            .map(|l| l.trim().split_once(' ').unwrap())
            .map(|(pid, line)| (pid.parse().unwrap(), line.trim().to_owned()))
            .collect()
    }

    /// The process of `port` that runs: its guard, or its recorder.
    #[track_caller]
    fn process(&self, port: &str, guard: bool) -> libc::pid_t {
        let of = |line: &str| {
            line.contains(&format!("--interface {port} ")) && line.contains("agent-guard") == guard
        };
        let all = self.recorders();
        let found: Vec<_> = all.iter().filter(|(_, line)| of(line)).collect();
        assert_eq!(found.len(), 1, "{port}: {all:?}");
        found[0].0
    }

    /// Waits until every guard and recorder of this environment has ended.
    #[track_caller]
    fn recorders_end(&self) {
        until("the end of the recorders", || {
            self.recorders().is_empty().then_some(())
        });
    }

    /// The process that holds the lock of `port` after its recorder, of the mode `stuck`.
    #[track_caller]
    fn holder(&self, port: &str) -> libc::pid_t {
        let all = self.recorders();
        let held = format!(" held {port}");
        let found = all.iter().find(|(_, line)| line.ends_with(&held));
        found.unwrap_or_else(|| panic!("{port}: {all:?}")).0
    }

    /// `agent --config` on `socket`, with this environment's data folder and ports.
    fn server_command(&self, socket: &Path) -> Command {
        let dir = self.dir.path();
        let config = dir.join("agent.toml");
        let text = format!(
            "socket = '{}'\ndata_dir = '{}'\nsysfs = '{}'\nsender_run = '{}'\n{}{AGENT_PORTS}",
            socket.display(),
            self.home().display(),
            dir.join("sys").display(),
            self.sender_run().display(),
            recorder_keys(dir, &self.recorder()),
        );
        fs::write(&config, text).unwrap();
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_softes664-scope"));
        cmd.args(["agent", "--config"])
            .arg(&config)
            .env("SCOPE_FAKE", &self.fake_modes)
            .env("SCOPE_FAKE_PHC", &self.fake_phc)
            .env("SCOPE_TEST_KILL_MS", KILL.as_millis().to_string())
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped());
        start_with(&mut cmd, &ENDING, libc::SIG_DFL);
        cmd
    }

    /// A server on [`Env::socket`], once it serves.
    fn serve(&self) -> Server {
        self.serve_within(&[])
    }

    /// [`Env::serve`] with the times `ms`, a variable and its ms each.
    fn serve_within(&self, ms: &[(&str, u32)]) -> Server {
        let mut server = self.spawn_within(ms);
        server.serves().unwrap();
        server
    }

    /// The same, not waited for.
    fn spawn_within(&self, ms: &[(&str, u32)]) -> Server {
        let socket = self.socket();
        let mut cmd = self.server_command(&socket);
        cmd.envs(ms.iter().map(|(name, ms)| (name, ms.to_string())));
        Server::spawn(cmd, &socket)
    }

    /// [`Env::serve`], but the server ends a reservation after `ms` ms of silence.
    fn serve_with_silence(&self, ms: u32) -> Server {
        self.serve_within(&[("SCOPE_TEST_SILENCE_MS", ms)])
    }

    /// A server on [`Env::socket`] and a client of it.
    fn client(&self) -> (Server, Client) {
        let server = self.serve();
        let client = server.connect();
        (server, client)
    }

    /// The files in `captures/` (sorted).
    fn files(&self) -> Vec<String> {
        let Ok(rd) = fs::read_dir(self.captures()) else {
            return Vec::new();
        };
        let mut v: Vec<String> = rd
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        v.sort();
        v
    }
}

/// An `agent --config` child in a process group with its guards and their fakes. Dropped, it is
/// killed with its group.
struct Server {
    child: Child,
    /// Shared with the watchdog.
    group: Arc<Group>,
    /// Its stderr, line by line.
    log: Receiver<String>,
    /// What came of it after the line that it serves.
    said: Vec<String>,
    socket: PathBuf,
    /// Dropped, it cancels the watchdog.
    _cancel: Sender<()>,
}

impl Server {
    fn spawn(mut cmd: Command, socket: &Path) -> Self {
        let group = Group::new();
        let mut child = group.spawn(&mut cmd).expect("spawn the server");
        let err = child.stderr.take().expect("stderr piped");
        let (tx, log) = mpsc::channel();
        thread::spawn(move || {
            for line in BufReader::new(err).lines().map_while(Result::ok) {
                let _ = tx.send(line);
            }
        });
        Self::watched(child, group, log, socket)
    }

    /// The server `child` of `group`, killed with it after [`WATCHDOG`].
    fn watched(child: Child, group: Group, log: Receiver<String>, socket: &Path) -> Self {
        let (cancel, cancelled) = mpsc::channel::<()>();
        let group = Arc::new(group);
        let watched = Arc::clone(&group);
        thread::spawn(move || {
            if cancelled.recv_timeout(WATCHDOG) == Err(RecvTimeoutError::Timeout) {
                eprintln!("watchdog: agent killed after {WATCHDOG:?}");
                watched.signal(libc::SIGKILL);
            }
        });
        Self {
            child,
            group,
            log,
            said: Vec::new(),
            socket: socket.to_path_buf(),
            _cancel: cancel,
        }
    }

    /// Waits until the server serves; when it ends instead, gives its stderr (it must have
    /// refused the start with exit code 1).
    fn serves(&mut self) -> Result<(), String> {
        let deadline = Instant::now() + WAIT;
        let mut said = String::new();
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            match self.log.recv_timeout(left) {
                Ok(line) if line.starts_with("agent: serving on ") => return Ok(()),
                Ok(line) => said = said + &line + "\n",
                Err(RecvTimeoutError::Timeout) => panic!("not serving within {WAIT:?}: {said}"),
                Err(RecvTimeoutError::Disconnected) => {
                    assert_eq!(self.wait_exit(WAIT).code(), Some(1), "{said}");
                    return Err(said);
                }
            }
        }
    }

    /// Waits until the server has ended because its configuration is refused, with exit code 2;
    /// gives its stderr.
    fn refuses(&mut self) -> Vec<String> {
        let deadline = Instant::now() + WAIT;
        let mut said = Vec::new();
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            match self.log.recv_timeout(left) {
                Ok(line) => said.push(line),
                Err(RecvTimeoutError::Timeout) => panic!("not ended within {WAIT:?}: {said:?}"),
                Err(RecvTimeoutError::Disconnected) => break,
            }
        }
        assert_eq!(self.wait_exit(WAIT).code(), Some(2), "{said:?}");
        said
    }

    fn connect(&self) -> Client {
        Client::new(UnixStream::connect(&self.socket).expect("connect to the server"))
    }

    /// SIGTERM to the agent alone, then waits for its exit.
    fn terminate(&mut self) -> ExitStatus {
        self.signal(libc::SIGTERM);
        self.wait_exit(WAIT)
    }

    /// `sig` to the agent alone.
    #[expect(
        unsafe_code,
        reason = "libc FFI (kill), each block with its SAFETY comment"
    )]
    fn signal(&self, sig: libc::c_int) {
        let pid = libc::pid_t::try_from(self.child.id()).unwrap();
        // SAFETY: kill(2) on our own unreaped child.
        assert_eq!(unsafe { libc::kill(pid, sig) }, 0);
    }

    /// Waits for the agent to exit (panics after `limit`) and kills what is left of its group.
    fn wait_exit(&mut self, limit: Duration) -> ExitStatus {
        let t0 = Instant::now();
        let status = loop {
            if let Some(status) = self.child.try_wait().unwrap() {
                break status;
            }
            assert!(t0.elapsed() < limit, "agent still running after {limit:?}");
            thread::sleep(Duration::from_millis(20));
        };
        self.group.signal(libc::SIGKILL);
        status
    }

    /// Its stderr so far, from after the line that it serves.
    fn log_now(&mut self) -> &[String] {
        self.said.extend(self.log.try_iter());
        &self.said
    }

    /// Waits for a line with `what` before it serves.
    fn says(&mut self, what: &str) {
        let deadline = Instant::now() + WAIT;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            let line = self.log.recv_timeout(left);
            if line.expect("the line in time").contains(what) {
                return;
            }
        }
    }

    /// Waits until it is at the stop of the capture `capture`.
    fn is_stopping(&mut self, capture: &str) {
        let line = format!("agent: finishing {capture}");
        until("the stop", || self.log_now().contains(&line).then_some(()));
    }

    /// Waits until it has logged a line on the reservation `id` with `what`.
    fn logged(&mut self, id: &str, what: &str) {
        until(what, || {
            let log = self.log_now();
            log.iter()
                .any(|l| l.contains(id) && l.contains(what))
                .then_some(())
        });
    }

    /// Ends the server and gives its stderr from after the line that it serves.
    fn end_log(&mut self) -> Vec<String> {
        self.terminate();
        self.last_log()
    }

    /// The same of a server that has ended.
    fn last_log(&mut self) -> Vec<String> {
        let deadline = Instant::now() + WAIT;
        let mut lines = std::mem::take(&mut self.said);
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            match self.log.recv_timeout(left) {
                Ok(line) => lines.push(line),
                Err(RecvTimeoutError::Disconnected) => return lines,
                Err(RecvTimeoutError::Timeout) => panic!("stderr still open: {lines:?}"),
            }
        }
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.group.signal(libc::SIGKILL);
        let _ = self.child.wait();
    }
}

/// Sends `sig` to the process `pid`, which this test has started.
#[expect(
    unsafe_code,
    reason = "libc FFI (kill), each block with its SAFETY comment"
)]
#[track_caller]
fn signal(pid: libc::pid_t, sig: libc::c_int) {
    // SAFETY: plain kill(2) on a process that this test has started.
    assert_eq!(unsafe { libc::kill(pid, sig) }, 0);
}

/// SIGKILL to the process `pid`, which this test has started.
fn kill(pid: libc::pid_t) {
    signal(pid, libc::SIGKILL);
}

/// One connection to a [`Server`]; a read that gets nothing within its limit fails the test.
struct Client {
    r: BufReader<UnixStream>,
}

impl Client {
    fn new(stream: UnixStream) -> Self {
        // macOS refuses the option once the peer has closed; a read then does not wait anyway.
        let _ = stream.set_read_timeout(Some(WAIT));
        Self {
            r: BufReader::new(stream),
        }
    }

    fn send(&mut self, line: &str) {
        let mut w = self.r.get_ref();
        w.write_all(format!("{line}\n").as_bytes()).unwrap();
    }

    fn ev(&mut self) -> Event {
        proto::read_event(&mut self.r)
            .expect("an event in time")
            .expect("an open connection")
    }

    fn cmd(&mut self, line: &str) -> Event {
        self.send(line);
        self.ev()
    }

    /// The running captures and the last capture of each End System that ended.
    fn status(&mut self) -> (Vec<Running>, Vec<Finished>) {
        match self.cmd(STATUS) {
            Event::Status { captures, last, .. } => (captures, last),
            ev => panic!("expected status, got {ev:?}"),
        }
    }

    /// The running capture, which must be the only one.
    fn running(&mut self) -> Running {
        match <[Running; 1]>::try_from(self.status().0) {
            Ok([run]) => run,
            Err(captures) => panic!("not one capture runs: {captures:?}"),
        }
    }

    /// Waits until every port of `want` has its frame count.
    fn frames_reach(&mut self, want: &[(&str, u64)]) {
        until("the frames", || {
            let frames = self.running().frames;
            want.iter()
                .all(|(p, n)| frames.get(*p) == Some(&Some(*n)))
                .then_some(())
        });
    }

    /// The first error of the running capture, once there is one.
    fn error(&mut self) -> String {
        until("an error of the capture", || {
            self.running().errors.into_iter().next()
        })
    }

    /// Stops the capture `capture`.
    fn stop(&mut self, capture: &str) -> Finished {
        match self.cmd(&stop_line(capture)) {
            Event::Stopped(st) => *st,
            other => panic!("expected stopped, got {other:?}"),
        }
    }

    /// Fetches `capture`; its bytes match the sum that follows them.
    fn fetch(&mut self, file: &str) -> Vec<u8> {
        let size = match self.cmd(&fetch_line(file)) {
            Event::Data { size } => size,
            other => panic!("expected data, got {other:?}"),
        };
        let bytes = self.payload(size).unwrap();
        let sha256 = sha256_hex(&bytes);
        assert_eq!(self.ev(), Event::Done { sha256 });
        bytes
    }

    /// The payload after a `data` event.
    fn payload(&mut self, size: u64) -> std::io::Result<Vec<u8>> {
        let mut bytes = Vec::new();
        proto::read_payload(&mut self.r, size, &mut bytes)?;
        Ok(bytes)
    }
}

/// The places of `events` in the server's log `log`, one each, which must be in this order.
#[track_caller]
fn assert_in_order(log: &[String], events: &[&str]) {
    let places: Vec<usize> = events
        .iter()
        .map(|event| {
            let found: Vec<usize> = (0..log.len()).filter(|&i| log[i].contains(event)).collect();
            assert_eq!(found.len(), 1, "{event:?} in {log:#?}");
            found[0]
        })
        .collect();
    assert!(places.is_sorted(), "{events:?}: {places:?} in {log:#?}");
}

/// Asks `f` again and again until it gives a value (fails after [`WAIT`]).
fn until<T>(what: &str, mut f: impl FnMut() -> Option<T>) -> T {
    let deadline = Instant::now() + WAIT;
    loop {
        if let Some(v) = f() {
            return v;
        }
        assert!(Instant::now() < deadline, "{what}: not within {WAIT:?}");
        thread::sleep(Duration::from_millis(10));
    }
}

/// The `tx_100` table.
fn table() -> Vec<u8> {
    fs::read(data("tx_100.table.bin")).unwrap()
}

/// A `start` of `ports` at 100 Mb/s.
fn start_line(ports: &[&str]) -> String {
    start_at(ports, 100)
}

/// A `start` of `ports` at `mbps`.
fn start_at(ports: &[&str], mbps: u32) -> String {
    let ports: Vec<String> = ports.iter().map(|p| format!("\"{p}\"")).collect();
    format!(
        r#"{{"cmd":"start","ports":[{}],"speed_mbps":{mbps}}}"#,
        ports.join(",")
    )
}

/// The name of a capture that no test has.
const OTHER: &str = "x";

const STATUS: &str = r#"{"cmd":"status"}"#;

fn stop_line(capture: &str) -> String {
    format!(r#"{{"cmd":"stop","capture":"{capture}"}}"#)
}

fn fetch_line(file: &str) -> String {
    format!(r#"{{"cmd":"fetch","file":"{file}"}}"#)
}

fn delete_line(file: &str) -> String {
    format!(r#"{{"cmd":"delete","file":"{file}"}}"#)
}

/// The name of the capture that has started.
fn started(ev: Event) -> String {
    match ev {
        Event::Started { capture } => capture,
        other => panic!("expected started, got {other:?}"),
    }
}

/// The name of the recording of the network `net` of the capture `capture`, ending in `end`.
fn name_of(capture: &str, net: &str, end: &str) -> String {
    format!("{capture}-{net}.pcapng{end}")
}

/// The files of the capture `capture` whose recorders, on the networks `nets`, have all ended well, sorted.
fn files_of(capture: &str, nets: &[&str]) -> Vec<String> {
    let recordings = nets.iter().map(|net| name_of(capture, net, ""));
    recordings.chain([proto::note_name(capture)]).collect()
}

/// The `msg` of an `error` answering `cmd`.
fn error_msg(ev: Event, cmd: &str) -> String {
    match ev {
        Event::Error { cmd: c, msg, .. } => {
            assert_eq!(c, cmd, "{msg}");
            msg
        }
        other => panic!("expected an error for {cmd}, got {other:?}"),
    }
}

/// The port that an `error` answering a `start` names, and whether that is gone.
fn refused_port(ev: Event) -> Option<(String, bool)> {
    match ev {
        Event::Error { cmd, refused, .. } if cmd == "start" => refused.map(|r| (r.port, r.gone)),
        other => panic!("expected an error for start, got {other:?}"),
    }
}

/// The `who` and the `why` of [`reserve`].
const WHO: &str = "tester";
const WHY: &str = "board test";

/// The refusal of `end_system`, which [`reserve`] holds.
fn held_by_tester(end_system: &str) -> String {
    format!("{end_system} is reserved by {WHO}: {WHY}")
}

/// The recording `name` ends with the block of its totals.
fn has_totals(env: &Env, name: &str) -> bool {
    let bytes = fs::read(env.captures().join(name)).unwrap();
    let mut blocks = scope_file::pcapng::Growing::default();
    blocks.push(&bytes);
    while blocks.next().unwrap().is_some() {}
    blocks.is_whole()
}

fn reserve_line(end_systems: &[&str], who: &str, why: &str) -> String {
    let r = proto::Command::Reserve(proto::Reserve {
        end_systems: end_systems.iter().map(|&e| e.into()).collect(),
        who: who.into(),
        why: why.into(),
        resumable: false,
    });
    let mut line = Vec::new();
    proto::write_command(&mut line, &r).unwrap();
    String::from_utf8(line).unwrap().trim_end().to_owned()
}

/// Reserves `end_systems` for `c`; gives the id.
fn reserve(c: &mut Client, end_systems: &[&str]) -> String {
    match c.cmd(&reserve_line(end_systems, WHO, WHY)) {
        Event::Reserved { id } => id,
        ev => panic!("expected reserved, got {ev:?}"),
    }
}

fn release_line(id: &str) -> String {
    format!(r#"{{"cmd":"release","id":"{id}"}}"#)
}

/// `line`, a command object, with the field `reservation`.
fn with_id(line: &str, id: &str) -> String {
    let open = line.strip_suffix('}').expect("an object");
    format!(r#"{open},"reservation":"{id}"}}"#)
}

/// A `start` of `ports` in the reservation `id`.
fn start_in(ports: &[&str], id: &str) -> String {
    with_id(&start_line(ports), id)
}

/// A `stop` of `capture` in the reservation `id`.
fn stop_in(capture: &str, id: &str) -> String {
    with_id(&stop_line(capture), id)
}

fn reservations(c: &mut Client) -> Vec<proto::Reservation> {
    match c.cmd(STATUS) {
        Event::Status { reservations, .. } => reservations,
        ev => panic!("expected status, got {ev:?}"),
    }
}

/// The capture `capture` is finished: its note, the last of its files, is written, and its recordings are
/// whole.
fn finished(env: &Env, capture: &str) -> bool {
    let files = env.files();
    let mut recordings = ["A", "B"].map(|net| name_of(capture, net, "")).to_vec();
    recordings.retain(|name| files.contains(name));
    files.contains(&proto::note_name(capture))
        && !recordings.is_empty()
        && recordings.iter().all(|name| has_totals(env, name))
}

/// The ids of the reservations held, each with its mark `lost`.
fn held(c: &mut Client) -> Vec<(String, bool)> {
    let list = reservations(c).into_iter();
    list.map(|r| (r.id, r.lost)).collect()
}

/// Closes `c` and waits until `other` sees that `want` is what is held then.
fn close(c: Client, other: &mut Client, want: &[(String, bool)]) {
    drop(c);
    until("the end of a connection", || {
        (held(other) == want).then_some(())
    });
}

/// Closes `c` and gives another connection to `server`, once the agent knows of the end of `c`: a
/// reservation that `c` takes for this ends with it.
fn leave(server: &Server, mut c: Client) -> Client {
    reserve(&mut c, &["es-2"]);
    let mut other = server.connect();
    close(c, &mut other, &[]);
    other
}

fn sha256_hex(b: &[u8]) -> String {
    proto::hex(&Sha256::digest(b))
}

/// Stamps and bytes per frame.
type Frames = (Vec<i64>, Vec<Vec<u8>>);

/// The frames of the channel `c`.
fn channel(c: &scope_core::model::RawChannel) -> Frames {
    let frames = c.ranges.iter().map(|r| c.data[r.start..r.end].to_vec());
    (c.stamps.clone(), frames.collect())
}

/// `tx_100.pcap` as a channel.
fn tx_100_frames() -> Frames {
    channel(&scope_file::read(&data("tx_100.pcap")).unwrap().channels[0])
}
