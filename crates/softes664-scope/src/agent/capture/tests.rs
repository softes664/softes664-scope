// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
use std::num::NonZeroU32;
use std::path::Path;
use std::process::ExitStatus;
use std::sync::mpsc;

use super::ends::{SETTLE_S, STOP_S};
use super::files::FILES_LIMIT;
use super::*;
use crate::agent::config::{FileConfig, Loaded};
use crate::agent::guard::PID_LINE;
use crate::agent::port_lock;
use crate::agent::start::Run;
use crate::agent::test_bins::{self, Kid};
use crate::agent::{Agent, Config};
use crate::remote::proto::{Finished, Network};
use crate::test_data::recorder_keys;
use scope_file::capture::FORMAT;

fn log_of(lines: &[&str]) -> ErrLog {
    let mut log = ErrLog::default();
    for l in lines {
        log.push((*l).to_string());
    }
    log
}

/// The values of `key` in the unit file that the package gives.
fn of_the_unit(key: &str) -> Vec<&'static str> {
    include_str!("../../../../../packaging/softes664-scope-agent.service")
        .lines()
        .filter_map(|line| line.strip_prefix(key)?.strip_prefix('='))
        .collect()
}

/// systemd kills an agent whose end takes longer, and cards are then not put back: 4 End Systems are
/// stopped one after another, and 30 s are the least for what has no limit of its own, putting their
/// cards back.
#[test]
fn the_unit_gives_the_agent_the_time_to_stop_4_end_systems() {
    let [stop] = of_the_unit("TimeoutStopSec")[..] else {
        panic!("one TimeoutStopSec")
    };
    assert!(
        stop.parse::<u64>().unwrap() >= 4 * (STOP_S + SETTLE_S) + 30,
        "{stop} s"
    );
}

/// The recorder's figures were measured with these two rights alone. It reads `/dev/ptpN` and the boot
/// id below `/proc/sys` and writes below `/sys`, which these settings of systemd would take from it.
#[test]
fn the_unit_gives_two_rights_and_hides_no_device_and_no_file_of_the_kernel() {
    assert_eq!(
        of_the_unit("AmbientCapabilities"),
        ["CAP_NET_RAW CAP_NET_ADMIN"]
    );
    for hiding in [
        "PrivateDevices",
        "ProtectKernelTunables",
        "ProcSubset",
        "DevicePolicy",
    ] {
        assert!(of_the_unit(hiding).is_empty(), "{hiding}");
    }
}

#[test]
fn the_guard_pid_line_is_kept_apart() {
    let log = log_of(&[&format!("{PID_LINE}4242"), "one", "two"]);
    assert_eq!(log.recorder_pid, Some(4242));
    assert_eq!(log.tail(), ["one", "two"]);
    assert_eq!(log_of(&[&format!("{PID_LINE}x")]).recorder_pid, None);
}

/// A guard that has to be killed takes its recorder with it, which would otherwise run on.
#[test]
fn killing_a_stuck_guard_kills_the_recorder() {
    let dir = tempfile::tempdir().unwrap();
    let program = test_bins::fake_recorder();
    recorder_keys(dir.path(), &program);
    let run = recorder::Run {
        guard: &test_bins::guard(),
        program: &program,
        config: &dir.path().join("recorder.conf"),
        port: "p",
        output: &dir.path().join("rec"),
    };
    let mut cmd = run.command(port_lock::take(dir.path(), "p").unwrap());
    cmd.env("SCOPE_FAKE", "p=idle");
    let mut kid = Kid::spawn(cmd);
    let log = Arc::new(Mutex::new(ErrLog::default()));
    {
        let err = kid.child.stderr.take().unwrap();
        let log = Arc::clone(&log);
        thread::spawn(move || read_stderr(err, "p", &log));
    }
    let wait = |what: &str, done: &mut dyn FnMut() -> bool| {
        let t0 = Instant::now();
        while !done() {
            assert!(t0.elapsed() < Duration::from_secs(10), "{what}");
            thread::sleep(POLL);
        }
    };
    wait("no pid line", &mut || lock(&log).recorder_pid.is_some());
    let mut port = Live {
        log,
        lock: Arc::new(Watch::open(dir.path(), "p").unwrap()),
        ..port_of(std::process::Command::new("true").spawn().unwrap())
    };
    std::mem::swap(&mut port.guard, &mut kid.child);
    assert!(!port.exited() && port.may_run());
    port.kill();
    wait("the recorder still runs", &mut || !port.may_run());
    wait("the guard still runs", &mut || port.exited());
    std::mem::swap(&mut port.guard, &mut kid.child);
    port.guard.wait().unwrap();
}

/// The note of a capture of `es`, without a port.
fn note() -> Box<Note> {
    Box::new(Note {
        format: FORMAT,
        agent: "0".into(),
        end_system: "es".into(),
        speed_mbps: 100,
        ports: Vec::new(),
        clocks: None,
        cards_set: String::new(),
        cards_back: None,
        reached_max_mb: None,
        agent_toml_sha256: String::new(),
    })
}

/// The capture `f` in `dir`, without a port.
fn capture_in(dir: &Path) -> Capture {
    Capture {
        run_id: 7,
        name: "f".into(),
        end_system: "es".into(),
        dir: dir.into(),
        max_mb: 2000,
        ports: Vec::new(),
        note: note(),
        clocks: None,
        started: Instant::now(),
        errors: Vec::new(),
    }
}

/// The names in `dir`, sorted.
fn names_in(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

/// The names of the files and the note have one limit together, the one that a stop is given for them:
/// what the names took the note has no more.
#[test]
fn the_note_has_the_time_that_the_names_left() {
    let dir = tempfile::tempdir().unwrap();
    let (_tx, rx) = mpsc::channel();
    let t0 = Instant::now();
    let (mut finished, left) = capture_in(dir.path()).stop(&rx, &mut VecDeque::new());
    let note = left.settle(&mut finished).unwrap();
    // the limit began before the names
    let left = FILES_LIMIT.saturating_sub(t0.elapsed());
    assert!(note.within < FILES_LIMIT && note.within >= left);
}

/// The lock of a port that nobody holds.
fn free_lock() -> Arc<Watch> {
    let dir = tempfile::tempdir().unwrap();
    let lock = port_lock::take(dir.path(), "p").unwrap();
    // not by its end: a child that another test starts just then has a copy
    lock.unlock().unwrap();
    Arc::new(Watch::open(dir.path(), "p").unwrap())
}

/// The port `p` with the guard `guard`, whose recorder records; one frame was read.
fn port_of(guard: std::process::Child) -> Live {
    Live {
        name: "p".into(),
        guard,
        log: Arc::new(Mutex::new(ErrLog::default())),
        lock: free_lock(),
        network: Network::A,
        recording: ".f-A.rec".into(),
        frames: Arc::new(AtomicU64::new(1)),
        uncounted: false,
        started: Some(String::new()),
        ended_at: None,
        asked: false,
        interrupted: false,
        end: None,
        status: None,
        failed: None,
    }
}

/// The port `p`, whose file is not read to its end, with its guard already reaped, so that no stop
/// signals it: it has exited with `code`.
fn open_port(code: i32) -> Live {
    let mut guard = std::process::Command::new("sh");
    let mut guard = guard.args(["-c", &format!("exit {code}")]).spawn().unwrap();
    let status: ExitStatus = guard.wait().unwrap();
    Live {
        status: Some(status),
        ..port_of(guard)
    }
}

/// The recordings count together, to the byte, and one that is not there counts nothing.
#[test]
fn a_capture_is_full_when_its_recordings_together_have_the_maximum() {
    let dir = tempfile::tempdir().unwrap();
    let files = [".f-A.rec", ".f-B.rec"];
    let mut capture = capture_in(dir.path());
    capture.max_mb = 1;
    capture.ports = files
        .map(|file| Live {
            recording: file.into(),
            ..open_port(0)
        })
        .into();
    let is_full_with = |sizes: [u64; 2]| {
        for (file, size) in files.iter().zip(sizes) {
            let file = File::create(dir.path().join(file)).unwrap();
            file.set_len(size).unwrap();
        }
        capture.is_full()
    };
    assert!(!is_full_with([500_000, 499_999]));
    assert!(is_full_with([500_000, 500_000]));
    assert!(!is_full_with([499_999, 500_000]));
    assert!(is_full_with([1_000_000, 0]));
    fs::remove_file(dir.path().join(files[1])).unwrap();
    assert!(capture.is_full());
    fs::remove_file(dir.path().join(files[0])).unwrap();
    assert!(!capture.is_full());
}

/// A recorder that had ended by itself when the stop came did not fail at the stop, also when its
/// file is read to the end only then.
#[test]
fn a_recorder_gone_before_the_stop_did_not_fail_at_it() {
    let dir = tempfile::tempdir().unwrap();
    let mut agent = agent_with(dir.path(), Vec::new());
    let mut run = agent.captures.take("f").unwrap();
    run.capture.ports = vec![open_port(1)];
    let (tx, rx) = mpsc::channel();
    let end = FileEnd::Cut;
    tx.send(Msg::PortEnded {
        run_id: 7,
        port: 0,
        at_ns: 0,
        end,
    })
    .unwrap();
    let (finished, _) = run.capture.stop(&rx, &mut VecDeque::new());
    let failed = &finished.failed["p"];
    assert_eq!(failed, "the recorder stopped: it said nothing");
    assert_eq!(finished.failed_at_stop, [""; 0]);
}

/// The configuration of an agent in `dir`, without a port.
fn config_in(dir: &Path) -> Config {
    let file = FileConfig {
        socket: dir.join("s"),
        data_dir: dir.into(),
        recorder: "/none".into(),
        recorder_config: "/none".into(),
        sysfs: dir.join("sys"),
        sender_run: dir.join("sender"),
        max_capture_mb: NonZeroU32::MIN,
        ports: Vec::new(),
    };
    let sha256 = "ab".to_owned();
    Config::new(Loaded { file, sha256 }).unwrap()
}

/// The guard of the second port cannot be started while the first port records: the start names the
/// port, the first recorder is asked to end, and no file stays.
#[test]
fn a_guard_that_cannot_be_started_ends_the_port_before_it() {
    let dir = tempfile::tempdir().unwrap();
    let captures = dir.path().join("captures");
    fs::create_dir(&captures).unwrap();
    let mut cap = capture_in(&captures);
    let first = std::process::Command::new("sleep").arg("30").spawn();
    cap.ports.push(port_of(first.unwrap()));
    fs::write(captures.join(".f-A.rec"), "x").unwrap();
    let mut cfg = config_in(dir.path());
    cfg.guard = dir.path().join("gone");
    let port = Port {
        name: "q".into(),
        end_system: "es".into(),
        network: Network::B,
    };
    let lock = port_lock::take(dir.path(), "q").unwrap();
    let watch = Watch::open(dir.path(), "q").unwrap();
    let ports = [(&port, (lock, watch))].into_iter();
    let (tx, rx) = mpsc::channel();
    let failed = cap.spawn_ports(ports, &cfg, None, &tx).unwrap_err();
    let named = "port q: cannot run the guard of its recorder: ";
    assert!(failed.why.starts_with(named), "{}", failed.why);
    // the first recorder's file is read to its end once it is gone
    tx.send(port_ended()).unwrap();
    let mut left = cap.abort(&rx, &mut VecDeque::new());
    assert!(left.is_over());
    let status = left.guards[0].try_wait().unwrap().expect("it ended");
    assert!(!status.success(), "it was asked to, before its 30 s");
    assert!(left.settle(&mut Finished::default()).is_none());
    assert_eq!(names_in(&captures), [""; 0]);
    test_bins::lock_comes_free(dir.path(), "q");
}

/// An agent in `dir` whose capture, on the port `p`, has one frame; `waiting` has come for it, and
/// nothing more comes.
fn agent_with(dir: &Path, waiting: Vec<Msg>) -> Agent {
    let captures = dir.join("captures");
    fs::create_dir(&captures).unwrap();
    fs::write(captures.join(".f-A.rec"), "x").unwrap();
    let mut capture = capture_in(&captures);
    capture.ports.push(open_port(0));
    let cfg = config_in(dir);
    let cards = cfg.cards.set(&[], 100).unwrap();
    let (tx, rx) = mpsc::channel();
    for msg in waiting {
        tx.send(msg).unwrap();
    }
    let mut agent = Agent::new(cfg, mpsc::channel().0, rx);
    agent.captures.add(Run {
        capture,
        cards,
        reservation: None,
    });
    agent
}

fn line(line: &str) -> Msg {
    Msg::Line {
        conn: 1,
        at: Instant::now(),
        line: line.into(),
    }
}

/// The recorder of the port `p` ended by itself, its file whole.
fn port_ended() -> Msg {
    ended(FileEnd::Whole { drops: Some(0) })
}

/// The recorder of the port `p` is gone, its file read to `end`.
fn ended(end: FileEnd) -> Msg {
    Msg::PortEnded {
        run_id: 7,
        port: 0,
        at_ns: 0,
        end,
    }
}

/// A port that ended while the agent was busy is at its end: neither a stop nor a signal that came before
/// its end or after it waits for it once more.
#[test]
fn a_port_that_ended_before_the_stop_is_not_waited_for() {
    let stop = || line(r#"{"cmd":"stop","capture":"f"}"#);
    for waiting in [
        vec![stop(), port_ended()],
        vec![port_ended(), stop()],
        vec![Msg::Shutdown, port_ended()],
        vec![port_ended(), Msg::Shutdown],
        vec![stop(), port_ended(), Msg::Shutdown],
    ] {
        let came = format!("{waiting:?}");
        let dir = tempfile::tempdir().unwrap();
        let mut agent = agent_with(dir.path(), waiting);
        agent.serve();
        let last = agent.captures.last().pop().expect("a capture that ended");
        // the end of its file, not that of the wait for it
        assert_eq!(last.frames["p"], Some(1), "{came}: {last:?}");
    }
}

/// What went wrong in the capture counts before the commands that came first, and a signal is seen
/// behind them; the commands keep their order.
#[test]
fn news_of_the_capture_goes_before_the_commands_that_wait() {
    let dir = tempfile::tempdir().unwrap();
    let unread = Msg::ReadFailed {
        run_id: 7,
        port: 0,
        why: "a bad block".into(),
    };
    let waiting = vec![line("a"), unread, line("b"), port_ended()];
    let mut agent = agent_with(dir.path(), waiting);
    assert!(!agent.take_in());
    let capture = agent.captures.of("es").unwrap();
    let errors = &capture.errors;
    assert!(
        matches!(&errors[..], [read, end] if read.contains("a bad block")
            && [read, end].iter().all(|e| e.contains("port p"))),
        "{errors:?}"
    );
    assert!(capture.ports[0].ended());
    assert!(
        matches!(agent.pending.make_contiguous(), [Msg::Line { line: a, .. }, Msg::Line { line: b, .. }]
            if a == "a" && b == "b"),
        "{:?}",
        agent.pending
    );
    agent.pending.push_back(Msg::Shutdown);
    assert!(agent.take_in());
}

/// How a port failed, as the capture knows it: by whether it was asked to end, its status and what
/// was read, never by a text.
#[test]
fn a_port_knows_when_it_failed() {
    let whole = Some(FileEnd::Whole { drops: Some(3) });
    let cut = Some(FileEnd::Cut);
    for (code, stopped, started, end, when, drops) in [
        (0, true, true, whole, None, Some(3)),
        // only its reader is late: a file longer than the time that a stop has
        (0, true, true, None, None, None),
        (0, true, true, cut, Some(When::AtStop), None),
        (1, true, true, cut, Some(When::AtStop), None),
        // the totals were there, and the recorder took them back
        (1, true, true, whole, Some(When::AtStop), None),
        (0, false, true, whole, Some(When::Early), None),
        (1, false, true, cut, Some(When::Early), None),
        (2, false, true, cut, Some(When::Early), None),
        (1, false, false, cut, Some(When::Early), None),
        (2, false, false, cut, Some(When::Refused), None),
    ] {
        let mut port = open_port(code);
        port.started = started.then(String::new);
        (port.asked, port.end) = (stopped, end);
        port.judge();
        let got = port.failed.as_ref().map(|f| f.when);
        assert_eq!(
            (got, port.drops()),
            (when, drops),
            "{code} {stopped} {started} {end:?}"
        );
    }
}

/// A reader that fails is an error of the capture at once, and the port goes on: a recorder that ends
/// well has not failed, only its numbers are unknown; what it fails of itself is told.
#[test]
fn a_reader_that_fails_takes_only_the_numbers() {
    for (code, why) in [
        (0, None),
        (1, Some("the recorder stopped: it said nothing")),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let failed = Msg::ReadFailed {
            run_id: 7,
            port: 0,
            why: "a bad block".into(),
        };
        let mut agent = agent_with(dir.path(), vec![failed]);
        agent.take_in();
        let Run { mut capture, .. } = agent.captures.take("f").unwrap();
        let running = capture.running();
        assert_eq!(running.frames["p"], None);
        let [error] = &running.errors[..] else {
            panic!("{running:?}");
        };
        assert!(error.contains("port p") && error.contains("a bad block"));
        assert!(!capture.ports[0].ended());
        capture.ports[0].status = open_port(code).status;
        capture.ports[0].asked = true;
        let (tx, rx) = mpsc::channel();
        tx.send(ended(FileEnd::Unread)).unwrap();
        let (finished, _) = capture.stop(&rx, &mut VecDeque::new());
        assert_eq!((finished.frames["p"], finished.drops["p"]), (None, None));
        let told = finished.failed.get("p").map(String::as_str);
        assert_eq!(told, why, "{code}");
    }
}

/// Nobody could say that a port records whose file cannot be read: the start fails with the reader's
/// cause.
#[test]
fn a_reader_that_fails_before_the_start_fails_its_port() {
    let dir = tempfile::tempdir().unwrap();
    let mut capture = capture_in(dir.path());
    let mut port = open_port(0);
    port.started = None;
    capture.ports.push(port);
    capture.unread(0, "a bad block");
    let failed = capture.ports[0].failed.as_ref().unwrap();
    assert_eq!(failed.when, When::Early);
    assert!(failed.why.contains("a bad block"), "{}", failed.why);
}
