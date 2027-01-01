// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! `capture --host` against a server with the stand-in recorder, on its socket and through the fake
//! ssh (both fakes are built by `tools/test-agent.sh`), and against a scripted agent.

use std::collections::HashMap;
use std::io::Write;
use std::net::Shutdown;
use std::os::unix::net::{UnixListener, UnixStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use scope_core::model::Net;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use super::test_data::{note, recording};
use super::*;

mod home;
mod lines;
mod max_size;
mod no_table;
mod owned;
mod pcap;
mod put_back;
mod recording;
mod reserved;
mod silent;

/// The frames of the stand-in recorder's recording, sent at once.
const FAST: &str = "cap0=nopace";

/// `capture` of the End System `es-1` through the agent at `host` to the name `out`.
fn capture(env: &CaptureEnv, host: &str) -> std::process::Command {
    let mut cmd = env.command();
    cmd.args(["capture", "--host", host, "--end-system", "es-1", "--table"])
        .arg(data().join("tx_100.table.bin"))
        .arg("-o")
        .arg(env.path("out.scope.pcapng"));
    cmd
}

/// The capture `out`, opened by its recording of network A.
#[track_caller]
fn fetched(env: &CaptureEnv) -> scope_file::Source {
    scope_file::read(&env.path("out-A.pcapng")).unwrap()
}

/// Frames in the fetched recording, which must be whole and without a drop.
#[track_caller]
fn fetched_frames(env: &CaptureEnv) -> usize {
    let source = fetched(env);
    assert_eq!(source.stats.expect("counts").ifaces[0].drops, Some(0));
    source.channels[0].stamps.len()
}

/// Another client of the server.
pub(super) struct Client(BufReader<UnixStream>);

impl Client {
    pub(super) fn connect(env: &CaptureEnv) -> Self {
        let stream = UnixStream::connect(env.path("agent.sock")).unwrap();
        stream.set_read_timeout(Some(WAIT)).unwrap();
        Self(BufReader::new(stream))
    }

    /// Sends `line` without waiting for its answer.
    pub(super) fn send(&self, line: &str) {
        writeln!(self.0.get_ref(), "{line}").unwrap();
    }

    pub(super) fn cmd(&mut self, line: &str) -> Value {
        self.send(line);
        let mut answer = String::new();
        self.0.read_line(&mut answer).unwrap();
        serde_json::from_str(&answer).unwrap()
    }

    /// The first running capture, `null` when none runs.
    fn running(&mut self) -> Value {
        self.cmd(r#"{"cmd":"status"}"#)["captures"][0].clone()
    }

    /// Ends the first reservation by its id, and so the capture in it.
    #[track_caller]
    fn release(&mut self) {
        let status = self.cmd(r#"{"cmd":"status"}"#);
        let id = status["reservations"][0]["id"].as_str().expect("an id");
        let released = self.cmd(&format!(r#"{{"cmd":"release","id":"{id}"}}"#));
        assert_eq!(released["ev"], "released", "{released}");
    }

    /// The name of the running capture once it has every frame.
    fn recorded(&mut self) -> String {
        let deadline = Instant::now() + WAIT;
        loop {
            let run = self.running();
            if run["frames"]["cap0"] == 2240 {
                return run["capture"].as_str().unwrap().to_owned();
            }
            assert!(Instant::now() < deadline, "{run}");
            thread::sleep(Duration::from_millis(20));
        }
    }
}

#[track_caller]
fn capture_for_seconds(host: impl Fn(&CaptureEnv) -> String) {
    let env = CaptureEnv::new();
    let server = env.serve(FAST);
    let mut cmd = capture(&env, &host(&env));
    cmd.args(["--seconds", "2"]);
    let r = Job::spawn(cmd).end();
    assert_eq!(r.code, Some(0), "{}", r.stderr);
    assert!(r.stderr.contains("started"), "{}", r.stderr);
    // however far the recording came in this time
    let frames = fetched_frames(&env);
    assert!(frames > 0);
    assert_eq!(frame_counts(&r.stdout), [frames]);
    assert!(env.host_files().is_empty(), "{:?}", env.host_files());
    drop(server);
    env.assert_no_leftovers();
}

#[test]
fn capture_through_a_socket_writes_a_readable_file() {
    capture_for_seconds(CaptureEnv::unix);
}

#[test]
fn capture_through_ssh_writes_a_readable_file() {
    capture_for_seconds(CaptureEnv::ssh);
}

/// [`capture`] through ssh, with the default action of every signal that ends it.
fn capture_by_ssh(env: &CaptureEnv) -> std::process::Command {
    let mut cmd = capture(env, &env.ssh());
    start_with(&mut cmd, &ENDING, libc::SIG_DFL);
    cmd
}

/// The whole recording was fetched and its copy on the agent deleted; nothing is left running, no
/// tunnel and no folder of one.
#[track_caller]
fn assert_fetched_and_closed(env: &CaptureEnv, server: Job) {
    assert_eq!(fetched_frames(env), 2240);
    assert!(env.host_files().is_empty(), "{:?}", env.host_files());
    // The fake ssh shows the folder of its socket, which is in the env, in `ps`.
    let ssh = || env.leftovers().into_iter().find(|p| p.contains("fake_ssh"));
    assert_eq!(ssh(), None);
    drop(server);
    env.assert_no_leftovers();
}

/// The tunnel has its own process group, so the signal leaves it up for the stop and the fetch.
#[track_caller]
fn capture_until(sig: libc::c_int) {
    let env = CaptureEnv::new();
    let server = env.serve(FAST);
    let mut job = Job::spawn(capture_by_ssh(&env));
    job.until("started");
    Client::connect(&env).recorded();
    job.signal(sig);
    let r = job.end();
    assert_eq!(r.code, Some(0), "{}", r.stderr);
    assert!(r.stdout.contains("2240 frames"), "{}", r.stdout);
    assert_fetched_and_closed(&env, server);
}

#[test]
fn capture_until_ctrl_c() {
    capture_until(libc::SIGINT);
}

#[test]
fn capture_until_sigterm() {
    capture_until(libc::SIGTERM);
}

#[test]
fn capture_until_sighup() {
    capture_until(libc::SIGHUP);
}

/// A closed terminal, or a pipe whose reader the same Ctrl-C ended.
#[test]
fn a_capture_that_cannot_write_its_output_is_still_fetched() {
    for sig in ENDING {
        let env = CaptureEnv::new();
        let server = env.serve(FAST);
        let (job, stdout, stderr) = Job::unread(capture_by_ssh(&env));
        Client::connect(&env).recorded();
        drop((stdout, stderr));
        job.signal(sig);
        assert_eq!(job.end().code, Some(0), "signal {sig}");
        assert_fetched_and_closed(&env, server);
    }
}

/// zsh sends SIGHUP twice to the job of a terminal that closes, GNU `timeout` its signal.
#[test]
fn a_signal_sent_twice_at_once_does_not_abort_the_fetch() {
    for (sig, name) in [(libc::SIGHUP, "SIGHUP"), (libc::SIGTERM, "SIGTERM")] {
        let env = CaptureEnv::new();
        let server = env.serve(FAST);
        let mut job = Job::spawn(capture_by_ssh(&env));
        job.until("started");
        Client::connect(&env).recorded();
        job.signal(sig);
        // The first has been taken: the second cannot merge with it in the kernel.
        job.until(name);
        job.signal(sig);
        let r = job.end();
        assert_eq!(r.code, Some(0), "{}", r.stderr);
        assert_fetched_and_closed(&env, server);
    }
}

/// A script that sent SIGINT and, the capture not yet ended, SIGTERM: the same stop, not an abort.
/// A recorder that takes 2 s to end makes the stop last.
#[test]
fn a_sigterm_after_the_clients_own_sigint_is_the_same_stop() {
    let env = CaptureEnv::new();
    let server = env.serve("cap0=nopace,stop_ms:2000");
    let mut job = Job::spawn(capture_by_ssh(&env));
    job.until("started");
    Client::connect(&env).recorded();
    job.signal(libc::SIGINT);
    job.until("Ctrl-C: stopping");
    job.until("stopping");
    job.signal(libc::SIGTERM);
    let r = job.end();
    assert_eq!(r.code, Some(0), "{}", r.stderr);
    assert!(!r.stderr.contains("aborting"), "{}", r.stderr);
    assert!(r.stdout.contains("2240 frames"), "{}", r.stdout);
    assert_fetched_and_closed(&env, server);
}

/// `started` comes once every card runs at the speed of the table and the recorder of every port
/// records: here one whose set-up takes 1.5 s.
#[test]
fn started_comes_when_every_card_and_recorder_is_ready() {
    let env = CaptureEnv::with_two_end_systems();
    for port in ["pa", "pb"] {
        fs::write(env.path("sys/class/net").join(port).join("card"), AUTO).unwrap();
    }
    let _server = env.serve("pa=idle;pb=idle,setup_ms:1500");
    let mut cmd = env.command();
    cmd.args(["capture", "--host", &env.unix(), "--end-system", "es-2"])
        .arg("--table")
        .arg(data().join("tx_100.table.bin"))
        .arg("-o")
        .arg(env.path("out.scope.pcapng"));
    let t0 = Instant::now();
    let mut job = Job::spawn(cmd);
    job.until("started");
    assert!(
        t0.elapsed() >= Duration::from_millis(1500),
        "{:?}",
        t0.elapsed()
    );
    for port in ["pa", "pb"] {
        let card = fs::read_to_string(env.path("sys/class/net").join(port).join("card"));
        assert_eq!(card.unwrap().trim(), fixed(100), "{port}");
        let recorder = format!("/recorder --interface {port} ");
        let running = env
            .leftovers()
            .into_iter()
            .filter(|p| p.contains(&recorder) && !p.contains("agent-guard"));
        assert_eq!(running.count(), 1, "{port}: {:?}", env.leftovers());
    }
    job.ctrl_c();
    let r = job.end();
    assert_eq!(r.code, Some(0), "{}", r.stderr);
}

/// `nohup` in a script, whose shell also ignores SIGINT for a background job: a SIGHUP does
/// not count, so the Ctrl-C after it is the first signal and the fetch is not aborted.
#[test]
fn an_inherited_ignore_of_sighup_is_kept() {
    let env = CaptureEnv::new();
    let server = env.serve(FAST);
    let mut cmd = capture(&env, &env.ssh());
    start_with(&mut cmd, &[libc::SIGHUP, libc::SIGINT], libc::SIG_IGN);
    let mut job = Job::spawn(cmd);
    job.until("started");
    Client::connect(&env).recorded();
    job.signal(libc::SIGHUP);
    job.ctrl_c();
    let r = job.end();
    assert_eq!(r.code, Some(0), "{}", r.stderr);
    assert!(!r.stderr.contains("SIGHUP"), "{}", r.stderr);
    assert!(!r.stderr.contains("aborting"), "{}", r.stderr);
    assert_fetched_and_closed(&env, server);
}

/// `capture --seconds 1` of `cap0` with the table arguments `table`; its output.
fn capture_with(env: &CaptureEnv, table: &[&str]) -> Ended {
    let mut cmd = env.command();
    cmd.args(["capture", "--host", &env.unix(), "--seconds", "1", "-o"])
        .arg(env.path("out.scope.pcapng"))
        .args(table);
    Job::spawn(cmd).end()
}

/// An env with the table `bytes` as `own.bin`, and the path of that.
fn with_table(bytes: &[u8]) -> (CaptureEnv, String) {
    let env = CaptureEnv::new();
    let path = env.path("own.bin");
    fs::write(&path, bytes).unwrap();
    (env, path.display().to_string())
}

#[test]
fn the_speed_comes_from_the_table() {
    let bytes = table_of(10);
    let (env, own) = with_table(&bytes);
    fs::write(env.cap0("card"), AUTO).unwrap();
    let _server = env.serve("cap0=idle");
    let r = capture_with(&env, &["--table", &own]);
    assert_eq!(r.code, Some(0), "{}", r.stderr);
    let source = fetched(&env);
    assert_eq!(source.meta.speed_mbps, Some(10));
    assert_eq!(source.table_bytes, Some(bytes));
    let set = format!("set {}", fixed(10));
    assert_eq!(env.card_log()[..3], ["supported", "current", &set]);
    assert_eq!(env.card(), AUTO);
}

/// The table is judged before the agent is asked: none runs here, and nothing is written.
#[test]
fn a_table_that_no_capture_can_run_with_starts_nothing() {
    for (bytes, why) in [
        (b"junk".to_vec(), "own.bin: not a configuration table"),
        (table_of(0), "own.bin: the table has no link speed"),
        (
            table_of(1000),
            "This table is for 1000 Mb/s. Capture supports 10 and 100 Mb/s.",
        ),
    ] {
        let (env, own) = with_table(&bytes);
        let r = capture_with(&env, &["--table", &own]);
        assert_eq!(r.code, Some(1), "{}", r.stderr);
        assert!(r.stderr.contains(why), "{}", r.stderr);
        assert!(env.outputs().is_empty(), "{:?}", env.outputs());
    }
}

#[test]
fn a_port_failure_is_printed_once() {
    let env = CaptureEnv::new();
    let _server = env.serve("cap0=exit_after:10");
    let mut cmd = capture(&env, &env.unix());
    cmd.args(["--seconds", "3"]);
    let r = Job::spawn(cmd).end();
    assert_eq!(r.code, Some(1), "{}", r.stderr);
    let failures = r
        .stderr
        .lines()
        .filter(|l| l.starts_with("agent: port cap0"));
    assert_eq!(failures.count(), 1, "{}", r.stderr);
    assert!(r.stdout.contains(": 10 frames"), "{}", r.stdout);
}

/// The recording comes home as it is, with a block that nobody can read: the port is named once while the
/// capture runs, and at the end its unknown drops are the reason of the status.
#[test]
fn a_recorders_file_that_stays_on_the_agent_is_named() {
    let env = CaptureEnv::new();
    let _server = env.serve("cap0=nopace,bad_block:100");
    let cmd = capture(&env, &env.unix());
    let mut job = Job::spawn(cmd);
    let first = "agent: port cap0: the recorder's file cannot be read";
    job.until(first);
    job.ctrl_c();
    let r = job.end();
    assert_eq!(r.code, Some(1), "{}", r.stderr);
    let failures = r.stderr.lines().filter(|l| l.starts_with(first));
    assert_eq!(failures.count(), 1, "{}", r.stderr);
    let last = r.stderr.lines().last().unwrap();
    assert!(
        last.ends_with(": the drops of port cap0 are unknown"),
        "{last}"
    );
    assert!(r.stdout.contains(": 100 frames"), "{}", r.stdout);
    assert!(env.host_files().is_empty(), "{:?}", env.host_files());
}

/// A capture that was over before its failure was asked for names every port that failed, not only
/// those that failed at the stop.
#[test]
fn a_port_that_failed_unseen_is_named_at_the_end() {
    let ended = "{\"ev\":\"status\",\"captures\":[],\"last\":[{\"capture\":\"x\",\
                 \"end_system\":\"es-1\",\"frames\":{\"cap0\":3},\"drops\":{\"cap0\":null},\
                 \"recordings\":[],\"failed\":{\"cap0\":\"the recorder stopped: gone\"}}],\
                 \"reservations\":[],\"max_capture_mb\":2000}\n";
    let (_, _, r) = scripted(&[("status", ended)]);
    let said = "agent: port cap0: the recorder stopped: gone";
    assert!(r.stderr.lines().any(|l| l == said), "{}", r.stderr);
}

/// The channels (network and port) and the End System in the files of a capture with `args` and
/// `--seconds 0`, through an agent with two End Systems; or why it was refused.
fn channels_of(args: &[&str]) -> Result<(String, String), String> {
    let env = CaptureEnv::with_two_end_systems();
    let _server = env.serve("cap0=idle;pa=idle;pb=idle");
    let out = env.path("out.scope.pcapng");
    let mut cmd = env.command();
    cmd.args(["capture", "--host", &env.unix(), "--seconds", "0"])
        .arg("--table")
        .arg(data().join("tx_100.table.bin"))
        .arg("-o")
        .arg(&out)
        .args(args);
    let r = Job::spawn(cmd).end();
    if r.code != Some(0) {
        assert_eq!(r.code, Some(1), "{}", r.stderr);
        assert!(env.host_files().is_empty(), "{:?}", env.host_files());
        return Err(r.stderr);
    }
    let one = ["out-A.pcapng", "out-B.pcapng"].map(|name| env.path(name));
    let one = one.into_iter().find(|path| path.exists()).unwrap();
    let source = scope_file::read(&one).unwrap();
    let channels: Vec<String> = source
        .channels
        .iter()
        .map(|c| format!("{:?} {}", c.net.unwrap(), c.iface))
        .collect();
    Ok((channels.join(", "), source.meta.board.unwrap()))
}

#[test]
fn an_end_system_and_its_channels_are_chosen_by_name() {
    for (args, want) in [
        // every channel it has, A first
        (&["--end-system", "es-2"][..], "A pa, B pb"),
        (&["--end-system", "es-2", "--channel", "B"], "B pb"),
        (
            &["--channel=B", "--channel=A", "--end-system=es-2"],
            "A pa, B pb",
        ),
    ] {
        let (channels, name) = channels_of(args).unwrap();
        assert_eq!((&channels[..], &name[..]), (want, "es-2"));
    }
    for (args, why) in [
        (
            &[][..],
            "several End Systems; choose one with --end-system: es-1, es-2",
        ),
        (
            &["--channel", "B"],
            "several End Systems; choose one with --end-system: es-1, es-2",
        ),
        (&["--end-system", "x"], "no End System x; it has es-1, es-2"),
        (
            &["--end-system", "es-1", "--channel", "B"],
            "End System es-1 has no channel B; it has A",
        ),
    ] {
        let err = channels_of(args).unwrap_err();
        assert!(err.contains(why), "{args:?}: {err}");
    }
}

#[test]
fn the_only_end_system_needs_no_name() {
    let env = CaptureEnv::new();
    let _server = env.serve(FAST);
    let mut cmd = env.command();
    cmd.args([
        "capture",
        "--host",
        &env.unix(),
        "--seconds",
        "1",
        "--table",
    ])
    .arg(data().join("tx_100.table.bin"))
    .arg("-o")
    .arg(env.path("out.scope.pcapng"));
    let r = Job::spawn(cmd).end();
    assert_eq!(r.code, Some(0), "{}", r.stderr);
    assert!(
        r.stderr.contains("End System es-1, channel A (cap0)"),
        "{}",
        r.stderr
    );
    fetched_frames(&env);
}

/// `capture` with `args` ends as a usage error; its stderr.
#[track_caller]
fn usage_error(env: &CaptureEnv, args: &[&str]) -> String {
    let mut cmd = env.command();
    cmd.arg("capture").args(args);
    let r = Job::spawn(cmd).end();
    assert_eq!(r.code, Some(2), "{}", r.stderr);
    r.stderr
}

/// The cards stamp the frames, and there is no choice.
#[test]
fn stamps_is_an_unknown_option() {
    let env = CaptureEnv::new();
    let unix = env.unix();
    let args = ["--host", &unix, "--speed", "100", "--stamps", "host"];
    let err = usage_error(&env, &args);
    assert!(err.contains("unexpected argument '--stamps'"), "{err}");
}

#[test]
fn capture_needs_an_address_and_exactly_one_table() {
    let env = CaptureEnv::new();
    let unix = env.unix();
    let table = ["--table", "t.bin"];
    let host = ["--host", &unix];
    let with = |parts: &[&[&str]]| usage_error(&env, &parts.concat());

    assert!(with(&[&table]).contains("--host"));
    for (bad, why) in [
        ("bench", "is not an address"),
        ("ssh://-x", "starts with a `-`"),
        ("unix://agent.sock", "absolute"),
    ] {
        let err = with(&[&table, &["--host", bad]]);
        assert!(err.contains(why) && err.contains("--host"), "{bad}: {err}");
    }
    for gone in [
        &["--agent", "local"][..],
        &["--wake"],
        &["--port", "cap0"],
        &["--board", "es-1"],
        &["--lb-a", "1000"],
        &["--lb-b", "1000"],
        &["--host-table", "/t.bin"],
        &["--newest-host-table"],
    ] {
        let err = with(&[&table, &host, gone]);
        let unknown = format!("unexpected argument '{}'", gone[0]);
        assert!(err.contains(&unknown), "{err}");
    }
    let none = with(&[&host]);
    assert!(
        none.contains("--table") && none.contains("--speed"),
        "{none}"
    );
    let both = with(&[&host, &table, &["--speed", "100"]]);
    assert!(both.contains("cannot be used with"), "{both}");
    let channel = with(&[&host, &table, &["--channel", "C"]]);
    assert!(channel.contains("A, B"), "{channel}");
}

#[test]
fn capture_refuses_an_existing_output() {
    let env = CaptureEnv::new();
    let out = env.path("out.scope.pcapng");
    fs::write(&out, b"keep").unwrap();
    let r = Job::spawn(capture(&env, &env.unix())).end();
    assert_eq!(r.code, Some(1), "{}", r.stderr);
    assert!(r.stderr.contains("exists"), "{}", r.stderr);
    assert_eq!(fs::read(&out).unwrap(), b"keep");
}

/// An agent of the test on the socket of an env, for one connection. Its capture is called
/// `x`; it has a small recording of `cap0` and the note.
struct Scripted {
    cmds: Arc<Mutex<Vec<String>>>,
    /// Set by the test: an answer with [`LATER`] goes out.
    go_on: Arc<AtomicBool>,
}

/// An answer that ends the connection, after what stands before it.
const CLOSE: &str = "close";
/// Before an answer that waits for [`Scripted::go_on`].
const LATER: &str = "later";
const HELLO: &str = "{\"ev\":\"hello\",\"version\":\"0.1.0\",\"proto\":6}\n";
const PORTS: &str = "{\"ev\":\"ports\",\"ports\":[{\"name\":\"cap0\",\
    \"end_system\":\"es-1\",\"network\":\"A\",\
    \"link\":false}]}\n";
const RESERVED: &str = "{\"ev\":\"reserved\",\"id\":\"a-1\"}\n";
const RELEASED: &str = "{\"ev\":\"released\",\"id\":\"a-1\"}\n";
const STARTED: &str = "{\"ev\":\"started\",\"capture\":\"x\"}\n";
/// The refusal of a `start`.
const REFUSED_START: &str = "{\"ev\":\"error\",\"cmd\":\"start\",\"msg\":\"no\"}\n";
const RUNNING: &str = "{\"ev\":\"status\",\"captures\":[{\"capture\":\"x\",\
    \"end_system\":\"es-1\",\"ports\":[\"cap0\"],\"elapsed_ms\":1,\"frames\":{\"cap0\":1},\
    \"size\":1,\"max_mb\":2000,\"errors\":[]}],\"last\":[],\"reservations\":[],\"max_capture_mb\":2000}\n";
const DONE: &str = "{\"ev\":\"status\",\"captures\":[],\"last\":[{\"capture\":\"x\",\
    \"end_system\":\"es-1\",\"frames\":{\"cap0\":3},\"drops\":{\"cap0\":0},\
    \"recordings\":[{\"name\":\"x-A.pcapng\",\"size\":3}]}],\"reservations\":[],\"max_capture_mb\":2000}\n";
const STOPPED: &str = "{\"ev\":\"stopped\",\"capture\":\"x\",\"end_system\":\"es-1\",\
    \"frames\":{\"cap0\":3},\"drops\":{\"cap0\":0},\
    \"recordings\":[{\"name\":\"x-A.pcapng\",\"size\":3}]}\n";
/// The answer to a `fetch` with the file asked for.
const FILE: &str = "file";
const DELETED: &str = "{\"ev\":\"deleted\",\"file\":\"x\"}\n";
/// The refusal of a `fetch` of the note and of the recording: they are not there.
const NO_NOTE: &str =
    "{\"ev\":\"error\",\"cmd\":\"fetch\",\"msg\":\"x.capture.json: no such file\"}\n";
const NO_RECORDING: &str =
    "{\"ev\":\"error\",\"cmd\":\"fetch\",\"msg\":\"x-A.pcapng: no such file\"}\n";
/// 10 of 100000 bytes, then nothing more.
const STALLED: &str = "{\"ev\":\"data\",\"size\":100000}\n0123456789";

/// The commands of a capture in no reservation, from its `release` on: the note and the recording,
/// and both deleted.
const WAY_HOME: [&str; 5] = ["release", "fetch", "fetch", "delete", "delete"];

/// The file `name` of the capture `x`, in the answer to its `fetch`.
fn file_of_x(name: &str) -> Vec<u8> {
    data_of(&match name {
        "x.capture.json" => note(&[(Net::A, "cap0")]),
        name if name.starts_with("x-A.pcapng") => recording("cap0", 3),
        name => panic!("a fetch of {name}"),
    })
}

/// The answer to a `fetch` with `bytes`.
fn data_of(bytes: &[u8]) -> Vec<u8> {
    let sum = Sha256::digest(bytes)
        .iter()
        .fold(String::new(), |mut s, b| {
            write!(s, "{b:02x}").unwrap();
            s
        });
    let mut answer = format!("{{\"ev\":\"data\",\"size\":{}}}\n", bytes.len()).into_bytes();
    answer.extend(bytes);
    answer.extend(format!("{{\"ev\":\"done\",\"sha256\":\"{sum}\"}}\n").into_bytes());
    answer
}

impl Scripted {
    /// Answers each command with the next of its `answers` (the last one again when there are no
    /// more); without one, those of a capture that ends well: a `fetch` gives the [`FILE`], and there
    /// are no `files`.
    fn serve(env: &CaptureEnv, answers: &[(&'static str, &'static str)]) -> Self {
        let mut script: HashMap<&str, Vec<&str>> = HashMap::new();
        for &(cmd, answer) in answers {
            script.entry(cmd).or_default().push(answer);
        }
        script.entry("hello").or_insert(vec![HELLO]);
        script.entry("list").or_insert(vec![PORTS]);
        script.entry("reserve").or_insert(vec![RESERVED]);
        script.entry("release").or_insert(vec![RELEASED]);
        script.entry("start").or_insert(vec![STARTED]);
        script.entry("fetch").or_insert(vec![FILE]);
        script.entry("delete").or_insert(vec![DELETED]);
        let none = "{\"ev\":\"files\",\"files\":[]}\n";
        script.entry("files").or_insert(vec![none]);
        let listener = UnixListener::bind(env.path("agent.sock")).unwrap();
        let seen = Arc::new(Mutex::new(Vec::new()));
        let cmds = Arc::clone(&seen);
        let go_on = Arc::new(AtomicBool::new(false));
        let may_go_on = Arc::clone(&go_on);
        thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let lines = BufReader::new(stream.try_clone().unwrap()).lines();
            for line in lines.map_while(Result::ok) {
                let line: Value = serde_json::from_str(&line).unwrap();
                let cmd = line["cmd"].as_str().unwrap();
                cmds.lock().unwrap().push(cmd.to_owned());
                let answers = script.get_mut(cmd).expect("a scripted command");
                let answer = if answers.len() > 1 {
                    answers.remove(0)
                } else {
                    answers[0]
                };
                let (answer, closes) = match answer.strip_suffix(CLOSE) {
                    Some(answer) => (answer, true),
                    None => (answer, false),
                };
                let answer = answer.strip_prefix(LATER).map_or(answer, |answer| {
                    let deadline = Instant::now() + WAIT;
                    while !may_go_on.load(Ordering::SeqCst) && Instant::now() < deadline {
                        thread::sleep(Duration::from_millis(10));
                    }
                    answer
                });
                let answer = if answer == FILE {
                    file_of_x(line["file"].as_str().unwrap())
                } else {
                    answer.as_bytes().to_vec()
                };
                if stream.write_all(&answer).is_err() || closes {
                    let _ = stream.shutdown(Shutdown::Both);
                    return;
                }
            }
        });
        Self { cmds: seen, go_on }
    }

    /// The commands so far, in order.
    fn cmds(&self) -> Vec<String> {
        self.cmds.lock().unwrap().clone()
    }

    /// Waits until the last command is `cmd`.
    #[track_caller]
    fn until(&self, cmd: &str) {
        let deadline = Instant::now() + WAIT;
        while self.cmds().last().is_none_or(|last| last != cmd) {
            assert!(Instant::now() < deadline, "no {cmd}: {:?}", self.cmds());
            thread::sleep(Duration::from_millis(10));
        }
    }
}

/// `capture --seconds 0` against a scripted agent.
fn scripted(answers: &[(&'static str, &'static str)]) -> (CaptureEnv, Vec<String>, Ended) {
    scripted_in("", answers)
}

/// [`scripted`] with `SCOPE_RESERVATION` set to `id` (empty: in no reservation).
fn scripted_in(
    id: &str,
    answers: &[(&'static str, &'static str)],
) -> (CaptureEnv, Vec<String>, Ended) {
    let env = CaptureEnv::new();
    let agent = Scripted::serve(&env, answers);
    let mut cmd = capture(&env, &env.unix());
    cmd.args(["--seconds", "0"]).env("SCOPE_RESERVATION", id);
    let r = Job::spawn(cmd).end();
    (env, agent.cmds(), r)
}

#[test]
fn a_stop_refused_as_none_runs_is_followed_by_a_status() {
    let refused = "{\"ev\":\"error\",\"cmd\":\"stop\",\"msg\":\"no capture runs\"}\n";
    let (env, cmds, r) = scripted(&[("status", RUNNING), ("stop", refused), ("status", DONE)]);
    assert_eq!(r.code, Some(0), "{}", r.stderr);
    let begin = [
        "hello", "list", "reserve", "start", "status", "stop", "status",
    ];
    assert_eq!(cmds, [&begin[..], &WAY_HOME].concat());
    assert!(r.stdout.contains("out-A.pcapng: 3 frames"), "{}", r.stdout);
    assert_eq!(fetched_frames(&env), 3);
}

/// A `delete` that another client has made needless is no failure; any other refusal is told.
#[test]
fn the_agents_copy_may_be_another_clients_to_delete() {
    let delete = |answer| {
        let (_, cmds, r) = scripted(&[
            ("status", RUNNING),
            ("stop", STOPPED),
            ("delete", answer),
            ("delete", DELETED),
        ]);
        assert_eq!(r.code, Some(0), "{}", r.stderr);
        assert_eq!(cmds.last().unwrap(), "delete");
        r.stderr.contains("warning")
    };
    assert!(!delete(
        "{\"ev\":\"error\",\"cmd\":\"delete\",\"msg\":\"x-A.pcapng: no such file\"}\n"
    ));
    assert!(!delete(
        "{\"ev\":\"error\",\"cmd\":\"delete\",\"msg\":\"x-A.pcapng is in use (a fetch)\"}\n"
    ));
    assert!(delete(
        "{\"ev\":\"error\",\"cmd\":\"delete\",\"msg\":\"x-A.pcapng: Permission denied\"}\n"
    ));
}

/// Nothing of it comes, and the table stays here.
#[test]
fn a_file_that_another_client_took_is_named_as_gone() {
    let (env, cmds, r) = scripted(&[
        ("status", DONE),
        ("fetch", NO_NOTE),
        ("fetch", NO_RECORDING),
    ]);
    assert_eq!(r.code, Some(1), "{}", r.stderr);
    for not_sent in ["stop", "delete"] {
        assert!(!cmds.contains(&not_sent.to_owned()), "{cmds:?}");
    }
    let gone = "no longer on the agent (another client fetched it)";
    assert!(r.stderr.contains(gone), "{}", r.stderr);
    assert!(!r.stderr.contains("stay on"), "{}", r.stderr);
    assert_eq!(env.outputs(), ["out.table.bin"]);
}

/// Cut inside the payload or inside a line: the connection is lost, and the agent keeps its copy. The
/// note that was here already is removed, the table stays.
#[test]
fn a_connection_lost_in_the_fetch_keeps_the_agents_copy() {
    for answer in ["{\"ev\":\"data\",\"size\":3}\naclose", "{\"ev\":\"daclose"] {
        let (env, cmds, r) = scripted(&[
            ("status", RUNNING),
            ("stop", STOPPED),
            ("fetch", FILE),
            ("fetch", answer),
        ]);
        assert_eq!(r.code, Some(1), "{}", r.stderr);
        assert_eq!(cmds.last().unwrap(), "fetch");
        let last = r.stderr.lines().last().unwrap();
        let want = format!(
            "softes664-scope capture: connection closed: {}; the files of x stay on the agent",
            env.unix()
        );
        assert_eq!(last, want);
        assert_eq!(env.outputs(), ["out.table.bin"]);
    }
}

/// The result says that no port has a recording, and why: nothing is asked for.
#[test]
fn a_capture_without_a_recording_is_not_fetched() {
    let nothing = "{\"ev\":\"stopped\",\"capture\":\"x\",\"end_system\":\"es-1\",\
                   \"frames\":{\"cap0\":0},\"drops\":{\"cap0\":0},\"recordings\":[],\
                   \"missing\":{\"cap0\":\"it was empty\"}}\n";
    let (env, cmds, r) = scripted(&[("status", RUNNING), ("stop", nothing)]);
    assert_eq!(r.code, Some(1), "{}", r.stderr);
    let last = r.stderr.lines().last().unwrap();
    let why = ": port cap0 has no recording: it was empty";
    assert!(last.ends_with(why), "{last}");
    assert_eq!(env.outputs(), ["out.table.bin"]);
    assert!(!cmds.contains(&"delete".to_owned()), "{cmds:?}");
}

/// A start that failed says which card was not put back, behind why it failed.
#[test]
fn a_card_left_by_a_failed_start_is_named() {
    let refused = "{\"ev\":\"error\",\"cmd\":\"start\",\"msg\":\"port cap0: no\",\
                   \"port\":\"cap0\",\"cards\":\"port cap0: not switched off again: gone\"}\n";
    let (_, _, r) = scripted(&[("start", refused)]);
    assert_eq!(r.code, Some(1), "{}", r.stderr);
    let last = r.stderr.lines().last().unwrap();
    let why = "port cap0: no; port cap0: not switched off again: gone";
    assert!(last.ends_with(why), "{last}");
}

/// The second signal during the fetch: the partial file is removed, the agent's copy kept.
#[test]
fn a_second_signal_aborts_the_fetch_and_keeps_the_agents_copy() {
    let at_once = Duration::ZERO;
    second_signal_aborts(libc::SIGINT, at_once, libc::SIGINT);
    second_signal_aborts(libc::SIGTERM, at_once, libc::SIGHUP);
    second_signal_aborts(libc::SIGHUP, at_once, libc::SIGINT);
    // Later than the repeats that count as one signal.
    let later = Duration::from_millis(2200);
    second_signal_aborts(libc::SIGTERM, later, libc::SIGTERM);
    second_signal_aborts(libc::SIGHUP, later, libc::SIGHUP);
}

/// `first` during the capture, and `second` once the fetch has gone on for `pause`.
#[track_caller]
fn second_signal_aborts(first: libc::c_int, pause: Duration, second: libc::c_int) {
    let env = CaptureEnv::new();
    let agent = Scripted::serve(
        &env,
        &[("status", RUNNING), ("stop", STOPPED), ("fetch", STALLED)],
    );
    let mut cmd = capture(&env, &env.unix());
    start_with(&mut cmd, &ENDING, libc::SIG_DFL);
    let mut job = Job::spawn(cmd);
    job.until("started");
    job.signal(first);
    job.until("fetching");
    thread::sleep(pause);
    job.signal(second);
    let r = job.end();
    assert_eq!(r.code, Some(1), "{}", r.stderr);
    assert!(
        r.stderr
            .contains("aborted; the files of x stay on the agent"),
        "{}",
        r.stderr
    );
    assert_eq!(env.outputs(), ["out.table.bin"]);
    assert_eq!(agent.cmds().last().unwrap(), "fetch");
}

/// Ctrl-C while the agent does not answer: the tunnel is ended and nothing is left.
#[test]
fn ctrl_c_while_connecting_ends_the_tunnel() {
    let env = CaptureEnv::new();
    let agent = Scripted::serve(&env, &[("hello", "")]);
    let job = Job::spawn(capture(&env, &env.ssh()));
    agent.until("hello");
    let t0 = Instant::now();
    job.ctrl_c();
    let r = job.end();
    // Well before the 20 s that an agent has to answer `hello`.
    assert!(t0.elapsed() < Duration::from_secs(10), "{}", r.stderr);
    assert_eq!(r.code, Some(1), "{}", r.stderr);
    assert_eq!(agent.cmds(), ["hello"]);
    env.assert_no_leftovers();
}
