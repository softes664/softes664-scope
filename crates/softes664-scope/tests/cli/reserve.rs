// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! `reserve` and `status` against a server with the stand-in recorder (`tools/test-agent.sh` builds it).
//! COMMAND is a shell line that gets the binary in `SCOPE` and the agent's address in `HOST`.

use base64::Engine as _;
use serde_json::Value;

use super::capture::Client;
use super::*;

/// `reserve` through the agent of `env` with `args` before `--` and `sh -c line` after it.
fn reserve(env: &CaptureEnv, args: &[&str], line: &str) -> std::process::Command {
    let mut cmd = env.command();
    cmd.args(["reserve", "--host", &env.unix()])
        .args(args)
        .args(["--", "sh", "-c", line])
        .env("SCOPE", env!("CARGO_BIN_EXE_softes664-scope"))
        .env("HOST", env.unix())
        .env("USER", "tester")
        .current_dir(env.path(""));
    cmd
}

/// `status` of the agent at `host`.
fn status(env: &CaptureEnv, host: &str) -> Ended {
    let mut cmd = env.command();
    cmd.args(["status", "--host", host]);
    Job::spawn(cmd).end()
}

/// The reservations the agent lists.
fn reservations(env: &CaptureEnv) -> Vec<Value> {
    let status = Client::connect(env).cmd(r#"{"cmd":"status"}"#);
    status["reservations"].as_array().unwrap().clone()
}

/// Waits until the agent lists `n` reservations; gives them.
#[track_caller]
fn until_reserved(env: &CaptureEnv, n: usize) -> Vec<Value> {
    let deadline = Instant::now() + WAIT;
    loop {
        let held = reservations(env);
        if held.len() == n {
            return held;
        }
        assert!(Instant::now() < deadline, "{held:?}");
        thread::sleep(Duration::from_millis(20));
    }
}

/// Waits until the file `rel` of the env exists.
#[track_caller]
fn until_file(env: &CaptureEnv, rel: &str) {
    let deadline = Instant::now() + WAIT;
    while !env.path(rel).exists() {
        assert!(Instant::now() < deadline, "no {rel}");
        thread::sleep(Duration::from_millis(20));
    }
}

/// `sig` to the process `pid` alone.
fn kill(sig: &str, pid: u32) {
    let ok = std::process::Command::new("kill")
        .args([&format!("-{sig}"), &pid.to_string()])
        .status()
        .unwrap();
    assert!(ok.success());
}

/// A client that holds `es-1` for `tester` because of `board`; its id.
fn holder(env: &CaptureEnv) -> (Client, String) {
    let mut c = Client::connect(env);
    let reserved =
        c.cmd(r#"{"cmd":"reserve","end_systems":["es-1"],"who":"tester","why":"board"}"#);
    assert_eq!(reserved["ev"], "reserved", "{reserved}");
    let id = reserved["id"].as_str().unwrap().to_owned();
    (c, id)
}

/// Lines of `reserve` itself in `stderr`.
fn own_lines(stderr: &str) -> Vec<&str> {
    let own = stderr
        .lines()
        .filter(|l| l.starts_with("softes664-scope reserve:"));
    own.collect()
}

#[test]
fn command_gets_the_id_and_its_status_comes_back() {
    let env = CaptureEnv::new();
    let _server = env.serve("cap0=idle");
    let mut cmd = reserve(
        &env,
        &["--end-system", "es-1", "--why", "a test"],
        r#"echo "id=$SCOPE_RESERVATION"; exit 7"#,
    );
    // An empty variable counts as not set.
    cmd.env("SCOPE_RESERVATION", "");
    let r = Job::spawn(cmd).end();
    assert_eq!(r.code, Some(7), "{}", r.stderr);
    let id = r.stdout.trim().strip_prefix("id=").unwrap();
    let (prefix, count) = id.split_once('-').unwrap();
    assert!(
        prefix.len() == 8 && prefix.chars().all(|c| c.is_ascii_hexdigit()),
        "{id}"
    );
    assert_eq!(count, "1");
    assert!(own_lines(&r.stderr).is_empty(), "{}", r.stderr);
    assert_eq!(reservations(&env), Vec::<Value>::new());

    let r = Job::spawn(reserve(
        &env,
        &["--end-system", "es-1", "--why", "t"],
        "kill -TERM $$",
    ))
    .end();
    assert_eq!(r.code, Some(128 + libc::SIGTERM), "{}", r.stderr);
    assert_eq!(reservations(&env), Vec::<Value>::new());
}

#[test]
fn a_reserved_end_system_is_refused_with_125_and_the_holder() {
    let env = CaptureEnv::new();
    let _server = env.serve("cap0=idle");
    let (_c, _) = holder(&env);
    let r = Job::spawn(reserve(
        &env,
        &["--end-system", "es-1", "--why", "t"],
        "touch ran",
    ))
    .end();
    assert_eq!(r.code, Some(125), "{}", r.stderr);
    let last = r.stderr.lines().last().unwrap();
    assert!(
        last.contains("es-1 is reserved by tester: board"),
        "{}",
        r.stderr
    );
    assert!(!env.path("ran").exists());
}

#[test]
fn a_command_that_cannot_run_is_126_and_one_that_is_not_there_127() {
    let env = CaptureEnv::new();
    let _server = env.serve("cap0=idle");
    fs::write(env.path("plain"), "echo no\n").unwrap();
    for (program, code) in [(env.path("plain"), 126), (env.path("absent"), 127)] {
        let mut cmd = env.command();
        cmd.args([
            "reserve",
            "--host",
            &env.unix(),
            "--end-system",
            "es-1",
            "--why",
            "t",
        ])
        .arg("--")
        .arg(&program);
        let r = Job::spawn(cmd).end();
        assert_eq!(r.code, Some(code), "{}", r.stderr);
        let last = r.stderr.lines().last().unwrap();
        assert!(last.contains(&*program.to_string_lossy()), "{}", r.stderr);
        assert_eq!(reservations(&env), Vec::<Value>::new());
    }
}

#[test]
fn all_takes_every_end_system_for_user_at_host() {
    let env = CaptureEnv::with_two_end_systems();
    let _server = env.serve("cap0=idle;pa=idle;pb=idle");
    let r = Job::spawn(reserve(
        &env,
        &["--all", "--why", "power off"],
        r#""$SCOPE" status --host "$HOST""#,
    ))
    .end();
    // The status of COMMAND: something is reserved.
    assert_eq!(r.code, Some(3), "{}", r.stderr);
    assert!(
        r.stdout.contains("es-1, es-2: reserved by tester@") && r.stdout.contains(": power off ("),
        "{}",
        r.stdout
    );
    assert_eq!(reservations(&env), Vec::<Value>::new());
}

#[test]
fn a_killed_reserve_leaves_no_reservation() {
    let env = CaptureEnv::new();
    let _server = env.serve("cap0=idle");
    let mut job = Job::spawn(reserve(
        &env,
        &["--end-system", "es-1", "--why", "t"],
        "sleep 30",
    ));
    until_reserved(&env, 1);
    job.child.kill().unwrap();
    let _ = job.child.wait();
    until_reserved(&env, 0);
}

#[test]
fn a_nested_reserve_inside_a_covering_one_takes_nothing() {
    let env = CaptureEnv::with_two_end_systems();
    let _server = env.serve("cap0=idle;pa=idle;pb=idle");
    for inner in [
        "--end-system es-2",
        "--all",
        "--end-system es-1 --end-system es-2",
    ] {
        let line = format!(
            r#""$SCOPE" reserve --host "$HOST" {inner} --why inner -- "$SCOPE" status --host "$HOST""#
        );
        let outer = [
            "--end-system",
            "es-1",
            "--end-system",
            "es-2",
            "--why",
            "outer",
        ];
        let r = Job::spawn(reserve(&env, &outer, &line)).end();
        assert_eq!(r.code, Some(3), "{inner}: {}", r.stderr);
        let held: Vec<&str> = r
            .stdout
            .lines()
            .filter(|l| l.contains("reserved by"))
            .collect();
        assert_eq!(held.len(), 1, "{inner}: {}", r.stdout);
        assert!(held[0].contains(": outer ("), "{inner}: {}", r.stdout);
    }
}

#[test]
fn a_nested_reserve_in_an_ended_or_smaller_one_is_125() {
    let env = CaptureEnv::with_two_end_systems();
    let _server = env.serve("cap0=idle;pa=idle;pb=idle");
    let (mut c, id) = holder(&env);
    c.cmd(&format!(r#"{{"cmd":"release","id":"{id}"}}"#));
    let mut cmd = reserve(&env, &["--end-system", "es-1", "--why", "t"], "touch ran");
    cmd.env("SCOPE_RESERVATION", &id);
    let r = Job::spawn(cmd).end();
    assert_eq!(r.code, Some(125), "{}", r.stderr);
    assert!(
        r.stderr.lines().last().unwrap().contains(&id),
        "{}",
        r.stderr
    );
    assert!(!env.path("ran").exists());

    let line = r#""$SCOPE" reserve --host "$HOST" --end-system es-1 --end-system es-2 --why inner -- touch ran"#;
    let r = Job::spawn(reserve(
        &env,
        &["--end-system", "es-1", "--why", "outer"],
        line,
    ))
    .end();
    assert_eq!(r.code, Some(125), "{}", r.stderr);
    assert!(
        r.stderr.lines().last().unwrap().contains("es-2"),
        "{}",
        r.stderr
    );
    assert!(!env.path("ran").exists());
    assert_eq!(reservations(&env), Vec::<Value>::new());
}

#[test]
fn the_agent_ends_while_command_runs() {
    let env = CaptureEnv::new();
    let server = env.serve("cap0=idle");
    let line = "while [ ! -e go ]; do sleep 0.05; done; exit 5";
    let mut job = Job::spawn(reserve(&env, &["--end-system", "es-1", "--why", "t"], line));
    until_reserved(&env, 1);
    drop(server);
    job.until("lost");
    fs::write(env.path("go"), "").unwrap();
    let r = job.end();
    assert_eq!(r.code, Some(5), "{}", r.stderr);
    assert_eq!(own_lines(&r.stderr).len(), 1, "{}", r.stderr);
}

#[test]
fn sigterm_and_sighup_reach_command() {
    for (sig, trap) in [("TERM", "TERM"), ("HUP", "HUP")] {
        let env = CaptureEnv::new();
        let _server = env.serve("cap0=idle");
        let line =
            format!("trap 'echo got; exit 9' {trap}; touch ready; while :; do sleep 0.05; done");
        let mut cmd = reserve(&env, &["--end-system", "es-1", "--why", "t"], &line);
        start_with(&mut cmd, &ENDING, libc::SIG_DFL);
        let job = Job::spawn(cmd);
        until_file(&env, "ready");
        kill(sig, job.child.id());
        let r = job.end();
        assert_eq!(r.code, Some(9), "{sig}: {}", r.stderr);
        assert_eq!(r.stdout, "got", "{sig}");
        assert_eq!(reservations(&env), Vec::<Value>::new(), "{sig}");
    }
}

/// Ctrl-C reaches COMMAND from the terminal; `reserve` survives it and releases.
#[test]
fn ctrl_c_ends_command_and_its_status_comes_back() {
    let env = CaptureEnv::new();
    let _server = env.serve("cap0=idle");
    let mut cmd = env.command();
    cmd.args([
        "reserve",
        "--host",
        &env.unix(),
        "--end-system",
        "es-1",
        "--why",
        "t",
    ])
    .args(["--", "sleep", "30"]);
    start_with(&mut cmd, &ENDING, libc::SIG_DFL);
    let job = Job::spawn(cmd);
    until_reserved(&env, 1);
    job.ctrl_c();
    let r = job.end();
    assert_eq!(r.code, Some(128 + libc::SIGINT), "{}", r.stderr);
    assert!(own_lines(&r.stderr).is_empty(), "{}", r.stderr);
    assert_eq!(reservations(&env), Vec::<Value>::new());
}

/// Two `reserve` calls in a row, outside any reservation: the first ends only once its `release`
/// is answered, which waits behind its sign of life, which waits behind the slow stop of another
/// End System's capture; so the second is not refused by the first.
#[test]
fn two_reserves_back_to_back_both_run() {
    let env = CaptureEnv::with_two_end_systems();
    let _server = env.serve("cap0=idle;pa=idle,ignore_int;pb=idle");
    let mut other = Client::connect(&env);
    let table = base64::engine::general_purpose::STANDARD.encode(table_of(100));
    let started = other.cmd(&format!(
        r#"{{"cmd":"start","ports":["pa","pb"],"table_b64":"{table}","speed_mbps":100}}"#
    ));
    assert_eq!(started["ev"], "started", "{started}");
    let line = r#"r() { "$SCOPE" reserve --host "$HOST" --end-system es-1 "$@"; }
        r --why one -- sh -c 'while [ ! -e go ]; do sleep 0.05; done; echo one' &&
        r --why two -- echo two"#;
    let mut cmd = std::process::Command::new("sh");
    cmd.args(["-c", line])
        .env("SCOPE", env!("CARGO_BIN_EXE_softes664-scope"))
        .env("HOST", env.unix())
        .env("USER", "tester")
        .env("SCOPE_TEST_ALIVE_MS", "100")
        .env_remove("SCOPE_RESERVATION")
        .current_dir(env.path(""));
    let job = Job::spawn(cmd);
    until_reserved(&env, 1);
    // The guard of `pa` waits 5 s before it kills its recorder.
    let file = started["file"].as_str().unwrap();
    other.send(&format!(r#"{{"cmd":"stop","file":"{file}"}}"#));
    thread::sleep(Duration::from_millis(500));
    fs::write(env.path("go"), "").unwrap();
    let t0 = Instant::now();
    let r = job.end();
    assert_eq!(r.code, Some(0), "{}", r.stderr);
    assert_eq!(r.stdout, "one\ntwo", "{}", r.stderr);
    assert!(
        t0.elapsed() > Duration::from_secs(2),
        "no wait behind the stop: {:?}",
        t0.elapsed()
    );
    assert_eq!(reservations(&env), Vec::<Value>::new());
}

/// The series of a board test: two captures in a row inside one `reserve`, without a table and with
/// the pcap; another client's `capture` between them is refused and names the holder.
#[test]
fn captures_in_a_row_inside_reserve_with_nobody_in_between() {
    let env = CaptureEnv::new();
    let _server = env.serve("cap0=nopace");
    fs::write(env.cap0("card"), AUTO).unwrap();
    let line = r#"cap() { "$SCOPE" capture --host "$HOST" --seconds 1 --speed 100 --pcap -o "$1"; }
        cap one.scope.pcapng && touch between && while [ ! -e go ]; do sleep 0.05; done &&
        cap two.scope.pcapng"#;
    let job = Job::spawn(reserve(
        &env,
        &["--end-system", "es-1", "--why", "series"],
        line,
    ));
    until_file(&env, "between");
    let mut other = env.command();
    other
        .args(["capture", "--host", &env.unix(), "--seconds", "1"])
        .args(["--speed", "100", "-o"])
        .arg(env.path("other.scope.pcapng"));
    let r = Job::spawn(other).end();
    assert_eq!(r.code, Some(1), "{}", r.stderr);
    assert!(r.stderr.contains("is reserved by tester@"), "{}", r.stderr);
    assert!(r.stderr.contains(": series"), "{}", r.stderr);
    assert!(!env.path("other.scope.pcapng").exists());
    fs::write(env.path("go"), "").unwrap();
    let r = job.end();
    assert_eq!(r.code, Some(0), "{}", r.stderr);
    for stem in ["one", "two"] {
        let cap = scope_file::open(&env.path(&format!("{stem}.scope.pcapng"))).unwrap();
        assert_eq!(cap.channels[0].frames.len(), 2240, "{stem}");
        let pcap = scope_file::read(&env.path(&format!("{stem}-A.pcap"))).unwrap();
        assert_eq!(pcap.channels[0].stamps.len(), 2240, "{stem}");
    }
    assert_eq!(env.card(), AUTO);
    assert!(env.host_files().is_empty(), "{:?}", env.host_files());
    assert_eq!(reservations(&env), Vec::<Value>::new());
}

#[test]
fn status_says_free_or_what_is_captured_and_reserved() {
    let env = CaptureEnv::new();
    let _server = env.serve("cap0=idle");
    let r = status(&env, &env.unix());
    assert_eq!(
        (r.code, r.stdout.as_str()),
        (Some(0), "free"),
        "{}",
        r.stderr
    );

    let (mut c, id) = holder(&env);
    let r = status(&env, &env.unix());
    assert_eq!(r.code, Some(3), "{}", r.stderr);
    let want = format!("es-1: reserved by tester: board ({id}, ");
    assert!(
        r.stdout.starts_with(&want) && r.stdout.ends_with(" s)"),
        "{}",
        r.stdout
    );
    assert_eq!(r.stdout.lines().count(), 1, "{}", r.stdout);

    let table = base64::engine::general_purpose::STANDARD.encode(table_of(100));
    let started = c.cmd(&format!(
        r#"{{"cmd":"start","ports":["cap0"],"table_b64":"{table}","speed_mbps":100,"reservation":"{id}"}}"#
    ));
    let file = started["file"].as_str().unwrap();
    let r = status(&env, &env.unix());
    assert_eq!(r.code, Some(3), "{}", r.stderr);
    let lines: Vec<&str> = r.stdout.lines().collect();
    assert_eq!(lines.len(), 2, "{}", r.stdout);
    assert!(
        lines[0].starts_with(&format!("es-1: capture {file}, ")),
        "{}",
        r.stdout
    );
    assert!(lines[1].starts_with(&want), "{}", r.stdout);
}

#[test]
fn status_without_an_agent_is_1() {
    let env = CaptureEnv::new();
    let r = status(&env, &env.unix());
    assert_eq!(r.code, Some(1), "{}", r.stderr);
    assert!(r.stdout.is_empty(), "{}", r.stdout);
    assert!(r.stderr.contains("unreachable"), "{}", r.stderr);
    // The default address is the agent's socket on this machine.
    let mut cmd = env.command();
    cmd.arg("status");
    let r = Job::spawn(cmd).end();
    assert_eq!(r.code, Some(1), "{}", r.stderr);
    assert!(
        r.stderr.contains("/run/softes664-scope/agent.sock"),
        "{}",
        r.stderr
    );
}

/// Usage errors and an agent that cannot be reached are failures of `reserve` itself: 125, and
/// COMMAND does not run.
#[test]
fn usage_errors_and_an_unreachable_agent_are_125() {
    let env = CaptureEnv::new();
    for args in [
        &["--why", "w", "--", "touch", "ran"][..],
        &[
            "--all",
            "--end-system",
            "a",
            "--why",
            "w",
            "--",
            "touch",
            "ran",
        ],
        &["--all", "--", "touch", "ran"],
        &["--all", "--why", "w"],
        &["--all", "--why", "w", "--bad", "--", "touch", "ran"],
        &[
            "--host",
            &env.unix(),
            "--all",
            "--why",
            "w",
            "--",
            "touch",
            "ran",
        ],
    ] {
        let mut cmd = env.command();
        cmd.arg("reserve").args(args).current_dir(env.path(""));
        let r = Job::spawn(cmd).end();
        assert_eq!(r.code, Some(125), "{args:?}: {}", r.stderr);
        assert!(!env.path("ran").exists(), "{args:?}");
    }
    let mut cmd = env.command();
    cmd.args(["reserve", "--help"]);
    let r = Job::spawn(cmd).end();
    assert_eq!(r.code, Some(0), "{}", r.stderr);
}

#[test]
fn an_explicit_who_is_shown() {
    let env = CaptureEnv::new();
    let _server = env.serve("cap0=idle");
    let r = Job::spawn(reserve(
        &env,
        &[
            "--end-system",
            "es-1",
            "--why",
            "t",
            "--who",
            "bench script",
        ],
        r#""$SCOPE" status --host "$HOST""#,
    ))
    .end();
    assert_eq!(r.code, Some(3), "{}", r.stderr);
    assert!(
        r.stdout.starts_with("es-1: reserved by bench script: t ("),
        "{}",
        r.stdout
    );
}

/// A capture alone, without a reservation, is not free either.
#[test]
fn status_of_a_capture_without_a_reservation_is_3() {
    let env = CaptureEnv::new();
    let _server = env.serve("cap0=idle");
    let mut c = Client::connect(&env);
    let table = base64::engine::general_purpose::STANDARD.encode(table_of(100));
    let started = c.cmd(&format!(
        r#"{{"cmd":"start","ports":["cap0"],"table_b64":"{table}","speed_mbps":100}}"#
    ));
    let file = started["file"].as_str().unwrap();
    let r = status(&env, &env.unix());
    assert_eq!(r.code, Some(3), "{}", r.stderr);
    assert_eq!(r.stdout.lines().count(), 1, "{}", r.stdout);
    assert!(
        r.stdout.starts_with(&format!("es-1: capture {file}, ")),
        "{}",
        r.stdout
    );
}

/// Another connection releases the reservation while COMMAND runs: `reserve` says once that it is
/// lost, COMMAND goes on, and its status comes back.
#[test]
fn a_reservation_released_elsewhere_is_lost_once_and_command_goes_on() {
    let env = CaptureEnv::new();
    let _server = env.serve("cap0=idle");
    let line = "while [ ! -e go ]; do sleep 0.05; done; exit 4";
    let mut cmd = reserve(&env, &["--end-system", "es-1", "--why", "t"], line);
    cmd.env("SCOPE_TEST_ALIVE_MS", "100");
    let mut job = Job::spawn(cmd);
    let held = until_reserved(&env, 1);
    let id = held[0]["id"].as_str().unwrap();
    let released = Client::connect(&env).cmd(&format!(r#"{{"cmd":"release","id":"{id}"}}"#));
    assert_eq!(released["ev"], "released", "{released}");
    job.until("lost");
    fs::write(env.path("go"), "").unwrap();
    let r = job.end();
    assert_eq!(r.code, Some(4), "{}", r.stderr);
    assert_eq!(own_lines(&r.stderr).len(), 1, "{}", r.stderr);
}
