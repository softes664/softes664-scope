// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The stand-in for the recorder (`examples/fake_recorder.rs`) by itself: its file as both readers
//! of it see it, its modes and its ends.

use std::io::Read as _;
use std::time::{SystemTime, UNIX_EPOCH};

use scope_file::pcapng::{Block, Growing};
use softes664_capture_agent::config::Config;
use softes664_capture_agent::ends::{Abort, PROGRAM, Refusal, VERSION};
use softes664_capture_agent::setup_line;

use super::*;

const CONFIG: &str = "\
card=8086:150e mode=adapter stamp_acc_ns=2000 timebase_ppb=5000 evidence=T/1
card=8086:1521 mode=host stamp_acc_ns=900000 timebase_ppb=90000 evidence=T/2
";

/// Frames of `tx_100.pcap`.
const FRAMES: usize = 2240;

/// A run of the stand-in in a process group of its own.
struct Recorder {
    dir: TempDir,
    child: Child,
    group: Group,
}

/// How a run ended, and its file.
struct Ended {
    code: Option<i32>,
    said: String,
    file: Vec<u8>,
}

impl Recorder {
    /// Records port `pa` with the modes `modes` and the further arguments `more`; `{}` in `modes`
    /// stands for the folder of the run.
    fn start(modes: &str, more: &[&str]) -> Self {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("config"), CONFIG).unwrap();
        let modes = modes.replace("{}", &dir.path().display().to_string());
        let mut cmd = Command::new(example("fake_recorder"));
        cmd.args(["--interface", "pa", "--config"])
            .arg(dir.path().join("config"))
            .arg("--output")
            .arg(dir.path().join("rec.pcapng"))
            .args(more)
            .env("SCOPE_FAKE", format!("other=idle;pa={modes}"))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped());
        start_with(&mut cmd, &ENDING, libc::SIG_DFL);
        let group = Group::new();
        let child = group.spawn(&mut cmd).unwrap();
        Self { dir, child, group }
    }

    fn path(&self) -> PathBuf {
        self.dir.path().join("rec.pcapng")
    }

    /// Waits until its file holds `frames` frames.
    fn recorded(&self, frames: usize) {
        until("the frames in the file", || {
            let file = fs::read(self.path()).ok()?;
            (blocks(&file).0.frames.len() >= frames).then_some(())
        });
    }

    /// Sends `sig` and waits for the end.
    fn stop(self, sig: libc::c_int) -> Ended {
        self.group.signal(sig);
        self.end()
    }

    /// Waits for the end.
    fn end(mut self) -> Ended {
        let status = until("the end of the stand-in", || self.child.try_wait().unwrap());
        let mut said = String::new();
        let mut err = self.child.stderr.take().unwrap();
        err.read_to_string(&mut said).unwrap();
        Ended {
            code: status.code(),
            said,
            file: fs::read(self.path()).unwrap_or_default(),
        }
    }
}

/// What [`Growing`] finds in a file.
#[derive(Default)]
struct Found {
    card: Option<String>,
    comment: Option<String>,
    frames: Vec<(i64, Vec<u8>)>,
    end: Option<Block>,
}

/// The blocks of `file`, and whether it is whole.
fn blocks(file: &[u8]) -> (Found, bool) {
    let mut growing = Growing::new();
    let mut found = Found::default();
    for piece in file.chunks(1000) {
        growing.push(piece);
        while let Some(block) = growing.next().unwrap() {
            match block {
                Block::Interface { card, comment, .. } => {
                    (found.card, found.comment) = (card, comment);
                }
                Block::Frame { stamp_ns, data, .. } => found.frames.push((stamp_ns, data)),
                end @ Block::End { .. } => found.end = Some(end),
            }
        }
    }
    (found, growing.is_whole())
}

#[test]
fn both_readers_give_the_same_frames_of_its_file() {
    let r = Recorder::start("nopace", &[]);
    r.recorded(FRAMES);
    let ended = r.stop(libc::SIGTERM);
    assert_eq!((ended.code, ended.said.as_str()), (Some(0), ""));

    let (found, whole) = blocks(&ended.file);
    assert!(whole);
    let capture = pcapng::read(&ended.file).unwrap();
    assert_eq!(capture.channels.len(), 1);
    let channel = &capture.channels[0];
    assert_eq!(channel.iface, "pa");
    let read: Vec<(i64, Vec<u8>)> = channel
        .stamps
        .iter()
        .zip(&channel.ranges)
        .map(|(stamp, range)| (*stamp, channel.data[range.clone()].to_vec()))
        .collect();
    assert_eq!(read, found.frames);

    // readings of the clock at the begin, after every 100 frames and at the end
    let readings = |file: &[u8]| {
        let marker = b"softes664-clock/1 ";
        file.windows(marker.len()).filter(|w| w == marker).count()
    };
    assert_eq!(readings(&ended.file), 1 + FRAMES / 100 + 1);

    // and they are those of the recording it plays
    let sent = scope_file::pcap::read(&fs::read(data("tx_100.pcap")).unwrap()).unwrap();
    assert_eq!(read.len(), FRAMES);
    assert_eq!(channel.stamps, sent.channel.stamps);
    assert_eq!(channel.data, sent.channel.data);

    assert_eq!(found.card.as_deref(), Some("8086:150e"));
    let config = Config::decode(CONFIG.as_bytes()).unwrap();
    let expected = setup_line::text(&config.lines[0], VERSION, &config.sha256);
    assert_eq!(found.comment, Some(expected));
    let zero = Block::End {
        ifdrop: Some(0),
        osdrop: Some(0),
        losses: Some(0),
        damaged: Some(0),
    };
    assert_eq!(found.end, Some(zero));
}

#[test]
fn its_modes_change_the_frames_and_the_totals() {
    let r = Recorder::start(
        "nopace,net:B,shift_ns:-5,drops:3,ifdrops:4,tee:{}/copy",
        &[],
    );
    r.recorded(FRAMES);
    let copy = r.dir.path().join("copy");
    // the folder goes with the run
    let kept = tempfile::tempdir().unwrap();
    let link = kept.path().join("copy");
    fs::hard_link(copy, &link).unwrap();
    let ended = r.stop(libc::SIGINT);
    assert_eq!(ended.code, Some(0));
    assert_eq!(fs::read(link).unwrap(), ended.file);
    let (found, whole) = blocks(&ended.file);
    assert!(whole);
    assert!(found.frames.iter().all(|f| f.1[11] == 0x40));
    let sent = scope_file::pcap::read(&fs::read(data("tx_100.pcap")).unwrap()).unwrap();
    assert_eq!(found.frames[0].0, sent.channel.stamps[0] - 5);
    let Some(Block::End { ifdrop, osdrop, .. }) = found.end else {
        panic!("no totals");
    };
    assert_eq!((ifdrop, osdrop), (Some(4), Some(3)));
}

#[test]
fn it_goes_on_without_end_when_asked_to() {
    let r = Recorder::start("nopace,loop", &[]);
    r.recorded(FRAMES + 100);
    let (found, whole) = blocks(&r.stop(libc::SIGTERM).file);
    assert!(whole);
    assert!(found.frames.is_sorted_by_key(|f| f.0));
}

#[test]
fn an_abort_leaves_a_file_without_totals() {
    let ended = Recorder::start("nopace,exit_after:5", &[]).end();
    assert_eq!(ended.code, Some(1));
    let line = format!("{PROGRAM}: aborted: ");
    assert!(ended.said.starts_with(&line), "{}", ended.said);
    let (found, whole) = blocks(&ended.file);
    assert_eq!((found.frames.len(), found.end), (5, None));
    assert!(!whole);
}

#[test]
fn it_waits_for_the_file_it_is_told_and_paces_the_frames() {
    let r = Recorder::start("from:{}/go,speed:1", &[]);
    until("the start of the file", || {
        fs::metadata(r.path()).ok().filter(|m| m.len() > 0)
    });
    thread::sleep(Duration::from_millis(100));
    assert_eq!(blocks(&fs::read(r.path()).unwrap()).0.frames.len(), 0);
    fs::write(r.dir.path().join("go"), "").unwrap();
    r.recorded(1);
    let (found, _) = blocks(&r.stop(libc::SIGTERM).file);
    // the whole recording lasts 5 s
    assert!(found.frames.len() < FRAMES);
}

#[test]
fn without_a_frame_the_file_is_whole() {
    let r = Recorder::start("idle", &[]);
    until("the start of the file", || {
        fs::metadata(r.path()).ok().filter(|m| m.len() > 0)
    });
    let ended = r.stop(libc::SIGTERM);
    let (found, whole) = blocks(&ended.file);
    assert_eq!((ended.code, found.frames.len(), whole), (Some(0), 0, true));
}

#[test]
fn signals_it_ignores_do_not_end_it() {
    let mut r = Recorder::start("idle,ignore_int", &[]);
    until("the start of the file", || {
        fs::metadata(r.path()).ok().filter(|m| m.len() > 0)
    });
    for sig in ENDING {
        r.group.signal(sig);
    }
    thread::sleep(Duration::from_millis(200));
    assert_eq!(r.child.try_wait().unwrap(), None);
    assert_eq!(r.stop(libc::SIGKILL).code, None);
}

#[test]
fn it_refuses_as_the_recorder_does() {
    let refused = |more: &[&str], why: &str| {
        let ended = Recorder::start("idle", more).end();
        assert_eq!(ended.code, Some(2));
        let line = format!("{PROGRAM}: refused: {why}\n");
        assert_eq!(ended.said, line);
        assert_eq!(ended.file, b"");
    };
    refused(&["--mode"], "--mode has no value");
    refused(&["--mode", "x"], "\"x\" is no mode (adapter or host)");
    refused(&["--snaplen", "0"], "\"--snaplen\" is no option");
}

#[test]
fn it_takes_the_line_of_the_mode_asked_for() {
    let r = Recorder::start("nopace", &["--mode", "host"]);
    r.recorded(1);
    let (found, _) = blocks(&r.stop(libc::SIGTERM).file);
    assert_eq!(found.card.as_deref(), Some("8086:1521"));
    assert!(found.comment.unwrap().contains("mode=host"));
}

/// The line of a refusal, or of an abort, with `cause`.
fn line_of(what: &str, cause: &str) -> String {
    format!("{PROGRAM}: {what}: {cause}\n")
}

#[test]
fn it_refuses_with_the_cause_it_is_given() {
    let ended = Recorder::start("refuse:no such luck: 1", &[]).end();
    let line = line_of("refused", "no such luck: 1");
    assert_eq!((ended.code, ended.said), (Some(2), line));
    assert_eq!(ended.file, b"");
    // the late one has made its file, which is empty and goes
    let r = Recorder::start("refuse_late:busy", &[]);
    until("the empty file", || fs::metadata(r.path()).ok());
    assert_eq!(fs::read(r.path()).unwrap(), b"");
    let gone = r.path();
    let ended = r.end();
    assert_eq!(
        (ended.code, ended.said),
        (Some(2), line_of("refused", "busy"))
    );
    assert!(!gone.exists());
}

/// A stop before the recording: a refusal, or in the first moment the signal itself, and no file.
#[test]
fn a_stop_in_its_set_up_leaves_no_file() {
    let stopped = Refusal::Stopped.to_string();
    for (modes, made) in [
        ("setup_ms:60000", false),
        ("no_file", false),
        ("empty_file", true),
    ] {
        let r = Recorder::start(modes, &[]);
        if made {
            until("the empty file", || fs::metadata(r.path()).ok());
        } else {
            // until it has its handlers, which nothing shows
            thread::sleep(Duration::from_millis(300));
            assert!(!r.path().exists(), "{modes}");
        }
        let ended = r.stop(libc::SIGINT);
        assert_eq!(ended.code, Some(2), "{modes}");
        assert_eq!(ended.said, line_of("refused", &stopped), "{modes}");
        assert!(ended.file.is_empty(), "{modes}");
    }
    let ended = Recorder::start("early_signal:60000", &[]).stop(libc::SIGINT);
    assert_eq!((ended.code, ended.said.as_str()), (None, ""));
}

#[test]
fn it_ends_with_the_status_and_the_line_it_is_given() {
    let ended = Recorder::start("line:101:thread panicked: x", &[]).end();
    assert_eq!(
        (ended.code, ended.said.as_str()),
        (Some(101), "thread panicked: x\n")
    );
    // 128 and the signal
    let ended = Recorder::start("line:143:gone", &[]).end();
    assert_eq!((ended.code, ended.said.as_str()), (None, "gone\n"));
    // after some frames
    let ended = Recorder::start("nopace,exit_after:3,line:0:tired", &[]).end();
    assert_eq!((ended.code, ended.said.as_str()), (Some(0), "tired\n"));
    assert_eq!(blocks(&ended.file).0.frames.len(), 3);
}

#[test]
fn an_abort_before_the_first_blocks_leaves_an_empty_file() {
    let r = Recorder::start("abort_first:disk full", &[]);
    let path = r.path();
    let kept = tempfile::tempdir().unwrap();
    let link = kept.path().join("rec");
    until("the empty file", || fs::hard_link(&path, &link).ok());
    let ended = r.end();
    assert_eq!(
        (ended.code, ended.said),
        (Some(1), line_of("aborted", "disk full"))
    );
    assert_eq!(fs::read(link).unwrap(), b"");
}

/// The ends that come at the stop: without a link, with the totals taken back, with a block cut.
#[test]
fn a_file_without_totals_at_the_stop() {
    for (modes, code, cause) in [
        ("no_carrier", 1, Some(Abort::NoCarrierAtEnd.to_string())),
        ("take_back", 1, None),
        ("cut_end", 0, None),
    ] {
        let r = Recorder::start(&format!("nopace,{modes}"), &[]);
        r.recorded(FRAMES);
        let ended = r.stop(libc::SIGTERM);
        assert_eq!(ended.code, Some(code), "{modes}");
        if let Some(cause) = cause {
            assert_eq!(ended.said, line_of("aborted", &cause));
        }
        assert_eq!(ended.said.is_empty(), code == 0, "{modes}");
        let (found, whole) = blocks(&ended.file);
        assert_eq!((found.frames.len(), found.end), (FRAMES, None), "{modes}");
        assert!(!whole, "{modes}");
    }
}

/// More frames come at the stop, in blocks written in pieces, and the end takes its time.
#[test]
fn a_burst_and_a_slow_end() {
    let r = Recorder::start("nopace,cut_writes,burst:300,stop_ms:400", &[]);
    r.recorded(FRAMES);
    let t0 = Instant::now();
    let ended = r.stop(libc::SIGTERM);
    assert!(t0.elapsed() >= Duration::from_millis(400));
    let (found, whole) = blocks(&ended.file);
    assert_eq!((ended.code, whole), (Some(0), true));
    assert_eq!(found.frames.len(), FRAMES + 300);
    assert!(found.frames.is_sorted_by_key(|f| f.0));
}

#[test]
fn a_file_that_was_moved_while_it_recorded_shows_in_its_end() {
    let r = Recorder::start("idle", &[]);
    until("the start of the file", || {
        fs::metadata(r.path()).ok().filter(|m| m.len() > 0)
    });
    fs::rename(r.path(), r.dir.path().join("moved")).unwrap();
    let ended = r.stop(libc::SIGTERM);
    assert_eq!(ended.code, Some(1), "{}", ended.said);
}

#[test]
fn a_block_nobody_can_read_does_not_stop_it() {
    let r = Recorder::start("nopace,bad_block:5", &[]);
    // the file ends with its totals all the same
    until("the frames", || {
        (fs::metadata(r.path()).ok()?.len() > 200_000).then_some(())
    });
    let ended = r.stop(libc::SIGTERM);
    assert_eq!(ended.code, Some(0));
    let mut growing = Growing::new();
    growing.push(&ended.file);
    let mut frames = 0;
    let read = loop {
        match growing.next() {
            Ok(Some(Block::Frame { .. })) => frames += 1,
            Ok(Some(_)) => {}
            end => break end,
        }
    };
    assert_eq!((frames, read.is_err()), (5, true));
}

/// Two that record the same End System hold the same frames where both record, but for the one
/// that the second is told to miss.
#[test]
fn frames_of_an_end_system_that_sends_all_the_time() {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
    let t0 = i64::try_from(now.as_nanos()).unwrap();
    let one = Recorder::start(&format!("live:{t0}"), &[]);
    one.recorded(1);
    thread::sleep(Duration::from_millis(300));
    let two = Recorder::start(&format!("live:{t0},miss_ms:300"), &[]);
    until("a frame after the missing one", || {
        let frames = blocks(&fs::read(two.path()).ok()?).0.frames;
        (frames.last()?.0 > frames[0].0 + 400_000_000).then_some(())
    });
    let two = blocks(&two.stop(libc::SIGTERM).file).0.frames;
    let one = blocks(&one.stop(libc::SIGTERM).file).0.frames;
    assert!(one[0].0 < two[0].0);
    let both = one
        .iter()
        .filter(|f| (two[0].0..=two[two.len() - 1].0).contains(&f.0));
    let missing: Vec<i64> = both.filter(|f| !two.contains(f)).map(|f| f.0).collect();
    assert_eq!(missing.len(), 1);
    let after = missing[0] - two[0].0;
    assert!((300_000_000..400_000_000).contains(&after), "{after} ns");
}
