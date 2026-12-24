// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! `capture --pcap`: tcpdump's own pcap of each port fetched beside the capture file, and the exit
//! status that says whether every port ended well.

use super::*;

/// The fake tcpdump of `cap0` with the modes `modes`, keeping a copy of what it puts out in
/// `cap0.out` of the env.
fn teed(env: &CaptureEnv, modes: &str) -> String {
    format!("cap0={modes},tee:{}", env.path("cap0.out").display())
}

/// `capture --pcap` of `es-1` with the arguments `args` into `out` of the env.
fn capture_pcap(env: &CaptureEnv, out: &str, args: &[&str]) -> std::process::Command {
    let mut cmd = env.command();
    cmd.args(["capture", "--host", &env.unix(), "--pcap", "--table"])
        .arg(data().join("tx_100.table.bin"))
        .arg("-o")
        .arg(env.path(out))
        .args(args);
    cmd
}

#[test]
fn the_pcap_is_fetched_and_verified_beside_the_output() {
    let env = CaptureEnv::new();
    let server = env.serve(&teed(&env, "nopace"));
    for (out, pcap) in [
        ("out.scope.pcapng", "out-A.pcap"),
        ("other.bin", "other.bin-A.pcap"),
    ] {
        let r = Job::spawn(capture_pcap(&env, out, &["--seconds", "1"])).end();
        assert_eq!(r.code, Some(0), "{out}: {}", r.stderr);
        let bytes = fs::read(env.path(pcap)).unwrap();
        assert_eq!(bytes, fs::read(env.path("cap0.out")).unwrap(), "{out}");
        let line = format!(
            "wrote {}: {} bytes, sha256 ",
            env.path(pcap).display(),
            bytes.len()
        );
        assert!(r.stdout.contains(&line), "{out}: {}", r.stdout);
        assert!(r.stdout.contains("2240 frames"), "{out}: {}", r.stdout);
        assert!(env.host_files().is_empty(), "{out}: {:?}", env.host_files());
        let src = scope_file::read(&env.path(pcap)).unwrap();
        assert_eq!(src.channels[0].stamps.len(), 2240, "{out}");
    }
    drop(server);
    env.assert_no_leftovers();
}

/// A file of the set, or its `.part`, that exists: refused before the capture starts.
#[test]
fn an_existing_target_is_refused_before_the_capture_starts() {
    for taken in ["out-A.pcap", "out-A.pcap.part", "out.scope.pcapng.part"] {
        let env = CaptureEnv::new();
        let _server = env.serve("cap0=idle");
        fs::write(env.path(taken), b"keep").unwrap();
        let r = Job::spawn(capture_pcap(&env, "out.scope.pcapng", &["--seconds", "0"])).end();
        assert_eq!(r.code, Some(1), "{taken}: {}", r.stderr);
        let said = format!("{}: exists", env.path(taken).display());
        assert!(r.stderr.contains(&said), "{taken}: {}", r.stderr);
        assert!(!r.stderr.contains("started"), "{taken}: {}", r.stderr);
        assert!(
            env.host_files().is_empty(),
            "{taken}: {:?}",
            env.host_files()
        );
        assert_eq!(fs::read(env.path(taken)).unwrap(), b"keep");
    }
}

/// The capture ends with status 1 and says why, every file fetched and deleted on the agent.
#[track_caller]
fn fails_after_the_fetch(r: &Ended, env: &CaptureEnv, why: &str) {
    assert_eq!(r.code, Some(1), "{}", r.stderr);
    assert!(r.stderr.contains(why), "{why}: {}", r.stderr);
    for file in ["out.scope.pcapng", "out-A.pcap"] {
        assert!(env.path(file).exists(), "{file}: {}", r.stderr);
    }
    assert!(env.host_files().is_empty(), "{:?}", env.host_files());
}

/// A port that fails during the capture: status 1 with `--pcap` only, the files fetched.
#[test]
fn a_port_that_fails_during_the_capture_gives_status_1_with_pcap() {
    let env = CaptureEnv::new();
    let _server = env.serve("cap0=exit_after:10");
    let r = Job::spawn(capture_pcap(&env, "out.scope.pcapng", &["--seconds", "2"])).end();
    fails_after_the_fetch(
        &r,
        &env,
        "port cap0 failed: tcpdump ended during the capture",
    );
    assert_eq!(
        scope_file::read(&env.path("out-A.pcap")).unwrap().channels[0]
            .stamps
            .len(),
        10
    );

    // Without `--pcap` the status stays as it is.
    fs::remove_file(env.path("out.scope.pcapng")).unwrap();
    let mut cmd = capture(&env, &env.unix());
    cmd.args(["--seconds", "2"]);
    let r = Job::spawn(cmd).end();
    assert_eq!(r.code, Some(0), "{}", r.stderr);
    assert!(r.stdout.contains(": 10 frames"), "{}", r.stdout);
}

#[test]
fn a_tcpdump_that_ends_with_an_error_at_the_stop_gives_status_1() {
    let env = CaptureEnv::new();
    let _server = env.serve("cap0=idle,stop_exit:3");
    let r = Job::spawn(capture_pcap(&env, "out.scope.pcapng", &["--seconds", "0"])).end();
    fails_after_the_fetch(
        &r,
        &env,
        "port cap0 failed: tcpdump ended with exit status: 3",
    );
    assert!(r.stdout.contains("drops: cap0 0") || r.stderr.contains("drops: cap0 0"));
}

#[test]
fn unknown_drops_give_status_1() {
    let env = CaptureEnv::new();
    let _server = env.serve("cap0=idle,no_summary");
    let r = Job::spawn(capture_pcap(&env, "out.scope.pcapng", &["--seconds", "0"])).end();
    fails_after_the_fetch(&r, &env, "the drops of port cap0 are unknown");
    assert!(!r.stderr.contains("failed:"), "{}", r.stderr);
}

/// The reservation of the capture ends, with a port that failed: the result in `last` counts the
/// same.
#[test]
fn a_capture_whose_reservation_was_released_gives_status_1_when_a_port_failed() {
    let env = CaptureEnv::new();
    let _server = env.serve("cap0=exit_after:10");
    let mut job = Job::spawn(capture_pcap(&env, "out.scope.pcapng", &[]));
    job.until("started");
    let mut other = Client::connect(&env);
    let deadline = Instant::now() + WAIT;
    loop {
        let run = other.running();
        if run["errors"].as_array().is_some_and(|e| !e.is_empty()) {
            break;
        }
        assert!(Instant::now() < deadline, "{run}");
        thread::sleep(Duration::from_millis(20));
    }
    other.release();
    let r = job.end();
    assert!(r.stderr.contains("was stopped elsewhere"), "{}", r.stderr);
    fails_after_the_fetch(&r, &env, "port cap0 failed");
}

const STOPPED_PCAPS: &str = "{\"ev\":\"stopped\",\"file\":\"x.scope.pcapng\",\
    \"frames\":{\"cap0\":7},\"drops\":{\"cap0\":0},\"size\":3,\
    \"pcap\":[{\"name\":\"x-A.pcap\",\"size\":3},{\"name\":\"x-B.pcap\",\"size\":3}]}\n";

/// Somebody took one file meanwhile, a pcap or the capture file: the others are fetched, the
/// missing one named, status 1.
#[test]
fn a_file_that_somebody_took_is_named_and_the_others_fetched() {
    let gone_main =
        "{\"ev\":\"error\",\"cmd\":\"fetch\",\"msg\":\"x.scope.pcapng: no such file\"}\n";
    let gone_a = "{\"ev\":\"error\",\"cmd\":\"fetch\",\"msg\":\"x-A.pcap: no such file\"}\n";
    for (taken, fetches) in [
        ("x-A.pcap", [ABC, gone_a, ABC]),
        ("x.scope.pcapng", [gone_main, ABC, ABC]),
    ] {
        let env = CaptureEnv::new();
        let agent = Scripted::serve(
            &env,
            &[
                ("status", RUNNING),
                ("stop", STOPPED_PCAPS),
                ("fetch", fetches[0]),
                ("fetch", fetches[1]),
                ("fetch", fetches[2]),
                ("delete", DELETED),
                ("delete", DELETED),
            ],
        );
        let r = Job::spawn(capture_pcap(&env, "out.scope.pcapng", &["--seconds", "0"])).end();
        assert_eq!(r.code, Some(1), "{taken}: {}", r.stderr);
        let last = r.stderr.lines().last().unwrap();
        assert!(
            last.contains(taken) && last.contains("no longer on the agent"),
            "{taken}: {}",
            r.stderr
        );
        let local = [
            ("x.scope.pcapng", "out.scope.pcapng"),
            ("x-A.pcap", "out-A.pcap"),
            ("x-B.pcap", "out-B.pcap"),
        ];
        for (name, path) in local {
            let there = fs::read(env.path(path)).ok();
            let want = (name != taken).then(|| b"abc".to_vec());
            assert_eq!(there, want, "{taken}: {path}");
            assert!(
                !env.path(&format!("{path}.part")).exists(),
                "{taken}: {path}"
            );
        }
        let cmds = agent.cmds();
        let tail = &cmds[cmds.len() - 5..];
        assert_eq!(
            tail,
            ["fetch", "fetch", "fetch", "delete", "delete"],
            "{taken}"
        );
    }
}

/// A second Ctrl-C while a pcap is fetched: the partial file goes, every copy stays on the agent.
#[test]
fn an_aborted_fetch_keeps_the_agents_copies() {
    let env = CaptureEnv::new();
    let agent = Scripted::serve(
        &env,
        &[
            ("status", RUNNING),
            ("stop", STOPPED_PCAPS),
            ("fetch", ABC),
            // 10 of 100000 bytes, then nothing more.
            ("fetch", "{\"ev\":\"data\",\"size\":100000}\n0123456789"),
        ],
    );
    let mut cmd = capture_pcap(&env, "out.scope.pcapng", &[]);
    start_with(&mut cmd, &ENDING, libc::SIG_DFL);
    let mut job = Job::spawn(cmd);
    job.until("started");
    job.ctrl_c();
    let part = env.path("out-A.pcap.part");
    let deadline = Instant::now() + WAIT;
    while fs::metadata(&part).map_or(0, |m| m.len()) < 10 {
        assert!(Instant::now() < deadline, "no payload of the pcap");
        thread::sleep(Duration::from_millis(10));
    }
    job.ctrl_c();
    let r = job.end();
    assert_eq!(r.code, Some(1), "{}", r.stderr);
    assert!(
        r.stderr.contains("aborted") && r.stderr.contains("stay on the agent"),
        "{}",
        r.stderr
    );
    assert!(!part.exists() && !env.path("out-A.pcap").exists());
    assert!(
        !agent.cmds().contains(&"delete".to_owned()),
        "{:?}",
        agent.cmds()
    );
}
