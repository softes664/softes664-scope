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

use serde_json::{Value, json};

use super::*;

mod no_table;
mod owned;
mod pcap;
mod put_back;
mod recording;
mod reserved;
mod silent;

/// The frames of the stand-in recorder's recording, sent at once.
const FAST: &str = "cap0=nopace";

/// `capture` of the End System `es-1` through the agent at `host` into `out.scope.pcapng`.
fn capture(env: &CaptureEnv, host: &str) -> std::process::Command {
    let mut cmd = env.command();
    cmd.args(["capture", "--host", host, "--end-system", "es-1", "--table"])
        .arg(data().join("tx_100.table.bin"))
        .arg("-o")
        .arg(env.path("out.scope.pcapng"));
    cmd
}

/// Frames in the fetched file, which must hold its `stats`.
fn fetched_frames(env: &CaptureEnv) -> usize {
    let out = env.path("out.scope.pcapng");
    let cap = scope_file::pcapng::read(&fs::read(&out).unwrap()).unwrap();
    assert_eq!(cap.stats.expect("finished stats").drops, [0]);
    scope_file::open(&out).unwrap().channels[0].frames.len()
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

    /// The name of the running capture once it holds the whole recording.
    fn recorded(&mut self) -> String {
        let deadline = Instant::now() + WAIT;
        loop {
            let run = self.running();
            if run["frames"]["cap0"] == 2240 {
                return run["file"].as_str().unwrap().to_owned();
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
/// The recorder that ignores the signals makes the stop last 5 s.
#[test]
fn a_sigterm_after_the_clients_own_sigint_is_the_same_stop() {
    let env = CaptureEnv::new();
    let server = env.serve("cap0=nopace,ignore_int");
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
    let out = env.path("out.scope.pcapng");
    let run = scope_file::open(&out).unwrap();
    assert_eq!(run.channels[0].frames.len(), 2240);
    assert!(env.host_files().is_empty(), "{:?}", env.host_files());
    drop(server);
    env.assert_no_leftovers();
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

/// `nohup`, and `tools/scenario-bench.sh`, whose shell also ignores SIGINT for a background job: a
/// SIGHUP does not count, so the Ctrl-C after it is the first signal and the fetch is not aborted.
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

/// An env with the table `bytes` as `own.bin` and, under the table root of the agent, `host.bin`.
fn with_tables(bytes: &[u8]) -> (CaptureEnv, [String; 2]) {
    let env = CaptureEnv::new();
    fs::create_dir_all(env.path("home/tables")).unwrap();
    let paths = ["own.bin", "home/tables/host.bin"].map(|rel| {
        fs::write(env.path(rel), bytes).unwrap();
        env.path(rel).display().to_string()
    });
    (env, paths)
}

#[test]
fn the_speed_comes_from_every_kind_of_table() {
    let bytes = table_of(10);
    for kind in ["--table", "--host-table", "--newest-host-table"] {
        let (env, [own, host]) = with_tables(&bytes);
        fs::write(env.cap0("card"), AUTO).unwrap();
        let _server = env.serve("cap0=idle");
        let args = match kind {
            "--table" => vec![kind, &own],
            "--host-table" => vec![kind, &host],
            _ => vec![kind],
        };
        let r = capture_with(&env, &args);
        assert_eq!(r.code, Some(0), "{kind}: {}", r.stderr);
        let cap = fs::read(env.path("out.scope.pcapng")).unwrap();
        let cap = scope_file::pcapng::read(&cap).unwrap();
        assert_eq!(cap.meta.unwrap().speed_mbps, Some(10), "{kind}");
        assert_eq!(cap.table.as_ref(), Some(&bytes), "{kind}");
        let log = env.card_log();
        let want = [
            "supported".into(),
            "current".into(),
            format!("set {}", fixed(10)),
        ];
        assert_eq!(log[..3], want, "{kind}");
        assert_eq!(env.card(), AUTO, "{kind}");
    }
}

#[test]
fn a_table_that_no_capture_can_run_with_starts_nothing() {
    for (bytes, why) in [
        (b"junk".to_vec(), "not a configuration table"),
        (table_of(0), "no link speed"),
        (
            table_of(1000),
            "This table is for 1000 Mb/s. Capture supports 10 and 100 Mb/s.",
        ),
    ] {
        let (env, [own, host]) = with_tables(&bytes);
        // the own table is judged before the agent is asked: none runs yet
        let r = capture_with(&env, &["--table", &own]);
        assert_eq!(r.code, Some(1), "{}", r.stderr);
        assert!(r.stderr.contains(why), "{}", r.stderr);

        let _server = env.serve("cap0=idle");
        let r = capture_with(&env, &["--host-table", &host]);
        assert_eq!(r.code, Some(1), "{}", r.stderr);
        assert!(r.stderr.contains(why), "{}", r.stderr);
        assert!(!r.stderr.contains("; stopping after") && !r.stderr.contains("Ctrl-C stops"));
        assert!(env.host_files().is_empty(), "{:?}", env.host_files());
        assert_eq!(env.card_log(), ["supported"]);
    }
}

#[test]
fn a_port_failure_is_printed_once() {
    let env = CaptureEnv::new();
    let _server = env.serve("cap0=exit_after:10");
    let mut cmd = capture(&env, &env.unix());
    cmd.args(["--seconds", "3"]);
    let r = Job::spawn(cmd).end();
    assert_eq!(r.code, Some(0), "{}", r.stderr);
    let failures = r.stderr.lines().filter(|l| l.starts_with("agent: "));
    assert_eq!(failures.count(), 1, "{}", r.stderr);
    assert!(r.stdout.contains(": 10 frames"), "{}", r.stdout);
}

/// What the end says of a port that failed before is printed when it says more: here where the frames
/// are that the file misses.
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
    assert_eq!(r.code, Some(0), "{}", r.stderr);
    let failure = |l: &&str| l.starts_with(first);
    let failures: Vec<&str> = r.stderr.lines().filter(failure).collect();
    assert_eq!(failures.len(), 2, "{}", r.stderr);
    assert!(failures[1].contains("-A.pcapng"), "{}", r.stderr);
}

/// A capture that was over before its failure was asked for names every port that failed, not only
/// those that failed at the stop.
#[test]
fn a_port_that_failed_unseen_is_named_at_the_end() {
    let ended = "{\"ev\":\"status\",\"captures\":[],\"last\":[{\"file\":\"x.scope.pcapng\",\
                 \"end_system\":\"es-1\",\"frames\":{\"cap0\":3},\"drops\":{\"cap0\":null},\
                 \"size\":3,\"failed\":{\"cap0\":\"the recorder stopped: gone\"}}],\
                 \"reservations\":[]}\n";
    let gone = "{\"ev\":\"error\",\"cmd\":\"fetch\",\"msg\":\"x.scope.pcapng: no such file\"}\n";
    let (_, _, r) = scripted(&[("status", ended), ("fetch", gone)]);
    let said = "agent: port cap0: the recorder stopped: gone";
    assert!(r.stderr.lines().any(|l| l == said), "{}", r.stderr);
}

/// The channels (network and port) and the End System in the file of a capture with `args` and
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
    let cap = scope_file::pcapng::read(&fs::read(&out).unwrap()).unwrap();
    let channels: Vec<String> = cap
        .channels
        .iter()
        .map(|c| format!("{:?} {}", c.net.unwrap(), c.iface))
        .collect();
    Ok((channels.join(", "), cap.meta.unwrap().board.unwrap()))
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
    let table = ["--host-table", "/t.bin"];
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
    ] {
        let err = with(&[&table, &host, gone]);
        assert!(err.contains("unexpected argument"), "{err}");
    }
    assert!(with(&[&host]).contains("--table"));
    let both = with(&[&host, &table, &["--newest-host-table"]]);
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
/// `x.scope.pcapng`.
struct Scripted {
    cmds: Arc<Mutex<Vec<String>>>,
    /// Set by the test: an answer with [`LATER`] goes out.
    go_on: Arc<AtomicBool>,
}

/// An answer that ends the connection, after what stands before it.
const CLOSE: &str = "close";
/// Before an answer that waits for [`Scripted::go_on`].
const LATER: &str = "later";
const HELLO: &str = "{\"ev\":\"hello\",\"version\":\"0.1.0\",\"proto\":4}\n";
const PORTS: &str = "{\"ev\":\"ports\",\"ports\":[{\"name\":\"cap0\",\
    \"end_system\":\"es-1\",\"network\":\"A\",\
    \"link\":false}]}\n";
const RESERVED: &str = "{\"ev\":\"reserved\",\"id\":\"a-1\"}\n";
const RELEASED: &str = "{\"ev\":\"released\",\"id\":\"a-1\"}\n";
const STARTED: &str = "{\"ev\":\"started\",\"file\":\"x.scope.pcapng\"}\n";
/// The refusal of a `start`.
const REFUSED_START: &str = "{\"ev\":\"error\",\"cmd\":\"start\",\"msg\":\"no\"}\n";
const RUNNING: &str = "{\"ev\":\"status\",\"captures\":[{\"file\":\"x.scope.pcapng\",\
    \"end_system\":\"es-1\",\"ports\":[\"cap0\"],\"elapsed_ms\":1,\"frames\":{\"cap0\":1},\
    \"bytes\":1,\"errors\":[]}],\"last\":[],\"reservations\":[]}\n";
const DONE: &str = "{\"ev\":\"status\",\"captures\":[],\"last\":[{\"file\":\"x.scope.pcapng\",\
    \"end_system\":\"es-1\",\"frames\":{\"cap0\":7},\"drops\":{\"cap0\":0},\"size\":3}],\
    \"reservations\":[]}\n";
const STOPPED: &str = "{\"ev\":\"stopped\",\"file\":\"x.scope.pcapng\",\
    \"frames\":{\"cap0\":7},\"drops\":{\"cap0\":0},\"size\":3}\n";
const ABC: &str = "{\"ev\":\"data\",\"size\":3}\nabc{\"ev\":\"done\",\"sha256\":\
    \"ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad\"}\n";
const DELETED: &str = "{\"ev\":\"deleted\",\"file\":\"x.scope.pcapng\"}\n";

impl Scripted {
    /// Answers each command with the next of its `answers` (the last one again when there are no
    /// more); `hello`, `list`, `reserve`, `release` and `start` have an answer of their own.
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
                if stream.write_all(answer.as_bytes()).is_err() || closes {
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
    let (env, cmds, r) = scripted(&[
        ("status", RUNNING),
        (
            "stop",
            "{\"ev\":\"error\",\"cmd\":\"stop\",\"msg\":\"no capture runs\"}\n",
        ),
        ("status", DONE),
        ("fetch", ABC),
        ("delete", DELETED),
    ]);
    assert_eq!(r.code, Some(0), "{}", r.stderr);
    assert_eq!(
        cmds,
        [
            "hello", "list", "reserve", "start", "status", "stop", "status", "release", "fetch",
            "delete"
        ]
    );
    assert!(r.stdout.contains("7 frames, 3 bytes"), "{}", r.stdout);
    assert_eq!(fs::read(env.path("out.scope.pcapng")).unwrap(), b"abc");
}

/// A `delete` that another client has made needless is no failure; any other refusal is told.
#[test]
fn the_agents_copy_may_be_another_clients_to_delete() {
    let delete = |answer| {
        let (_, cmds, r) = scripted(&[
            ("status", RUNNING),
            ("stop", STOPPED),
            ("fetch", ABC),
            ("delete", answer),
        ]);
        assert_eq!(r.code, Some(0), "{}", r.stderr);
        assert_eq!(cmds.last().unwrap(), "delete");
        r.stderr.contains("warning")
    };
    assert!(!delete(
        "{\"ev\":\"error\",\"cmd\":\"delete\",\"msg\":\"x.scope.pcapng: no such file\"}\n"
    ));
    assert!(!delete(
        "{\"ev\":\"error\",\"cmd\":\"delete\",\"msg\":\"x.scope.pcapng is in use (a fetch)\"}\n"
    ));
    assert!(delete(
        "{\"ev\":\"error\",\"cmd\":\"delete\",\"msg\":\"x.scope.pcapng: Permission denied\"}\n"
    ));
}

#[test]
fn a_file_that_another_client_took_is_named_as_gone() {
    let (env, cmds, r) = scripted(&[
        ("status", DONE),
        (
            "fetch",
            "{\"ev\":\"error\",\"cmd\":\"fetch\",\"msg\":\"x.scope.pcapng: no such file\"}\n",
        ),
    ]);
    assert_eq!(r.code, Some(1), "{}", r.stderr);
    assert!(!cmds.contains(&"stop".to_owned()), "{cmds:?}");
    assert!(
        r.stderr
            .contains("no longer on the agent (another client fetched it)"),
        "{}",
        r.stderr
    );
    assert!(!r.stderr.contains("stays on"), "{}", r.stderr);
    assert!(!env.path("out.scope.pcapng.part").exists());
}

/// Cut inside the payload or inside a line: the connection is lost, and the agent keeps its copy.
#[test]
fn a_connection_lost_in_the_fetch_keeps_the_agents_copy() {
    for answer in ["{\"ev\":\"data\",\"size\":3}\naclose", "{\"ev\":\"daclose"] {
        let (env, cmds, r) = scripted(&[("status", RUNNING), ("stop", STOPPED), ("fetch", answer)]);
        assert_eq!(r.code, Some(1), "{}", r.stderr);
        assert_eq!(cmds.last().unwrap(), "fetch");
        let last = r.stderr.lines().last().unwrap();
        let want = format!(
            "softes664-scope capture: connection closed: {}; x.scope.pcapng stays on the agent",
            env.unix()
        );
        assert_eq!(last, want);
        for file in ["out.scope.pcapng", "out.scope.pcapng.part"] {
            assert!(!env.path(file).exists(), "{file}");
        }
    }
}

/// The agent's message says the file was set aside; it is no longer a capture file, so it is not
/// fetched.
#[test]
fn a_failed_capture_is_not_fetched() {
    let (_, cmds, r) = scripted(&[
        ("status", RUNNING),
        (
            "stop",
            "{\"ev\":\"error\",\"cmd\":\"stop\",\"msg\":\"finishing x.scope.pcapng: disk\"}\n",
        ),
        (
            "status",
            "{\"ev\":\"status\",\"captures\":[],\"last\":[{\"file\":\"x.scope.pcapng\",\
             \"end_system\":\"es-1\",\
             \"error\":\"finishing x.scope.pcapng: disk; kept as x.scope.pcapng.failed\"}],\
             \"reservations\":[]}\n",
        ),
    ]);
    assert_eq!(r.code, Some(1), "{}", r.stderr);
    assert!(r.stderr.contains("x.scope.pcapng.failed"), "{}", r.stderr);
    assert!(!r.stderr.contains("stays on"), "{}", r.stderr);
    assert_eq!(cmds[cmds.len() - 2..], ["status", "release"]);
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
        &[
            ("status", RUNNING),
            ("stop", STOPPED),
            // 10 of 100000 bytes, then nothing more.
            ("fetch", "{\"ev\":\"data\",\"size\":100000}\n0123456789"),
        ],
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
            .contains("aborted; x.scope.pcapng stays on the agent"),
        "{}",
        r.stderr
    );
    assert!(!env.path("out.scope.pcapng").exists());
    assert!(!env.path("out.scope.pcapng.part").exists());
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
