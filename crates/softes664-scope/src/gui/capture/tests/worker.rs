// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The session thread: what its tests share. They run it against a test server with the fake
//! recorder (`server.rs`, and `owned.rs` for whose a capture is) and against a peer that gives fixed
//! answers (`scripted.rs`, `lost.rs` for lost connections, `copies.rs` for copies that fail and
//! `heard.rs` for the moments the countdown is based on). `home.rs`, against both, is for what is here
//! in the end, `commands.rs` for the user's own commands of a capture.

use std::io::{BufRead as _, BufReader, Write as _};
use std::os::unix::net::UnixListener;
use std::thread::{self, JoinHandle};

use scope_core::model::Net;

use super::live::here;
use super::*;
use crate::gui::capture::commands::Commands;
use crate::gui::capture::own::{Back, WHY};
use crate::gui::capture::words;
use crate::gui::capture::worker::connector;
use crate::remote::client::{Session, Timeouts};
use crate::remote::proto::{PROTO, Reservation};
use crate::test_data::{AUTO, fixed, note, recordable_card, recording};

mod commands;
mod copies;
mod heard;
mod home;
mod lost;
mod owned;
mod scripted;
mod server;

/// Longest wait for a report.
pub(super) const LIMIT: Duration = Duration::from_secs(20);

const PORT: &str = "[[port]]\nname = \"cap0\"\nend_system = \"es-1\"\n\
    network = \"A\"\n";

/// What the dialog says of the card of `cap0` when it cannot be set.
const CARD_LEFT: [&str; 2] = [
    "The capture machine could not restore network card cap0.",
    "Input/output error.",
];

/// What it says of `cap0` when the recorder's file was empty.
pub(super) const NOT_RECORDED: [&str; 2] = ["Channel A has no recording.", "It was empty."];

/// The lines of [`CARD_LEFT`].
fn card_left() -> Vec<Line> {
    vec![Line::error(CARD_LEFT[0]), Line::note(CARD_LEFT[1])]
}

/// A server in `dir` with the port `cap0` (up) and the fake in `fake` mode.
pub(super) fn serve(dir: &Path, fake: &str) -> test_bins::Kid {
    sysfs(dir);
    test_bins::serve(dir, PORT, fake)
}

/// The data folder of a server in `dir` and its sysfs with the port `cap0`.
fn sysfs(dir: &Path) {
    fs::create_dir_all(dir.join("home")).unwrap();
    fs::create_dir_all(dir.join("sys/class/net/cap0")).unwrap();
    fs::write(dir.join("sys/class/net/cap0/operstate"), "up\n").unwrap();
    fs::write(dir.join("sys/class/net/cap0/card"), fixed(100)).unwrap();
    recordable_card(&dir.join("sys/class/net/cap0"));
}

/// The card of `cap0` in `dir` negotiates its speed, so that a capture sets it and puts it back.
fn negotiating(dir: &Path) {
    fs::write(dir.join("sys/class/net/cap0/card"), AUTO).unwrap();
}

/// From now on the card of `cap0` in `dir` cannot be set.
fn break_the_card(dir: &Path) {
    let error = dir.join("sys/class/net/cap0/card.error");
    fs::write(error, libc::EIO.to_string()).unwrap();
}

pub(super) fn address(dir: &Path) -> Address {
    Address::parse(&format!("unix://{}", dir.join("agent.sock").display())).unwrap()
}

/// Another client of the server in `dir`.
pub(super) fn other_client(dir: &Path) -> Session {
    let cancel = AtomicBool::new(false);
    Session::open(&address(dir), Timeouts::default(), &cancel).unwrap()
}

/// ssh ends one pause after its third unanswered question: that leaves 40 s of the minute that a
/// capture goes on. Everything else is as on the command line.
#[test]
fn the_dialog_notices_a_dead_connection_sooner() {
    let (t, usual) = (super::super::worker::timeouts(), Timeouts::default());
    assert_eq!((3 + 1) * t.alive, Duration::from_secs(20));
    assert_eq!(
        (t.hello, t.answer, t.payload),
        (usual.hello, usual.answer, usual.payload)
    );
}

/// A thread that connects to the agent in `dir` and comes back to `back`.
fn spawn(dir: &Path, back: Back, cancel: &Arc<AtomicBool>) -> Worker {
    let connect = connector(address(dir));
    let commands = Arc::new(Commands::new());
    Worker::spawn(connect, back, Arc::clone(cancel), Box::new(|| {}), commands)
}

/// A worker on the agent in `dir` and a new machine connected through it, as after a start of the
/// viewer.
pub(super) fn connect(dir: &Path) -> (Worker, Machine) {
    connect_with(dir, &Arc::new(AtomicBool::new(false)))
}

/// As [`connect`], with the flag of Cancel.
fn connect_with(dir: &Path, cancel: &Arc<AtomicBool>) -> (Worker, Machine) {
    let mut m = Machine::new(Ok(dir.join("mac")));
    m.address = address(dir).to_string();
    let w = begin_again(dir, &mut m, cancel);
    until(&w, &mut m, Machine::connected);
    (w, m)
}

/// The next Connect of `m`, as far as the press of the button.
fn begin_again(dir: &Path, m: &mut Machine, cancel: &Arc<AtomicBool>) -> Worker {
    m.connect().unwrap();
    spawn(dir, m.back(), cancel)
}

/// The next Connect of `m`, until it is connected or has failed.
pub(super) fn again(dir: &Path, m: &mut Machine) -> Worker {
    let w = begin_again(dir, m, &Arc::new(AtomicBool::new(false)));
    until(&w, m, |m| m.phase != Phase::Connecting);
    w
}

/// Disconnect pressed; waits for the end of the thread.
pub(super) fn disconnect(w: &Worker, m: &mut Machine) {
    assert!(m.disconnect());
    w.leave();
    until_ended_unheard(w);
}

/// Waits for the end of the thread, whose reports nobody hears any more.
fn until_ended_unheard(w: &Worker) {
    let deadline = Instant::now() + LIMIT;
    while !w.ended() {
        assert!(Instant::now() < deadline, "the thread still runs");
        thread::sleep(Duration::from_millis(5));
    }
}

/// Applies reports to `m` until `done`; returns them.
#[track_caller]
fn until(w: &Worker, m: &mut Machine, done: impl Fn(&Machine) -> bool) -> Vec<Report> {
    let deadline = Instant::now() + LIMIT;
    let mut seen = Vec::new();
    while !done(m) {
        match w.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
            Ok(r) => {
                m.on(r.clone());
                seen.push(r);
            }
            Err(e) => panic!("{e:?} in {:?} after {seen:?}", m.phase),
        }
    }
    seen
}

/// Applies reports to `m` until the thread has ended; returns them.
#[track_caller]
pub(super) fn until_ended(w: &Worker, m: &mut Machine) -> Vec<Report> {
    let deadline = Instant::now() + LIMIT;
    let mut seen = Vec::new();
    loop {
        match w.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
            Ok(r) => {
                m.on(r.clone());
                seen.push(r);
            }
            Err(RecvTimeoutError::Disconnected) => return seen,
            Err(e) => panic!("{e:?} in {:?} after {seen:?}", m.phase),
        }
    }
}

fn is_running(m: &Machine) -> bool {
    matches!(m.phase, Phase::Running { .. })
}

fn is_stopping(m: &Machine) -> bool {
    matches!(m.phase, Phase::Stopping { .. })
}

/// Starts a capture on `cap0`.
pub(super) fn start(w: &Worker, m: &mut Machine) {
    m.choose_end_system("es-1");
    m.set_table(ChosenTable::here(&data("tx_100.table.bin")));
    w.send(m.start().unwrap());
    until(w, m, is_running);
}

/// The capture that runs on the server in `dir`.
fn capture_on(dir: &Path) -> String {
    let status = other_client(dir).status(None).unwrap();
    let [running] = <[Running; 1]>::try_from(status.captures).expect("one running capture");
    running.capture
}

/// The one reservation on the server in `dir`.
fn reservation_on(dir: &Path) -> Reservation {
    let status = other_client(dir).status(None).unwrap();
    let [held] = <[Reservation; 1]>::try_from(status.reservations).expect("one reservation");
    held
}

/// What another client sends as `start`.
fn start_command() -> Start {
    Start {
        ports: vec!["cap0".into()],
        speed_mbps: 100,
        reservation: None,
        max_mb: None,
    }
}

/// The line under the address, where the end of a session is explained.
pub(super) fn said(m: &Machine) -> &str {
    m.address_lines.first().map_or("", |l| l.text.as_str())
}

/// The texts under the address.
fn texts(m: &Machine) -> Vec<&str> {
    texts_of(&m.address_lines)
}

/// Where the recording of the capture `capture` goes in `dir`.
fn recording_of(dir: &Path, capture: &str) -> PathBuf {
    let folder = dir.join("mac").join(capture);
    folder.join(proto::recording_name(capture, Network::A, true))
}

/// The files of a whole capture with a table, as [`here`] gives them.
pub(super) const WHOLE: [&str; 3] = ["-A.pcapng", ".capture.json", ".table.bin"];
/// Those of one that has not come yet.
const KEPT: [&str; 1] = [".table.bin"];

/// The session is over and the capture `capture` is here with its note, its recording to be opened in the
/// main view.
#[track_caller]
fn assert_copied(dir: &Path, m: &mut Machine, capture: &str) {
    assert_eq!((&m.phase, said(m)), (&Phase::Idle, ""));
    assert_eq!(m.take_opened(), Some(recording_of(dir, capture)));
    assert_eq!(here(dir)[..2], WHOLE[..2]);
}

/// [`assert_copied`] of [`CAPTURE`] from a peer with fixed answers; nothing is remembered of it.
#[track_caller]
fn assert_here(dir: &Path, m: &mut Machine) {
    assert_copied(dir, m, CAPTURE);
    assert_eq!(fs::read(recording_of(dir, CAPTURE)).unwrap(), recorded());
    assert_eq!(m.back().own, None);
}

// --- a peer with fixed answers ---

/// The commands a peer expects after `hello`, each with the bytes of its answer.
pub(super) type Script = Vec<(&'static str, Vec<u8>)>;

/// In a [`Script`]: the peer closes the connection at once, not at the next command.
const CLOSE: (&str, Vec<u8>) = ("", Vec::new());

/// The commands that come when the test asks for them. Until then the thread asks for the `status`
/// every second, as often as the test takes time.
const ASKED_FOR: [&str; 2] = ["stop", "list"];

/// A command that a peer got.
struct Got {
    name: String,
    /// When it was read, before its answer.
    at: Steady,
    /// A `status` before one of [`ASKED_FOR`], answered as the one before it.
    again: bool,
}

/// An agent in `dir` that answers `hello`, then each command as `script` says. Any other command,
/// or the end of the script, ends the connection. Gives the names of the commands it got, without a
/// `status` that came again.
fn scripted(dir: &Path, script: Script) -> JoinHandle<Vec<String>> {
    let peer = scripted_each(dir, vec![script]);
    thread::spawn(move || peer.join().unwrap().remove(0))
}

/// As [`scripted`], for one connection after the other.
pub(super) fn scripted_each(dir: &Path, scripts: Vec<Script>) -> JoinHandle<Vec<Vec<String>>> {
    let peer = timed_each(dir, scripts);
    let names = |got: Vec<Got>| {
        let first = got.into_iter().filter(|g| !g.again);
        first.map(|g| g.name).collect()
    };
    thread::spawn(move || peer.join().unwrap().into_iter().map(names).collect())
}

/// As [`scripted_each`], but gives every command with its time.
fn timed_each(dir: &Path, scripts: Vec<Script>) -> JoinHandle<Vec<Vec<Got>>> {
    let listener = UnixListener::bind(dir.join("agent.sock")).unwrap();
    let play = move |script: Script| {
        let (mut stream, _) = listener.accept().unwrap();
        stream.set_read_timeout(Some(LIMIT)).unwrap();
        let lines = BufReader::new(stream.try_clone().unwrap()).lines();
        let hello = line(&Event::Hello {
            version: "0.1.0".into(),
            proto: PROTO,
        });
        let mut script = std::iter::once(("hello", hello)).chain(script).peekable();
        let (mut got, mut last_status) = (Vec::new(), None::<Vec<u8>>);
        for text in lines.map_while(Result::ok) {
            let at = Steady::now();
            let cmd: serde_json::Value = serde_json::from_str(&text).unwrap();
            let name = cmd["cmd"].as_str().unwrap().to_owned();
            let waits = script.peek().is_some_and(|(c, _)| ASKED_FOR.contains(c));
            let again = last_status.as_ref().filter(|_| waits && name == "status");
            got.push(Got {
                name: name.clone(),
                at,
                again: again.is_some(),
            });
            if let Some(answer) = again {
                stream.write_all(answer).unwrap();
                continue;
            }
            match script.next() {
                Some((expected, answer)) if expected == name => {
                    stream.write_all(&answer).unwrap();
                    if name == "status" {
                        last_status = Some(answer);
                    }
                }
                _ => break,
            }
            if script.peek().is_some_and(|(c, _)| *c == CLOSE.0) {
                break;
            }
        }
        got
    };
    thread::spawn(move || scripts.into_iter().map(play).collect())
}

pub(super) fn line(ev: &Event) -> Vec<u8> {
    let mut out = Vec::new();
    proto::write_event(&mut out, ev).unwrap();
    out
}

/// The reservation `r-1` of `es-1` that this user's dialog took; `lost` when its connection closed.
pub(super) fn dialogs_reservation(lost: bool) -> Reservation {
    Reservation {
        id: "r-1".into(),
        end_systems: vec!["es-1".into()],
        who: client::default_who(),
        why: WHY.into(),
        held_ms: 10,
        lost,
    }
}

/// The answer to `status` with the captures and reservations given, and how `last` ended.
pub(super) fn status_of(
    captures: Vec<Running>,
    last: Option<Finished>,
    reservations: Vec<Reservation>,
) -> (&'static str, Vec<u8>) {
    let answer = Event::Status {
        captures,
        last: last.into_iter().collect(),
        reservations,
        max_capture_mb: 2000,
        owed: Vec::new(),
    };
    ("status", line(&answer))
}

/// The answer to `status` with the own capture or how it ended.
pub(super) fn status(capture: Option<Running>, last: Option<Finished>) -> (&'static str, Vec<u8>) {
    let held = capture.iter().map(|_| dialogs_reservation(false));
    let held = held.collect();
    status_of(capture.into_iter().collect(), last, held)
}

/// The capture [`CAPTURE`] on `cap0`.
pub(super) fn cap0_running(elapsed_ms: u64, frames: u64, errors: &[&str]) -> Running {
    Running {
        ports: vec!["cap0".into()],
        frames: [("cap0".to_owned(), Some(frames))].into(),
        ..running(elapsed_ms, frames, errors)
    }
}

/// The answer to `list`.
pub(super) fn lists() -> Script {
    let cap0 = port("cap0", "es-1", Network::A, true);
    vec![("list", line(&Event::Ports { ports: vec![cap0] }))]
}

/// The answers to what a client asks after `hello`; `running` is a capture that a former run of the
/// viewer lost.
pub(super) fn greeting(running: Option<Running>) -> Script {
    let mut script = lists();
    let Some(running) = running else {
        script.push(status(None, None));
        return script;
    };
    let lost = vec![dialogs_reservation(true)];
    script.push(status_of(vec![running], None, lost));
    script.push(held("resume"));
    script
}

/// The answer to `cmd`, a `reserve` or a `resume`: `r-1` is held.
pub(super) fn held(cmd: &'static str) -> (&'static str, Vec<u8>) {
    (cmd, line(&Event::Reserved { id: "r-1".into() }))
}

pub(super) fn released() -> (&'static str, Vec<u8>) {
    ("release", line(&Event::Released { id: "r-1".into() }))
}

/// The answers to a Start that goes well.
pub(super) fn started() -> Script {
    let started = (
        "start",
        line(&Event::Started {
            capture: CAPTURE.into(),
        }),
    );
    vec![held("reserve"), started]
}

/// What the peer has: [`RECORDING`], and the note of its capture.
pub(super) fn recorded() -> Vec<u8> {
    recording("cap0", 7)
}

/// How [`CAPTURE`] ended, with a recording of `size` bytes.
pub(super) fn done(size: u64) -> Finished {
    let recording = FileInfo {
        name: RECORDING.into(),
        size,
    };
    Finished {
        capture: CAPTURE.into(),
        end_system: "es-1".into(),
        frames: [("cap0".to_owned(), Some(7))].into(),
        drops: [("cap0".to_owned(), Some(0))].into(),
        recordings: vec![recording],
        ..Finished::default()
    }
}

/// [`done`] with a card that was not put back.
fn without_card() -> Finished {
    let cards = "port cap0: its former setting is not back: Input/output error (os error 5)";
    Finished {
        cards: Some(cards.into()),
        ..done(4)
    }
}

/// [`done`] without a recording.
pub(super) fn nothing_recorded() -> Finished {
    Finished {
        recordings: Vec::new(),
        missing: [("cap0".to_owned(), "it was empty".to_owned())].into(),
        ..done(0)
    }
}

/// The answer to `stop` of [`CAPTURE`], whose recording has `size` bytes.
pub(super) fn stopped(size: u64) -> (&'static str, Vec<u8>) {
    ("stop", line(&Event::Stopped(Box::new(done(size)))))
}

/// The answer to `files`, each of 4 bytes.
pub(super) fn files(names: &[&str]) -> (&'static str, Vec<u8>) {
    let listed = names.iter().map(|name| FileInfo {
        name: (*name).into(),
        size: 4,
    });
    let files = listed.collect();
    ("files", line(&Event::Files { files }))
}

/// The answer to `fetch` with `bytes` and the sum `sha256`.
pub(super) fn sent(bytes: &[u8], sha256: String) -> (&'static str, Vec<u8>) {
    let size = bytes.len() as u64;
    let data = [
        line(&Event::Data { size }),
        bytes.to_vec(),
        line(&Event::Done { sha256 }),
    ];
    ("fetch", data.concat())
}

/// [`sent`] with the right sum.
pub(super) fn whole(bytes: &[u8]) -> (&'static str, Vec<u8>) {
    use sha2::Digest as _;
    sent(bytes, proto::hex(&sha2::Sha256::digest(bytes)))
}

/// The answers to the `fetch` of the note and, `last`, to that of the recording.
pub(super) fn copying(last: (&'static str, Vec<u8>)) -> Script {
    vec![whole(&note(&[(Net::A, "cap0")])), last]
}

/// The answers to a copy that goes well: note and recording, then the `delete` of both.
pub(super) fn fetched() -> Script {
    let deleted = (
        "delete",
        line(&Event::Deleted {
            file: RECORDING.into(),
        }),
    );
    [copying(whole(&recorded())), vec![deleted; 2]].concat()
}

/// The answer to `fetch` that stops in the middle of 4 bytes.
fn half() -> (&'static str, Vec<u8>) {
    let half = [line(&Event::Data { size: 4 }), b"fi".to_vec()];
    ("fetch", half.concat())
}

/// The refusal of a `resume` after the minute.
pub(super) fn over() -> (&'static str, Vec<u8>) {
    let why = "the reservation r-1 is not held";
    ("resume", line(&Event::error("resume", why)))
}

/// `first`, then the lists and the parts `then`.
pub(super) fn coming_back(first: (&'static str, Vec<u8>), then: Script) -> Script {
    [vec![first], lists(), then].concat()
}

/// The commands of `script`, `hello` before them.
fn names(script: &[(&'static str, Vec<u8>)]) -> Vec<String> {
    let names = script.iter().map(|(name, _)| *name);
    std::iter::once("hello")
        .chain(names.filter(|name| *name != CLOSE.0))
        .map(str::to_owned)
        .collect()
}
