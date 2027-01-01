// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! Ctrl-C while an agent behind the fake ssh says nothing more, as over a stalled link.

use super::*;

/// The longest an abort may take here, well before an answer that does not come is given up.
const SOON: Duration = Duration::from_secs(3);

/// `capture --speed 100` through ssh.
fn command(env: &CaptureEnv) -> std::process::Command {
    let mut cmd = env.command();
    cmd.args(["capture", "--host", &env.ssh(), "-o"])
        .arg(env.path("out.scope.pcapng"))
        .args(["--speed", "100"]);
    cmd
}

/// Sends the Ctrl-C that ends `job`, which then leaves nothing here and deletes nothing there;
/// its stderr.
#[track_caller]
fn aborted(env: &CaptureEnv, agent: &Scripted, job: Job, at: &str) -> String {
    let t0 = Instant::now();
    job.ctrl_c();
    let r = job.end();
    let took = t0.elapsed();
    assert!(took < SOON, "{at}: {took:?}, {}", r.stderr);
    assert_eq!(r.code, Some(1), "{at}: {}", r.stderr);
    // the table is kept from the start on
    let left: Vec<String> = env.outputs();
    assert!(left.iter().all(|f| f == "out.table.bin"), "{at}: {left:?}");
    assert!(!agent.cmds().contains(&"delete".to_owned()), "{at}");
    env.assert_no_leftovers();
    r.stderr
}

#[test]
fn ctrl_c_before_the_start_is_not_held_and_starts_nothing() {
    // After a `reserve` the end of the connection ends what the agent gives then.
    for silent in ["list", "reserve"] {
        let env = CaptureEnv::new();
        let agent = Scripted::serve(&env, &[(silent, "")]);
        let job = Job::spawn(command(&env));
        agent.until(silent);
        let said = aborted(&env, &agent, job, silent);
        assert!(said.contains("aborted"), "{silent}: {said}");
        assert_eq!(agent.cmds().last().unwrap(), silent, "nothing after it");
    }
}

/// The `start` waits in the agent, behind a slow stop for example. The reservation ends with the
/// connection, and so does a capture that starts all the same.
#[test]
fn ctrl_c_while_the_start_waits_is_not_held() {
    let env = CaptureEnv::new();
    let agent = Scripted::serve(&env, &[("start", "")]);
    let job = Job::spawn(command(&env));
    agent.until("start");
    let said = aborted(&env, &agent, job, "start");
    let words = "aborted; if a capture has started, the agent ends it within about a minute and \
                 keeps its files";
    assert!(said.contains(words), "{said}");
    assert_eq!(agent.cmds().last().unwrap(), "start", "nothing after it");
}

/// In the reservation of `reserve` a capture would go on after its client: the first Ctrl-C waits
/// for the start and stops the capture, the second one ends the wait.
#[test]
fn ctrl_c_while_a_start_waits_in_a_reservation_leaves_no_capture() {
    let later = format!("{LATER}{STARTED}").leak();
    let answers = [("start", &*later), ("status", RUNNING), ("stop", STOPPED)];
    let begin = || {
        let env = CaptureEnv::new();
        let agent = Scripted::serve(&env, &answers);
        let mut cmd = command(&env);
        cmd.env("SCOPE_RESERVATION", "b-7");
        let mut job = Job::spawn(cmd);
        agent.until("start");
        job.ctrl_c();
        job.until("Ctrl-C: stopping");
        (env, agent, job)
    };
    let (env, agent, job) = begin();
    agent.go_on.store(true, Ordering::SeqCst);
    let r = job.end();
    assert_eq!(r.code, Some(0), "{}", r.stderr);
    let to_stop = ["hello", "list", "start", "status", "stop"];
    assert_eq!(agent.cmds(), [&to_stop[..], &WAY_HOME[1..]].concat());
    env.assert_no_leftovers();

    let (env, agent, job) = begin();
    let said = aborted(&env, &agent, job, "start");
    let words = "aborted; if a capture has started, it lasts as long as the reservation b-7";
    assert!(said.contains(words), "{said}");
    assert_eq!(agent.cmds().last().unwrap(), "start", "nothing after it");
}

#[test]
fn a_second_ctrl_c_is_not_held_wherever_the_fetch_waits() {
    for (at, answer, copied) in [
        ("before data", "", 0),
        ("in the payload", "{\"ev\":\"data\",\"size\":3}\na", 1),
        ("before done", "{\"ev\":\"data\",\"size\":3}\nabc", 3),
    ] {
        let env = CaptureEnv::new();
        let agent = Scripted::serve(
            &env,
            &[("status", RUNNING), ("stop", STOPPED), ("fetch", answer)],
        );
        let mut job = Job::spawn(capture(&env, &env.ssh()));
        job.until("started");
        job.ctrl_c();
        agent.until("fetch");
        // what the agent gave has arrived
        let part = env.path("out.capture.json.part");
        let deadline = Instant::now() + WAIT;
        while fs::metadata(&part).map_or(0, |m| m.len()) < copied {
            assert!(Instant::now() < deadline, "{at}: no payload");
            thread::sleep(Duration::from_millis(10));
        }
        let said = aborted(&env, &agent, job, at);
        let words = "aborted; the files of x stay on the agent";
        assert!(said.contains(words), "{at}: {said}");
    }
}

/// The capture has ended: a second Ctrl-C ends the wait for `released`, and the files stay.
#[test]
fn a_second_ctrl_c_ends_the_wait_for_the_release() {
    let env = CaptureEnv::new();
    let agent = Scripted::serve(
        &env,
        &[("status", RUNNING), ("stop", STOPPED), ("release", "")],
    );
    let mut job = Job::spawn(capture(&env, &env.ssh()));
    job.until("started");
    job.ctrl_c();
    agent.until("release");
    let said = aborted(&env, &agent, job, "release");
    let words = "aborted; the files of x stay on the agent";
    assert!(said.contains(words), "{said}");
}
