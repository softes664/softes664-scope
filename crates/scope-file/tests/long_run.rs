// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! Long-run performance check (ignored by default; run in release):
//! `cargo test --release -p scope-file --test long_run -- --ignored`.

use std::fs;
use std::path::Path;
use std::time::Instant;

use scope_core::frame::FrameKind;
use scope_core::model::{Fact, FactKind, Meta, RawChannel, Run};
use scope_core::view::{ViewWindow, density, visible_range};
use scope_file::{open, synth};

/// Timeline width of the check, px.
const WIDTH_PX: f32 = 1600.0;

/// Checks that the synthetic `run` is on one time base: every frame of A has its copy on B, at the
/// distance written.
fn assert_copies_at_their_distance(run: &Run) {
    let [a, b] = &run.channels[..] else {
        panic!("{} channels", run.channels.len());
    };
    assert_eq!(a.frames.len(), b.frames.len());
    let jitter = synth::JITTER_NS.cast_signed();
    let mut most = i64::MIN;
    for (i, (a, b)) in a.frames.iter().zip(&b.frames).enumerate() {
        assert_eq!((a.vl, a.sn, a.frag_k), (b.vl, b.sn, b.frag_k), "frame {i}");
        let apart = b.t_ns - a.t_ns;
        assert!(apart >= synth::SKEW_B_NS - jitter, "frame {i}: {apart}");
        most = most.max(apart);
    }
    let written = synth::SKEW_B_NS..=synth::SKEW_B_NS + jitter;
    assert!(written.contains(&most), "{most}");
}

#[test]
#[ignore = "long: run with `cargo test --release -p scope-file --test long_run -- --ignored`"]
fn ten_minute_run_builds_under_5_s() {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("long_run");
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("long_10min.scope.pcapng");

    let t = Instant::now();
    let written = synth::write_long(&path, 10).unwrap();
    let write_s = t.elapsed().as_secs_f64();

    let t = Instant::now();
    let run = open(&path).unwrap();
    let open_s = t.elapsed().as_secs_f64();
    eprintln!(
        "long run: {written} frames, {} bytes; written in {write_s:.2} s, opened (read + model) in {open_s:.3} s",
        fs::metadata(&path).unwrap().len()
    );

    let frames: usize = run.channels.iter().map(|c| c.frames.len()).sum();
    assert_eq!(frames as u64, written);
    assert_eq!(written, 4687 * 56 * 2);
    assert!(open_s < 5.0, "model built in {open_s:.3} s, limit 5 s");

    // the synthetic run has no count of lost frames
    let no_counts = FactKind::DropsUnknown { partly: false };
    assert_eq!(run.facts, [Fact::of_run(no_counts)]);
    for c in &run.channels {
        assert!(c.frames.iter().all(|f| f.kind == FrameKind::Data));
    }
    assert_copies_at_their_distance(&run);

    // density over the whole span: at most one cell per pixel column of every row
    let t0 = run.channels.iter().map(|c| c.frames[0].t_ns).min().unwrap();
    let t1 = run
        .channels
        .iter()
        .map(|c| c.frames.last().unwrap().t_ns)
        .max()
        .unwrap();
    let win = ViewWindow {
        v0_ns: t0,
        span_ns: t1 + 1 - t0,
    };
    let t = Instant::now();
    let mut rows = 0;
    for c in &run.channels {
        let mut row_starts: Vec<Vec<i64>> = vec![c.frames.iter().map(|f| f.t_ns).collect()];
        row_starts.extend(c.vls.iter().map(|v| {
            v.frames
                .iter()
                .map(|&i| c.frames[i as usize].t_ns)
                .collect()
        }));
        for starts in &row_starts {
            let ends: Vec<i64> = starts.iter().map(|s| s + 1).collect();
            let r = visible_range(starts, &ends, 1, win.v0_ns, win.span_ns);
            assert_eq!(r, 0..starts.len());
            let cells = density(starts, r, win, WIDTH_PX);
            assert!(cells.len() <= WIDTH_PX as usize);
            assert!(cells.windows(2).all(|w| w[0].col < w[1].col));
            assert_eq!(
                cells
                    .iter()
                    .map(scope_core::view::Cell::count)
                    .sum::<usize>(),
                starts.len()
            );
            rows += 1;
        }
    }
    eprintln!(
        "long run: density of {rows} rows over the full span in {:.3} ms",
        t.elapsed().as_secs_f64() * 1000.0
    );
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn one_minute_ab_run_has_every_copy() {
    // the only A+B check with fragmented VLs, jitter and drift that runs by default
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("short_run");
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("long_1min.scope.pcapng");
    let written = synth::write_long(&path, 1).unwrap();
    let run = open(&path).unwrap();
    fs::remove_dir_all(&dir).unwrap();
    assert_eq!(written, u64::from(synth::periods(1)) * 56 * 2);
    // the synthetic run has no count of lost frames
    let no_counts = FactKind::DropsUnknown { partly: false };
    assert_eq!(run.facts, [Fact::of_run(no_counts)]);
    assert_copies_at_their_distance(&run);
    // some VL is fragmented
    assert!(run.channels[0].frames.iter().any(|f| f.frag_n > 1));
}

/// FNV-1a 64 of the first `n` frames (stamp and bytes) of every channel of `cap`.
fn digest_first(cap: &scope_file::pcapng::Capture, n: usize) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    let mut eat = |b: &[u8]| {
        for &x in b {
            h ^= u64::from(x);
            h = h.wrapping_mul(0x0100_0000_01b3);
        }
    };
    for c in &cap.channels {
        for (s, r) in c.stamps.iter().zip(&c.ranges).take(n) {
            eat(&s.to_le_bytes());
            eat(&c.data[r.clone()]);
        }
    }
    h
}

#[test]
fn write_long_keeps_its_bytes() {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("keep_bytes");
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("long_1min.scope.pcapng");
    synth::write_long(&path, 1).unwrap();
    let cap = scope_file::pcapng::read(&fs::read(&path).unwrap()).unwrap();
    fs::remove_dir_all(&dir).unwrap();
    // two periods of both channels: source MAC 02:00:00:01:02, IPv4 source 10.1.2.1 (user ID
    // 258, partition 1), SN from 1
    assert_eq!(digest_first(&cap, 112), 0xabea_0183_49ee_6458);
}

#[test]
#[ignore = "long: run with `cargo test --release -p scope-file --test long_run -- --ignored`"]
fn payload_past_4_gib_keeps_its_frames() {
    // a channel whose payload passes 4 GiB: the ranges of the frames after it are not cut to
    // empty (zeroed buffer: its pages are not touched)
    let mut raw = RawChannel::new("eth0", None);
    raw.data = vec![0u8; (1 << 32) - 30];
    let frame: Vec<u8> = (0..60u8).collect();
    raw.push(1_000, &frame);
    raw.push(2_000, &frame);
    assert!(raw.ranges[1].start > u32::MAX as usize);
    for r in &raw.ranges {
        assert_eq!(&raw.data[r.clone()], &frame[..]);
    }
    let run = Run::build(Meta::default(), None, vec![raw]);
    let ch = &run.channels[0];
    assert_eq!(ch.frames.len(), 2);
    for f in &ch.frames {
        assert_eq!(&ch.data[f.bytes.clone()], &frame[..]);
    }
}
