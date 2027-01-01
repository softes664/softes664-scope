// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! How long the frame checks take on 10^6 ES frames (TOR-TXCAP-012): the board selection, the
//! ports, the datagrams with the sub-VLs, and the checks 030 to 040, 043 and 101. The placement,
//! which has tests of its own, is given. Ignored by default; run in release, one test at a time.
//! Each prints its time and fails on a failure line or above [`LIMIT`].
//!
//! A test takes up to 1.7 GB, most of it for its input. Before a change of a shape, measure it with
//! fewer frames: the placement holds 8 bytes for each segment and entry of the repeated part of the
//! schedule, 480 GB for a pause before each frame of 60,000 VLs.
//!
//! ```text
//! cargo test --manifest-path crates/scope-analyze/Cargo.toml --target-dir target/analyzer \
//!     --release --locked --lib -- \
//!     --ignored --nocapture --test-threads=1 datagrams::tests::long
//! ```

use std::time::Duration;

use scope_decode::table::{ACT_TX, Entry, NETWORK_A, PortDef, Table, VlDef};

use crate::checks::testkit::{self, PERIOD_NS, Rec, T0_NS};
use crate::checks::{Inputs, REGISTRY, board, pauses, run_with};
use crate::cli::Net;
use crate::{inputs, pcapng};

/// The most the checks may take, a target set for this tool.
const LIMIT: Duration = Duration::from_secs(2);

/// The ES frames of each capture.
const FRAMES: usize = 1_000_000;

/// The checks measured.
const UIDS: [u16; 13] = [30, 31, 32, 33, 34, 35, 36, 37, 38, 39, 40, 43, 101];

/// The transmit VL of the sample table whose queuing port sends messages of two frames.
const TWO_FRAMES: usize = 2;

/// A message of table `t`, the two frames of a datagram with its UDP checksum: that of port
/// `port` with identification `id`, their sequence numbers still 0.
fn message(t: &Table, port: usize, id: u16) -> [Vec<u8>; 2] {
    let lmax = t.vls[usize::from(t.ports[port].vl)].lmax;
    let datagram = testkit::datagram(t, port, u32::from(id));
    let datagram = testkit::with_udp_checksum(t, port, datagram);
    let parts = testkit::fragments(&datagram, lmax);
    let frames: Vec<Vec<u8>> = parts
        .iter()
        .map(|(data, flags)| testkit::frame(t, port, data, id, *flags, 0))
        .collect();
    frames.try_into().unwrap()
}

/// `frame` as frame `n` of its VL, from 0: its sequence number.
fn numbered(mut frame: Vec<u8>, n: usize) -> Vec<u8> {
    let sn = if n == 0 { 0 } else { (n - 1) % 255 + 1 };
    *frame.last_mut().unwrap() = u8::try_from(sn).unwrap();
    frame
}

/// The time of position `position` of the schedule of `t`, whose entries are all of network A, ns.
fn stamp_ns(t: &Table, position: usize) -> i64 {
    let n = t.entries.len();
    let period = i64::try_from(position / n).unwrap();
    T0_NS + period * PERIOD_NS + i64::from(t.entries[position % n].time_us) * 1000
}

/// Judges `recs` on table `t`, the first on the first TX entry, with `pauses`, each given by the
/// record after it and the entries that go by in it: no check may fail, and all in [`LIMIT`]. The
/// records go as soon as the file holds them, so that the test does not hold the frames twice.
fn judge(what: &str, t: &Table, recs: Vec<Rec>, pauses: &[(usize, u64)]) {
    assert_eq!(recs.len(), FRAMES);
    let (file, sizes) = testkit::paused_file(&recs, pauses);
    drop(recs);
    let capture = pcapng::decode(&file).unwrap();
    // No check here reads the limits, which such a table does not have.
    let options = testkit::options();
    let limits = inputs::limits(&testkit::sample(), options.net, &capture.setup).unwrap();
    let selected = board::select(t, &capture, Net::A);
    let placement = pauses::as_given(t, Net::A, &capture, &selected, 0, &sizes);
    let table = t.clone();
    let (results, took) = testkit::timed(what, || {
        // Selected once more: the time of a run holds it.
        let board = board::select(&table, &capture, options.net);
        let inputs = Inputs::new(options, table, capture, limits, board, placement);
        run_with(&UIDS, REGISTRY, &inputs)
    });
    assert_eq!(results.failures, [], "{what}");
    assert!(took <= LIMIT, "{what}: {took:?}, above {LIMIT:?}");
}

/// A table of `count` VLs of BAG `bag_ms`, whose entries take turns `apart_us` apart, each with a
/// port of messages of two frames.
fn many_vls(count: u16, bag_ms: u8, apart_us: u32) -> Table {
    let mut t = testkit::sample();
    let (vl, port) = (t.vls[TWO_FRAMES], t.ports[TWO_FRAMES]);
    let of = |i: u16| VlDef {
        vl_id: 1 + i,
        bag_ms,
        networks: NETWORK_A,
        ..vl
    };
    t.vls = (0..count).map(of).collect();
    t.ports = (0..count).map(|vl| PortDef { vl, ..port }).collect();
    let round = |ms: u32| {
        (0..count).map(move |vl| Entry {
            time_us: ms * 1000 + apart_us * u32::from(vl),
            vl,
            action: ACT_TX,
        })
    };
    let rounds = (0..128).step_by(usize::from(bag_ms));
    t.entries = rounds.flat_map(round).collect();
    testkit::decoded(&t).table
}

/// The capture of a table of [`many_vls`]; `sizes` gives the entries that go by before each frame
/// but the first, whole rounds of the VLs.
fn sent_by_many_vls(t: &Table, sizes: impl Fn(usize) -> usize) -> Vec<Rec> {
    let vls = t.vls.len();
    let mut position = 0;
    (0..FRAMES)
        .map(|i| {
            position += if i == 0 { 0 } else { 1 + sizes(i) };
            let (vl, turn) = (i % vls, i / vls);
            let id = u16::try_from(turn / 2).unwrap();
            let frame = message(t, vl, id)[turn % 2].clone();
            testkit::rec(stamp_ns(t, position), &numbered(frame, turn))
        })
        .collect()
}

#[test]
#[ignore = "timing, in release"]
fn a_million_frames_of_60_000_vls() {
    let t = many_vls(60_000, 128, 2);
    let recs = sent_by_many_vls(&t, |_| 0);
    judge("10^6 frames, 60,000 VLs", &t, recs, &[]);
}

/// A round of the 32 VLs goes by between two datagrams of each, nothing in the other pauses. Not
/// more VLs: see the memory in the module's text.
#[test]
#[ignore = "timing, in release"]
fn a_million_frames_with_a_pause_before_each() {
    let t = many_vls(32, 32, 1000);
    let size = |i: usize| if i.is_multiple_of(64) { 32 } else { 0 };
    let recs = sent_by_many_vls(&t, size);
    let pauses: Vec<(usize, u64)> = (1..FRAMES)
        .map(|i| (i, u64::try_from(size(i)).unwrap()))
        .collect();
    judge("10^6 frames, a pause before each", &t, recs, &pauses);
}

/// Four sub-VLs of 250 ports each take turns, and the messages of a sub-VL go to its ports in turn.
#[test]
#[ignore = "timing, in release"]
fn a_million_frames_of_a_vl_with_1000_ports() {
    let mut t = testkit::sample();
    let (vl, port) = (t.vls[TWO_FRAMES], t.ports[TWO_FRAMES]);
    t.vls = vec![VlDef {
        bag_ms: 1,
        sub_vl_count: 4,
        ..vl
    }];
    t.ports = (0..1000)
        .map(|i| PortDef {
            vl: 0,
            src_udp: 3000 + i,
            sub_vl: u8::try_from(i % 4).unwrap(),
            ..port
        })
        .collect();
    t.entries = (0..128)
        .map(|ms| Entry {
            time_us: 1000 * ms,
            vl: 0,
            ..t.entries[0]
        })
        .collect();
    let t = testkit::decoded(&t).table;
    let recs: Vec<Rec> = (0..FRAMES)
        .map(|i| {
            let (sub_vl, turn) = (i % 4, i / 4);
            let count = turn / 2 * 4 + sub_vl;
            let id = u16::try_from(count % 65_536).unwrap();
            let frame = message(&t, count % 1000, id)[turn % 2].clone();
            testkit::rec(stamp_ns(&t, i), &numbered(frame, i))
        })
        .collect();
    judge("10^6 frames, a VL of 1000 ports", &t, recs, &[]);
}
