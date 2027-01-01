// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The reader of a port against a file that the test writes, and the lock that it holds.

use std::fs;
use std::io::Write as _;
use std::path::Path;
use std::sync::mpsc::{self, Receiver};
use std::time::Instant;

use softes664_capture_agent::clock::Reading as ClockReading;
use softes664_capture_agent::environment::BootId;
use softes664_capture_agent::pcapng::{
    ClockBlock, Packet, Section, Totals, clock_block, enhanced_packet, first_blocks, statistics,
};

use super::*;
use crate::agent::port_lock;

/// Longest wait for a message.
const LIMIT: Duration = Duration::from_secs(10);

/// A reader that runs, and the lock of its port as the recorder holds it.
struct Reading {
    dir: tempfile::TempDir,
    lock: Option<File>,
    main: Receiver<Msg>,
    frames: Arc<AtomicU64>,
    first: Receiver<usize>,
}

impl Reading {
    /// The port 1 of the run 7.
    fn start() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let lock = port_lock::take(dir.path(), "p").unwrap();
        Self::start_in(dir, Some(lock))
    }

    /// The same on a port whose recorder is gone before the first look, with `bytes` in its file.
    fn start_late(bytes: &[u8]) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let lock = port_lock::take(dir.path(), "p").unwrap();
        // not by its end: a child that another test starts just then has a copy
        lock.unlock().unwrap();
        append(&dir.path().join("rec"), bytes);
        Self::start_in(dir, None)
    }

    fn start_in(dir: tempfile::TempDir, lock: Option<File>) -> Self {
        let (tell, main) = mpsc::channel();
        let frames = Arc::new(AtomicU64::new(0));
        let (first_frame, first) = mpsc::channel();
        let reader = Reader {
            run_id: 7,
            port: 1,
            path: dir.path().join("rec"),
            lock: Arc::new(Watch::open(dir.path(), "p").unwrap()),
            first_frame: Some(first_frame),
            frames: Arc::clone(&frames),
            main: tell,
        };
        thread::spawn(move || reader.run(thread::spawn(|| {})));
        Self {
            dir,
            lock,
            main,
            frames,
            first,
        }
    }

    fn write(&self, bytes: &[u8]) {
        append(&self.dir.path().join("rec"), bytes);
    }

    /// The recorder is gone.
    fn gone(&mut self) {
        self.lock = None;
    }

    /// The next message; `None` when none comes for a while.
    fn told(&self, limit: Duration) -> Option<Msg> {
        self.main.recv_timeout(limit).ok()
    }

    #[track_caller]
    fn started(&self) {
        let msg = self.told(LIMIT);
        assert!(
            matches!(
                msg,
                Some(Msg::Started {
                    run_id: 7,
                    port: 1,
                    ..
                })
            ),
            "{msg:?}"
        );
    }

    #[track_caller]
    fn ended(&self, want: FileEnd) {
        let msg = self.told(LIMIT);
        assert!(
            matches!(msg, Some(Msg::PortEnded { run_id: 7, port: 1, end, .. }) if end == want),
            "{msg:?}, not {want:?}"
        );
    }

    /// The frames counted so far.
    fn counted(&self) -> u64 {
        self.frames.load(Ordering::Relaxed)
    }
}

fn append(path: &Path, bytes: &[u8]) {
    let file = File::options().create(true).append(true).open(path);
    file.unwrap().write_all(bytes).unwrap();
}

/// The first two blocks of a recorder's file.
fn head() -> Vec<u8> {
    first_blocks(&Section {
        interface: "p",
        card: "8086:1521",
        system: "test",
        set_up: "test",
    })
    .unwrap()
}

/// The frame stamped `stamp_ns`.
fn frame(stamp_ns: u64) -> Vec<u8> {
    let mut block = Vec::new();
    let packet = Packet {
        number: stamp_ns,
        stamp_ns,
        tag: None,
        data: &[5; 60],
        losses: 0,
    };
    enhanced_packet(&packet, &mut block).unwrap();
    block
}

fn totals(card_drops: u64, socket_drops: u64) -> Vec<u8> {
    statistics(&Totals {
        stamp_ns: 9,
        card_drops,
        socket_drops,
        losses: 0,
        damaged: 0,
    })
    .unwrap()
}

/// The reading of the clock of the card at `card_ns`.
fn clock(card_ns: u64) -> Vec<u8> {
    let boot = BootId::decode("0f1e2d3c-4b5a-6978-8796-a5b4c3d2e1f0").unwrap();
    let reading = ClockReading {
        card_ns,
        read_ns: card_ns + 8,
        before_ns: card_ns,
        after_ns: card_ns + 2000,
    };
    clock_block(&ClockBlock {
        reading,
        link_down: false,
        boot: &boot,
    })
    .unwrap()
}

/// An empty file is no start; the first two blocks are, and what comes after the end of the
/// recorder's last look is read too.
#[test]
fn a_file_is_read_along_to_its_end() {
    let mut r = Reading::start();
    r.write(b"");
    assert!(r.told(EVERY * 4).is_none(), "started by an empty file");
    let head = head();
    r.write(&head[..head.len() - 1]);
    assert!(r.told(EVERY * 4).is_none(), "started by a cut block");
    r.write(&head[head.len() - 1..]);
    r.started();
    r.write(&[clock(1), frame(1), clock(2), frame(2)].concat());
    assert_eq!(r.first.recv_timeout(LIMIT), Ok(1));
    let t0 = Instant::now();
    while r.counted() < 2 {
        assert!(t0.elapsed() < LIMIT, "{} counted", r.counted());
        thread::sleep(EVERY);
    }
    r.write(&[frame(3), totals(4, 3)].concat());
    r.gone();
    r.ended(FileEnd::Whole { drops: Some(7) });
    assert_eq!(r.counted(), 3);
    assert!(r.first.try_recv().is_err(), "told once");
}

/// A recorder that is gone before anybody looked at its file: the start that is read then is told
/// before the end, and with no later time.
#[test]
fn a_start_seen_after_the_end_is_not_later() {
    let r = Reading::start_late(&[head(), frame(1), totals(0, 0)].concat());
    let started = r.told(LIMIT);
    let Some(Msg::Started { at_ns: started, .. }) = started else {
        panic!("{started:?}")
    };
    let ended = r.told(LIMIT);
    let Some(Msg::PortEnded { at_ns: ended, .. }) = ended else {
        panic!("{ended:?}")
    };
    assert!(started <= ended, "{} ns later", started - ended);
}

/// The port ends only when its lock is free, whatever is in the file.
#[test]
fn totals_alone_are_no_end() {
    let mut r = Reading::start();
    r.write(&[head(), totals(0, 0)].concat());
    r.started();
    assert!(r.told(EVERY * 4).is_none());
    r.gone();
    r.ended(FileEnd::Whole { drops: Some(0) });
}

#[test]
fn a_file_without_its_totals_is_cut() {
    for rest in [
        vec![],
        frame(2)[..50].to_vec(),
        totals(0, 0)[..20].to_vec(),
        clock(2),
    ] {
        let mut r = Reading::start();
        r.write(&[head(), frame(1), rest].concat());
        r.started();
        r.gone();
        r.ended(FileEnd::Cut);
        assert_eq!(r.counted(), 1);
    }
}

#[test]
fn a_port_without_a_file_ends_too() {
    let mut r = Reading::start();
    r.gone();
    r.ended(FileEnd::Cut);
    // one that is taken away again while it is open
    let mut r = Reading::start();
    r.write(b"");
    thread::sleep(EVERY * 3);
    fs::remove_file(r.dir.path().join("rec")).unwrap();
    r.gone();
    r.ended(FileEnd::Cut);
}

/// Told at once and once, with the frames before it; the end still waits for the recorder.
#[test]
fn a_file_that_cannot_be_read_is_told_at_once() {
    let mut r = Reading::start();
    r.write(&[head(), frame(1), vec![0; 12], frame(2)].concat());
    r.started();
    let msg = r.told(LIMIT);
    assert!(
        matches!(
            msg,
            Some(Msg::ReadFailed {
                run_id: 7,
                port: 1,
                ..
            })
        ),
        "{msg:?}"
    );
    r.write(&[frame(3), totals(0, 0)].concat());
    assert!(r.told(EVERY * 4).is_none());
    r.gone();
    r.ended(FileEnd::Unread);
    assert_eq!(r.counted(), 1);
}

/// A link in place of the file, a folder.
#[test]
fn only_a_file_is_read() {
    let link = |path: &Path| std::os::unix::fs::symlink("/dev/null", path).unwrap();
    let folder = |path: &Path| fs::create_dir(path).unwrap();
    for make in [link as fn(&Path), folder] {
        let mut r = Reading::start();
        make(&r.dir.path().join("rec"));
        assert!(matches!(r.told(LIMIT), Some(Msg::ReadFailed { .. })));
        r.gone();
        r.ended(FileEnd::Unread);
    }
}
