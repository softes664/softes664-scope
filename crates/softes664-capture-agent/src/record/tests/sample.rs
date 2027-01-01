// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The sample of a recording in mode adapter that other programs of this project test their readers
//! with. It is a recording of the simulated host, so its boot, its system and its frames are made up.

use std::path::Path;

use super::*;

/// The sample, from the folder of this crate.
const SAMPLE: &str = "../../tests/data/recorder_adapter.pcapng";
/// The frames in it.
const FRAMES: u32 = 40;

/// 40 short frames, a loss of the link after the first 20.
fn recording() -> Run {
    let mut host = Host::new();
    host.link_up_ns = 100 * MS;
    let frames: Vec<Vec<u8>> = (0..FRAMES).map(frame).collect();
    let (before, after) = frames.split_at(20);
    send(&mut host, READY, 20 * MS, before);
    let back = cut(&mut host, READY + 520 * MS, 50 * MS, Counts::default());
    send(&mut host, back + 30 * MS, 20 * MS, after);
    host.at(READY + 1_500 * MS, Event::Stop);
    record(host)
}

fn frame(number: u32) -> Vec<u8> {
    known(number, 60, [0x03, 0, 0, 0, 0, 0x01], &[])
}

/// A change of the file means a new sample: the test leaves it in a folder of its own.
///
/// Verifies: TOR-CAPAG-012 (holds), TOR-CAPAG-035 (holds), TOR-CAPAG-036 (holds)
#[test]
fn the_sample_is_what_the_recorder_writes() {
    let run = recording();
    let capture = run.recorded();
    let sent: Vec<Vec<u8>> = (0..FRAMES).map(frame).collect();
    capture.assert_frames(&sent);
    assert_eq!(capture.marks(), [(20, "softes664-link/1 losses=1")]);
    capture.assert_totals(0, 0, "softes664-link/1 losses=1 damaged=0");
    assert!(capture.clocked.len() >= 8, "{:?}", capture.clocked);
    let down = capture.clocked.iter().filter(|block| block.link_down);
    assert_eq!(down.count(), 1, "{:?}", capture.clocked);

    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(SAMPLE);
    if fs::read(&path).ok().as_deref() != Some(run.host().written()) {
        let new = tempfile::tempdir().unwrap().keep();
        let new = new.join("recorder_adapter.pcapng");
        fs::write(&new, run.host().written()).unwrap();
        panic!(
            "{SAMPLE} is another recording; the new one is {}",
            new.display()
        );
    }
}
