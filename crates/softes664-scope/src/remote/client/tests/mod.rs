// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! Tests of the client: against the server of the agent, through a fake ssh, and against a peer of
//! the test that answers what it likes.

use std::fs;
use std::io::{self, BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, JoinHandle};
use std::time::Instant;

use sha2::{Digest, Sha256};
use tempfile::TempDir;

use super::io::rename_new;
use super::*;
use crate::agent::test_bins;
use crate::remote::fake_ssh::FakeSsh;
use crate::remote::proto::{self, Event, PROTO, Start};
use crate::remote::tunnel::Ssh;
use crate::test_data::{fixed, recordable_card};

mod fetch;
mod follow;
mod open;
mod reserve;
mod session;

fn data(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/data")
        .join(name)
}

fn sha256_hex(b: &[u8]) -> String {
    proto::hex(&Sha256::digest(b))
}

/// The port in the server's `agent.toml`.
const AGENT_PORT: &str = "[[port]]\nname = \"cap0\"\nend_system = \"es-1\"\n\
    network = \"A\"\n";

/// A temp folder for a server: its data folder and a sysfs with the port `cap0` (up).
struct Env {
    dir: TempDir,
}

impl Env {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path();
        fs::create_dir_all(p.join("home")).unwrap();
        fs::create_dir_all(p.join("sys/class/net/cap0")).unwrap();
        fs::write(p.join("sys/class/net/cap0/operstate"), "up\n").unwrap();
        fs::write(p.join("sys/class/net/cap0/card"), fixed(100)).unwrap();
        recordable_card(&p.join("sys/class/net/cap0"));
        Self { dir }
    }

    fn path(&self, rel: &str) -> PathBuf {
        self.dir.path().join(rel)
    }

    /// A server (`agent --config`) on the socket [`Env::socket`], once it serves; its captures
    /// are in `home/captures`.
    fn serve(&self) -> test_bins::Kid {
        test_bins::serve(self.dir.path(), AGENT_PORT, "")
    }

    fn socket(&self) -> PathBuf {
        self.path("agent.sock")
    }

    /// [`FakeSsh::ssh`] in this folder.
    fn ssh(&self, mode: &str, config: Option<&Path>) -> Ssh {
        FakeSsh::new(self.dir.path()).ssh(mode, config)
    }

    /// [`FakeSsh::assert_none_left`] in this folder.
    #[track_caller]
    fn assert_no_ssh_left(&self, count: usize) {
        FakeSsh::new(self.dir.path()).assert_none_left(count);
    }
}

fn start() -> Start {
    let table = CaptureTable::read(&data("tx_100.table.bin")).unwrap();
    Request {
        ports: vec!["cap0".into()],
        ..Request::default()
    }
    .with(&table)
}

fn quick() -> Timeouts {
    Timeouts {
        hello: Duration::from_secs(10),
        answer: Duration::from_secs(15),
        payload: Duration::from_secs(15),
        ..Timeouts::default()
    }
}

/// The agent of the test at the other end of a session's connection.
struct Peer {
    /// Gives the commands it got, once the session has closed the connection.
    thread: JoinHandle<Vec<&'static str>>,
}

impl Peer {
    /// Closes `s` and gives the commands it had sent after `hello`.
    fn commands(self, s: Session) -> Vec<&'static str> {
        drop(s);
        self.thread.join().unwrap()
    }
}

/// A session with a peer that answers `hello` and leaves every other command to `answer`, which
/// writes to the connection what it likes.
fn scripted(
    t: Timeouts,
    mut answer: impl FnMut(&proto::Command, &mut UnixStream) + Send + 'static,
) -> (Session, Peer) {
    let (ours, mut theirs) = UnixStream::pair().unwrap();
    let thread = thread::spawn(move || {
        let mut seen = Vec::new();
        let lines = BufReader::new(theirs.try_clone().unwrap()).lines();
        for line in lines.map_while(Result::ok) {
            let cmd = proto::parse_command(&line).unwrap();
            if cmd == proto::Command::Hello {
                let hello = Event::Hello {
                    version: "0.1.0".into(),
                    proto: PROTO,
                };
                proto::write_event(&mut theirs, &hello).unwrap();
            } else {
                seen.push(cmd.name());
                answer(&cmd, &mut theirs);
            }
        }
        seen
    });
    let cancel = AtomicBool::new(false);
    let s = Session::over(ours, None, "here".into(), t, &cancel).unwrap();
    (s, Peer { thread })
}

/// A session with a peer that gives `answers` in turn, one per command after `hello`.
fn answered(answers: Vec<Event>) -> Session {
    let mut answers = answers.into_iter();
    let (s, _) = scripted(quick(), move |_, to| {
        proto::write_event(to, &answers.next().expect("an answer")).unwrap();
    });
    s
}

/// Sets `flag` after 300 ms.
fn set_soon(flag: &Arc<AtomicBool>) {
    let flag = Arc::clone(flag);
    thread::spawn(move || {
        thread::sleep(Duration::from_millis(300));
        flag.store(true, Ordering::SeqCst);
    });
}
