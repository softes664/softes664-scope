// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The offsets of the port clocks in the `stats` block: written and read back, and the time base
//! and the copy skew of the run they give.

use std::fs;
use std::path::{Path, PathBuf};

use scope_core::frame::{SRC_NET_AT, SRC_NET_B};
use scope_core::model::{CopySkew, Net, RawChannel, Run, WarningKind};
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

/// Every copy `max_ns` after its frame on A, `error_ns` either way.
fn measured(max_ns: i64, error_ns: i64) -> CopySkew {
    CopySkew::Measured {
        channels: [0, 1],
        error_ns,
        pairs: FRAMES,
        max_ns: Some(max_ns),
    }
}

#[test]
fn the_same_offset_at_start_and_stop_gives_the_true_skew() {
    let run = run_of("steady", &[A, B], offsets(&[0, AHEAD], &[0, AHEAD], 0));
    assert_eq!(run.copy_skew, measured(DELAY, 0));
    assert_eq!(run.warnings, []);
    for c in &run.channels {
        assert!(c.frames.iter().all(|f| f.copy_skew_ns == Some(DELAY)));
    }
}

#[test]
fn a_drift_between_the_readings_gives_the_mean_and_half_of_it_as_error() {
    let clocks = offsets(&[0, AHEAD], &[0, AHEAD + 400], 300);
    let run = run_of("drift", &[A, B], clocks);
    assert_eq!(run.copy_skew, measured(DELAY - 200, 500));
    // an odd drift, downwards: its half is rounded up
    let clocks = offsets(&[0, AHEAD], &[0, AHEAD - 401], 300);
    let run = run_of("drift_odd", &[A, B], clocks);
    assert_eq!(run.copy_skew, measured(DELAY + 200, 501));
}

#[test]
fn the_error_counts_once_for_each_port_that_is_not_interface_0() {
    let run = run_of("with_0", &[A, B], offsets(&[0, AHEAD], &[0, AHEAD], 300));
    assert_eq!(run.copy_skew, measured(DELAY, 300));
    // interface 0 has no frame: the copies are on interfaces 1 and 2
    let idle = (Net::A, 0, false);
    let of_three = [0, 70_000, AHEAD];
    let run = run_of(
        "without_0",
        &[idle, (Net::A, 70_000, true), B],
        offsets(&of_three, &of_three, 300),
    );
    let on_1_and_2 = CopySkew::Measured {
        channels: [1, 2],
        error_ns: 600,
        pairs: FRAMES,
        max_ns: Some(DELAY),
    };
    assert_eq!(run.copy_skew, on_1_and_2);
}

#[test]
fn interface_0_has_no_offset_whatever_its_list_entry() {
    let clocks = offsets(&[900, AHEAD], &[90_000, AHEAD], 300);
    let run = run_of("first_not_0", &[A, B], clocks);
    assert_eq!(run.copy_skew, measured(DELAY, 300));
}

/// The errors of the `ClockOffsetUnusable` warnings.
fn unusable(run: &Run) -> Vec<i64> {
    run.warnings
        .iter()
        .filter_map(|w| match w.kind {
            WarningKind::ClockOffsetUnusable { error_ns } => Some(error_ns),
            _ => None,
        })
        .collect()
}

#[test]
fn an_error_above_10_us_makes_the_offsets_unusable() {
    let same = [0, AHEAD];
    let run = run_of("error_at_limit", &[A, B], offsets(&same, &same, 10_000));
    assert_eq!(run.copy_skew, measured(DELAY, 10_000));
    assert_eq!(unusable(&run), []);

    let run = run_of("error_over_limit", &[A, B], offsets(&same, &same, 10_001));
    assert_eq!(run.copy_skew, CopySkew::NoClocks);
    assert_eq!(unusable(&run), [10_001]);
    // half the drift counts too
    let drifted = offsets(&same, &[0, AHEAD + 20_000], 1);
    let run = run_of("drift_over_limit", &[A, B], drifted);
    assert_eq!(run.copy_skew, CopySkew::NoClocks);
    assert_eq!(unusable(&run), [10_001]);
}

#[test]
fn one_unusable_offset_leaves_every_port_on_its_own_clock() {
    // the reading of an idle port is bad, the last one or one before a good one: one warning with
    // the largest error
    let idle = (Net::B, 0, false);
    let (good, bad) = ((AHEAD, AHEAD + 2), (0, 50_000));
    for (name, ports, [second, third]) in [
        ("last_of_three", [A, B, idle], [good, bad]),
        ("second_of_three", [A, idle, B], [bad, good]),
    ] {
        let clocks = offsets(&[0, second.0, third.0], &[0, second.1, third.1], 100);
        let run = run_of(name, &ports, clocks);
        assert_eq!(unusable(&run), [25_100], "{name}");
        assert_eq!(run.copy_skew, CopySkew::NoClocks, "{name}");
        // B's frames keep their own stamps
        let mut with_frames = run.channels.iter().filter_map(|c| c.frames.first());
        let (a, b) = (with_frames.next().unwrap(), with_frames.next().unwrap());
        assert_eq!(b.t_ns - a.t_ns, DELAY + AHEAD, "{name}");
    }
}

#[test]
fn offsets_at_the_ends_of_the_range_do_not_overflow() {
    let extreme = [
        ("min_max", i64::MIN, i64::MAX, 0, i64::MAX),
        ("max_min", i64::MAX, i64::MIN, 300, i64::MAX),
        ("error_max", AHEAD, AHEAD, u64::MAX, i64::MAX),
    ];
    for (name, start, stop, error, largest) in extreme {
        let run = run_of(name, &[A, B], offsets(&[0, start], &[0, stop], error));
        assert_eq!(run.copy_skew, CopySkew::NoClocks, "{name}");
        assert_eq!(unusable(&run), [largest], "{name}");
    }
    // read twice the same: usable, and the stamps it moves out of range are left out
    for (name, offset) in [("max", i64::MAX), ("min", i64::MIN)] {
        let run = run_of(name, &[A, B], offsets(&[0, offset], &[0, offset], 0));
        assert_eq!(unusable(&run), [], "{name}");
        assert!(
            run.warnings
                .iter()
                .any(|w| w.kind == WarningKind::StampsDropped { n: FRAMES as u64 }),
            "{name}"
        );
    }
}

#[test]
fn lists_of_another_length_than_the_interfaces_are_not_recorded() {
    let without = run_of("no_tags", &[A, B], None);
    assert_eq!(without.copy_skew, CopySkew::NoClocks);
    assert_eq!(unusable(&without), []);
    let (two, three) = ([0, AHEAD], [0, AHEAD, 0]);
    for (name, start, stop) in [
        ("short_start", &two[..1], &two[..]),
        ("short_stop", &two[..], &two[..1]),
        ("long_start", &three[..], &two[..]),
        ("long_stop", &two[..], &three[..]),
        ("long_both", &three[..], &three[..]),
        ("empty", &[][..], &[][..]),
    ] {
        // even an error over the limit gives no warning
        let mut run = run_of(name, &[A, B], offsets(start, stop, 20_000));
        run.table_file.clone_from(&without.table_file);
        assert_eq!(run, without, "{name}");
    }
}
