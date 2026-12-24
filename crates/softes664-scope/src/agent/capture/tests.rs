// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
use std::os::fd::AsRawFd;
use std::os::unix::process::CommandExt;

use super::writer::FRAME_QUEUE;
use super::*;
use crate::agent::config::FileConfig;
use crate::agent::guard::PID_LINE;
use crate::agent::start::Run;
use crate::agent::tcpdump::test_bins;
use crate::agent::{Agent, Config};
use crate::remote::proto::Outcome;

fn log_of(lines: &[&str]) -> ErrLog {
    let mut log = ErrLog::default();
    for l in lines {
        log.push((*l).to_string());
    }
    log
}

#[test]
fn only_time_stamp_warnings_count() {
    let benign = log_of(&[
        "tcpdump: WARNING: cap0: no IPv4 address assigned",
        "tcpdump: WARNING: snaplen raised from 0 to 262144",
        "tcpdump: listening on cap0, link-type EN10MB (Ethernet), snapshot length 262144 bytes",
    ]);
    assert_eq!(benign.warning, None);
    assert!(benign.listening);
    for line in [
        "tcpdump: WARNING: When trying to set timestamp type 'adapter_unsynced' on cap0: That \
         type of time stamp is not supported by that device",
        "Warning: tstamp type cannot be set",
        "tcpdump: warning: time stamp precision nano not supported",
    ] {
        assert_eq!(log_of(&[line]).warning.as_deref(), Some(line), "{line}");
    }
}

#[test]
fn the_guard_pid_line_is_kept_apart() {
    let log = log_of(&[&format!("{PID_LINE}4242"), "tcpdump: listening on p"]);
    assert_eq!(log.tcpdump_pid, Some(4242));
    assert_eq!(log.tail(), "tcpdump: listening on p");
    assert_eq!(log_of(&[&format!("{PID_LINE}x")]).tcpdump_pid, None);
}

/// A guard that has to be killed takes tcpdump with it (an idle tcpdump would otherwise run
/// on: it never writes, so it never gets SIGPIPE).
#[test]
#[expect(
    unsafe_code,
    reason = "libc FFI (kill), each block with its SAFETY comment"
)]
fn killing_a_stuck_guard_kills_tcpdump() {
    let fake = test_bins::fake();
    let mut cmd = tcpdump::guard_command(&test_bins::guard(), &fake, "p", "");
    cmd.env("SCOPE_FAKE", "p=idle").process_group(0);
    let mut guard = cmd.spawn().unwrap();
    let log = Arc::new(Mutex::new(ErrLog::default()));
    {
        let err = guard.stderr.take().unwrap();
        let log = Arc::clone(&log);
        thread::spawn(move || read_stderr(err, "p", &log));
    }
    let t0 = Instant::now();
    let pid = loop {
        if let Some(pid) = lock(&log).tcpdump_pid {
            break pid;
        }
        if t0.elapsed() > Duration::from_secs(10) {
            test_bins::kill_group(guard.id());
            let _ = guard.wait();
            panic!("no pid line: {}", lock(&log).text());
        }
        thread::sleep(POLL);
    };
    let status = reap(&mut guard, "p", &log, Duration::ZERO);
    assert!(status.is_some());
    let t0 = Instant::now();
    // SAFETY: kill(2) with signal 0 only checks whether `pid` exists.
    while unsafe { libc::kill(pid, 0) } == 0 {
        if t0.elapsed() > Duration::from_secs(5) {
            // SAFETY: the fake this test started, still running.
            unsafe { libc::kill(pid, libc::SIGKILL) };
            panic!("tcpdump {pid} still runs after its guard was killed");
        }
        thread::sleep(POLL);
    }
}

/// dup2(2) of `from` onto `to`, close-on-exec like every descriptor Rust opens (else children
/// that other tests spawn meanwhile inherit it, and its file's lock with it).
#[expect(
    unsafe_code,
    reason = "libc FFI (dup2, fcntl), each block with its SAFETY comment"
)]
fn dup2_cloexec(from: libc::c_int, to: libc::c_int) {
    // SAFETY: dup2(2) and fcntl(2) on descriptors the caller keeps open.
    unsafe {
        assert!(libc::dup2(from, to) >= 0);
        assert!(libc::fcntl(to, libc::F_SETFD, libc::FD_CLOEXEC) >= 0);
    }
}

/// A writer of `path` with one interface whose descriptor reads only (every write fails
/// with EBADF) until `writable` is put back onto it.
#[expect(
    unsafe_code,
    reason = "libc FFI (fcntl, from_raw_fd), each block with its SAFETY comment"
)]
fn failing_writer(path: &Path) -> (Writer<File>, File) {
    let mut w = Writer::new(
        File::create(path).unwrap(),
        &Meta::default(),
        &[Some(Net::A)],
        None,
    )
    .unwrap();
    w.add_interface("p").unwrap();
    // SAFETY: fcntl(2) F_DUPFD_CLOEXEC of the descriptor the writer's file owns.
    let writable = unsafe { libc::fcntl(w.get_ref().as_raw_fd(), libc::F_DUPFD_CLOEXEC, 0) };
    assert!(writable >= 0);
    // SAFETY: a new descriptor that nothing else owns.
    let writable = unsafe { <File as std::os::fd::FromRawFd>::from_raw_fd(writable) };
    let ro = File::open(path).unwrap();
    dup2_cloexec(ro.as_raw_fd(), w.get_ref().as_raw_fd());
    (w, writable)
}

fn frame() -> ToWriter {
    ToWriter::Frame {
        iface: 0,
        stamp_ns: 1,
        data: vec![0; 60],
        raw: vec![1; 76],
    }
}

#[test]
fn the_frame_queue_is_bounded() {
    let (tx, _rx) = mpsc::sync_channel::<ToWriter>(FRAME_QUEUE);
    for _ in 0..FRAME_QUEUE {
        tx.try_send(frame()).unwrap();
    }
    assert!(matches!(
        tx.try_send(frame()),
        Err(mpsc::TrySendError::Full(_))
    ));
}

/// A capture without ports on `w` (a running writer thread) and the queue to it; `lock` is
/// the capture's second descriptor of the file.
fn writing_capture(dir: &Path, w: Writer<File>, lock: File) -> (Capture, Receiver<Msg>) {
    let out = Output {
        file: w,
        pcaps: Vec::new(),
    };
    writing_set(dir, out, vec![lock])
}

/// A capture without ports on `out` (a running writer thread) and the queue to it; `locks` are
/// the capture's second descriptors of its files, the capture file first.
fn writing_set(dir: &Path, out: Output, locks: Vec<File>) -> (Capture, Receiver<Msg>) {
    let file = "f.scope.pcapng";
    let pcaps = out.pcaps.iter().map(|(name, _)| name.clone()).collect();
    let counts: Arc<Vec<AtomicU64>> = Arc::new(vec![AtomicU64::new(0)]);
    let abandon = Arc::new(AtomicBool::new(false));
    let (to_writer, from_main) = frame_queue();
    let (main, msgs) = mpsc::channel();
    let writer = {
        let counts = Arc::clone(&counts);
        let abandon = Arc::clone(&abandon);
        thread::spawn(move || write_loop(out, &from_main, &counts, &abandon, 7, file, &main))
    };
    let cap = Capture {
        run_id: 7,
        file: file.into(),
        end_system: "es".into(),
        dir: dir.into(),
        pcaps,
        ports: Vec::new(),
        to_writer: Some(to_writer),
        writer: Some(writer),
        abandon,
        locks,
        aside: move_aside,
        counts,
        clocks: None,
        started: Instant::now(),
        errors: Vec::new(),
    };
    (cap, msgs)
}

/// Writes `frame()` through the capture's queue.
fn send_frame(cap: &Capture) {
    cap.to_writer.as_ref().unwrap().send(frame()).unwrap();
}

/// The failing writer of `failing_writer` in a capture, after one failed frame write and with
/// the disk working again; the file is locked as by `store::create_capture`, only by the
/// capture's own descriptor. Gives the file size after the failure.
fn failed_capture(dir: &Path) -> (Capture, u64) {
    let path = dir.join("f.scope.pcapng");
    let (w, writable) = failing_writer(&path);
    let fd = w.get_ref().as_raw_fd();
    assert!(store::try_lock(&writable, true).unwrap());
    let (cap, msgs) = writing_capture(dir, w, writable.try_clone().unwrap());
    send_frame(&cap);
    assert!(matches!(
        msgs.recv_timeout(Duration::from_secs(10)),
        Ok(Msg::WriteFailed { run_id: 7, .. })
    ));
    let before = writable.metadata().unwrap().len();
    // The disk works again: later frames are still dropped.
    // The writer's descriptor stays open until the thread ends.
    dup2_cloexec(writable.as_raw_fd(), fd);
    send_frame(&cap);
    (cap, before)
}

/// A frame write that failed fails the stop even when the disk works again by then: the
/// file is set aside as `.failed` (not a capture file name) and gets no stats block.
#[test]
fn a_failed_frame_write_fails_the_stop_and_sets_the_file_aside() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("f.scope.pcapng");
    let (cap, before) = failed_capture(dir.path());
    let (_tx, rx) = mpsc::channel();
    let err = cap.stop(&rx, &mut VecDeque::new()).unwrap_err();
    assert!(
        err.contains("a frame write failed") && err.contains("f.scope.pcapng.failed"),
        "{err}"
    );
    assert!(!path.exists());
    let failed = dir.path().join("f.scope.pcapng.failed");
    // Neither the later frame nor a stats block was written.
    assert_eq!(fs::metadata(&failed).unwrap().len(), before);
    assert!(!proto::valid_file_name("f.scope.pcapng.failed"));
    let left = store::list_files(dir.path()).unwrap();
    assert!(left.is_empty(), "{left:?}");
}

#[test]
fn a_failing_capture_file_is_reported_once() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("f.scope.pcapng");
    let (w, _writable) = failing_writer(&path);
    let counts: Arc<Vec<AtomicU64>> = Arc::new(vec![AtomicU64::new(0)]);
    let (to_writer, from_main) = mpsc::channel();
    let (main, msgs) = mpsc::channel();
    let writer = {
        let counts = Arc::clone(&counts);
        let no = AtomicBool::new(false);
        let out = Output {
            file: w,
            pcaps: Vec::new(),
        };
        thread::spawn(move || {
            write_loop(out, &from_main, &counts, &no, 7, "f.scope.pcapng", &main);
        })
    };
    for _ in 0..3 {
        to_writer.send(frame()).unwrap();
    }
    drop(to_writer);
    writer.join().unwrap();
    let msgs: Vec<Msg> = msgs.try_iter().collect();
    assert_eq!(msgs.len(), 1, "{msgs:?}");
    match &msgs[0] {
        Msg::WriteFailed { run_id: 7, msg } => {
            assert!(
                msg.contains("f.scope.pcapng") && msg.contains("later frames are lost"),
                "{msg}"
            );
        }
        other => panic!("{other:?}"),
    }
    assert_eq!(counts[0].load(Ordering::Relaxed), 0);
}

/// The writer has closed its descriptor of a failed file by the time `finish` answers, yet
/// no client can open it until it is set aside: the capture's own descriptor keeps
/// the exclusive lock.
#[test]
fn a_failed_file_stays_locked_until_it_is_set_aside() {
    let dir = tempfile::tempdir().unwrap();
    let file = "f.scope.pcapng";
    let (mut cap, _) = failed_capture(dir.path());
    assert!(cap.finish(Vec::new(), None, FINISH_LIMIT).is_err());
    assert!(cap.writer.is_none(), "writer thread joined");
    let err = store::open_capture(dir.path(), file, false).unwrap_err();
    assert!(err.contains("in use"), "{err}");
    cap.set_aside();
    drop(cap);
    let failed = dir.path().join("f.scope.pcapng.failed");
    assert!(failed.exists());
    assert!(!dir.path().join(file).exists());
}

/// A FIFO at `path` that nobody reads, opened for a writer (read and write: the open does not wait
/// for a reader, and the pipe stays open).
#[expect(
    unsafe_code,
    reason = "libc FFI (mkfifo), each block with its SAFETY comment"
)]
fn fifo(path: &Path) -> File {
    use std::os::unix::ffi::OsStrExt as _;

    let c = std::ffi::CString::new(path.as_os_str().as_bytes()).unwrap();
    // SAFETY: mkfifo(2) with a valid path string.
    assert_eq!(unsafe { libc::mkfifo(c.as_ptr(), 0o600) }, 0);
    File::options().read(true).write(true).open(path).unwrap()
}

/// Fills the buffer of the FIFO `path`, so that its next write waits; gives the descriptor that
/// filled it.
fn fill_up(path: &Path) -> File {
    use std::io::Write as _;
    use std::os::unix::fs::OpenOptionsExt as _;

    let mut fill = File::options()
        .read(true)
        .write(true)
        .custom_flags(libc::O_NONBLOCK)
        .open(path)
        .unwrap();
    while fill.write(&[0]).is_ok() {}
    fill
}

/// Runs `finish` with a limit of 300 ms on `cap` in a thread, then empties the FIFO `fill` (reads
/// unblock the writer, whatever happened); gives the answer, the time it took and the capture.
fn finish_stalled(
    mut cap: Capture,
    mut fill: File,
) -> (Result<Written, String>, Duration, Capture) {
    let (done, answer) = mpsc::channel();
    thread::spawn(move || {
        let t0 = Instant::now();
        let r = cap.finish(Vec::new(), None, Duration::from_millis(300));
        let _ = done.send((r.map_err(|e| e.to_string()), t0.elapsed(), cap));
    });
    let got = answer.recv_timeout(Duration::from_secs(10));
    let mut buf = vec![0; 1 << 16];
    let t0 = Instant::now();
    while t0.elapsed() < Duration::from_millis(500) {
        let _ = std::io::Read::read(&mut fill, &mut buf);
        thread::sleep(POLL);
    }
    got.expect("finish waits for a stalled writer")
}

/// A writer stuck on the disk (here a FIFO that nobody reads) when every stream has ended
/// does not hold the stop: `finish` answers within its limit and gives the writer up.
#[test]
fn a_stalled_writer_does_not_hold_the_stop() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("f.scope.pcapng");
    let f = fifo(&path);
    let lock = f.try_clone().unwrap();
    let mut w = Writer::new(f, &Meta::default(), &[Some(Net::A)], None).unwrap();
    w.add_interface("p").unwrap();
    let fill = fill_up(&path);
    let (cap, _msgs) = writing_capture(dir.path(), w, lock);
    let (r, took, cap) = finish_stalled(cap, fill);
    let err = r.unwrap_err();
    assert!(err.contains("not written and synced"), "{err}");
    assert!(took < Duration::from_secs(5), "{took:?}");
    assert!(cap.writer.is_none());
    assert!(cap.abandon.load(Ordering::SeqCst));
    cap.set_aside();
    assert!(dir.path().join("f.scope.pcapng.failed").exists());
}

/// A capture file and, from `pcap`, its pcap `f-A.pcap` of the port `p`, each locked by the
/// capture as by `store::create_capture`.
fn with_pcap(dir: &Path, pcap: File) -> (Capture, Receiver<Msg>) {
    let f = File::create(dir.join("f.scope.pcapng")).unwrap();
    assert!(store::try_lock(&f, true).unwrap());
    let locks = vec![f.try_clone().unwrap(), pcap.try_clone().unwrap()];
    let mut w = Writer::new(f, &Meta::default(), &[Some(Net::A)], None).unwrap();
    w.add_interface("p").unwrap();
    let out = Output {
        file: w,
        pcaps: vec![("f-A.pcap".into(), pcap)],
    };
    writing_set(dir, out, locks)
}

/// The names in `dir`, sorted.
fn names_in(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

/// A failed write of a pcap fails the stop like one of the capture file: every file of the capture
/// is set aside.
#[test]
fn a_failed_pcap_write_fails_the_stop_and_sets_every_file_aside() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    fs::write(d.join("f-A.pcap"), b"").unwrap();
    // Read only: every write fails.
    let pcap = File::open(d.join("f-A.pcap")).unwrap();
    assert!(store::try_lock(&pcap, true).unwrap());
    let (cap, msgs) = with_pcap(d, pcap);
    send_frame(&cap);
    match msgs.recv_timeout(Duration::from_secs(10)) {
        Ok(Msg::WriteFailed { run_id: 7, msg }) => {
            assert!(msg.contains("writing f-A.pcap"), "{msg}");
        }
        other => panic!("{other:?}"),
    }
    let (_tx, rx) = mpsc::channel();
    let err = cap.stop(&rx, &mut VecDeque::new()).unwrap_err();
    assert!(
        err.contains("captures/f.scope.pcapng.failed and captures/f-A.pcap.failed"),
        "{err}"
    );
    assert_eq!(names_in(d), ["f-A.pcap.failed", "f.scope.pcapng.failed"]);
}

/// A pcap write stuck on the disk is answered within the limit; the files stay locked until they
/// are set aside together.
#[test]
fn a_stalled_pcap_write_does_not_hold_the_stop() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    let pcap = fifo(&d.join("f-A.pcap"));
    let fill = fill_up(&d.join("f-A.pcap"));
    let (cap, _msgs) = with_pcap(d, pcap);
    send_frame(&cap);
    let (r, took, cap) = finish_stalled(cap, fill);
    let err = r.unwrap_err();
    assert!(err.contains("not written and synced"), "{err}");
    assert!(took < Duration::from_secs(5), "{took:?}");
    let refused = store::open_capture(d, "f.scope.pcapng", false).unwrap_err();
    assert!(refused.contains("in use"), "{refused}");
    cap.set_aside();
    assert_eq!(names_in(d), ["f-A.pcap.failed", "f.scope.pcapng.failed"]);
}

/// Lets `stalled_aside` go on.
static ASIDE_GATE: AtomicBool = AtomicBool::new(false);

/// A set-aside stuck on a stalled disk: waits for `ASIDE_GATE` (at most 20 s) before it
/// renames the files.
fn stalled_aside(dir: &Path, set: &[String]) -> String {
    let t0 = Instant::now();
    while !ASIDE_GATE.load(Ordering::SeqCst) && t0.elapsed() < Duration::from_secs(20) {
        thread::sleep(POLL);
    }
    move_aside(dir, set)
}

/// A rename (or unlink) that hangs on a stalled disk does not hold the stop: it answers
/// within its bound, and the file stays locked (no fetch) until it is set aside.
#[test]
fn a_stalled_set_aside_does_not_hold_the_stop() {
    let dir = tempfile::tempdir().unwrap();
    let file = "f.scope.pcapng";
    let (mut cap, _) = failed_capture(dir.path());
    cap.aside = stalled_aside;
    let (_tx, rx) = mpsc::channel();
    let t0 = Instant::now();
    let err = cap.stop(&rx, &mut VecDeque::new()).unwrap_err();
    let took = t0.elapsed();
    assert!(took < ASIDE_LIMIT + Duration::from_secs(3), "{took:?}");
    assert!(
        err.contains("a frame write failed") && err.contains("did not end"),
        "{err}"
    );
    // The capture is gone, the set-aside still holds the lock.
    assert!(dir.path().join(file).exists());
    let refused = store::open_capture(dir.path(), file, false).unwrap_err();
    assert!(refused.contains("in use"), "{refused}");
    ASIDE_GATE.store(true, Ordering::SeqCst);
    let failed = dir.path().join("f.scope.pcapng.failed");
    let t0 = Instant::now();
    while !failed.exists() {
        assert!(t0.elapsed() < Duration::from_secs(10), "not set aside");
        thread::sleep(POLL);
    }
    assert!(!dir.path().join(file).exists());
}

/// The port `p` with its stream open and its guard already reaped, so that no stop signals it.
fn open_port() -> Live {
    let mut guard = std::process::Command::new("true").spawn().unwrap();
    let status = guard.wait().unwrap();
    Live {
        name: "p".into(),
        guard,
        log: Arc::new(Mutex::new(ErrLog::default())),
        pump: None,
        header_at: Some(Instant::now()),
        ended: false,
        status: Some(status),
        failed: None,
    }
}

/// A port whose stream has not ended at the stop may still have frames for the queue: no
/// `Finish` (they would come after it and be lost), the file is given up and the writer ends
/// at its next frame without a stats block.
#[test]
fn a_stream_still_open_at_the_stop_gives_up_the_file() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("f.scope.pcapng");
    let f = File::create(&path).unwrap();
    assert!(store::try_lock(&f, true).unwrap());
    let lock = f.try_clone().unwrap();
    let mut w = Writer::new(f, &Meta::default(), &[Some(Net::A)], None).unwrap();
    w.add_interface("p").unwrap();
    let (mut cap, _msgs) = writing_capture(dir.path(), w, lock);
    cap.ports.push(open_port());
    let frames = cap.to_writer.clone().unwrap();
    send_frame(&cap);
    let err = cap.finish(Vec::new(), None, FINISH_LIMIT).unwrap_err();
    assert!(err.to_string().contains("port p did not end"), "{err}");
    // The reader's last frame: the writer drops it and ends, which unblocks the reader.
    let _ = frames.send(frame());
    assert!(cap.writer.is_none());
    let t0 = Instant::now();
    while frames.send(frame()).is_ok() {
        assert!(t0.elapsed() < Duration::from_secs(10), "writer did not end");
        thread::sleep(POLL);
    }
    drop(cap);
    let cap = scope_file::pcapng::read(&fs::read(&path).unwrap()).unwrap();
    assert!(cap.stats.is_none(), "no stats block");
}

/// An agent in `dir` whose capture, on the port `p`, has one frame; `waiting` has come for it, and
/// nothing more comes.
fn agent_with(dir: &Path, waiting: Vec<Msg>) -> Agent {
    let captures = dir.join("captures");
    fs::create_dir(&captures).unwrap();
    let f = File::create(captures.join("f.scope.pcapng")).unwrap();
    let lock = f.try_clone().unwrap();
    let mut w = Writer::new(f, &Meta::default(), &[Some(Net::A)], None).unwrap();
    w.add_interface("p").unwrap();
    let (mut capture, _) = writing_capture(&captures, w, lock);
    capture.ports.push(open_port());
    send_frame(&capture);
    let cfg = Config::new(FileConfig {
        socket: dir.join("s"),
        data_dir: dir.into(),
        table_roots: Vec::new(),
        tcpdump: "/none".into(),
        sysfs: dir.join("sys"),
        ports: Vec::new(),
    })
    .unwrap();
    let cards = cfg.cards.set(&[], 100).unwrap();
    let (tx, rx) = mpsc::channel();
    for msg in waiting {
        tx.send(msg).unwrap();
    }
    let mut agent = Agent::new(cfg, mpsc::channel().0, rx);
    agent.captures.add(Run {
        capture,
        cards,
        reservation: None,
    });
    agent
}

fn line(line: &str) -> Msg {
    Msg::Line {
        conn: 1,
        at: Instant::now(),
        line: line.into(),
    }
}

/// The stream of the port `p` ended by itself.
fn port_ended() -> Msg {
    Msg::PortEnded {
        run_id: 7,
        port: 0,
        why: None,
    }
}

/// A port that ended while the agent was busy has all its frames in the file: neither a stop nor a
/// signal that came before its end or after it waits for it once more and gives the file up.
#[test]
fn a_port_that_ended_before_the_stop_is_not_waited_for() {
    let stop = || line(r#"{"cmd":"stop","file":"f.scope.pcapng"}"#);
    for waiting in [
        vec![stop(), port_ended()],
        vec![port_ended(), stop()],
        vec![Msg::Shutdown, port_ended()],
        vec![port_ended(), Msg::Shutdown],
        vec![stop(), port_ended(), Msg::Shutdown],
    ] {
        let came = format!("{waiting:?}");
        let dir = tempfile::tempdir().unwrap();
        let mut agent = agent_with(dir.path(), waiting);
        agent.serve();
        let outcome = agent
            .captures
            .last()
            .pop()
            .expect("a capture that ended")
            .outcome;
        assert!(
            matches!(&outcome, Outcome::Done(totals) if totals.frames["p"] == 1),
            "{came}: {outcome:?}"
        );
    }
}

/// What went wrong in the capture counts before the commands that came first, and a signal is seen
/// behind them; the commands keep their order.
#[test]
fn news_of_the_capture_goes_before_the_commands_that_wait() {
    let dir = tempfile::tempdir().unwrap();
    let write_failed = Msg::WriteFailed {
        run_id: 7,
        msg: "the disk is full".into(),
    };
    let waiting = vec![line("a"), port_ended(), line("b"), write_failed];
    let mut agent = agent_with(dir.path(), waiting);
    assert!(!agent.take_in());
    let errors = &agent.captures.by_run(7).unwrap().errors;
    assert!(
        matches!(&errors[..], [port, disk] if port.contains("port p") && disk == "the disk is full"),
        "{errors:?}"
    );
    assert!(
        matches!(agent.pending.make_contiguous(), [Msg::Line { line: a, .. }, Msg::Line { line: b, .. }]
            if a == "a" && b == "b"),
        "{:?}",
        agent.pending
    );
    agent.pending.push_back(Msg::Shutdown);
    assert!(agent.take_in());
}
