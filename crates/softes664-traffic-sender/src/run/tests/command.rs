// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The command `softes664-scope send` and this program, on the simulated machine.

use std::fs;
use std::io::{self, BufRead as _, BufReader};
use std::os::unix::net::{UnixListener, UnixStream};
use std::process::{Child, Stdio};
use std::time::Instant;

use super::*;
use crate::sim::stage::Output;

/// The command, killed when a test ends before it does.
struct Send(Child);

impl Drop for Send {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// What is said to the command, which the stage hears too: its reactions follow it.
struct Said(UnixStream, Output);

impl Write for Said {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.write_all(bytes)?;
        self.1.write_all(bytes)?;
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Has the command `program` send both files, as a script does, to this program on `stage`; gives its
/// exit status, what it says and the records.
fn send(program: &str, mut stage: Stage) -> (Option<i32>, Vec<String>, [Option<String>; 2]) {
    let folder = tempfile::tempdir().unwrap();
    let path = |name: &str| folder.path().join(name);
    for (name, file) in ["a", "b"].iter().zip(files()) {
        fs::write(path(name), scope_file::traffic::write(&file).unwrap()).unwrap();
    }
    let listener = UnixListener::bind(path("s")).unwrap();
    let child = std::process::Command::new(program)
        .args("send --speed 100 --socket s --file tx1 a ra --file tx2 b rb".split(' '))
        .current_dir(folder.path())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut child = Send(child);
    listener.set_nonblocking(true).unwrap();
    let begin = Instant::now();
    let stream = loop {
        match listener.accept() {
            Ok((stream, _)) => break stream,
            Err(error) => assert!(begin.elapsed() < 20 * SECOND, "{error}"),
        }
        thread::sleep(10 * MS);
    };
    stream.set_nonblocking(false).unwrap();

    let mut words = child.0.stdin.take().unwrap();
    let lines = BufReader::new(child.0.stdout.take().unwrap()).lines();
    let script = thread::spawn(move || {
        let answer = |line: io::Result<String>| {
            let line = line.unwrap();
            if line == "ready" {
                writeln!(words, "begin").unwrap();
            } else if line.starts_with("sent B") {
                writeln!(words, "end").unwrap();
            }
            line
        };
        lines.map(answer).collect::<Vec<String>>()
    });
    // Slow enough for the answers of the other program.
    stage.pace = Some(20);
    let run = tempfile::tempdir().unwrap();
    let input = Input::new(stream.try_clone().unwrap());
    let mut said = Said(stream, stage.output.clone());
    let end = stage.serve_on(run.path(), Some(CONFIG), input, &mut said);
    assert_eq!(end.left, Vec::<String>::new());
    drop(said);
    let status = child.0.wait().unwrap().code();
    let records = ["ra", "rb"].map(|name| fs::read_to_string(path(name)).ok());
    (status, script.join().unwrap(), records)
}

/// The value of the field `name` of `line`, a line of the command or a record.
#[track_caller]
fn field<'a>(line: &'a str, name: &str) -> &'a str {
    let mut fields = line
        .split_ascii_whitespace()
        .filter_map(|field| field.split_once('='));
    let value = fields.find_map(|(other, value)| (other == name).then_some(value));
    value.unwrap_or_else(|| panic!("no {name}: {line}"))
}

/// `line` with `N` for the values that depend on the moments of a run, which have to be possible ones.
#[track_caller]
fn without_moments(line: &str) -> String {
    let least = field(line, "least_ahead_us");
    let least_us: i64 = least.parse().unwrap();
    // The lead is 0.4 s.
    assert!((399_000..=400_001).contains(&least_us), "{line}");
    let mut line = line.replacen(&format!("least_ahead_us={least}"), "least_ahead_us=N", 1);
    for name in ["first", "again", "begin_raw_ns", "file_sha256"] {
        if line.contains(&format!(" {name}=")) {
            let value = format!(" {name}={}", field(&line, name));
            line = line.replacen(&value, &format!(" {name}=N"), 1);
        }
    }
    line
}

/// Run by hand after a change of what the two say to each other, with the built command.
#[test]
#[ignore = "needs the program softes664-scope, its path in SCOPE_SEND_PROGRAM"]
fn the_command_send_and_this_program() {
    let program = std::env::var("SCOPE_SEND_PROGRAM").expect("SCOPE_SEND_PROGRAM");
    let record = |network: &str, end: &str| {
        let begin = format!("softes664-sent/2 network={network} file_sha256=N frames=800");
        format!("{begin} {end}\n")
    };
    let (status, said, records) = send(&program, Stage::new());
    let said: Vec<String> = said
        .iter()
        .map(|line| {
            let is_sent = line.starts_with("sent ");
            if is_sent {
                without_moments(line)
            } else {
                line.clone()
            }
        })
        .collect();
    let good = [
        "ready",
        "begun",
        "sent A frames=800 sent=800 least_ahead_us=N",
        "sent B frames=800 sent=800 least_ahead_us=N",
        "ended",
    ];
    assert_eq!((status, &said[..]), (Some(0), &good.map(str::to_owned)[..]));
    let [Some(a), Some(b)] = &records else {
        panic!("{records:?}")
    };
    for (line, network) in [(a, "A"), (b, "B")] {
        let end = "sent=800 least_ahead_us=N begin_raw_ns=N fault=none";
        assert_eq!(without_moments(line), record(network, end));
    }
    assert_eq!(field(a, "begin_raw_ns"), field(b, "begin_raw_ns"));
    assert_ne!(field(a, "file_sha256"), field(b, "file_sha256"));

    let mut stage = Stage::new();
    stage.host.port("tx2").wire.refuses = vec![119];
    let (status, said, _) = send(&program, stage);
    assert_eq!(status, Some(1));
    // Those behind the refused one had to wait for its time, and still were with the card before theirs.
    let (begin, end) = (
        "sent B frames=800 sent=799 least_ahead_us=",
        " fault=late first=120",
    );
    assert!(
        said[3].starts_with(begin) && said[3].ends_with(end),
        "{}",
        said[3]
    );
}

/// A cut of 1 s, and the same with a count that cannot be read any more after it.
#[test]
#[ignore = "needs the program softes664-scope, its path in SCOPE_SEND_PROGRAM"]
fn the_command_send_and_a_cut() {
    let program = std::env::var("SCOPE_SEND_PROGRAM").expect("SCOPE_SEND_PROGRAM");
    let one_cut = || {
        Stage::new()
            .on("begun", SECOND, |stage| stage.host.cut("tx1"))
            .on("begun", 2 * SECOND, |stage| stage.host.join_at_once("tx1"))
    };
    let (status, said, records) = send(&program, one_cut());
    let line = &said[2];
    let sent = field(line, "sent");
    let form = format!("sent A frames=800 sent={sent} least_ahead_us=N fault=link first=N again=N");
    assert_eq!((status, without_moments(line)), (Some(1), form));
    let [first, again]: [u64; 2] =
        ["first", "again"].map(|name| field(line, name).parse().unwrap());
    // The frames in the card at the cut are lost too, 0.4 s of them.
    let missing = 800 - sent.parse::<u64>().unwrap();
    assert!(
        (again - first..=again - first + 100).contains(&missing),
        "{line}"
    );
    let of_a = records[0].as_ref().unwrap();
    for name in [
        "frames",
        "sent",
        "least_ahead_us",
        "fault",
        "first",
        "again",
    ] {
        assert_eq!(field(of_a, name), field(line, name));
    }
    assert!(records[1].as_ref().unwrap().ends_with(" fault=none\n"));

    let stage = one_cut().on("begun", 3_600 * MS, |stage| {
        stage.host.port("tx1").unread = Some(crate::sim::Unread::Count);
    });
    let (status, said, records) = send(&program, stage);
    let line = "sent A frames=800 sent=unknown least_ahead_us=N fault=link,count first=N again=N";
    assert_eq!((status, &*without_moments(&said[2])), (Some(1), line));
    assert!(records[0].is_none() && records[1].is_some());
}
