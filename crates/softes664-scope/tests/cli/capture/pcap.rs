// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! `capture --pcap`: the pcap of each port made beside its recording, and the exit status that says
//! whether every port ended well.

use super::*;

/// The stand-in recorder of `cap0` with the modes `modes`, keeping a copy of its file in `cap0.out`
/// of the env.
pub(super) fn teed(env: &CaptureEnv, modes: &str) -> String {
    format!("cap0={modes},tee:{}", env.path("cap0.out").display())
}

/// `capture --pcap` of `es-1` with the arguments `args` into `out` of the env.
pub(super) fn capture_pcap(env: &CaptureEnv, out: &str, args: &[&str]) -> std::process::Command {
    let mut cmd = env.command();
    cmd.args(["capture", "--host", &env.unix(), "--pcap", "--table"])
        .arg(data().join("tx_100.table.bin"))
        .arg("-o")
        .arg(env.path(out))
        .args(args);
    cmd
}

#[test]
fn the_pcap_is_made_beside_the_recording() {
    let env = CaptureEnv::new();
    let server = env.serve(&teed(&env, "nopace"));
    for (out, pcap) in [
        ("out.scope.pcapng", "out-A.pcap"),
        ("other.bin", "other.bin-A.pcap"),
    ] {
        let r = Job::spawn(capture_pcap(&env, out, &["--seconds", "1"])).end();
        assert_eq!(r.code, Some(0), "{out}: {}", r.stderr);
        let bytes = fs::read(env.path(pcap)).unwrap();
        let line = format!(
            "wrote {}: 2240 frames, {} bytes, sha256 ",
            env.path(pcap).display(),
            bytes.len()
        );
        assert!(r.stdout.contains(&line), "{out}: {}", r.stdout);
        assert!(env.host_files().is_empty(), "{out}: {:?}", env.host_files());
        let src = &scope_file::read(&env.path(pcap)).unwrap().channels[0];
        let recorded = scope_file::pcapng::read(&fs::read(env.path("cap0.out")).unwrap());
        let recorded = &recorded.unwrap().channels[0];
        assert_eq!(src.stamps, recorded.stamps, "{out}");
        assert!(src.data == recorded.data, "{out}: other bytes");
    }
    drop(server);
    env.assert_no_leftovers();
}

/// A file of the set, or its `.part`, that exists: refused before the capture starts.
#[test]
fn an_existing_target_is_refused_before_the_capture_starts() {
    for taken in ["out-A.pcap", "out-A.pcap.part", "out.scope.pcapng"] {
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
    let want = [
        "out-A.pcap",
        "out-A.pcapng.failed",
        "out.capture.json",
        "out.table.bin",
    ];
    assert_eq!(env.outputs(), want, "{}", r.stderr);
    assert!(env.host_files().is_empty(), "{:?}", env.host_files());
}

/// A port that fails during the capture: status 1 with and without `--pcap`, the files fetched.
#[test]
fn a_port_that_fails_during_the_capture_gives_status_1() {
    let env = CaptureEnv::new();
    let _server = env.serve("cap0=exit_after:10");
    let r = Job::spawn(capture_pcap(&env, "out.scope.pcapng", &["--seconds", "2"])).end();
    fails_after_the_fetch(&r, &env, "port cap0 failed: the recorder stopped: ");
    assert_eq!(
        scope_file::read(&env.path("out-A.pcap")).unwrap().channels[0]
            .stamps
            .len(),
        10
    );

    for file in env.outputs() {
        fs::remove_file(env.path(&file)).unwrap();
    }
    let mut cmd = capture(&env, &env.unix());
    cmd.args(["--seconds", "2"]);
    let r = Job::spawn(cmd).end();
    assert_eq!(r.code, Some(1), "{}", r.stderr);
    assert!(r.stdout.contains(": 10 frames"), "{}", r.stdout);
    assert!(!env.path("out-A.pcap").exists());
}

#[test]
fn a_recorder_that_gives_up_at_the_stop_gives_status_1() {
    let env = CaptureEnv::new();
    let _server = env.serve("cap0=idle,no_carrier");
    let r = Job::spawn(capture_pcap(&env, "out.scope.pcapng", &["--seconds", "0"])).end();
    fails_after_the_fetch(&r, &env, "port cap0 failed: the recorder stopped: ");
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

/// Somebody took the recording of B meanwhile: that of A comes, with its pcap, B is named, status 1, and
/// nothing is deleted.
#[test]
fn a_file_that_somebody_took_is_named_and_the_others_fetched() {
    let two = STOPPED.replace(
        "\"recordings\":[",
        "\"recordings\":[{\"name\":\"x-B.pcapng\",\"size\":3},",
    );
    let gone = NO_RECORDING.replace("x-A", "x-B");
    let env = CaptureEnv::new();
    let agent = Scripted::serve(
        &env,
        &[
            ("status", RUNNING),
            ("stop", two.leak()),
            ("fetch", FILE),
            ("fetch", gone.leak()),
            ("fetch", FILE),
        ],
    );
    let r = Job::spawn(capture_pcap(&env, "out.scope.pcapng", &["--seconds", "0"])).end();
    assert_eq!(r.code, Some(1), "{}", r.stderr);
    let last = r.stderr.lines().last().unwrap();
    let missing = "no recording of channel B is on the agent";
    assert!(last.contains(missing), "{last}");
    let want = [
        "out-A.pcap",
        "out-A.pcapng",
        "out.capture.json",
        "out.table.bin",
    ];
    assert_eq!(env.outputs(), want);
    assert_eq!(agent.cmds().last().unwrap(), "fetch");
}

/// A file with the name of the pcap appears during the capture: it is left alone, the recording is here
/// and its copy on the agent deleted, status 1.
#[test]
fn a_pcap_that_cannot_be_made_gives_status_1() {
    let env = CaptureEnv::new();
    let _server = env.serve(FAST);
    let mut job = Job::spawn(capture_pcap(&env, "out.scope.pcapng", &[]));
    job.until("started");
    Client::connect(&env).recorded();
    let pcap = env.path("out-A.pcap");
    fs::write(&pcap, b"keep").unwrap();
    job.ctrl_c();
    let r = job.end();
    assert_eq!(r.code, Some(1), "{}", r.stderr);
    let last = r.stderr.lines().last().unwrap();
    let want = format!("no pcap of channel A: {}: exists", pcap.display());
    assert!(last.ends_with(&want), "{last}");
    assert_eq!(fs::read(&pcap).unwrap(), b"keep");
    assert_eq!(fetched_frames(&env), 2240);
    assert!(r.stdout.contains("out-A.pcapng: 2240 frames"));
    assert!(env.host_files().is_empty(), "{:?}", env.host_files());
}

/// A recording with a damaged block: its pcap has the frames before and stays, and the reason is said.
#[test]
fn the_pcap_of_a_damaged_recording_is_kept() {
    let env = CaptureEnv::new();
    let _server = env.serve("cap0=nopace,bad_block:100");
    let mut job = Job::spawn(capture_pcap(&env, "out.scope.pcapng", &[]));
    job.until("agent: port cap0: ");
    job.ctrl_c();
    let r = job.end();
    assert_eq!(r.code, Some(1), "{}", r.stderr);
    let last = r.stderr.lines().last().unwrap();
    assert!(
        last.contains("out-A.pcap ends early: the recording is damaged after 100 frames"),
        "{last}"
    );
    let pcap = scope_file::read(&env.path("out-A.pcap")).unwrap();
    assert_eq!(pcap.channels[0].stamps.len(), 100);
}
