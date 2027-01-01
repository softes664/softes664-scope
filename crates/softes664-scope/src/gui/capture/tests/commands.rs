// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The commands of a capture with a real `sh`; what the session's thread reports is handed in.

use std::process::Command;
use std::thread::sleep;
use std::time::Duration;

use tempfile::TempDir;

use super::*;
use crate::gui::capture::commands::{Commands, Folder, Look, Popup, folder};
use crate::order::Which;

/// The longest wait for what has to come.
const DEADLINE: Duration = Duration::from_secs(20);

/// Longer than two turns of the thread: what has not happened by then does not happen.
const A_WHILE: Duration = Duration::from_millis(300);

/// The commands of [`CAPTURE`], in a home folder of their own; dropped, it kills what still runs.
struct Rig {
    commands: Arc<Commands>,
    home: TempDir,
    log: PathBuf,
}

impl Rig {
    /// `change` shortens a time.
    fn new(change: impl FnOnce(&mut Commands)) -> Self {
        let home = tempfile::tempdir().unwrap();
        let mut commands = Commands::new();
        commands.home = Some(home.path().into());
        change(&mut commands);
        Self {
            commands: Arc::new(commands),
            log: home.path().join("captures/commands.log"),
            home,
        }
    }

    /// The End System is reserved for a capture with these commands.
    fn begin(&self, before: &str, after: &str) {
        let [before, after] = [before, after].map(|line| Some(line.to_owned()));
        self.commands.begin(before, after, self.log.clone());
    }

    /// Waits for the end of the first command; whether the capture may start.
    fn ready(&self) -> bool {
        self.until("the first command", || self.commands.may_start().is_some());
        self.commands.may_start().unwrap()
    }

    /// The capture has ended; `waits`: a recorder may still run.
    fn stopped(&self, waits: bool) {
        let mut finished = finished(5, &[]);
        finished.waits = waits.then(|| "a recorder still runs".to_owned());
        self.commands.on(&Report::Stopped(finished));
    }

    fn log(&self) -> String {
        fs::read_to_string(&self.log).unwrap_or_default()
    }

    /// Waits until the log has the line `line`.
    fn wrote(&self, line: &str) {
        self.until(line, || self.log().lines().any(|l| l == line));
    }

    fn until(&self, what: &str, is_so: impl Fn() -> bool) {
        let began = Instant::now();
        while !is_so() {
            let look = self.commands.look();
            let late = began.elapsed() > DEADLINE;
            assert!(!late, "{what}: {look:?}, log: {}", self.log());
            sleep(Duration::from_millis(10));
        }
    }

    /// The popup, which is there.
    fn popup(&self) -> Popup {
        self.commands.look().popup.expect("a popup")
    }

    /// Waits until both commands have ended; what there is to tell then.
    fn told(&self) -> Vec<String> {
        self.until("the end of the commands", || !self.commands.look().at_work);
        let popup = self.commands.look().popup;
        assert!(
            popup.as_ref().is_none_or(|p| p.lasts.is_none()),
            "{popup:?}"
        );
        popup.map_or_else(Vec::new, |p| p.told)
    }

    /// The script `name` in the home folder, written by a process of its own: a file that this one still
    /// has open, in a child that another test starts, could not be executed.
    fn script(&self, name: &str, body: &str) -> PathBuf {
        let path = self.home.path().join(name);
        let made = Command::new("sh")
            .args([
                "-c",
                r#"printf '#!/bin/sh\n%s\n' "$2" > "$1" && chmod +x "$1""#,
            ])
            .arg("sh")
            .arg(&path)
            .arg(body)
            .status();
        assert!(made.unwrap().success());
        path
    }
}

impl Drop for Rig {
    fn drop(&mut self) {
        self.commands.kill();
    }
}

/// What the first command leaves in the background goes on and holds up nothing. Its output is beside the
/// recordings from the start of the capture on.
#[test]
fn the_capture_begins_after_the_first_command_and_the_second_after_the_capture() {
    let mut rig = Rig::new(|_| {});
    let left = "(sleep 1; touch left) & echo one; echo two >&2";
    rig.begin(left, "echo three");
    assert!(rig.ready());
    let mut place = Place::under(rig.home.path().join("captures"));
    place.ready(CAPTURE).unwrap();
    rig.log = place.commands_log();
    rig.commands.on(&Report::Kept(place));
    rig.commands.cancel(Which::Before);
    assert_eq!(rig.commands.look().popup, None);
    rig.stopped(true);
    sleep(A_WHILE);
    let first = format!("$ {left}\none\ntwo\n");
    assert_eq!(rig.log(), first, "a recorder may still need the link");
    assert!(rig.commands.look().at_work);
    rig.stopped(false);
    assert_eq!(rig.told(), [""; 0]);
    assert_eq!(rig.log(), format!("{first}$ echo three\nthree\n"));
    let left = rig.home.path().join("left");
    rig.until("what was left running", || left.exists());
}

#[test]
fn a_script_runs_in_its_own_folder() {
    let rig = Rig::new(|_| {});
    let dir = rig.home.path().join("my tests");
    fs::create_dir(&dir).unwrap();
    fs::write(dir.join("beside"), "found\n").unwrap();
    let script = rig.script("my tests/test.sh", "cat beside");
    rig.begin(&format!("'{}'", script.display()), "true");
    rig.wrote("found");
}

#[test]
fn the_folder_goes_by_the_first_word() {
    let of = |dir: &str| Folder::Of(dir.into());
    for (line, expected) in [
        ("/opt/es-1/test.sh sabre 100", of("/opt/es-1")),
        ("~/work/es-1/test.sh sabre 100", of("/h/me/work/es-1")),
        ("/usr/bin/python3 ~/a.py", of("/usr/bin")),
        (r#"~/"my tests"/test.sh"#, of("/h/me/my tests")),
        (r"~/my\ tests/test.sh", of("/h/me/my tests")),
        (r#""/opt/my tests/test.sh""#, of("/opt/my tests")),
        ("'/opt/my tests/test.sh';ls", of("/opt/my tests")),
        ("./test.sh", Folder::Relative),
        ("  es-1/test.sh", Folder::Relative),
        (r#""~/my tests/test.sh""#, Folder::Relative),
        ("make test", Folder::Home),
        ("python3 ~/work/es-1/test.py", Folder::Home),
        ("cd ~/work/es-1 && ./test.sh", Folder::Home),
        ("$DIR/test.sh", Folder::Home),
        ("X=1 ~/work/es-1/test.sh", Folder::Home),
        ("X=/opt/es-1 make", Folder::Home),
        ("~alice/test.sh", Folder::Home),
        ("'/opt/test.sh", Folder::Home),
    ] {
        let found = folder(line, Some(Path::new("/h/me")));
        assert_eq!(found, expected, "{line}");
    }
}

/// The popup is there from the start of a script on, shows what it writes while it runs, and goes when it has ended
/// well. The second one begins with a terminal of its own.
#[test]
fn the_popup_shows_a_script_while_it_runs() {
    let rig = Rig::new(|_| {});
    let body =
        |to| format!("echo $PYTHONUNBUFFERED; echo {to}; until [ -e {to} ]; do sleep 0.05; done");
    let on = rig.script("on.sh", &body("one"));
    let off = rig.script("off.sh", &body("two"));
    let lines = [on, off].map(|path| format!("{} 100", path.display()));
    rig.begin(&lines[0], &lines[1]);
    let mut number = 0;
    for (which, name, line, word) in [
        (Which::Before, "on.sh", &lines[0], "one"),
        (Which::After, "off.sh", &lines[1], "two"),
    ] {
        let text = format!("$ {line}\n1\n{word}\n");
        rig.until(word, || {
            let popup = rig.popup();
            assert!(popup.terminal.text.starts_with(&format!("$ {line}\n")));
            *popup.terminal.text == *text
        });
        let popup = rig.popup();
        assert_eq!((popup.which, popup.name.as_str()), (which, name));
        assert!(popup.lasts.is_some() && !popup.ending && popup.told.is_empty());
        assert!(popup.terminal.number > number);
        number = popup.terminal.number;
        fs::write(rig.home.path().join(word), "").unwrap();
        if which == Which::Before {
            assert!(rig.ready());
            assert_eq!(rig.commands.look().popup, None);
            rig.stopped(false);
        }
    }
    assert_eq!(rig.told(), [""; 0]);
}

/// No capture is made then, and the second command runs all the same, in the same terminal.
#[test]
fn after_a_failure_the_popup_stays_until_it_is_closed() {
    let rig = Rig::new(|_| {});
    let on = rig
        .script("on.sh", "printf 'no route'; exit 3")
        .display()
        .to_string();
    rig.begin(&on, "/no/such/folder/off.sh");
    assert!(!rig.ready());
    let told = rig.told();
    let expected = [
        "The script on.sh failed: exit status 3. No capture was made.",
        "The script off.sh failed: command not found.",
    ];
    assert_eq!(told, expected);
    let text = format!("$ {on}\nno route\n$ /no/such/folder/off.sh\n");
    assert_eq!(*rig.popup().terminal.text, *text);
    rig.commands.close();
    assert_eq!(rig.commands.look(), Look::default());

    rig.commands
        .begin(Some("exit 1".into()), None, rig.log.clone());
    assert_eq!(
        rig.told(),
        ["The script failed: exit status 1. No capture was made."]
    );
}

#[test]
fn a_cancelled_script_may_put_things_back() {
    let rig = Rig::new(|_| {});
    let line = "trap 'sleep 0.5; echo put back; exit 1' TERM; echo begun; \
                while :; do sleep 0.1; done";
    rig.begin(line, "echo off");
    rig.wrote("begun");
    assert_eq!(rig.commands.may_start(), None);
    // not the one that the popup shows
    rig.commands.cancel(Which::After);
    assert!(!rig.popup().ending);
    rig.commands.cancel(Which::Before);
    assert!(rig.popup().ending);
    assert_eq!(rig.commands.may_start(), Some(false));
    let name = "trap 'sleep 0.5; echo put back; exit 1' …";
    let told = format!("The script {name} was cancelled. No capture was made.");
    assert_eq!(rig.told(), [told]);
    let log = rig.log();
    assert!(log.ends_with("put back\n$ echo off\noff\n"), "{log}");
}

/// The line's own `sh` goes with the SIGTERM, the script it has started does not.
#[test]
fn a_cancel_kills_a_script_that_does_not_end() {
    let kill_after = Duration::from_secs(1);
    let rig = Rig::new(|c| c.kill_after = kill_after);
    let hangs = "trap '' TERM; echo begun; while :; do sleep 0.1; done";
    let script = rig.script("hang.sh", hangs).display().to_string();
    rig.commands
        .begin(None, Some(format!("{script}; echo over")), rig.log.clone());
    rig.stopped(false);
    rig.wrote("begun");
    let cancelled = Instant::now();
    rig.commands.cancel(Which::After);
    sleep(A_WHILE);
    assert!(rig.popup().ending && rig.popup().lasts.is_some());
    assert_eq!(rig.told().len(), 1);
    assert!(cancelled.elapsed() >= kill_after);
    assert_eq!(rig.log(), format!("$ {script}; echo over\nbegun\n"));
}

#[test]
fn without_a_session_the_capture_has_ended_after_a_time() {
    let away = Duration::from_secs(1);
    let rig = Rig::new(|c| c.away = away);
    let c = &rig.commands;
    rig.begin("echo on", "echo off");
    assert!(rig.ready());
    let began = Instant::now();
    while began.elapsed() < away + A_WHILE {
        c.on(&Report::Heard(Steady::now()));
        sleep(Duration::from_millis(20));
    }
    let session = c.session();
    sleep(away + A_WHILE);
    assert_eq!(rig.log(), "$ echo on\non\n");
    drop(session);
    assert_eq!(rig.told(), [""; 0]);
    rig.wrote("off");
}
