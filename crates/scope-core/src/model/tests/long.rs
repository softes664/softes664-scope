// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! How long a run takes to build when nearly every frame reads as a restart, when many frames
//! with a wrong SN come near one slot, or when many parts are far apart (ignored by default; run in
//! release):
//! `cargo test --release -p scope-core --lib -- --ignored model::tests::long`.

use std::time::Instant;

use super::*;

/// Frames of the checks, about as many as a capture of 7 minutes with one VL of BAG 4 ms.
const FRAMES: usize = 100_000;

/// The most a check may take, s: about twice what it takes when each part costs time by its own
/// frames and slots alone, less than a run that goes through all slots for each part takes.
const LIMIT_S: f64 = 2.0;

/// Builds the run of `raw`, the frames of `t` on network A without a known period count, and
/// asserts that it takes less than [`LIMIT_S`].
fn assert_built_in_time(t: &Table, raw: RawChannel, what: &str) -> Run {
    let started = Instant::now();
    let run = Run::build(Meta::default(), Some(t.clone()), vec![raw]);
    let took = started.elapsed().as_secs_f64();
    eprintln!(
        "{what}: {} frames built in {took:.2} s",
        run.channels[0].frames.len()
    );
    assert!(took < LIMIT_S, "{what}: {took:.2} s, limit {LIMIT_S} s");
    run
}

/// `FRAMES` frames of `t` on network A, all with SN 0.
fn sn_0_on_every_frame(t: &Table) -> RawChannel {
    let periods = FRAMES.div_ceil(t.entries.len());
    let raw = frames_of(
        t,
        u32::try_from(periods).unwrap(),
        SRC_NET_A,
        0,
        0.0,
        0,
        all,
    );
    let mut zero = RawChannel::new("eth0", None);
    for (&stamp, range) in raw.stamps.iter().zip(&raw.ranges) {
        let vl = u16::from(raw.data[range.start + 5]);
        zero.push(stamp, &frame(vl, SRC_NET_A, 0));
    }
    zero
}

/// One VL of BAG 4 ms.
fn one_vl() -> Table {
    let e: Vec<(u32, u16)> = (0..32).map(|k| (k * 4000, 0)).collect();
    table(&[(17, 4, 0x01)], &e)
}

#[test]
#[ignore = "long: run in release, `--ignored model::tests::long`"]
fn sn_0_on_every_frame_of_one_vl_builds_in_time() {
    let t = one_vl();
    assert_built_in_time(&t, sn_0_on_every_frame(&t), "one VL");
}

#[test]
#[ignore = "long: run in release, `--ignored model::tests::long`"]
fn sn_0_on_every_frame_of_two_vls_builds_in_time() {
    let t = two_vls(0x01);
    assert_built_in_time(&t, sn_0_on_every_frame(&t), "two VLs");
}

#[test]
#[ignore = "long: run in release, `--ignored model::tests::long`"]
fn many_frames_with_a_wrong_sn_before_a_slot_build_in_time() {
    let t = one_vl();
    // 40 periods: SNs 1 to 255 and on; the frame of slot 500 still comes
    let mut raw = frames_of(&t, 40, SRC_NET_A, 0, 0.0, 1, all);
    let sn_before = raw.data[raw.ranges[499].end - 1];
    let slot = raw.stamps[500];
    for k in 0..FRAMES {
        // the SN of the frame before, within half a BAG before the slot
        let at = slot - 1_900_000 + i64::try_from(k).unwrap() * 1_800_000 / 100_000;
        raw.push(at, &frame(17, SRC_NET_A, sn_before));
    }
    assert_built_in_time(&t, raw, "wrong SNs before a slot");
}

#[test]
#[ignore = "long: run in release, `--ignored model::tests::long`"]
fn many_frames_after_the_last_one_that_could_have_been_overtaken_build_in_time() {
    let t = one_vl();
    // slots 950 to 999 free, less than half an SN cycle before the last frame, in slot 1023
    let mut raw = frames_of(&t, 32, SRC_NET_A, 0, 0.0, 1, |p, k| {
        !(950..1000).contains(&(p as usize * 32 + k))
    });
    let last = raw.stamps.len() - 1;
    let sn_last = u16::from(raw.data[raw.ranges[last].end - 1]);
    let behind = u8::try_from((sn_last + 212 - 1) % 255 + 1).unwrap();
    let at = raw.stamps[last] + 500_000;
    for k in 0..FRAMES {
        // the SN of slot 980 a cycle on, as if later frames had overtaken it; none goes on
        raw.push(
            at + i64::try_from(k).unwrap(),
            &frame(17, SRC_NET_A, behind),
        );
    }
    assert_built_in_time(&t, raw, "wrong SNs after the last frame");
}

#[test]
#[ignore = "long: run in release, `--ignored model::tests::long`"]
fn many_frames_with_a_wrong_sn_before_the_first_one_build_in_time() {
    let t = one_vl();
    let mut raw = frames_of(&t, 32, SRC_NET_A, 0, 0.0, 10, all);
    let at = raw.stamps[0] - 4_000_000;
    for k in 0..FRAMES {
        // a slot before the first frame, and the SN of the slot two before it
        raw.push(at + i64::try_from(k).unwrap(), &frame(17, SRC_NET_A, 7));
    }
    assert_built_in_time(&t, raw, "wrong SNs before the first frame");
}

#[test]
#[ignore = "long: run in release, `--ignored model::tests::long`"]
fn many_parts_of_few_frames_far_apart_build_in_time_and_room() {
    let t = one_vl();
    // each part spans most of the periods a run may be given slots for
    let far = 30_000 * PERIOD;
    let mut raw = RawChannel::new("eth0", None);
    let mut start = 0;
    for _ in 0..12 {
        // two frames far apart tell no phase
        raw.push(start, &frame(17, SRC_NET_A, 0));
        raw.push(start + far + 3 * MS, &frame(17, SRC_NET_A, 5));
        start += 2 * far + 500 * MS;
    }
    // the last part has a period of frames
    for k in 0..32u8 {
        raw.push(start + i64::from(k) * 4 * MS, &frame(17, SRC_NET_A, k));
    }
    let limit = fit::period_limit(&[(raw.stamps.len(), 32)]);
    let run = assert_built_in_time(&t, raw, "parts far apart");
    let slots: usize = run.channels[0].vls.iter().map(|r| r.slots.len()).sum();
    assert!(slots <= 32 * usize::try_from(limit).unwrap(), "{slots}");
}
