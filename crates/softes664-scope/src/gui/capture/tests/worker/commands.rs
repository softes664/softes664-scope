// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The user's own commands of a capture, run by the session thread.

use tempfile::TempDir;

use super::*;
use crate::order::Which;

/// A dialog with commands and the folder of its agent; dropped, it kills what still runs.
struct Rig {
    commands: Arc<Commands>,
    m: Machine,
    tmp: TempDir,
}

impl Rig {
    fn new(before: &str, after: &str) -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let mut commands = Commands::new();
        commands.home = Some(tmp.path().into());
        let mut m = Machine::new(Ok(tmp.path().join("mac")));
        m.address = address(tmp.path()).to_string();
        (m.before, m.after) = (before.into(), after.into());
        Self {
            commands: Arc::new(commands),
            m,
            tmp,
        }
    }

    /// The next Connect, until it is connected.
    fn connect(&mut self) -> Worker {
        self.m.connect().unwrap();
        let w = Worker::spawn(
            connector(address(self.tmp.path())),
            self.m.back(),
            Arc::default(),
            Box::new(|| {}),
            Arc::clone(&self.commands),
        );
        until(&w, &mut self.m, Machine::connected);
        w
    }

    /// Waits until no command is at work.
    #[track_caller]
    fn wait(&mut self) {
        let deadline = Instant::now() + LIMIT;
        while self.commands.look().at_work {
            assert!(Instant::now() < deadline, "a command still runs");
            thread::sleep(Duration::from_millis(10));
        }
        self.m.work = false;
    }

    /// Waits until both commands have ended; what they wrote to `log`, below the folder of the captures.
    #[track_caller]
    fn wrote(&mut self, log: &str) -> String {
        self.wait();
        fs::read_to_string(self.tmp.path().join("mac").join(log)).unwrap()
    }
}

impl Drop for Rig {
    fn drop(&mut self) {
        self.commands.kill();
    }
}

/// The second command may cut the link: no recorder writes any more when it starts. The folder of the capture on
/// this computer, `mac`, is there from its start on; the agent's files may be fetched and gone by then.
#[test]
fn the_capture_runs_between_the_two_commands() {
    let list = "ls -A home/captures mac";
    let mut rig = Rig::new(list, list);
    // the agent makes it at its first capture, and a first command that fails prevents that
    fs::create_dir_all(rig.tmp.path().join("home/captures")).unwrap();
    let _server = serve(rig.tmp.path(), "");
    let w = rig.connect();
    start(&w, &mut rig.m);
    let capture = capture_on(rig.tmp.path());
    w.send(rig.m.stop().unwrap());
    until_ended(&w, &mut rig.m);
    let log = rig.wrote(&format!("{capture}/{capture}.commands.log"));
    let parts: Vec<&str> = log.split("$ ").collect();
    let ["", first, second] = parts[..] else {
        panic!("{log}")
    };
    assert!(!first.contains(&capture), "{log}");
    assert!(
        second.contains(&capture) && !second.contains(".rec"),
        "{log}"
    );
    assert_eq!(told(&rig.m), [""; 0]);
    let recording = recording_of(rig.tmp.path(), &capture);
    assert_eq!(rig.m.take_opened(), Some(recording));
}

/// Without a capture the End System is free again, the second command runs and the log is in the folder of
/// the captures.
#[test]
fn no_capture_is_made_when_the_first_command_fails_or_is_cancelled() {
    for (before, says) in [
        (
            "exit 3",
            "The script exit 3 failed: exit status 3. No capture was made.",
        ),
        (
            "sleep 60",
            "The script sleep 60 was cancelled. No capture was made.",
        ),
    ] {
        let mut rig = Rig::new(before, "echo off");
        let _server = serve(rig.tmp.path(), "");
        let w = rig.connect();
        rig.m.choose_end_system("es-1");
        rig.m
            .set_table(ChosenTable::here(&data("tx_100.table.bin")));
        w.send(rig.m.start().unwrap());
        if before != "exit 3" {
            until(&w, &mut rig.m, |m| m.back().own.is_some());
            // the reservation is kept as long as the command takes
            while !matches!(w.recv_timeout(LIMIT).unwrap(), Report::Heard(_)) {}
            rig.commands.cancel(Which::Before);
        }
        until(&w, &mut rig.m, |m| m.phase == Phase::Ready);
        let log = rig.wrote("commands.log");
        assert_eq!(log, format!("$ {before}\n$ echo off\noff\n"));
        assert_eq!(told(&rig.m), [""; 0]);
        assert_eq!(rig.commands.look().popup.unwrap().told, [says]);
        let status = other_client(rig.tmp.path()).status(None).unwrap();
        assert!(status.captures.is_empty() && status.last.is_empty());
        assert_eq!(status.reservations, []);
    }
}

/// The agent refuses the start after the first command: the second runs. Without a first one nothing was
/// switched on, and none runs.
#[test]
fn after_a_refused_start_the_second_command_runs_when_the_first_has() {
    for before in ["echo on", ""] {
        let mut rig = Rig::new(before, "echo off; touch ran");
        let refused = ("start", line(&Event::error("start", "port cap0: no")));
        let script = [greeting(None), vec![held("reserve"), refused, released()]].concat();
        let peer = scripted(rig.tmp.path(), script);
        let w = rig.connect();
        rig.m
            .set_table(ChosenTable::here(&data("tx_100.table.bin")));
        w.send(rig.m.start().unwrap());
        until(&w, &mut rig.m, |m| m.phase == Phase::Ready);
        assert_eq!(texts_of(&rig.m.refusal), ["Port cap0: no."]);
        let ran = rig.tmp.path().join("ran");
        if before.is_empty() {
            rig.wait();
            assert!(!ran.exists());
        } else {
            let log = rig.wrote("commands.log");
            assert_eq!(log, "$ echo on\non\n$ echo off; touch ran\noff\n");
        }
        w.leave();
        peer.join().unwrap();
    }
}
