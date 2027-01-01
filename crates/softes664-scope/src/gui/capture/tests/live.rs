// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The window with a live session, drawn without a screen: its clicks reach the session's thread
//! and what that thread reports shows. The other end is a test server or a peer with fixed answers.

use std::io::{BufRead as _, BufReader, Write as _};
use std::net::Shutdown;
use std::os::unix::net::{UnixListener, UnixStream};
use std::sync::mpsc;
use std::thread::{self, JoinHandle};

use egui_kittest::Harness;
use egui_kittest::kittest::Queryable as _;

use super::worker::{
    LIMIT, address, cap0_running, dialogs_reservation, line, other_client, said, serve, stopped,
};
use super::*;
use crate::gui::capture::form::Action;
use crate::gui::capture::words;
use crate::gui::chooser::tests::StandIn;
use crate::remote::proto::{PROTO, no_such_file, note_name};

/// The dialog, and the file it gave to the main view.
pub(super) struct Live {
    pub(super) d: Dialog,
    opened: Option<PathBuf>,
}

/// The open dialog, with the address of the agent in `dir` and `dir/mac` for its files.
pub(super) fn live(dir: &Path) -> Harness<'static, Live> {
    let mut d = Dialog::new();
    d.m = Machine::new(Ok(dir.join("mac")));
    d.m.address = address(dir).to_string();
    d.show_window();
    let mut chooser = StandIn::default().chooser();
    Harness::builder()
        .with_size(egui::vec2(1440.0, 900.0))
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .build_ui_state(
            move |ui, live: &mut Live| {
                let ctx = ui.ctx().clone();
                live.opened = live.d.ui(&ctx, &mut chooser).or(live.opened.take());
            },
            Live { d, opened: None },
        )
}

/// Draws until `come`.
#[track_caller]
pub(super) fn until(
    h: &mut Harness<'_, Live>,
    what: &str,
    come: impl Fn(&Harness<'_, Live>) -> bool,
) {
    let deadline = Instant::now() + LIMIT;
    while !come(h) {
        let m = &h.state().d.m;
        assert!(
            Instant::now() < deadline,
            "{what}: not in {:?}, {:?}",
            m.phase,
            m.address_lines
        );
        h.step();
        thread::sleep(Duration::from_millis(5));
    }
}

#[track_caller]
pub(super) fn click(h: &mut Harness<'_, Live>, label: &str) {
    until(h, label, |h| h.query_by_label(label).is_some());
    h.get_by_label(label).click();
    h.run_steps(2);
}

pub(super) fn act(h: &mut Harness<'_, Live>, action: Action) {
    let ctx = h.ctx.clone();
    let mut chooser = StandIn::default().chooser();
    h.state_mut().d.act(&ctx, &mut chooser, action);
}

pub(super) fn machine<'a>(h: &'a Harness<'_, Live>) -> &'a Machine {
    &h.state().d.m
}

fn connect(h: &mut Harness<'_, Live>) {
    click(h, "Connect");
    until(h, "connected", |h| machine(h).connected());
}

/// Chooses a table of this computer and starts the capture.
fn start(h: &mut Harness<'_, Live>) {
    let table = ChosenTable::here(&data("tx_100.table.bin"));
    h.state_mut().d.m.set_table(table);
    click(h, "Start capture");
}

#[test]
fn the_walk_from_connect_to_the_file() {
    let tmp = tempfile::tempdir().unwrap();
    let _server = serve(tmp.path(), "");
    let mut h = live(tmp.path());
    connect(&mut h);
    let shows = |label| move |h: &Harness<'_, Live>| h.query_by_label(label).is_some();
    until(
        &mut h,
        "the link",
        shows("Channel A, port cap0, cable connected"),
    );
    // the open window reads the links again and again
    let operstate = tmp.path().join("sys/class/net/cap0/operstate");
    fs::write(operstate, "down\n").unwrap();
    until(
        &mut h,
        "the pulled cable",
        shows("Channel A, port cap0, no link"),
    );
    start(&mut h);
    until(&mut h, "frames", |h| {
        machine(h).frames.get("cap0").is_some_and(|n| *n > Some(0))
    });
    click(&mut h, "Stop capture");
    until(&mut h, "the file", |h| h.state().opened.is_some());
    let file = h.state().opened.clone().unwrap();
    assert!(file.starts_with(tmp.path().join("mac")), "{file:?}");
    let run = scope_file::open(&file).unwrap();
    let told = machine(&h).frames["cap0"].unwrap();
    assert_eq!(run.channels[0].frames.len() as u64, told);
    assert!(!h.state().d.open, "the window makes room for the file");
}

#[test]
fn cancel_ends_a_connect_without_an_answer() {
    let tmp = tempfile::tempdir().unwrap();
    let _silent = UnixListener::bind(tmp.path().join("agent.sock")).unwrap();
    let mut h = live(tmp.path());
    click(&mut h, "Connect");
    assert_eq!(machine(&h).phase, Phase::Connecting);
    click(&mut h, "Cancel");
    until(&mut h, "the end", |h| machine(h).phase == Phase::Idle);
    assert_eq!(said(machine(&h)), "", "cancelled, not timed out");
}

/// A Cancel that crossed the end of what it was for does not end the next job.
#[test]
fn a_late_cancel_does_not_touch_the_next_job() {
    let tmp = tempfile::tempdir().unwrap();
    let _server = serve(tmp.path(), "");
    let mut h = live(tmp.path());
    connect(&mut h);
    act(&mut h, Action::Cancel);
    start(&mut h);
    click(&mut h, "Stop capture");
    until(&mut h, "the file", |h| h.state().opened.is_some());
}

/// A fault that ends the thread without a report.
#[test]
fn a_thread_that_ends_without_a_word_is_a_lost_connection() {
    let tmp = tempfile::tempdir().unwrap();
    let mut h = live(tmp.path());
    let d = &mut h.state_mut().d;
    d.m.connect().unwrap();
    d.worker = Some(Worker::spawn(
        // a panic without its message in the output of the tests
        Box::new(|_| std::panic::resume_unwind(Box::new(()))),
        d.m.back(),
        Arc::default(),
        Box::new(|| {}),
        Arc::clone(&d.commands),
    ));
    until(&mut h, "the end", |h| machine(h).phase == Phase::Idle);
    assert_eq!(said(machine(&h)), words::CONNECTION_LOST);
}

/// Disconnect, then Connect after the minute, by the buttons: the dialog knows its capture.
#[test]
fn a_connect_after_the_minute_brings_the_file_of_the_disconnected_capture() {
    let tmp = tempfile::tempdir().unwrap();
    let _server = serve(tmp.path(), "");
    let mut h = live(tmp.path());
    connect(&mut h);
    start(&mut h);
    until(&mut h, "all frames", |h| {
        machine(h).frames.get("cap0") == Some(&Some(2240))
    });
    click(&mut h, "Disconnect");
    assert_eq!(machine(&h).phase, Phase::Idle);
    let mut other = other_client(tmp.path());
    let held = other.status(None).unwrap().reservations;
    other.release(&held[0].id, None).unwrap();

    click(&mut h, "Connect");
    until(&mut h, "the file", |h| h.state().opened.is_some());
    let run = scope_file::open(h.state().opened.as_ref().unwrap()).unwrap();
    assert_eq!(run.channels[0].frames.len(), 2240);
}

/// What the thread of a former session still has to say does not reach the next one.
#[test]
fn a_late_word_of_a_former_session_does_not_touch_the_next_one() {
    let tmp = tempfile::tempdir().unwrap();
    let _server = serve(tmp.path(), "");
    let mut h = live(tmp.path());
    connect(&mut h);
    // in place of the thread one that speaks when the test lets it
    let (go, wait) = mpsc::channel::<()>();
    let (told, tells) = mpsc::channel();
    let late = Worker::spawn(
        Box::new(move |_| {
            let _ = wait.recv();
            Err(client::Error::Aborted)
        }),
        machine(&h).back(),
        // cancelled or not, the thread ends with a word
        Arc::default(),
        Box::new(move || told.send(()).unwrap()),
        Arc::clone(&h.state().d.commands),
    );
    h.state_mut().d.worker = Some(late);
    click(&mut h, "Disconnect");
    connect(&mut h);
    go.send(()).unwrap();
    tells.recv_timeout(LIMIT).expect("its word");
    // the thread has ended, so its word is there
    assert!(tells.recv_timeout(LIMIT).is_err());
    h.run_steps(3);
    assert_eq!(machine(&h).phase, Phase::Ready);
    assert!(h.state().d.worker.is_some());
}

// --- a peer with fixed answers ---

/// An agent in `dir` with the answers of [`reply`] and one connection, which it gives for the test
/// to cut.
fn cut_off(dir: &Path) -> mpsc::Receiver<UnixStream> {
    let listener = UnixListener::bind(dir.join("agent.sock")).unwrap();
    let (give, connection) = mpsc::channel();
    thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        give.send(stream.try_clone().unwrap()).unwrap();
        let lines = BufReader::new(stream.try_clone().unwrap()).lines();
        for text in lines.map_while(Result::ok) {
            let cmd: serde_json::Value = serde_json::from_str(&text).unwrap();
            let _ = stream.write_all(&reply(&cmd));
        }
    });
    connection
}

/// Closes the window, cuts `connection` and waits until the window is open again.
fn lose_behind(h: &mut Harness<'_, Live>, connection: &mpsc::Receiver<UnixStream>) {
    click(h, "Close");
    assert!(!h.state().d.open);
    let connection = connection.recv_timeout(LIMIT).unwrap();
    connection.shutdown(Shutdown::Both).unwrap();
    until(h, "the window", |h| h.state().d.open);
    h.run_steps(2);
    assert_eq!(machine(h).phase, Phase::Idle);
    assert!(h.query_by_label(words::CONNECTION_LOST).is_some());
}

/// The connection of a running capture is lost while the window is closed: it opens, says so and
/// counts how long the capture still goes on.
#[test]
fn a_loss_during_the_capture_opens_the_closed_window() {
    let tmp = tempfile::tempdir().unwrap();
    let connection = cut_off(tmp.path());
    let mut h = live(tmp.path());
    connect(&mut h);
    assert_eq!(h.state().d.button_label(), "Capture (running)…");
    lose_behind(&mut h, &connection);
    let line = "Capture stops in 0:ss. Connect to keep it.";
    assert_eq!(told(machine(&h)), [words::CONNECTION_LOST, line]);
    let counts = h.query_by_label_contains("Capture stops in 0:").is_some();
    assert!(counts, "the line is drawn");
}

#[test]
fn a_loss_during_the_copy_opens_the_closed_window() {
    let tmp = tempfile::tempdir().unwrap();
    let connection = cut_off(tmp.path());
    let mut h = live(tmp.path());
    stall_the_copy(&mut h, tmp.path());
    lose_behind(&mut h, &connection);
    assert_eq!(h.state().opened, None);
}

/// An agent in `dir` on which [`CAPTURE`] runs until its stop, lost by a former run of the viewer, and
/// whose `fetch` stops halfway. It takes `connections`, one after the other, and gives the commands
/// of each once the client has closed it.
fn stalling(dir: &Path, connections: usize) -> JoinHandle<Vec<Vec<String>>> {
    let listener = UnixListener::bind(dir.join("agent.sock")).unwrap();
    thread::spawn(move || {
        let serve = |_| {
            let (mut stream, _) = listener.accept().unwrap();
            stream.set_read_timeout(Some(LIMIT)).unwrap();
            let lines = BufReader::new(stream.try_clone().unwrap()).lines();
            let mut got = Vec::new();
            for text in lines {
                let cmd: serde_json::Value = serde_json::from_str(&text.unwrap()).unwrap();
                // the client may have gone
                let _ = stream.write_all(&reply(&cmd));
                got.push(cmd["cmd"].as_str().unwrap().to_owned());
            }
            got
        };
        (0..connections).map(serve).collect()
    })
}

/// The bytes a stalled `fetch` gives, of twice as many.
const HALF: usize = 1000;

/// The answer to `cmd` of an agent that has no note, and the recording of [`CAPTURE`], of which it gives
/// half.
pub(super) fn reply(cmd: &serde_json::Value) -> Vec<u8> {
    let size = 2 * HALF as u64;
    let note = note_name(CAPTURE);
    line(&match cmd["cmd"].as_str().unwrap() {
        "hello" => Event::Hello {
            version: "0.1.0".into(),
            proto: PROTO,
        },
        "list" => Event::Ports {
            ports: vec![port("cap0", "es-1", Network::A, true)],
        },
        "status" => Event::Status {
            captures: vec![cap0_running(10, 7, &[])],
            last: Vec::new(),
            reservations: vec![dialogs_reservation(true)],
            max_capture_mb: 2000,
            owed: Vec::new(),
        },
        "reserve" | "resume" => Event::Reserved { id: "r-1".into() },
        "release" => Event::Released { id: "r-1".into() },
        "start" => Event::Started {
            capture: CAPTURE.into(),
        },
        "files" => Event::Files {
            files: vec![FileInfo {
                name: RECORDING.into(),
                size,
            }],
        },
        "stop" => return stopped(size).1,
        "fetch" if cmd["file"] == note => Event::error("fetch", no_such_file(&note)),
        "fetch" => return [line(&Event::Data { size }), vec![7; HALF]].concat(),
        "delete" => Event::Deleted {
            file: RECORDING.into(),
        },
        cmd => Event::error(cmd, "not in this test"),
    })
}

/// The files of captures in `dir/mac`, each in the folder of its capture.
fn files_here(dir: &Path) -> Vec<PathBuf> {
    let list = |dir: &Path| {
        let entries = fs::read_dir(dir).into_iter().flatten();
        entries.map(|e| e.unwrap().path()).collect::<Vec<_>>()
    };
    let folders = list(&dir.join("mac"));
    folders.iter().flat_map(|folder| list(folder)).collect()
}

/// The ends of the names of [`files_here`], after that of the capture, in order.
pub(super) fn here(dir: &Path) -> Vec<String> {
    let end = |file: &PathBuf| {
        let stem = file.parent().unwrap().file_name().unwrap().to_str();
        let name = file.file_name().unwrap().to_str().unwrap();
        name.strip_prefix(stem.unwrap()).unwrap_or(name).to_owned()
    };
    let mut ends: Vec<String> = files_here(dir).iter().map(end).collect();
    ends.sort();
    ends
}

/// The sizes of the recordings that are in `dir/mac` or are being copied there.
pub(super) fn copies(dir: &Path) -> Vec<u64> {
    let files = files_here(dir).into_iter();
    let recordings = files.filter(|f| f.to_str().unwrap().contains(".pcapng"));
    // one may get its name meanwhile
    recordings
        .filter_map(|f| Some(f.metadata().ok()?.len()))
        .collect()
}

/// Connects, stops the capture that runs and waits until half of its file is here.
fn stall_the_copy(h: &mut Harness<'_, Live>, dir: &Path) {
    connect(h);
    click(h, "Stop capture");
    until(h, "half the file", |_| copies(dir) == [HALF as u64]);
}

/// The commands of `peer`, which ends when its connections are closed.
#[track_caller]
fn commands(peer: JoinHandle<Vec<Vec<String>>>) -> Vec<Vec<String>> {
    let deadline = Instant::now() + LIMIT;
    while !peer.is_finished() {
        assert!(Instant::now() < deadline, "the connection stays open");
        thread::sleep(Duration::from_millis(5));
    }
    peer.join().unwrap()
}

fn has(commands: &[String], name: &str) -> bool {
    commands.iter().any(|c| c == name)
}

#[test]
fn cancel_ends_a_stalled_copy_and_connect_works_again() {
    let tmp = tempfile::tempdir().unwrap();
    let peer = stalling(tmp.path(), 2);
    let mut h = live(tmp.path());
    stall_the_copy(&mut h, tmp.path());
    click(&mut h, "Cancel");
    until(&mut h, "the end", |h| machine(h).phase == Phase::Idle);
    assert_eq!(said(machine(&h)), words::COPY_CANCELLED);
    assert_eq!(here(tmp.path()), [""; 0], "nothing half copied stays");
    assert_eq!(h.state().opened, None);
    connect(&mut h);
    drop(h);
    let commands = commands(peer);
    assert!(
        has(&commands[0], "fetch") && !has(&commands[0], "delete"),
        "the agent keeps its file: {commands:?}"
    );
}

/// The viewer quits while it copies.
#[test]
fn the_end_of_the_dialog_gives_up_the_copy() {
    let tmp = tempfile::tempdir().unwrap();
    let peer = stalling(tmp.path(), 1);
    let mut h = live(tmp.path());
    stall_the_copy(&mut h, tmp.path());
    drop(h);
    assert_eq!(here(tmp.path()), [""; 0], "already when the drop returns");
    let commands = commands(peer);
    assert!(!has(&commands[0], "delete"), "{commands:?}");
}

#[test]
fn a_disconnect_from_a_running_capture_closes_the_session() {
    let tmp = tempfile::tempdir().unwrap();
    let peer = stalling(tmp.path(), 1);
    let mut h = live(tmp.path());
    connect(&mut h);
    click(&mut h, "Disconnect");
    assert_eq!(machine(&h).phase, Phase::Idle);
    let line = "Capture stops in 0:ss. Connect to keep it.";
    assert_eq!(told(machine(&h)), [line]);
    let commands = commands(peer);
    let ends = has(&commands[0], "stop") || has(&commands[0], "release");
    assert!(!ends, "{commands:?}");
    // the dialog has let go of it by itself, not by its end
    assert!(h.state().d.worker.is_none());
    // the user knows of it: closed, the window stays so
    click(&mut h, "Close");
    until(&mut h, "its thread", |h| h.state().d.leaving.is_empty());
    h.run_steps(3);
    assert!(!h.state().d.open);
}

/// Hidden, the window keeps the session, which goes on asking for the capture. Opened again, it
/// shows the capture; hidden once more, the file is fetched and opened when the capture ends.
#[test]
fn a_closed_window_keeps_the_running_capture() {
    let tmp = tempfile::tempdir().unwrap();
    let _server = serve(tmp.path(), "");
    let mut h = live(tmp.path());
    connect(&mut h);
    start(&mut h);
    // also when it was closed before the capture ran
    click(&mut h, "Close");
    let running = |h: &Harness<'_, Live>| matches!(machine(h).phase, Phase::Running { .. });
    until(&mut h, "running", running);
    let frames =
        |n: u64| move |h: &Harness<'_, Live>| machine(h).frames.get("cap0") >= Some(&Some(n));
    until(&mut h, "the counts go on", frames(2240));
    assert!(!h.state().d.open);
    assert_eq!(h.state().d.button_label(), "Capture (running)…");

    h.state_mut().d.show_window();
    let shows = |label| move |h: &Harness<'_, Live>| h.query_by_label(label).is_some();
    until(&mut h, "Stop", shows("Stop capture"));
    until(
        &mut h,
        "counts",
        shows("Channel A, port cap0, 100 Mb/s, 2240 frames"),
    );
    click(&mut h, "Close");
    // it ends in a way of its own
    let mut other = other_client(tmp.path());
    let held = other.status(None).unwrap().reservations;
    other.release(&held[0].id, None).unwrap();
    until(&mut h, "the file", |h| h.state().opened.is_some());
    assert!(!h.state().d.open);
    assert_eq!(h.state().d.button_label(), "Capture…");
}
