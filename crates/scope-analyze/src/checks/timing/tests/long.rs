// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! How long the timing checks take on 10^6 ES frames (TOR-TXCAP-077, 091, 094, 095, 109): on a
//! table of very many VLs, and with a pause before every frame. Ignored by default; run in
//! release, one test at a time. Each prints its times and fails on a wrong result or when the sum
//! is above [`LONGEST`].
//!
//! The placement is given, not searched for, so its time is not in them, but for the pass over the
//! delays that 094 and 095 read; nor is that of what lies in the pauses before each frame, which
//! 077 reads and the timing tests of the datagrams hold. The two are not combined: the placement of
//! a test counts the entries of every VL per segment.
//!
//! ```text
//! cargo test --manifest-path crates/scope-analyze/Cargo.toml --target-dir target/analyzer \
//!     --release --locked --lib -- \
//!     --ignored --nocapture --test-threads=1 timing::tests::long
//! ```

use std::time::Duration;

use scope_decode::table::{Entry, NETWORK_A, PortDef, Table, VlDef};

use super::super::{check_077, check_091, check_094, check_095, hiding_step};
use crate::checks::pauses::Extent;
use crate::checks::placement::placed;
use crate::checks::testkit::{
    Random, Rec, T0_NS, datagram, frame, marked_file, rec, sample, timed, with_given,
};
use crate::checks::{CheckFn, Inputs};
use crate::result::reasons::Reasons;

/// The ES frames of each capture.
const FRAMES: usize = 1_000_000;

/// The longest the checks may take together on one of them.
const LONGEST: Duration = Duration::from_secs(1);

/// A table of `count` transmit VLs of one entry a period, 2 us apart: VL record k at 2 k us.
fn many_vls(count: u16) -> Table {
    let mut t = sample();
    let (vl, port) = (t.vls[0], t.ports[0]);
    let records = || 0..count;
    t.vls = records().map(|k| VlDef { vl_id: k + 1, ..vl }).collect();
    t.ports = records().map(|k| PortDef { vl: k, ..port }).collect();
    t.entries = records()
        .map(|k| Entry {
            time_us: 2 * u32::from(k),
            vl: k,
            ..t.entries[0]
        })
        .collect();
    t
}

/// Correct traffic of [`FRAMES`] ES frames on `t`, each up to 1 us late: the first on the first TX
/// entry of the period, `sizes` the entries that go by between two frames, `None` without a pause.
/// Its capture, a loss marked for each pause, and the sizes of the pauses.
fn traffic(t: &Table, sizes: impl FnMut(usize) -> Option<u64>) -> (Vec<u8>, Vec<u64>) {
    let is_sent = |e: &&Entry| e.is_tx() && t.vls[usize::from(e.vl)].networks & NETWORK_A != 0;
    let entries: Vec<&Entry> = t.entries.iter().filter(is_sent).collect();
    // The entries of its VL before each one in the period, and those of each VL in a period.
    let mut in_period = vec![0_u64; t.vls.len()];
    let mut before = Vec::new();
    for entry in &entries {
        let count = &mut in_period[usize::from(entry.vl)];
        before.push(*count);
        *count += 1;
    }
    let period_len = u64::try_from(entries.len()).unwrap();
    let mut random = Random(77);
    let mut position = 0;
    let mut recs: Vec<Rec> = Vec::with_capacity(FRAMES);
    let (mut marks, mut pauses) = (Vec::new(), Vec::new());
    let steps = (1..FRAMES).map(sizes).map(Some).chain([None]);
    for (index, step) in steps.enumerate() {
        let period = position / period_len;
        let place = usize::try_from(position % period_len).unwrap();
        let vl = usize::from(entries[place].vl);
        // 0, 1, ..., 255, 1, ... by the entries of the VL so far.
        let sent = period * in_period[vl] + before[place];
        let number = sent.checked_sub(1).map_or(0, |n| n % 255 + 1);
        let number = u8::try_from(number).unwrap();
        // In these tables port k is that of VL record k.
        let data = frame(t, vl, &datagram(t, vl, 0), 0, 0, number);
        let e_us = i64::try_from(period).unwrap() * 128_000 + i64::from(entries[place].time_us);
        let late_ns = i64::from(random.below(1001));
        recs.push(rec(T0_NS + 1000 * e_us + late_ns, &data));
        let Some(size) = step else { break };
        if let Some(size) = size {
            marks.push((index + 1, 1));
            pauses.push(size);
        }
        position += 1 + size.unwrap_or(0);
    }
    assert_eq!(recs.len(), FRAMES);
    (marked_file(&recs, &marks), pauses)
}

/// Judges `inputs`, correct traffic of [`FRAMES`] ES frames, by the checks and 109, which must
/// find nothing, together within [`LONGEST`].
fn judge(what: &str, inputs: &Inputs<'_>) {
    assert_eq!(inputs.board.frames.len(), FRAMES);
    eprintln!("{what}:");
    let placed = placed(inputs).unwrap();
    let (delays, mut sum) = timed("delays", || placed.delays_anew().unwrap());
    let again = |d: &Extent| (d.latest, d.spread.ceil_ns());
    assert_eq!(again(&delays.network), again(&placed.delays.network));
    let checks: [(&str, CheckFn); 4] = [
        ("077", check_077),
        ("091", check_091),
        ("094", check_094),
        ("095", check_095),
    ];
    for (uid, check) in checks {
        let (outcome, took) = timed(uid, || check(inputs));
        assert_eq!(outcome.failures.first(), None, "{uid}");
        sum += took;
    }
    let (step, took) = timed("109", || hiding_step(inputs, &mut Reasons::default()));
    assert_eq!(step, None);
    sum += took;
    eprintln!("  sum: {:.3} s", sum.as_secs_f64());
    assert!(sum <= LONGEST, "{what}: {sum:?}, at most {LONGEST:?}");
}

/// 60,000 VLs, each of 16 or 17 frames, in four segments.
#[test]
#[ignore = "timing, in release"]
fn a_million_frames_of_60_000_vls() {
    let t = many_vls(60_000);
    let quarter = FRAMES / 4;
    let size = |index: usize| (index.is_multiple_of(quarter)).then_some(70_001);
    let (file, pauses) = traffic(&t, size);
    assert_eq!(pauses, [70_001; 3]);
    let what = "10^6 frames, 60,000 VLs, 3 pauses";
    with_given(&t, &file, (0, &pauses), |i| judge(what, i));
}

/// Three VLs with four entries a period, and a pause of 0 to 9 entries before every frame but the
/// first.
#[test]
#[ignore = "timing, in release"]
fn a_million_frames_with_a_pause_before_each() {
    let t = sample();
    let mut random = Random(91);
    let (file, pauses) = traffic(&t, |_| Some(u64::from(random.below(10))));
    assert_eq!(pauses.len(), FRAMES - 1);
    let what = "10^6 frames, a pause before each";
    with_given(&t, &file, (0, &pauses), |i| judge(what, i));
}
