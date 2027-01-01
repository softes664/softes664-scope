// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The program as its service starts it: a socket pair for its input and output. None of these
//! requests gets as far as a card.

#![cfg(target_os = "linux")]

use std::fs::{self, File};
use std::io::{BufRead as _, BufReader, Read as _, Write as _};
use std::net::Shutdown;
use std::os::fd::OwnedFd;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::Duration;

use scope_core::frame::Net;
use scope_file::traffic::{self, Traffic};
use softes664_traffic_sender::proto::{Answer, read_answer};

/// Longer than any run here; an end that does not come fails the test.
const DEADLINE: Duration = Duration::from_secs(20);

/// The program, killed when a test ends before it does.
struct Program(Child);

impl Drop for Program {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Starts it for the port `lo`, with a configuration file that names one card; gives the end of
/// the caller.
fn start(folder: &tempfile::TempDir) -> (Program, UnixStream) {
    let config = folder.path().join("recorder.conf");
    fs::write(&config, "card=8086:1533 send=launchtime evidence=test\n").unwrap();
    let (caller, own) = UnixStream::pair().unwrap();
    caller.set_read_timeout(Some(DEADLINE)).unwrap();
    let output = OwnedFd::from(own.try_clone().unwrap());
    let child = Command::new(env!("CARGO_BIN_EXE_softes664-traffic-sender"))
        .args(["serve", "--config"])
        .arg(&config)
        .arg("--agent-data")
        .arg(folder.path())
        .arg("--run")
        .arg(folder.path())
        .arg("lo")
        .stdin(OwnedFd::from(own))
        .stdout(output)
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    (Program(child), caller)
}

/// What the program answers to `said`, `hello` first, and its exit status. It closes the connection
/// at its end, while the caller stays.
fn answers(said: &[u8]) -> (Vec<Answer>, Option<i32>) {
    let folder = tempfile::tempdir().unwrap();
    let (mut program, mut caller) = start(&folder);
    caller.write_all(said).unwrap();
    let mut text = Vec::new();
    caller.read_to_end(&mut text).unwrap();
    let lines = text.split_inclusive(|&byte| byte == b'\n');
    let answers = lines.map(|line| read_answer(line.strip_suffix(b"\n").unwrap()).unwrap());
    (answers.collect(), program.0.wait().unwrap().code())
}

/// Asserts that `said` is refused for a cause that holds `word`.
fn assert_refused(said: &[u8], word: &str) {
    let (answers, status) = answers(said);
    let [Answer::Hello { proto: 2, .. }, Answer::Refused { cause }] = &answers[..] else {
        panic!("{answers:?}");
    };
    assert!(cause.contains(word), "{word:?}: {cause}");
    assert_eq!(status, Some(2));
}

/// The request to send a file without a frame out of `port`.
fn prepare(port: &str) -> Vec<u8> {
    let traffic = Traffic {
        net: Net::A,
        speed_mbps: 100,
        periods: 1,
        tool: "scope-traffic 1".to_owned(),
        table_sha256: [1; 32],
        scenario_sha256: None,
        frames: Vec::new(),
    };
    let file = traffic::write(&traffic).unwrap();
    let port = format!(r#"{{"port":"{port}","bytes":{}}}"#, file.len());
    let line = format!("{{\"cmd\":\"prepare\",\"speed_mbps\":100,\"ports\":[{port}]}}\n");
    [line.into_bytes(), file].concat()
}

#[test]
fn a_port_that_cannot_send_is_refused() {
    assert_refused(&prepare("lo"), "lo: this is no PCI network card");
    assert_refused(&prepare("tx9"), "tx9");
}

#[test]
fn a_broken_request_is_refused() {
    assert_refused(b"GET / HTTP/1.1\r\n\r\n", "no command");
    let junk =
        b"{\"cmd\":\"prepare\",\"speed_mbps\":100,\"ports\":[{\"port\":\"lo\",\"bytes\":3}]}\nabc";
    assert_refused(junk, "no traffic file");
}

#[test]
fn a_caller_that_says_no_more_ends_the_program() {
    let folder = tempfile::tempdir().unwrap();
    let (mut program, mut caller) = start(&folder);
    caller.write_all(&prepare("lo")[..20]).unwrap();
    caller.shutdown(Shutdown::Write).unwrap();
    let mut text = String::new();
    caller.read_to_string(&mut text).unwrap();
    assert!(text.contains("refused"), "{text}");
    assert_eq!(program.0.wait().unwrap().code(), Some(2));
}

/// The caller stays and says nothing.
#[test]
fn a_program_that_is_told_to_end_says_so() {
    let folder = tempfile::tempdir().unwrap();
    let (mut program, caller) = start(&folder);
    let mut lines = BufReader::new(caller).lines();
    // From its first line on it heeds the signal.
    assert!(lines.next().unwrap().unwrap().contains("hello"));
    let kill = format!("kill -TERM {}", program.0.id());
    let killed = Command::new("sh").args(["-c", &kill]).status().unwrap();
    assert!(killed.success());
    let last = lines.next().unwrap().unwrap();
    assert!(
        last.contains("refused") && last.contains("told to end"),
        "{last}"
    );
    assert!(lines.next().is_none());
    assert_eq!(program.0.wait().unwrap().code(), Some(2));
}

/// Runs `put-back` on `folder`; gives its exit status and what it says.
fn put_back(folder: &Path) -> (Option<i32>, String) {
    let output = Command::new(env!("CARGO_BIN_EXE_softes664-traffic-sender"))
        .arg("put-back")
        .arg("--run")
        .arg(folder)
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert_eq!(output.stdout, b"");
    let said = String::from_utf8(output.stderr).unwrap();
    (output.status.code(), said)
}

/// A port that is not there is all that this machine can have noted.
#[test]
fn a_put_back_says_how_it_ended() {
    let folder = tempfile::tempdir().unwrap();
    assert_eq!(put_back(folder.path()).0, Some(0));

    let notes = folder.path().join("notes");
    fs::write(&notes, "{\"port\":\"nosuch0\",\"was\":{\"on\":true}}\n").unwrap();
    fs::write(folder.path().join("sending-nosuch0"), "").unwrap();
    let (status, said) = put_back(folder.path());
    assert_eq!(status, Some(0), "{said}");
    assert!(said.contains("nosuch0"), "{said}");
    assert!(!notes.exists() && !folder.path().join("sending-nosuch0").exists());

    fs::write(&notes, "junk\n").unwrap();
    assert_eq!(put_back(folder.path()).0, Some(1));
    assert!(notes.exists());
    fs::remove_file(&notes).unwrap();

    let lock = File::create(folder.path().join("run.lock")).unwrap();
    lock.try_lock().unwrap();
    assert_eq!(put_back(folder.path()).0, Some(1));
    assert_eq!(put_back(&folder.path().join("none")).0, Some(1));
}

#[test]
fn wrong_arguments_are_refused() {
    for arguments in [
        &[][..],
        &["serve"],
        &["serve", "--config", "x", "--agent-data", "y"],
        &["put-back", "tx1"],
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_softes664-traffic-sender"))
            .args(arguments)
            .stdin(Stdio::null())
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(2), "{arguments:?}");
        assert!(output.stdout.is_empty(), "{arguments:?}");
    }
}
