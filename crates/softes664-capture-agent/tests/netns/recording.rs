// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! Whole recordings on a real kernel, and the program itself refused on interfaces that are no card. They need the `/sys` of the namespace.
//!
//! A veth has no PCI device, no driver igb and no counters of a card: [`CardStandIn`] answers for
//! these. Everything else is the system: the socket, its ring, stamps and drops, the loss count, the
//! carrier, the stop signal, the file. In mode adapter the stand-in is a card whose clock is
//! `CLOCK_REALTIME`: the stamps of the kernel, which are of that clock, are given out as its own. The
//! program has no way to get such answers.

use std::ffi::{OsStr, OsString};
use std::io;
use std::path::Path;
use std::sync::mpsc::{self, Receiver, Sender as Notify};

use softes664_capture_agent::driver::KnownDriver;
use softes664_capture_agent::ends::{Abort, End};
use softes664_capture_agent::environment::{BootId, Driver};
use softes664_capture_agent::output::{Output, OutputFile};
use softes664_capture_agent::record;
use softes664_capture_agent::request::Request;
use softes664_capture_agent::slots::SLOTS;
use softes664_capture_agent::system::{
    CLOCK_SAMPLES, CardRead, ClockSample, Frame, LinkRead, LinkState, PciIds, Refresh, Setting,
};

use super::calls::{Sender, clock_ns, signal, thread_number};
use super::common::{self, Run};
use super::*;

#[path = "../../src/pcapng/walk.rs"]
mod walk;

/// The configuration file of these recordings.
const CONFIG: &str =
    "card=8086:1521 mode=host stamp_acc_ns=50000 timebase_ppb=5000 evidence=TVP-CAPAG/test\n";
/// The same for mode adapter: the stamps are from after the arrival, and a time service may steer
/// the clock.
const CONFIG_ADAPTER: &str = "card=8086:1521 mode=adapter stamp_acc_ns=1000000 timebase_ppb=100000 evidence=TVP-CAPAG/test\n";
/// How long one step of a recording may take before the test fails.
const STEP: Duration = Duration::from_secs(20);
/// How long the traffic is quiet before a loss of the link and after its return.
const QUIET: Duration = Duration::from_millis(100);
/// How long the link is away: above the 200 ms in which a loss has to be found, so that a pass held
/// at the loss does not find the link back within them.
const AWAY: Duration = Duration::from_millis(300);
/// How often a recording is made again when the kernel held a pass at the loss: a correct abort,
/// since the change of the link holds the lock that the read of the carrier waits for.
const ATTEMPTS: usize = 10;

/// The system with what a veth lacks: the identity, the driver name and the counters of a card.
struct CardStandIn {
    system: Linux,
    /// The mode of the recording.
    mode: Mode,
    /// Told when the socket is bound.
    bound: Notify<()>,
}

impl CardStandIn {
    /// Fails in mode host, which `why`.
    fn assert_adapter(&self, why: &str) {
        assert_eq!(self.mode, Mode::Adapter, "mode host {why}");
    }
}

impl System for CardStandIn {
    fn pci_ids(&mut self) -> Result<Option<PciIds>, OsError> {
        let own = self.system.pci_ids()?;
        assert_eq!(own, None, "PCI ids of a veth");
        Ok(Some(PciIds {
            vendor: 0x8086,
            device: 0x1521,
        }))
    }

    fn driver(&mut self) -> Result<Driver, OsError> {
        let own = self.system.driver()?;
        Ok(Driver {
            name: "igb".to_owned(),
            ..own
        })
    }

    fn bind(&mut self) -> Result<(), OsError> {
        self.system.bind()?;
        let _ = self.bound.send(());
        Ok(())
    }

    fn card(&mut self, _: KnownDriver) -> Result<CardRead, OsError> {
        let before_ns = self.system.now_ns();
        let before = self.system.link()?;
        let link = self.system.link()?;
        Ok(CardRead {
            missed: 0,
            errors: 0,
            rfc: 0,
            rjc: 0,
            tx_timeouts: 0,
            link,
            refresh: Refresh::of(&before, &link, true)?,
            before_ns,
            after_ns: self.system.now_ns(),
        })
    }

    fn set_stamp_filter_all(&mut self) -> Result<(), OsError> {
        self.assert_adapter("asks nothing of the card");
        Ok(())
    }

    fn stamp_filter_is_all(&mut self) -> Result<bool, OsError> {
        self.assert_adapter("asks nothing of the card");
        Ok(true)
    }

    fn ask_stamps(&mut self, mode: Mode) -> Result<(), OsError> {
        assert_eq!(mode, self.mode);
        self.system.ask_stamps(Mode::Host)
    }

    fn frame(&self, place: usize) -> Result<Frame<'_>, OsError> {
        let mut frame = self.system.frame(place)?;
        if let (Mode::Adapter, Stamp::Software(ns)) = (self.mode, frame.stamp) {
            frame.stamp = Stamp::RawHardware(ns);
        }
        Ok(frame)
    }

    fn tx_timeouts(&mut self, _: KnownDriver) -> Result<u64, OsError> {
        self.assert_adapter("does not follow the clock of the card");
        Ok(0)
    }

    fn clock(&mut self) -> Result<[ClockSample; CLOCK_SAMPLES], OsError> {
        self.assert_adapter("does not follow the clock of the card");
        Ok(std::array::from_fn(|_| ClockSample {
            host_before_ns: clock_ns(libc::CLOCK_MONOTONIC_RAW),
            card_ns: clock_ns(libc::CLOCK_REALTIME),
            host_after_ns: clock_ns(libc::CLOCK_MONOTONIC_RAW),
        }))
    }

    fn raw_ns(&mut self) -> Result<u64, OsError> {
        self.assert_adapter("writes no reading of the clock of the card");
        self.system.raw_ns()
    }

    fn now_ns(&self) -> u64 {
        self.system.now_ns()
    }
    fn sleep_ns(&mut self, ns: u64) {
        self.system.sleep_ns(ns);
    }
    fn link_state(&mut self) -> Result<Option<LinkState>, OsError> {
        self.system.link_state()
    }
    fn virtual_functions(&mut self) -> Result<u32, OsError> {
        self.system.virtual_functions()
    }
    fn os_release(&mut self) -> Result<Vec<u8>, OsError> {
        self.system.os_release()
    }
    fn kernel_release(&mut self) -> Result<String, OsError> {
        self.system.kernel_release()
    }
    fn boot_id(&mut self) -> Result<BootId, OsError> {
        self.system.boot_id()
    }
    fn is_right(&mut self, setting: Setting) -> Result<bool, OsError> {
        self.system.is_right(setting)
    }
    fn correct(&mut self, driver: KnownDriver, setting: Setting) -> Result<(), OsError> {
        self.system.correct(driver, setting)
    }
    fn open_socket(&mut self) -> Result<(), OsError> {
        self.system.open_socket()
    }
    fn ask_promiscuous(&mut self) -> Result<(), OsError> {
        self.system.ask_promiscuous()
    }
    fn make_ring(&mut self) -> Result<(), OsError> {
        self.system.make_ring()
    }
    fn ignore_outgoing(&mut self) -> Result<bool, OsError> {
        self.system.ignore_outgoing()
    }
    fn stop_requested(&mut self) -> Result<bool, OsError> {
        self.system.stop_requested()
    }
    fn ready(&mut self) -> usize {
        self.system.ready()
    }
    fn release(&mut self, count: usize) {
        self.system.release(count);
    }
    fn wait(&mut self, ms: u32) -> Result<(), OsError> {
        self.system.wait(ms)
    }
    fn drops(&mut self) -> Result<u32, OsError> {
        self.system.drops()
    }
    fn socket_error(&mut self) -> Result<(), OsError> {
        self.system.socket_error()
    }
    fn link(&mut self) -> Result<LinkRead, OsError> {
        self.system.link()
    }
}

/// The write of the first frames, which waits.
struct Block {
    /// Told when the write begins.
    begins: Notify<()>,
    /// Gives the word to go on.
    goes_on: Receiver<()>,
}

/// The real file, one write of which may be blocked.
struct SlowFile {
    file: OutputFile,
    writes: usize,
    block: Option<Block>,
}

impl Output for SlowFile {
    fn append(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.writes += 1;
        // The first write is that of the two blocks.
        if let Some(block) = self.block.take_if(|_| self.writes == 2) {
            let _ = block.begins.send(());
            let word = block.goes_on.recv_timeout(STEP);
            assert!(word.is_ok(), "the blocked write: no word within {STEP:?}");
        }
        self.file.append(bytes)
    }
    fn look(&mut self) -> io::Result<()> {
        self.file.look()
    }
    fn create(&mut self) -> io::Result<()> {
        self.file.create()
    }
    fn remove(&mut self) -> io::Result<()> {
        self.file.remove()
    }
    fn sync(&mut self) -> io::Result<()> {
        self.file.sync()
    }
    fn cut_back(&mut self, bytes: u64) -> io::Result<()> {
        self.file.cut_back(bytes)
    }
    fn close(&mut self) -> io::Result<()> {
        self.file.close()
    }
}

/// A recorder in a thread of its own, so that the stop signal reaches it alone. Every wait for it has
/// a deadline; a thread left behind by a failed test ends with the test program.
struct Recorder {
    /// The number of its thread.
    thread: i32,
    end: Receiver<End>,
    /// Keeps the thread there after the end, so that a late signal has a target.
    _stays: Notify<()>,
}

impl Recorder {
    /// Starts a recording of the interface in `mode` into `output` and waits for its bind.
    fn start(mode: Mode, folder: &Path, output: &Path, block: Option<Block>) -> Recorder {
        let config = folder.join("capture.conf");
        let text = match mode {
            Mode::Adapter => CONFIG_ADAPTER,
            Mode::Host => CONFIG,
        };
        fs::write(&config, text).expect("write of the configuration file");
        let request = Request {
            interface: OWN.to_owned(),
            config,
            output: output.to_owned(),
            mode: Some(mode),
        };
        let (bound, is_bound) = mpsc::channel();
        let (tell_thread, thread) = mpsc::channel();
        let (tell_end, end) = mpsc::channel();
        let (stays, gone) = mpsc::channel::<()>();
        thread::spawn(move || {
            let mut system = CardStandIn {
                system: system(),
                mode,
                bound,
            };
            let mut file = SlowFile {
                file: OutputFile::new(&request.output),
                writes: 0,
                block,
            };
            let _ = tell_thread.send(thread_number());
            let end = record::run(&request, &mut system, &mut file);
            let _ = tell_end.send(end);
            let _ = gone.recv();
        });
        let recorder = Recorder {
            thread: thread
                .recv_timeout(STEP)
                .expect("the thread of the recorder begins"),
            end,
            _stays: stays,
        };
        if let Err(error) = is_bound.recv_timeout(STEP) {
            panic!(
                "expected a bind within {STEP:?}, got: {error}; the end: {:?}",
                recorder.end.try_recv().map(|end| end.line())
            );
        }
        recorder
    }

    /// Gives the stop request by SIGTERM and waits for the end.
    fn stop(self) -> End {
        signal(self.thread, libc::SIGTERM);
        match self.end.recv_timeout(STEP) {
            Ok(end) => end,
            Err(error) => panic!("expected an end within {STEP:?} of SIGTERM, got: {error}"),
        }
    }
}

/// Sends the frames `numbers`, slowly enough for the queue between the two interfaces, which holds
/// 1000 frames.
fn send(sender: &Sender, numbers: std::ops::Range<usize>, frame_of: fn(usize) -> Vec<u8>) {
    for number in numbers {
        sender.send(&frame_of(number));
        if number % 200 == 0 {
            thread::sleep(Duration::from_millis(1));
        }
    }
}

/// A frame of a capture.
struct Recorded {
    data: Vec<u8>,
    stamp_ns: u64,
    /// Its mark, empty without one.
    mark: String,
}

/// A reading of the clock of the card in a capture.
struct Clocked {
    /// The frames before it in the file.
    behind: usize,
    /// The clock of the card.
    card_ns: u64,
    /// The text behind its marker.
    text: String,
}

/// A capture: its frames in order, its readings and the values of its statistics block.
struct Capture {
    frames: Vec<Recorded>,
    clocked: Vec<Clocked>,
    card_drops: u64,
    socket_drops: u64,
    totals: String,
}

impl Capture {
    /// Reads the capture at `path`, which has to be whole and of `mode`.
    fn read(path: &Path, mode: &str) -> Capture {
        let bytes = fs::read(path).expect("read of the capture");
        let mut blocks = walk::walk(&bytes).unwrap_or_else(|why| panic!("the capture: {why}"));
        let kinds: Vec<u32> = blocks.iter().take(2).map(|block| block.kind).collect();
        assert_eq!(kinds, [0x0A0D_0D0A, 1], "the first two blocks");
        assert_eq!(blocks[1].codes(), [2, 15, 9, 1], "options of the interface");
        assert_eq!(blocks[1].text(2), OWN, "if_name");
        let set_up = blocks[1].text(1);
        assert!(
            set_up.starts_with(&format!("softes664-capture/1 card=8086:1521 mode={mode} ")),
            "set-up line: {set_up:?}"
        );
        let last = blocks.pop().expect("a last block");
        assert_eq!(last.kind, 5, "the last block: expected the statistics");
        assert_eq!(last.codes(), [5, 7, 1], "options of the statistics");
        let mut frames: Vec<Recorded> = Vec::new();
        let mut clocked = Vec::new();
        for block in blocks.drain(..).skip(2) {
            if block.kind == 5 {
                let text = block.text(1);
                let text = text.strip_prefix("softes664-clock/1 ");
                clocked.push(Clocked {
                    behind: frames.len(),
                    card_ns: block.stamp(4),
                    text: text.expect("a reading of the clock").to_owned(),
                });
                continue;
            }
            assert_eq!(block.kind, 6, "a block between the first two and the last");
            assert_eq!(block.word(12), block.word(16), "captured, original length");
            frames.push(Recorded {
                stamp_ns: block.stamp(4),
                mark: block.text(1),
                data: block.data,
            });
        }
        assert!(
            mode == "adapter" || clocked.is_empty(),
            "readings in mode host"
        );
        let last_ns = frames.last().map_or(0, |frame| frame.stamp_ns);
        assert_eq!(last.stamp(4), last_ns, "the time of the statistics block");
        Capture {
            frames,
            clocked,
            card_drops: last.number(5).expect("isb_ifdrop"),
            socket_drops: last.number(7).expect("isb_osdrop"),
            totals: last.text(1),
        }
    }

    /// Asserts that its frames are `sent` frames less the drops: those of `frame_of` from 0 on, in
    /// order and whole.
    fn assert_frames(&self, sent: usize, frame_of: fn(usize) -> Vec<u8>) {
        let drops = usize::try_from(self.socket_drops).unwrap();
        assert_eq!(
            self.frames.len() + drops,
            sent,
            "frames recorded ({}) and dropped ({drops}) against those sent",
            self.frames.len()
        );
        let differs = (0..self.frames.len()).find(|i| self.frames[*i].data != frame_of(*i));
        assert_eq!(differs, None, "the first frame that is not the one sent");
    }

    /// Asserts that the stamps never fall and are of this time: from 2026-01-01T00:00:00Z on.
    fn assert_stamps(&self) {
        let mut before = 1_767_225_600_000_000_000;
        for (i, frame) in self.frames.iter().enumerate() {
            assert!(
                frame.stamp_ns >= before,
                "frame {i}: expected a stamp from {before} on, got {}",
                frame.stamp_ns
            );
            before = frame.stamp_ns;
        }
    }

    /// The places of its marks and the marks.
    fn marks(&self) -> Vec<(usize, &str)> {
        let marks = self.frames.iter().enumerate();
        marks
            .filter(|(_, frame)| !frame.mark.is_empty())
            .map(|(i, frame)| (i, frame.mark.as_str()))
            .collect()
    }
}

/// Asserts that `folder` holds the files `names` and no other.
fn assert_files(folder: &Path, names: &[&str]) {
    let mut left: Vec<String> = fs::read_dir(folder)
        .expect("read of the folder")
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    left.sort();
    assert_eq!(left, names, "files in the folder of the test");
}

/// Verifies: TOR-CAPAG-005 (holds), TOR-CAPAG-012 (holds), TOR-CAPAG-018 (holds),
/// TOR-CAPAG-019 (holds), TOR-CAPAG-022 (holds), TOR-CAPAG-023 (holds), TOR-CAPAG-027 (holds),
/// TOR-CAPAG-029 (holds), TOR-CAPAG-030 (holds), TOR-CAPAG-033 (holds), TOR-CAPAG-046 (holds)
#[test]
#[ignore = "needs a network namespace: tools/test-recorder-netns.sh"]
fn a_whole_recording_has_every_frame_and_the_mark_of_a_loss() {
    /// Of every length from 60 to 1514 bytes.
    fn numbered(number: usize) -> Vec<u8> {
        frame(u32::try_from(number).unwrap(), 60 + number % 1455)
    }
    let _pair = Pair::new();
    let sender = Sender::new(PEER);
    let folder = tempfile::tempdir().expect("a folder for the capture");
    for attempt in 1..=ATTEMPTS {
        let output = folder.path().join(format!("x{attempt}.pcapng"));
        let recorder = Recorder::start(Mode::Host, folder.path(), &output, None);
        send(&sender, 0..1500, numbered);
        thread::sleep(QUIET);
        ip(&format!("link set {PEER} down"));
        thread::sleep(AWAY);
        ip(&format!("link set {PEER} up"));
        thread::sleep(QUIET);
        send(&sender, 1500..3000, numbered);
        let end = recorder.stop();
        if let End::Aborted(Abort::LossLate { elapsed_ns }) = end {
            println!("attempt {attempt}: the pass at the loss took {elapsed_ns} ns, once more");
            continue;
        }
        assert_eq!((end.status(), end.line()), (0, None), "the end");
        let capture = Capture::read(&output, "host");
        capture.assert_frames(3000, numbered);
        capture.assert_stamps();
        let mark = "softes664-link/1 losses=1";
        assert_eq!(capture.marks(), [(1500, mark)], "marks");
        assert_eq!(capture.totals, "softes664-link/1 losses=1 damaged=0");
        assert_eq!((capture.card_drops, capture.socket_drops), (0, 0), "drops");
        return;
    }
    panic!("expected one of {ATTEMPTS} recordings that found the loss within 200 ms");
}

/// The first write of a frame is blocked until more frames were sent than the ring holds.
///
/// Verifies: TOR-CAPAG-019 (holds), TOR-CAPAG-022 (holds), TOR-CAPAG-030 (holds)
#[test]
#[ignore = "needs a network namespace: tools/test-recorder-netns.sh"]
fn frames_sent_are_those_recorded_and_those_dropped() {
    fn short(number: usize) -> Vec<u8> {
        frame(u32::try_from(number).unwrap(), 60)
    }
    let _pair = Pair::new();
    let sender = Sender::new(PEER);
    let folder = tempfile::tempdir().expect("a folder for the capture");
    let output = folder.path().join("x1.pcapng");
    let (begins, has_begun) = mpsc::channel();
    let (go_on, goes_on) = mpsc::channel();
    let block = Block { begins, goes_on };
    let recorder = Recorder::start(Mode::Host, folder.path(), &output, Some(block));
    send(&sender, 0..1, short);
    if let Err(error) = has_begun.recv_timeout(STEP) {
        panic!("expected the write of a frame within {STEP:?}, got: {error}");
    }
    let sent = SLOTS + 1000;
    send(&sender, 1..sent, short);
    thread::sleep(NOTHING);
    go_on.send(()).expect("the write is still blocked");
    let end = recorder.stop();
    assert_eq!((end.status(), end.line()), (0, None), "the end");
    let capture = Capture::read(&output, "host");
    capture.assert_frames(sent, short);
    capture.assert_stamps();
    assert_eq!(capture.socket_drops, 1000, "frames above the ring");
    assert_eq!(capture.marks(), [], "marks");
    assert_eq!(capture.totals, "softes664-link/1 losses=0 damaged=0");
    assert_files(folder.path(), &["capture.conf", "x1.pcapng"]);
}

/// Bursts in the first 3 s, then one frame alone, just after which the stop request comes.
///
/// Verifies: TOR-CAPAG-012 (holds), TOR-CAPAG-032 (holds), TOR-CAPAG-035 (holds),
/// TOR-CAPAG-036 (holds)
#[test]
#[ignore = "needs a network namespace: tools/test-recorder-netns.sh"]
fn the_readings_of_the_clock_lie_behind_every_frame_from_before_them() {
    fn short(number: usize) -> Vec<u8> {
        frame(u32::try_from(number).unwrap(), 60)
    }
    let _pair = Pair::new();
    let sender = Sender::new(PEER);
    let folder = tempfile::tempdir().expect("a folder for the capture");
    let output = folder.path().join("x1.pcapng");
    let recorder = Recorder::start(Mode::Adapter, folder.path(), &output, None);
    for burst in 0..30 {
        send(&sender, burst * 100..(burst + 1) * 100, short);
        thread::sleep(QUIET);
    }
    send(&sender, 3000..3001, short);
    let end = recorder.stop();
    assert_eq!((end.status(), end.line()), (0, None), "the end");
    let capture = Capture::read(&output, "adapter");
    capture.assert_frames(3001, short);
    capture.assert_stamps();
    assert_eq!((capture.card_drops, capture.socket_drops), (0, 0), "drops");

    let boot = fs::read_to_string("/proc/sys/kernel/random/boot_id").unwrap();
    let tail = format!(" link=up boot={}", boot.trim_end());
    let count = capture.clocked.len();
    assert!(count >= 8, "expected a reading every 250 ms, got {count}");
    let mut last_after_ns = 0;
    let mut last_card_ns = 0;
    for Clocked {
        behind,
        card_ns,
        text,
    } in &capture.clocked
    {
        let times = text.strip_suffix(&tail).expect("link and boot");
        let times = times.strip_prefix("before_ns=").expect("the time before");
        let (before, after) = times.split_once(" after_ns=").expect("the time after");
        let [before_ns, after_ns] = [before, after].map(|time| time.parse::<u64>().unwrap());
        assert!(last_after_ns < before_ns && before_ns < after_ns, "{text}");
        assert!(last_card_ns < *card_ns, "{card_ns} after {last_card_ns}");
        (last_after_ns, last_card_ns) = (after_ns, *card_ns);
        let behind = capture.frames[*behind..].iter();
        let early = behind.filter(|frame| frame.stamp_ns + 1_000_000 < *card_ns);
        assert_eq!(early.count(), 0, "frames from before the reading {card_ns}");
    }
}

/// Runs the program itself for `interface`, the capture and its configuration file in `folder`.
fn program(interface: &str, folder: &Path) -> Run {
    let config = folder.join("capture.conf");
    fs::write(&config, CONFIG).expect("write of the configuration file");
    let output = folder.join("x1.pcapng");
    let args = [
        ("--interface", OsStr::new(interface)),
        ("--config", config.as_os_str()),
        ("--output", output.as_os_str()),
        ("--mode", OsStr::new("host")),
    ];
    let args: Vec<OsString> = args
        .into_iter()
        .flat_map(|(name, value)| [name.into(), value.to_owned()])
        .collect();
    common::run(&args)
}

/// TVP-CAPAG-007, 008 and 010 with the program itself. A veth set down is refused for its state or
/// for the PCI device it lacks, whichever is looked at first.
///
/// Verifies: TOR-CAPAG-003 (holds), TOR-CAPAG-007 (fails), TOR-CAPAG-011 (fails)
#[test]
#[ignore = "needs a network namespace: tools/test-recorder-netns.sh"]
fn the_program_refuses_interfaces_that_are_no_card() {
    let _pair = Pair::new();
    let folder = tempfile::tempdir().expect("a folder for the capture");
    let refused = |interface: &str, words: &[&str]| {
        let Run {
            status,
            stdout,
            stderr,
        } = program(interface, folder.path());
        assert_eq!(status, Some(2), "{interface}: status; line {stderr:?}");
        assert_eq!(stdout, "", "{interface}: standard output");
        assert!(
            stderr.contains(": refused: ") && stderr.matches('\n').count() == 1,
            "{interface}: expected the one line of a refusal, got {stderr:?}"
        );
        assert!(stderr.contains(interface), "{interface}: {stderr:?}");
        assert!(
            words.iter().any(|word| stderr.contains(word)),
            "{interface}: expected one of {words:?} in {stderr:?}"
        );
        assert_files(folder.path(), &["capture.conf"]);
    };
    refused("nosuch0", &["does not exist"]);
    refused(OWN, &["PCI", "driver"]);
    ip(&format!("link set {OWN} down"));
    refused(OWN, &["PCI", "driver", "not up"]);
}
