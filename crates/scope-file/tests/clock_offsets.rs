// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The offsets of the port clocks in the `stats` block: written and read back, and the time base
//! of the run they give.

use std::fs;
use std::path::{Path, PathBuf};

use scope_core::frame::{SRC_NET_AT, SRC_NET_B};
use scope_core::model::{Aligned, ClockOffset, Fact, FactKind, Net, RawChannel, Run};
use scope_file::blocks::{self, BlockError, ClockOffsets, KIND_STATS, Stats, Tlv};
use scope_file::pcapng::Writer;
use scope_file::{open, synth, trio};

/// B's real delay after A, ns.
const DELAY: i64 = 3_500;
/// B's port clock minus A's, ns.
const AHEAD: i64 = 2_000_000;
/// Frames of `tx_100`.
const FRAMES: usize = 2240;

fn offsets(start: &[i64], stop: &[i64], error_ns: u64) -> ClockOffsets {
    ClockOffsets {
        start: start.to_vec(),
        stop: stop.to_vec(),
        error_ns,
    }
}

fn stats(clocks: impl Into<Option<ClockOffsets>>) -> Stats {
    Stats {
        frames: vec![4, 2],
        drops: vec![0, 7],
        stop_utc_ns: Some(5),
        clocks: clocks.into(),
    }
}

fn i64s(v: &[i64]) -> Vec<u8> {
    v.iter().flat_map(|x| x.to_le_bytes()).collect()
}

#[test]
fn offsets_round_trip_through_the_stats_block() {
    let s = stats(offsets(
        &[0, AHEAD, i64::MIN],
        &[0, -400, i64::MAX],
        u64::MAX,
    ));
    let block = blocks::block(KIND_STATS, &blocks::stats_tlvs(&s));
    let (kind, tlvs) = blocks::parse(&block[8..block.len() - 4]).unwrap().unwrap();
    assert_eq!(kind, KIND_STATS);
    assert_eq!(blocks::decode_stats(&tlvs), Ok(s));
}

#[test]
fn offsets_are_tags_4_to_6_and_absent_when_not_read() {
    let tlvs = blocks::stats_tlvs(&stats(offsets(&[0, AHEAD], &[0, AHEAD + 400], 300)));
    assert_eq!(
        tlvs[3..],
        [
            Tlv::new(4, i64s(&[0, AHEAD])),
            Tlv::new(5, i64s(&[0, AHEAD + 400])),
            Tlv::new(6, 300u64.to_le_bytes()),
        ]
    );
    let tags: Vec<u16> = blocks::stats_tlvs(&stats(None))
        .iter()
        .map(|t| t.tag)
        .collect();
    assert_eq!(tags, [1, 2, 3]);
}

#[test]
fn offset_tags_with_a_wrong_length_are_errors() {
    for (tag, len) in [(4, 7), (5, 12), (6, 4), (6, 16)] {
        assert_eq!(
            blocks::decode_stats(&[Tlv::new(tag, vec![0; len])]),
            Err(BlockError::Tlv {
                kind: KIND_STATS,
                tag
            }),
            "tag {tag}, {len} bytes"
        );
    }
}

#[test]
fn offsets_with_a_tag_missing_are_not_recorded() {
    let all = [
        Tlv::new(4, i64s(&[0, AHEAD])),
        Tlv::new(5, i64s(&[0, AHEAD])),
        Tlv::new(6, 300u64.to_le_bytes()),
    ];
    assert!(blocks::decode_stats(&all).unwrap().clocks.is_some());
    for missing in 0..all.len() {
        let mut tlvs = all.to_vec();
        tlvs.remove(missing);
        assert_eq!(blocks::decode_stats(&tlvs), Ok(Stats::default()));
    }
}

/// A capture port: its network, its clock minus A's and whether the board's frames reach it.
type Port = (Net, i64, bool);

const A: Port = (Net::A, 0, true);
const B: Port = (Net::B, AHEAD, true);

/// Path of a captured file of `ports`: `tx_100`'s frames on A and their copies [`DELAY`] later
/// on B, every VL sent on both networks, with `clocks` in its `stats` block.
fn captured(name: &str, ports: &[Port], clocks: impl Into<Option<ClockOffsets>>) -> PathBuf {
    let pcap = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/data/tx_100.pcap");
    let mut src = trio::read(&pcap, None, None).unwrap();
    src.meta.from_trio = false;
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("clock_offsets")
        .join(name);
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let out = dir.join("cap.scope.pcapng");
    let nets: Vec<Option<Net>> = ports.iter().map(|p| Some(p.0)).collect();
    let mut w = Writer::create(&out, &src.meta, &nets, Some(&synth::table_bytes())).unwrap();
    for i in 0..ports.len() {
        w.add_interface(&format!("port{i}")).unwrap();
    }
    let frames: &RawChannel = &src.channels[0];
    for (&stamp, range) in frames.stamps.iter().zip(&frames.ranges) {
        for (i, &(net, ahead, _)) in ports.iter().enumerate().filter(|(_, p)| p.2) {
            let mut bytes = frames.data[range.clone()].to_vec();
            let mut sent = stamp;
            if net == Net::B {
                bytes[SRC_NET_AT] = SRC_NET_B;
                sent += DELAY;
            }
            w.write_frame(u32::try_from(i).unwrap(), sent + ahead, &bytes)
                .unwrap();
        }
    }
    let stats = Stats {
        frames: w.frames().to_vec(),
        drops: vec![0; ports.len()],
        clocks: clocks.into(),
        ..Stats::default()
    };
    w.finish(&stats).unwrap();
    out
}

fn run_of(name: &str, ports: &[Port], clocks: impl Into<Option<ClockOffsets>>) -> Run {
    open(&captured(name, ports, clocks)).unwrap()
}

/// How far each frame of B is behind that of A; the ports without frames do not count.
fn apart(run: &Run) -> i64 {
    let with_frames = run.channels.iter().filter(|c| !c.frames.is_empty());
    let [a, b] = with_frames.collect::<Vec<_>>()[..] else {
        panic!("not two ports with frames");
    };
    assert_eq!((a.frames.len(), b.frames.len()), (FRAMES, FRAMES));
    let pairs = a.frames.iter().zip(&b.frames);
    let mut apart = pairs.map(|(a, b)| b.t_ns - a.t_ns);
    let first = apart.next().unwrap();
    assert!(apart.all(|ns| ns == first), "not all {first} ns");
    first
}

/// The offset and the error of each port clock of the file.
fn read(name: &str, ports: &[Port], clocks: ClockOffsets) -> Vec<(i64, Option<i64>)> {
    let source = scope_file::read(&captured(name, ports, clocks)).unwrap();
    let of = |c: &RawChannel| {
        c.clock.map(
            |ClockOffset {
                 offset_ns,
                 error_ns,
             }| (offset_ns, error_ns),
        )
    };
    source.channels.iter().map(|c| of(c).unwrap()).collect()
}

/// Checks that `run` says nothing but that its clocks agree within `error_ns`.
#[track_caller]
fn assert_aligned(run: &Run, error_ns: Option<i64>) {
    assert_eq!(run.facts, []);
    assert_eq!(run.aligned, Some(Aligned { error_ns }));
}

#[test]
fn the_same_offset_at_start_and_stop_gives_the_true_distance() {
    let run = run_of("steady", &[A, B], offsets(&[0, AHEAD], &[0, AHEAD], 0));
    assert_eq!(apart(&run), DELAY);
    assert_aligned(&run, Some(0));
}

#[test]
fn a_drift_between_the_readings_gives_the_mean_and_half_of_it_as_error() {
    let clocks = offsets(&[0, AHEAD], &[0, AHEAD + 400], 300);
    assert_eq!(
        apart(&run_of("drift", &[A, B], clocks.clone())),
        DELAY - 200
    );
    assert_eq!(
        read("drift_read", &[A, B], clocks),
        [(0, Some(0)), (AHEAD + 200, Some(500))]
    );
    // an odd drift, downwards: its half is rounded up
    let clocks = offsets(&[0, AHEAD], &[0, AHEAD - 401], 300);
    assert_eq!(
        apart(&run_of("drift_odd", &[A, B], clocks.clone())),
        DELAY + 200
    );
    assert_eq!(
        read("odd_read", &[A, B], clocks),
        [(0, Some(0)), (AHEAD - 200, Some(501))]
    );
}

#[test]
fn the_offsets_of_two_ports_that_are_not_interface_0_count_both() {
    // interface 0 has no frame: the copies are on interfaces 1 and 2
    let idle = (Net::A, 0, false);
    let of_three = [0, 70_000, AHEAD];
    let run = run_of(
        "without_0",
        &[idle, (Net::A, 70_000, true), B],
        offsets(&of_three, &of_three, 300),
    );
    assert_eq!((apart(&run), run.facts), (DELAY, vec![]));
}

#[test]
fn interface_0_has_no_offset_whatever_its_list_entry() {
    let clocks = offsets(&[900, AHEAD], &[90_000, AHEAD], 300);
    assert_eq!(
        apart(&run_of("first_not_0", &[A, B], clocks.clone())),
        DELAY
    );
    assert_eq!(
        read("first_read", &[A, B], clocks),
        [(0, Some(0)), (AHEAD, Some(300))]
    );
}

#[test]
fn an_offset_is_used_whatever_its_error() {
    let same = [0, AHEAD];
    let run = run_of("large_error", &[A, B], offsets(&same, &same, 70_000_000));
    assert_eq!(apart(&run), DELAY);
    assert_aligned(&run, Some(70_000_000));
    // half the drift counts too
    let drifted = offsets(&same, &[0, AHEAD + 20_000], 1);
    let run = run_of("large_drift", &[A, B], drifted);
    assert_eq!(apart(&run), DELAY - 10_000);
    assert_aligned(&run, Some(10_001));
}

#[test]
fn the_largest_error_of_the_ports_is_told() {
    let idle = (Net::B, 0, false);
    let (good, bad) = ((AHEAD, AHEAD + 2), (0, 50_000));
    for (name, ports, [second, third]) in [
        ("last_of_three", [A, B, idle], [good, bad]),
        ("second_of_three", [A, idle, B], [bad, good]),
    ] {
        let clocks = offsets(&[0, second.0, third.0], &[0, second.1, third.1], 100);
        let run = run_of(name, &ports, clocks);
        assert_aligned(&run, Some(25_100));
        assert_eq!(apart(&run), DELAY - 1, "{name}");
    }
}

#[test]
fn offsets_at_the_ends_of_the_range_do_not_overflow() {
    // the mean of the two, rounded towards the first; the error is too large for a number
    let extreme = [
        ("min_max", i64::MIN, i64::MAX, 0, -1),
        ("max_min", i64::MAX, i64::MIN, 300, 0),
        ("error_max", AHEAD, AHEAD, u64::MAX, AHEAD),
        ("error_past_i64", AHEAD, AHEAD, 1 << 63, AHEAD),
    ];
    for (name, start, stop, error, offset) in extreme {
        let clocks = offsets(&[0, start], &[0, stop], error);
        let of_b = read(&format!("{name}_read"), &[A, B], clocks.clone())[1];
        assert_eq!(of_b, (offset, None), "{name}");
        let run = run_of(name, &[A, B], clocks);
        assert_eq!(apart(&run), DELAY + AHEAD - offset, "{name}");
        assert_aligned(&run, None);
    }
    let largest = offsets(&[0, AHEAD], &[0, AHEAD], i64::MAX.unsigned_abs());
    assert_aligned(&run_of("error_max_i64", &[A, B], largest), Some(i64::MAX));
    // an offset that moves the stamps out of range counts as not recorded
    for (name, offset) in [("max", i64::MAX), ("min", i64::MIN)] {
        let run = run_of(name, &[A, B], offsets(&[0, offset], &[0, offset], 0));
        assert_eq!(run.facts, [Fact::of_run(FactKind::ClocksApart)], "{name}");
        assert_eq!(run.aligned, None, "{name}");
        assert_eq!(apart(&run), DELAY + AHEAD, "{name}");
    }
}

#[test]
fn lists_of_another_length_than_the_interfaces_are_not_recorded() {
    let without = run_of("no_tags", &[A, B], None);
    assert_eq!(without.facts, [Fact::of_run(FactKind::ClocksApart)]);
    assert_eq!(without.aligned, None);
    let (two, three) = ([0, AHEAD], [0, AHEAD, 0]);
    for (name, start, stop) in [
        ("short_start", &two[..1], &two[..]),
        ("short_stop", &two[..], &two[..1]),
        ("long_start", &three[..], &two[..]),
        ("long_stop", &two[..], &three[..]),
        ("long_both", &three[..], &three[..]),
        ("empty", &[][..], &[][..]),
    ] {
        // nor is the error told
        let mut run = run_of(name, &[A, B], offsets(start, stop, 20_000));
        run.table_file.clone_from(&without.table_file);
        assert_eq!(run, without, "{name}");
    }
}
