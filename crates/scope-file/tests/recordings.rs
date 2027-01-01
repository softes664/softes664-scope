// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The recordings that `common/recording.rs` makes of the fault scenarios (`tests/data/scenarios.toml`),
//! opened as a user opens them.

use std::io::ErrorKind;
use std::path::PathBuf;

use scope_core::frame::{FrameKind, Net};
use scope_core::model::{Channel, Run};
use scope_core::table::NETWORK_A;
use scope_file::scenario::{self, Entry, Fault, Frames, Nets, Planned};

#[path = "common/recording.rs"]
mod recording;

use recording::Recorded;

fn catalogue() -> Vec<Entry> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/data/scenarios.toml");
    scenario::load(&path).unwrap_or_else(|e| panic!("{e}"))
}

fn by_id(id: &str) -> Entry {
    let found = catalogue().into_iter().find(|e| e.id == id);
    found.unwrap_or_else(|| panic!("no scenario {id}"))
}

/// The capture of `e` with its frames `f`.
fn recorded<'a>(e: &Entry, f: &'a Frames) -> Recorded<'a> {
    Recorded {
        swap_ports: e.swap_ports,
        ..Recorded::new(f.planned.iter().collect(), &f.table, f.speed_mbps)
    }
}

/// The run of `capture`, written and opened by its recording of A.
fn opened(capture: &Recorded) -> Run {
    let dir = tempfile::tempdir().unwrap();
    capture.files("run").unwrap().write(dir.path()).unwrap();
    scope_file::open(&dir.path().join("run-A.pcapng")).unwrap()
}

/// The channel of `run` that was read from the recording of `net`.
fn of_file(run: &Run, net: Net) -> &Channel {
    let is_it = |c: &&Channel| c.file.as_ref().unwrap().net == Some(net);
    run.channels.iter().find(is_it).unwrap()
}

/// The frames of `f` that `net` carries without an error.
fn sent(f: &Frames, net: Net) -> Vec<&Planned> {
    let of_net = f.planned.iter().filter(|p| p.net == net && !p.bad_fcs);
    of_net.collect()
}

/// The bytes of each frame of `channel`.
fn bytes(channel: &Channel) -> Vec<&[u8]> {
    let frames = channel.frames.iter();
    frames.map(|f| &channel.data[f.bytes.clone()]).collect()
}

/// The frames and the drops of the recording of A and of that of B.
fn counts(run: &Run) -> [(usize, Option<u64>); 2] {
    let stats = run.stats.as_ref().unwrap();
    [Net::A, Net::B].map(|net| {
        let channel = of_file(run, net);
        let port = stats.ifaces.iter().find(|i| i.iface == channel.iface);
        (channel.frames.len(), port.unwrap().drops)
    })
}

#[test]
fn every_scenario_opens_as_one_run_with_the_planned_frames() {
    for e in catalogue() {
        let id = &e.id;
        let f = e.scenario.frames().unwrap();
        let run = opened(&recorded(&e, &f));
        assert_eq!(run.facts, [], "{id}");
        assert_eq!(run.channels.len(), 2, "{id}");
        assert_eq!(run.meta.speed_mbps, Some(f.speed_mbps), "{id}");
        assert!(run.table.is_some(), "{id}");
        // the time of the run counts from its first frame, on both networks alike
        let start = f.planned.iter().filter(|p| !p.bad_fcs).map(|p| p.t_ns);
        let start = start.min().unwrap();
        for (net, port) in [(Net::A, "cap0"), (Net::B, "cap1")] {
            let channel = of_file(&run, net);
            assert_eq!(channel.iface, port, "{id}");
            let other = if net == Net::A { Net::B } else { Net::A };
            let planned = sent(&f, if e.swap_ports { other } else { net });
            let want: Vec<&[u8]> = planned.iter().map(|p| &p.bytes[..]).collect();
            assert!(bytes(channel) == want, "{id} {port}: other bytes");
            let times: Vec<i64> = channel.frames.iter().map(|f| f.t_ns).collect();
            let want: Vec<i64> = planned.iter().map(|p| p.t_ns - start).collect();
            assert_eq!(times, want, "{id} {port}");
        }
    }
}

#[test]
fn a_frame_with_a_wrong_fcs_is_left_out() {
    let e = by_id("FS-26");
    let f = e.scenario.frames().unwrap();
    assert!(f.planned.iter().any(|p| p.net == Net::A && p.bad_fcs));
    let mut capture = recorded(&e, &f);
    assert_eq!(
        counts(&opened(&capture)),
        [(4 * 56 - 1, Some(0)), (4 * 56, Some(0))]
    );
    // as a card counts it
    capture.card_drops = [1, 0];
    assert_eq!(
        counts(&opened(&capture)),
        [(4 * 56 - 1, Some(1)), (4 * 56, Some(0))]
    );
}

/// The catalogue has no frame with another constant field in its destination: that of FS-11, whose VL is not
/// in the table, gets one.
#[test]
fn a_frame_to_a_wrong_destination_is_on_the_row_of_the_vl_it_names() {
    let e = by_id("FS-11");
    let mut f = e.scenario.frames().unwrap();
    let is_it = |p: &&mut Planned| p.net == Net::A && p.bytes[4..6] == [0, 99];
    let row = |f: &Frames| {
        let run = opened(&recorded(&e, f));
        let channel = of_file(&run, Net::A);
        let row = channel.vls.iter().find(|r| r.vl_id == 99).unwrap();
        assert!(channel.frames.iter().all(|f| f.kind == FrameKind::Data));
        row.frames.clone()
    };
    let named = row(&f);
    assert_eq!(named.len(), 1);
    f.planned.iter_mut().find(is_it).unwrap().bytes[1] = 0x55;
    assert_eq!(row(&f), named);
}

#[test]
fn swapped_ports_record_the_frames_of_the_other_network() {
    let e = by_id("FS-14");
    assert!(e.swap_ports);
    let f = e.scenario.frames().unwrap();
    let run = opened(&recorded(&e, &f));
    for (file, carried) in [(Net::A, Net::B), (Net::B, Net::A)] {
        let frames = &of_file(&run, file).frames;
        assert_eq!(frames.len(), 4 * 56);
        assert!(frames.iter().all(|f| f.net == Some(carried)));
    }
}

#[test]
fn a_restart_goes_on_in_the_same_recordings() {
    let e = by_id("FS-45");
    let [Fault::Restart { at_ns, gap_ns, .. }] = e.scenario.faults[..] else {
        panic!("{:?}", e.scenario.faults);
    };
    let f = e.scenario.frames().unwrap();
    let start = f.planned.iter().map(|p| p.t_ns).min().unwrap();
    let run = opened(&recorded(&e, &f));
    for net in [Net::A, Net::B] {
        let frames = &of_file(&run, net).frames;
        let (before, after) = frames.split_at(frames.partition_point(|f| f.t_ns + start < at_ns));
        assert_ne!(before, []);
        // the first frame of the table, its number 0
        assert_eq!((after[0].t_ns + start, after[0].sn), (at_ns + gap_ns, 0));
        assert_eq!(after.len(), 4 * 56);
    }
}

#[test]
fn frames_that_no_recording_can_hold_are_refused() {
    // the last frame of the one period
    let (net, vl, nth) = (Nets::A, 19, 31);
    let far = |ns| Fault::Shift { net, vl, nth, ns };
    let long = |len| Fault::Length { net, vl, nth, len };
    for (fault, why) in [
        (far(9_000_000_000_000_000_000), Some("frame at 90000")),
        (far(14 * 3_600_000_000_000), Some("frame at 504")),
        (long(2049), Some("frame of 2049 bytes")),
        (long(2048), None),
        (far(12 * 3_600_000_000_000), None),
    ] {
        let mut e = by_id("FS-01");
        e.scenario.periods = 1;
        e.scenario.faults = vec![fault];
        let f = e.scenario.frames().unwrap();
        let files = recorded(&e, &f).files("run");
        let refused = files.err().map(|e| (e.kind(), e.to_string()));
        match (&refused, why) {
            (None, None) => {}
            (Some((ErrorKind::InvalidInput, m)), Some(why)) if m.starts_with(why) => {}
            _ => panic!("{refused:?}, not {why:?}"),
        }
    }
}

#[test]
fn a_network_without_a_frame_has_no_recording() {
    let mut e = by_id("FS-01");
    let networks = NETWORK_A;
    e.scenario.faults = [17, 18, 19]
        .map(|vl| Fault::VlNetworks { vl, networks })
        .into();
    let f = e.scenario.frames().unwrap();
    let run = opened(&recorded(&e, &f));
    let nets: Vec<_> = run.channels.iter().map(|c| c.net).collect();
    assert_eq!(nets, [Some(Net::A)]);
    assert!(run.table.is_some());
}
