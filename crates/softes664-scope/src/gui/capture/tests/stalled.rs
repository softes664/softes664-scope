// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The window with a session through the fake ssh whose agent says nothing more from some point on,
//! as over a stalled link: Cancel, Disconnect and the end of the viewer end it all the same.
//! And an agent that is only late: what it was asked to do still reaches it.

use std::io::{BufRead as _, BufReader, Write as _};
use std::os::unix::net::UnixListener;
use std::sync::Mutex;
use std::thread;

use egui_kittest::Harness;

use super::live::{Live, act, click, copies, here, live, machine, reply, until};
use super::worker::{LIMIT, line, said};
use super::*;
use crate::gui::capture::form::Action;
use crate::gui::capture::words;
use crate::remote::fake_ssh::FakeSsh;
use crate::remote::proto::{self, Event};

/// The longest the end of a session may take here: more than the 5 s that a quit waits at most,
/// also on a busy machine, and well before the times that the parts of a file and the
/// answers that do not come are waited for.
const SOON: Duration = Duration::from_secs(15);

/// The recording of the capture, which has no note.
const BYTES: &[u8] = b"file";

/// Where the agent falls silent: it has answered `cmd` as often as `before` says, and gives
/// `bytes` the next time, of which `copied` are of a file.
#[derive(Debug, Clone, Copy)]
struct Stall {
    cmd: &'static str,
    before: usize,
    bytes: &'static str,
    copied: u64,
    /// It is not silent for good but gives its answer once the viewer quits.
    late: bool,
}

const fn at(cmd: &'static str, before: usize) -> Stall {
    Stall {
        cmd,
        before,
        bytes: "",
        copied: 0,
        late: false,
    }
}

/// The three waits of the `fetch` of the recording, the second one: for `data`, for more of the file and
/// for `done`.
const FETCH: [Stall; 3] = [
    at("fetch", 1),
    Stall {
        bytes: "{\"ev\":\"data\",\"size\":4}\nf",
        copied: 1,
        ..at("fetch", 1)
    },
    Stall {
        bytes: "{\"ev\":\"data\",\"size\":4}\nfile",
        copied: 4,
        ..at("fetch", 1)
    },
];

/// What the dialog has on the agent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Had {
    Nothing,
    /// A capture that a former run lost.
    Running,
    /// A capture of its own, whose minute is over.
    Ended,
}

/// The dialog on an agent that stalls.
struct Stalled {
    dir: tempfile::TempDir,
    stall: Stall,
    ssh: FakeSsh,
    /// The commands the agent got.
    got: Arc<Mutex<Vec<String>>>,
    h: Harness<'static, Live>,
}

/// What the agent answers to `cmd` when the dialog `had` this on it.
fn answer_to(cmd: &serde_json::Value, had: Had) -> Vec<u8> {
    use sha2::Digest as _;
    match cmd["cmd"].as_str().unwrap() {
        "resume" if had == Had::Ended => line(&Event::error("resume", "not held")),
        "status" if had != Had::Running => line(&Event::Status {
            captures: Vec::new(),
            last: Vec::new(),
            reservations: Vec::new(),
            max_capture_mb: 2000,
            owed: Vec::new(),
        }),
        "fetch" if cmd["file"] == RECORDING => {
            let size = BYTES.len() as u64;
            let sha256 = proto::hex(&sha2::Sha256::digest(BYTES));
            let (data, done) = (Event::Data { size }, Event::Done { sha256 });
            [line(&data), BYTES.to_vec(), line(&done)].concat()
        }
        _ => reply(cmd),
    }
}

/// Waits for the end of the viewer, which sets the flag of Cancel first, and a little longer: a
/// connection closed at once is closed by then.
fn after_the_quit(cancel: &AtomicBool) {
    let deadline = Instant::now() + LIMIT;
    while !cancel.load(Ordering::SeqCst) && Instant::now() < deadline {
        thread::sleep(Duration::from_millis(5));
    }
    thread::sleep(Duration::from_millis(100));
}

impl Stalled {
    /// The dialog connects to an agent on which it `had` this.
    fn new(stall: Stall, had: Had) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let listener = UnixListener::bind(dir.path().join("agent.sock")).unwrap();
        let got = Arc::new(Mutex::new(Vec::new()));
        let seen = Arc::clone(&got);
        let mut h = live(dir.path());
        let quits = Arc::clone(&h.state().d.cancel);
        // Ends with the connection.
        thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let lines = BufReader::new(stream.try_clone().unwrap()).lines();
            let mut silent = false;
            for text in lines.map_while(Result::ok) {
                let cmd: serde_json::Value = serde_json::from_str(&text).unwrap();
                let name = cmd["cmd"].as_str().unwrap();
                let stalls = name == stall.cmd && count(&seen, name) == stall.before;
                seen.lock().unwrap().push(name.to_owned());
                if silent {
                    continue;
                }
                silent = stalls && !stall.late;
                if stalls && stall.late {
                    after_the_quit(&quits);
                }
                let bytes = if silent {
                    stall.bytes.into()
                } else {
                    answer_to(&cmd, had)
                };
                // the client may have gone
                let _ = stream.write_all(&bytes);
            }
        });
        let ssh = FakeSsh::new(dir.path());
        let d = &mut h.state_mut().d;
        d.m.connect().unwrap();
        if had == Had::Ended {
            d.m.choose_end_system("es-1");
            begun(&mut d.m);
            let place = Place::under(dir.path().join("mac"));
            d.m.on(Report::Kept(place));
            d.m.on(Report::Failed(Vec::new()));
            d.m.connect().unwrap();
        }
        let tunnel = ssh.clone();
        d.worker = Some(Worker::spawn(
            Box::new(move |cancel| tunnel.open(cancel)),
            d.m.back(),
            Arc::clone(&d.cancel),
            Box::new(|| {}),
            Arc::clone(&d.commands),
        ));
        Self {
            dir,
            stall,
            ssh,
            got,
            h,
        }
    }

    /// Draws until the dialog waits for the answer that does not come, and has what came of it.
    #[track_caller]
    fn reach(&mut self) {
        let Stall {
            cmd,
            before,
            copied,
            ..
        } = self.stall;
        let first = ["resume", "list", "status", "files"].contains(&cmd);
        if !first || before > 0 {
            until(&mut self.h, "connected", |h| machine(h).connected());
        }
        match cmd {
            "reserve" | "start" => {
                let table = ChosenTable::here(&data("tx_100.table.bin"));
                self.h.state_mut().d.m.set_table(table);
                act(&mut self.h, Action::Start);
            }
            "stop" | "release" | "fetch" | "delete" => act(&mut self.h, Action::Stop),
            _ => {}
        }
        let got = Arc::clone(&self.got);
        until(&mut self.h, cmd, |_| count(&got, cmd) > before);
        let dir = self.dir.path().to_owned();
        let here = |_: &Harness<'_, Live>| copied == 0 || copies(&dir) == [copied];
        until(&mut self.h, "the bytes", here);
        if cmd == "files" {
            // its Cancel is another button than that of the Connect
            until(&mut self.h, "the copy", |h| {
                matches!(machine(h).phase, Phase::Fetching { .. })
            });
        }
    }

    fn got(&self, cmd: &str) -> bool {
        count(&self.got, cmd) > 0
    }
}

/// How often `cmd` came.
fn count(got: &Mutex<Vec<String>>, cmd: &str) -> usize {
    let got = got.lock().unwrap();
    got.iter().filter(|c| *c == cmd).count()
}

/// Runs `test` for all of `cases` at once: some wait for seconds.
fn each<T: Copy + Send>(cases: &[T], test: impl Fn(T) + Sync) {
    let test = &test;
    thread::scope(|s| {
        for &case in cases {
            s.spawn(move || test(case));
        }
    });
}

#[track_caller]
fn assert_soon(since: Instant, what: &str) {
    let took = since.elapsed();
    assert!(took < SOON, "{what}: {took:?}");
}

#[test]
fn cancel_is_not_held_wherever_the_dialog_waits() {
    let [a, b, c] = FETCH;
    let cases = [
        (at("list", 0), Had::Running),
        (at("status", 0), Had::Running),
        (at("resume", 0), Had::Running),
        (at("resume", 0), Had::Ended),
        (at("files", 0), Had::Ended),
        (a, Had::Running),
        (b, Had::Running),
        (c, Had::Running),
    ];
    each(&cases, |(stall, had)| {
        let mut s = Stalled::new(stall, had);
        s.reach();
        let t0 = Instant::now();
        click(&mut s.h, "Cancel");
        until(&mut s.h, "the end", |h| machine(h).phase == Phase::Idle);
        assert_soon(t0, &format!("Cancel, {stall:?}"));
        let words = match stall.cmd {
            "fetch" => words::COPY_CANCELLED,
            "files" => words::ENDED_AWAY,
            _ => "",
        };
        assert_eq!(said(machine(&s.h)), words, "{stall:?}");
        until(&mut s.h, "the thread", |h| h.state().d.worker.is_none());
        s.ssh.assert_none_left(2);
        assert_eq!(here(s.dir.path()), [""; 0], "{stall:?}");
        assert!(!s.got("delete"), "{stall:?}");
    });
}

/// The process ends right after the drop: what is left then stays.
#[test]
fn the_end_of_the_viewer_leaves_no_ssh_whatever_is_waited_for() {
    let [a, b, c] = FETCH;
    let (none, runs) = (Had::Nothing, Had::Running);
    let cases = [
        (at("list", 0), runs),
        (at("list", 1), runs),
        (at("list", 1), none),
        (at("status", 0), runs),
        (at("status", 1), runs),
        (at("status", 1), none),
        (at("resume", 0), runs),
        (at("files", 0), Had::Ended),
        (at("reserve", 0), none),
        (at("start", 0), none),
        (at("stop", 0), runs),
        (at("release", 0), runs),
        (a, runs),
        (b, runs),
        (c, runs),
        (at("delete", 0), runs),
    ];
    each(&cases, |(stall, had)| {
        let mut s = Stalled::new(stall, had);
        s.reach();
        let t0 = Instant::now();
        drop(s.h);
        assert_soon(t0, &format!("the end, {stall:?}"));
        s.ssh.assert_none_left(2);
        // a copy that is complete stays, whatever becomes of the agent's
        let whole: &[&str] = match stall.cmd {
            "delete" => &["-A.pcapng"],
            _ => &[],
        };
        assert_eq!(here(s.dir.path()), whole, "{stall:?}");
        assert_eq!(count(&s.got, "delete"), usize::from(stall.cmd == "delete"));
    });
}

/// The viewer quits right after a click, before the thread has asked the agent: it still waits for
/// the answer to another command. Without its stop the capture would run on unnoticed.
#[test]
fn a_start_and_a_stop_still_reach_a_late_agent_when_the_viewer_quits() {
    let late = |cmd| Stall {
        late: true,
        ..at(cmd, 1)
    };
    let cases = [(late("list"), "start"), (late("status"), "stop")];
    each(&cases, |(stall, asked)| {
        let had = if asked == "stop" {
            Had::Running
        } else {
            Had::Nothing
        };
        let mut s = Stalled::new(stall, had);
        until(&mut s.h, "connected", |h| machine(h).connected());
        if asked == "start" {
            // the links are read again
            let got = Arc::clone(&s.got);
            until(&mut s.h, "the links", |_| count(&got, "list") > 1);
            let table = ChosenTable::here(&data("tx_100.table.bin"));
            s.h.state_mut().d.m.set_table(table);
            act(&mut s.h, Action::Start);
            assert_eq!(machine(&s.h).phase, Phase::Starting);
        } else {
            act(&mut s.h, Action::Stop);
            let stopping = matches!(machine(&s.h).phase, Phase::Stopping { .. });
            assert!(stopping, "{:?}", machine(&s.h).phase);
        }
        assert!(!s.got(asked), "{asked}: nothing left to wait for");
        // what is tested is that the end waits, not that this machine is fast
        s.h.state_mut().d.quit_wait = LIMIT;
        let t0 = Instant::now();
        drop(s.h);
        assert_soon(t0, asked);
        assert_eq!(count(&s.got, asked), 1, "{asked}");
        assert_eq!(
            count(&s.got, "release") > 0,
            asked == "stop",
            "a started one has its minute"
        );
        s.ssh.assert_none_left(2);
    });
}

#[test]
fn a_session_let_go_of_leaves_no_ssh_whatever_is_waited_for() {
    let mut cases = Vec::new();
    for (stall, had) in [
        (at("list", 1), Had::Nothing),
        (at("status", 1), Had::Running),
    ] {
        cases.extend([false, true].map(|quit| (stall, had, quit)));
    }
    each(&cases, |(stall, had, quit)| {
        let mut s = Stalled::new(stall, had);
        s.reach();
        let t0 = Instant::now();
        click(&mut s.h, "Disconnect");
        assert_eq!(machine(&s.h).phase, Phase::Idle);
        if quit {
            drop(s.h);
        } else {
            let ssh = s.ssh.clone();
            until(&mut s.h, "no ssh", |_| ssh.left().is_empty());
        }
        assert_soon(t0, &format!("Disconnect, {stall:?}, then the end: {quit}"));
        s.ssh.assert_none_left(2);
        assert!(
            !s.got
                .lock()
                .unwrap()
                .iter()
                .any(|c| c == "stop" || c == "release")
        );
    });
}
