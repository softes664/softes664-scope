// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! A traffic file is opened as the capture of another program, and is no part of a capture whose
//! recordings lie beside it.

use scope_file::capture;
use scope_file::traffic::{Frame, Traffic, write};

use super::facts::{Capture, frames};
use super::*;

/// Time from the start of a frame to that of the next, ns: more than the longest one takes at 100 Mb/s.
const STEP_NS: u64 = 200_000;

/// The traffic file of `net` with the first `count` frames of the sample, at most 60.
fn traffic(net: Net, count: usize) -> Vec<u8> {
    let sent = (0..).zip(frames(net)).take(count);
    let traffic = Traffic {
        net,
        speed_mbps: 100,
        periods: 2,
        tool: "scope-traffic 0.1.0".into(),
        table_sha256: [1; 32],
        scenario_sha256: None,
        frames: sent
            .map(|(i, (_, bytes))| Frame {
                t_ns: i * STEP_NS,
                bytes,
                // it is shown as any other
                bad_fcs: i == 3,
            })
            .collect(),
    };
    write(&traffic).unwrap()
}

/// `file`, the traffic of `net`, in the scratch folder `name`, where nothing else is.
fn alone(name: &str, net: Net, file: &[u8]) -> PathBuf {
    let path = scratch(name).join(format!("x-{}.traffic.pcapng", net.name()));
    fs::write(&path, file).unwrap();
    path
}

#[test]
fn a_traffic_file_opens_as_the_capture_of_another_program() {
    for (net, name) in [(Net::A, "traffic_a"), (Net::B, "traffic_b")] {
        let path = alone(name, net, &traffic(net, 60));
        let run = open(&path).unwrap();
        assert_eq!(run.channels.len(), 1);
        let channel = &run.channels[0];
        assert_eq!(
            (channel.net, channel.iface.as_str()),
            (Some(net), net.name())
        );
        let times: Vec<i64> = channel.frames.iter().map(|f| f.t_ns).collect();
        let want: Vec<i64> = (0..60).map(|i| i * STEP_NS.cast_signed()).collect();
        assert_eq!(times, want);
        // the stamps are those of the file, from 1970-01-01 on
        assert_eq!(scope_file::read(&path).unwrap().channels[0].stamps, want);
        assert!(run.table.is_none());
        assert_eq!(
            run_facts(&run),
            [FactKind::NoTable, FactKind::NoConsole, NO_COUNTS]
        );
    }
}

#[test]
fn a_traffic_file_without_a_frame_has_an_unknown_network() {
    let path = alone("traffic_none", Net::A, &traffic(Net::A, 0));
    let run = open(&path).unwrap();
    assert_eq!(run.channels.len(), 1);
    assert_eq!(run.channels[0].net, None);
    assert_eq!(run.channels[0].frames.len(), 0);
}

#[test]
fn a_traffic_file_and_the_recordings_beside_it_are_opened_each_alone() {
    let capture = Capture::new();
    let folder = capture.dir.path();
    let recordings = ["x-A.pcapng", "x-B.pcapng"].map(|name| folder.join(name));
    let before = recordings.each_ref().map(|path| open(path).unwrap());
    for net in [Net::A, Net::B] {
        let name = format!("x-{}.traffic.pcapng", net.name());
        let file = traffic(net, 60);
        capture.put(&name, &file);
        let alone = alone(&format!("traffic_beside_{}", net.name()), net, &file);
        let beside = open(&folder.join(name)).unwrap();
        assert_eq!(beside, open(&alone).unwrap());
    }
    for (path, before) in recordings.iter().zip(before) {
        assert_eq!(before.channels.len(), 2);
        assert_eq!(open(path).unwrap(), before);
        let found = capture::Files::of(path).recordings;
        assert_eq!(
            found,
            [
                (Some(Net::A), recordings[0].clone()),
                (Some(Net::B), recordings[1].clone())
            ]
        );
    }
}
