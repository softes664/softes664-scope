// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The end of the output file (TOR-CAPAG-033): the steps and their order, and what each failure
//! leaves.

use std::io;
use std::path::PathBuf;

use super::*;
use crate::ends::Abort;
use crate::output::OutputFile;
use crate::sim::Trouble;

/// The frames of these recordings.
const FRAMES: u32 = 20;

fn host() -> Host {
    let mut host = Host::new();
    send(&mut host, READY, MS, &k1s(0..FRAMES));
    host.at(READY + 500 * MS, Event::Stop);
    host
}

/// The writes of a recording without a failure: how many come before the statistics block, and the
/// bytes of that block.
fn writes() -> (usize, usize) {
    let run = record(host());
    run.recorded();
    let mut sizes: Vec<usize> = Vec::new();
    for call in run.calls() {
        if let Call::Append(bytes) = call {
            sizes.push(bytes);
        }
    }
    let last = sizes.pop().unwrap();
    (sizes.len(), last)
}

/// Asserts that `run` was aborted for the output file, whose capture has every frame and nothing
/// behind them.
fn assert_cut_back(run: &Run) {
    let capture = run.aborted(&["output file", "x1.pcapng", "made to fail"]);
    assert!(matches!(run.end, End::Aborted(Abort::Output(_))));
    capture.assert_frames(&k1s(0..FRAMES));
    assert_eq!(capture.unfinished, 0);
}

/// Verifies: TOR-CAPAG-005 (holds), TOR-CAPAG-033 (holds), TOR-CAPAG-020 (holds)
#[test]
fn the_end_goes_in_its_order() {
    let run = record(host());
    run.recorded();
    let calls = run.calls();
    let stop = calls.iter().rposition(|c| *c == Call::StopRequested);
    let end: Vec<Call> = calls[stop.unwrap()..]
        .iter()
        .map(|call| match call {
            Call::Sleep(_) => Call::Sleep(0),
            Call::Append(_) => Call::Append(0),
            other => *other,
        })
        .collect();
    let expected = [
        Call::StopRequested,
        Call::RawNs,
        Call::Ready,
        Call::Link,
        Call::Drops,
        Call::SocketError,
        Call::Sleep(0),
        Call::Card,
        Call::Clock,
        Call::SocketError,
        Call::Sync,
        Call::Append(0),
        Call::Sync,
        Call::Close,
    ];
    assert_eq!(end, expected);
}

/// Verifies: TOR-CAPAG-033 (fails), TOR-CAPAG-005 (fails)
#[test]
fn a_sync_that_fails_before_the_statistics_block_leaves_it_out() {
    let mut host = host();
    host.trouble(Call::Sync, 0, Trouble::Fails);
    let run = record(host);
    assert_cut_back(&run);
    let (before, _) = writes();
    let is_write = |call: &Call| matches!(call, Call::Append(_));
    assert_eq!(run.times(is_write).len(), before);
}

/// Verifies: TOR-CAPAG-033 (fails), TOR-CAPAG-005 (fails)
#[test]
fn a_statistics_block_written_in_part_is_cut_off() {
    let (before, bytes) = writes();
    for written in [0, 1, 4, 11, bytes - 1, bytes] {
        let mut host = host();
        host.trouble(Call::Append(0), before, Trouble::FailsAfter(written));
        assert_cut_back(&record(host));
    }
}

/// Verifies: TOR-CAPAG-033 (fails), TOR-CAPAG-005 (fails)
#[test]
fn a_statistics_block_is_cut_off_when_the_sync_or_the_close_after_it_fails() {
    for (call, before) in [(Call::Sync, 1), (Call::Close, 0)] {
        let mut host = host();
        host.trouble(call, before, Trouble::Fails);
        // `capture` asserts that the close is called once, whatever its answer.
        assert_cut_back(&record(host));
    }
}

/// Verifies: TOR-CAPAG-033 (fails), TOR-CAPAG-005 (fails), TOR-CAPAG-004 (fails)
#[test]
fn a_cut_back_that_fails_too_ends_with_the_first_cause() {
    for (call, before, word) in [(Call::Sync, 1, "sync"), (Call::Close, 0, "close")] {
        let mut host = host();
        host.trouble(call, before, Trouble::Fails);
        host.trouble(Call::CutBack(0), 0, Trouble::Fails);
        let run = record(host);
        let capture = run.aborted_with_any_file(&["output file", word]);
        assert!(capture.statistics.is_some(), "it could not be taken off");
    }
}

/// A real output file whose close fails, another file having taken its place.
struct Replaced {
    file: OutputFile,
    path: PathBuf,
}

impl Replaced {
    /// Where the file of the recorder is then.
    fn moved(&self) -> PathBuf {
        self.path.with_extension("moved")
    }
}

impl Output for Replaced {
    fn close(&mut self) -> io::Result<()> {
        self.file.close()?;
        fs::rename(&self.path, self.moved())?;
        fs::write(&self.path, b"another run")?;
        Err(io::Error::other("made to fail"))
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
    fn append(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.file.append(bytes)
    }
    fn sync(&mut self) -> io::Result<()> {
        self.file.sync()
    }
    fn cut_back(&mut self, bytes: u64) -> io::Result<()> {
        self.file.cut_back(bytes)
    }
}

/// Verifies: TOR-CAPAG-033 (holds)
#[test]
fn another_file_at_the_path_stays_whole() {
    let (mut sim, ..) = host().run();
    with_request(Some(Mode::Adapter), CFG_1, |request| {
        let mut output = Replaced {
            file: OutputFile::new(&request.output),
            path: request.output.clone(),
        };
        let end = run(request, &mut sim, &mut output);
        assert_eq!(end.status(), 1);
        let line = end.line().unwrap();
        assert!(
            line.contains("close") && line.contains("made to fail"),
            "{line}"
        );
        assert_eq!(fs::read(&request.output).unwrap(), b"another run");
        // The own file cannot be found any more, so its last block stays.
        let own = Capture::of(&fs::read(output.moved()).unwrap());
        own.assert_frames(&k1s(0..FRAMES));
        assert!(own.statistics.is_some());
    });
}

/// Verifies: TOR-CAPAG-033 (fails), TOR-CAPAG-004 (holds)
#[test]
fn a_frame_written_in_part_ends_the_file_there() {
    let mut host = host();
    // Five frames, then the sixth in part.
    let fails: Change = |host| host.trouble(Call::Append(0), 0, Trouble::FailsAfter(30));
    host.at(READY + 4_500 * US, Event::Change(fails));
    let run = record(host);
    assert!(run.ended_before_the_stop());
    let capture = run.aborted(&["output file", "write"]);
    capture.assert_frames(&k1s(0..5));
    assert_eq!(capture.unfinished, 30);
    let steps = run.times(|call| matches!(call, Call::Sync | Call::CutBack(_)));
    assert_eq!(steps, [], "there is no statistics block to cut off");
}

/// Verifies: TOR-CAPAG-033 (fails), TOR-CAPAG-004 (holds)
#[test]
fn the_first_two_blocks_not_written_abort() {
    let mut host = host();
    host.room_bytes = 0;
    let run = record(host);
    assert_eq!(run.end.status(), 1);
    assert!(run.ended_before_the_stop());
    assert_eq!(run.host().written(), b"");
    assert_eq!(run.calls().last(), Some(&Call::Close));
}

/// TVP-CAPAG-041 (a): a storage of 64 KiB, less than K1 has.
///
/// Verifies: TOR-CAPAG-033 (fails), TOR-CAPAG-004 (holds)
#[test]
fn a_full_storage_aborts() {
    let mut host = Host::new();
    k1_recording(&mut host);
    host.room_bytes = 65_536;
    let run = record(host);
    assert!(run.ended_before_the_stop());
    let capture = run.aborted(&["output file", "write", "x1.pcapng"]);
    let frames = u32::try_from(capture.packets.len()).unwrap();
    assert!(frames > 100, "{frames} frames");
    capture.assert_frames(&k1s(0..frames));
    assert_eq!(run.host().written().len(), 65_536);
}

/// The frame is the first cause; that the frames before it could not be written comes second.
///
/// Verifies: TOR-CAPAG-004 (holds), TOR-CAPAG-004 (fails)
#[test]
fn the_line_names_the_first_cause() {
    let mut host = Host::new();
    host.hold(READY, S);
    send(&mut host, READY + MS, MS, &k1s(0..10));
    host.at(READY + 100 * MS, Event::StampFilter(0));
    send(&mut host, READY + 200 * MS, MS, &k1s(10..20));
    host.at(READY + 5 * S, Event::Stop);
    let fails: Change = |host| host.trouble(Call::Append(0), 0, Trouble::Fails);
    host.at(READY + 50 * MS, Event::Change(fails));
    host.trouble(Call::Close, 0, Trouble::Fails);
    let capture = record(host).aborted(&["frame 11 "]);
    assert_eq!(capture.packets, []);
}
