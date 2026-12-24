// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
use super::*;

#[test]
fn sn_half_cycle_is_the_shortest_255_frame_span() {
    let te = |e_ns: i64, row: u16| TemplateEntry {
        e_ns,
        entry: 0,
        row,
    };
    // row 0: 32 frames at 0-31 ms (927 ms from slot 0); row 1: 32 every 4 ms (1020 ms)
    let mut t: Vec<TemplateEntry> = (0..32).map(|k| te(k * 1_000_000, 0)).collect();
    t.extend((0..32).map(|k| te(k * 4_000_000, 1)));
    assert_eq!(
        sn_half_cycles(&t, 3),
        vec![463_500_000, 510_000_000, 255 * PERIOD_NS / 2]
    );
}

/// The allowed jitter of the channels here, ns.
const JITTER: i64 = 195_000;

/// A frame stamped `y` of VL row `row`; [`run`] numbers it.
fn frame(y: i64, row: Option<u16>) -> FrameIn {
    FrameIn {
        y,
        at: y,
        row,
        sn: 0,
    }
}

/// [`super::run`] with the limit of this channel alone, the frames of each VL with the SNs from 0
/// on in the order of `frames`.
fn run(
    frames: &[FrameIn],
    template: &[TemplateEntry],
    half_by_row: &[i64],
    periods: Option<u32>,
    seed: &Seed,
) -> Matched {
    let limit = period_limit(&[(frames.len(), template.len())]);
    let mut sent = vec![0u32; half_by_row.len()];
    let numbered = frames.iter().map(|fr| {
        let n = fr.row.map_or(0, |r| {
            let n = &mut sent[usize::from(r)];
            *n += 1;
            *n - 1
        });
        // 0 is the first one alone
        let sn = if n == 0 { 0 } else { (n - 1) % 255 + 1 };
        FrameIn {
            sn: u8::try_from(sn).unwrap(),
            ..*fr
        }
    });
    let numbered: Vec<FrameIn> = numbered.collect();
    super::run(
        &numbered,
        template,
        half_by_row,
        periods,
        limit,
        JITTER,
        seed,
    )
}

#[test]
fn fit_entry_ns_through_ticks() {
    assert_eq!(entry_ns(4000, Some(3000)), 4_000_000);
    assert_eq!(entry_ns(4000, None), 4_000_000);
    // 1 us at 1500 ticks/ms: 1 tick (truncated) = 666 ns
    assert_eq!(entry_ns(1, Some(1500)), 666);
    // a timer rate of 0 gives no tick length: the time stays in us
    assert_eq!(entry_ns(4000, Some(0)), 4_000_000);
}

const HALF: [i64; 2] = [2_000_000, 64_000_000];

fn template() -> Vec<TemplateEntry> {
    // row 0 every 4 ms, row 1 once at 1 ms (no shift of the period maps it onto itself)
    let mut t: Vec<_> = (0..32)
        .map(|k| TemplateEntry {
            e_ns: k * 4_000_000,
            entry: 0,
            row: 0,
        })
        .chain([TemplateEntry {
            e_ns: 1_000_000,
            entry: 0,
            row: 1,
        }])
        .collect();
    t.sort_by_key(|e| e.e_ns);
    for (i, e) in t.iter_mut().enumerate() {
        e.entry = u16::try_from(i).unwrap();
    }
    t
}

/// Frames of `periods` periods of `t` from template position `from` on (the run's first
/// frame at `y` 0), one per entry.
fn rotated(t: &[TemplateEntry], from: usize, periods: u32) -> Vec<FrameIn> {
    let n = t.len() * periods as usize;
    (0..n)
        .map(|k| {
            let i = from + k;
            let p = i64::try_from(i / t.len()).unwrap();
            let e = t[i % t.len()];
            frame(p * PERIOD_NS + e.e_ns - t[from].e_ns, Some(e.row))
        })
        .collect()
}

#[test]
fn fit_anchor_picks_the_entry_of_the_first_frame() {
    let t = template();
    // capture starts at entry 5 of period 0 (row 0 at 16 ms)
    let frames = rotated(&t, 5, 1);
    let m = run(&frames, &t, &HALF, None, &Seed::Anchor);
    assert_eq!(m.matched, frames.len());
    assert_eq!(m.start, Some((t[5].e_ns, 5)));
    assert_eq!((m.slots[0].period, m.slots[0].entry), (0, 5));
    assert_eq!(m.slot_of[0], Some(0));
    // period 0 from entry 5 and period 1 cover the capture; no slots before the start
    assert_eq!(m.slots.len(), 2 * t.len() - 5);
    assert!((m.line.b - 1.0).abs() < 1e-12);
    assert!(!m.pairs_rejected);
}

#[test]
fn fit_anchor_counts_a_frame_in_time_before_one_out_of_time_at_its_slot() {
    // row 1 at 1 ms sends one more frame 0.3 ms before it; 64 ms later row 0 is in its slots again
    // and both frames of row 1 are within half its BAG of one: the one in time keeps the phase
    let t = template();
    let mut frames = rotated(&t, 0, 2);
    frames.push(frame(700_000, Some(1)));
    frames.sort_by_key(|fr| fr.y);
    let m = run(&frames, &t, &HALF, None, &Seed::Anchor);
    let in_time = frames.iter().position(|fr| fr.y == 1_000_000).unwrap();
    let slot = m.slots[m.slot_of[in_time].unwrap() as usize];
    // the frame added before it has the slot one period before by its SN
    assert_eq!(slot.row, 1);
    let late = f(frames[in_time].y) - m.line.at(f(slot.e_ns));
    assert!(late.abs() < 1.0, "{late} ns");
}

#[test]
fn fit_known_periods_from_another_entry_wrap_into_the_next_period() {
    // 3 periods from entry 5: the last 5 frames fall in period 3, as in the Python reference
    let t = template();
    let frames = rotated(&t, 5, 3);
    let m = run(&frames, &t, &HALF, Some(3), &Seed::Anchor);
    assert_eq!(m.matched, frames.len());
    assert_eq!(m.slots.len(), 3 * t.len());
    let first = m.slots[0];
    let last = m.slots[m.slots.len() - 1];
    assert_eq!((first.period, first.entry), (0, 5));
    assert_eq!((last.period, last.entry), (3, 4));
    assert!(m.slot_of.iter().all(Option::is_some));
}

/// Frame `frame` paired with a copy on time in `entry` of `period`.
fn pair(frame: u32, period: u32, entry: u16) -> Pair {
    Pair {
        frame,
        period,
        entry,
        late_ns: 0.0,
    }
}

#[test]
fn fit_pairs_agree_when_both_copies_are_late() {
    // the channel 2.5 ms later from frame 10 on, more than BAG/2 of row 0, as on the reference
    // channel
    let t = template();
    let mut frames = rotated(&t, 0, 2);
    let by = 2_500_000;
    for fr in &mut frames[10..] {
        *fr = FrameIn {
            y: fr.y + by,
            at: fr.at + by,
            ..*fr
        };
    }
    let pairs = |late_ns: f64| {
        let of = |(i, e): (u32, &TemplateEntry)| Pair {
            late_ns: if i < 10 { 0.0 } else { late_ns },
            ..pair(i, 0, e.entry)
        };
        (0u32..).zip(&t).map(of).collect()
    };
    for (late_ns, rejected) in [(f(by), false), (0.0, true)] {
        let seed = Seed::Pairs {
            pairs: pairs(late_ns),
            start: Some((0, 0)),
        };
        let m = run(&frames, &t, &HALF, None, &seed);
        assert_eq!(m.pairs_rejected, rejected, "{late_ns}");
        assert_eq!(m.matched, frames.len());
    }
}

#[test]
fn fit_pairs_seed_sets_the_phase() {
    let t = template();
    let frames: Vec<FrameIn> = t.iter().map(|e| frame(e.e_ns, Some(e.row))).collect();
    // frame 0 paired with period 0 entry 0: matched from there
    let seed = Seed::Pairs {
        pairs: vec![pair(0, 0, 0)],
        start: Some((0, 0)),
    };
    let m = run(&frames, &t, &HALF, Some(1), &seed);
    assert_eq!(m.matched, t.len());
    assert_eq!(m.start, Some((0, 0)));
    assert!(!m.pairs_rejected);
    assert!((0..t.len()).all(|i| m.slot_of[i] == Some(u32::try_from(i).unwrap())));
}

#[test]
fn fit_pairs_that_disagree_are_rejected() {
    let t = template();
    let frames = rotated(&t, 0, 2);
    // frame 1 (row 1 at 1 ms) paired right; frame 2 (row 0 at 4 ms) paired 3 slots late
    let seed = |pairs| Seed::Pairs {
        pairs,
        start: Some((0, 0)),
    };
    let m = run(
        &frames,
        &t,
        &HALF,
        None,
        &seed(vec![pair(1, 0, 1), pair(2, 0, 5)]),
    );
    assert!(m.pairs_rejected);
    // anchored on its own instead
    assert_eq!(m.start, Some((0, 0)));
    assert_eq!(m.matched, frames.len());
    // no pairs at all: rejected too
    assert!(run(&frames, &t, &HALF, None, &seed(vec![])).pairs_rejected);
    // a slope far from 1 (pairs 1 ms apart on the capture, 128 ms in the table)
    let m = run(
        &frames,
        &t,
        &HALF,
        None,
        &seed(vec![pair(0, 0, 0), pair(1, 1, 1)]),
    );
    assert!(m.pairs_rejected);
}

#[test]
fn fit_anchor_tie_keeps_the_smallest_spread() {
    // row 0 every 4 ms but entry 3 at 12.5 ms; the capture starts at entry 1 (4 ms). The
    // anchors at 0 and 4 ms both match all four frames; 4 ms with no spread wins.
    let t: Vec<TemplateEntry> = (0..32)
        .map(|k| TemplateEntry {
            e_ns: if k == 3 { 12_500_000 } else { k * 4_000_000 },
            entry: u16::try_from(k).unwrap(),
            row: 0,
        })
        .collect();
    let frames: Vec<FrameIn> = [0, 4_000_000, 8_500_000, 12_000_000]
        .into_iter()
        .map(|y| frame(y, Some(0)))
        .collect();
    let m = run(&frames, &t, &[2_000_000], None, &Seed::Anchor);
    assert_eq!(m.start, Some((4_000_000, 1)));
    assert_eq!(m.matched, 4);
}

#[test]
fn fit_frame_within_half_bag_matches_beyond_it_does_not() {
    // row 0 every 4 ms (BAG/2 = 2 ms); period 0 complete but slot 8 ms (entry 2) free
    let t: Vec<TemplateEntry> = (0..32)
        .map(|k| TemplateEntry {
            e_ns: k * 4_000_000,
            entry: u16::try_from(k).unwrap(),
            row: 0,
        })
        .collect();
    let mut frames: Vec<FrameIn> = t
        .iter()
        .filter(|e| e.entry != 2)
        .map(|e| frame(e.e_ns, Some(0)))
        .collect();
    // a frame 1.9 ms before the free slot: matched there
    frames.push(frame(6_100_000, Some(0)));
    frames.sort_by_key(|f| f.y);
    let m = run(&frames, &t, &[2_000_000], Some(1), &Seed::Anchor);
    assert_eq!(m.matched, 32);
    let i = frames.iter().position(|f| f.y == 6_100_000).unwrap();
    assert_eq!(m.slots[m.slot_of[i].unwrap() as usize].entry, 2);
    // 2.1 ms before it: outside BAG/2 of the free slot (and the slots around are taken)
    frames[i] = frame(5_900_000, Some(0));
    let m = run(&frames, &t, &[2_000_000], Some(1), &Seed::Anchor);
    assert_eq!(m.matched, 31);
    assert_eq!(m.slot_of[i], None);
}

#[test]
fn fit_implausible_periods_are_unknown() {
    let t = template();
    let frames = rotated(&t, 0, 2);
    // u32::MAX periods (a corrupt console line): treated as unknown, the capture covered
    let m = run(&frames, &t, &HALF, Some(u32::MAX), &Seed::Anchor);
    assert_eq!(m.slots.len(), 2 * t.len());
    assert_eq!(m.matched, frames.len());
    // a plausible count the frames do not fill (the board stopped): kept
    let m = run(&frames, &t, &HALF, Some(40), &Seed::Anchor);
    assert_eq!(m.slots.len(), 40 * t.len());
    // an outlier stamp a year later: slots bounded, the outlier unmatched
    let mut frames = frames;
    frames.push(frame(365 * 86_400 * 1_000_000_000, Some(0)));
    let m = run(&frames, &t, &HALF, None, &Seed::Anchor);
    assert!(m.slots.len() <= period_limit(&[(frames.len(), t.len())]) as usize * t.len());
    assert_eq!(m.matched, frames.len() - 1);
    assert_eq!(m.slot_of.last(), Some(&None));
}

#[test]
fn fit_frame_outside_half_bag_unmatched() {
    let t = template();
    let mut frames: Vec<FrameIn> = t.iter().map(|e| frame(e.e_ns, Some(e.row))).collect();
    frames.push(frame(PERIOD_NS + 50 * 1_000_000, Some(0)));
    frames.push(frame(10, None));
    frames.sort_by_key(|f| f.y);
    let m = run(&frames, &t, &HALF, Some(1), &Seed::Anchor);
    assert_eq!(m.matched, t.len());
    assert_eq!(m.slot_of.iter().filter(|s| s.is_none()).count(), 2);
}

/// Frames of `periods` whole periods of `t` (sorted), one per entry, on a clock running
/// `ppm` off the table (`y = x * (1 + ppm * 1e-6)`, the first frame at 0).
fn drifting(t: &[TemplateEntry], periods: u32, ppm: f64) -> Vec<FrameIn> {
    (0..i64::from(periods))
        .flat_map(|p| t.iter().map(move |e| (p * PERIOD_NS + e.e_ns, e.row)))
        .map(|(x, row)| {
            #[allow(clippy::cast_possible_truncation)]
            let y = (f(x - t[0].e_ns) * (1.0 + ppm * 1e-6)).round() as i64;
            frame(y, Some(row))
        })
        .collect()
}

/// One slot of one row at the start of the period (BAG 128 ms).
fn one_slot() -> Vec<TemplateEntry> {
    vec![TemplateEntry {
        e_ns: 0,
        entry: 0,
        row: 0,
    }]
}

fn assert_healthy(m: &Matched, frames: &[FrameIn], periods: u32, ppm: f64) {
    assert_eq!(m.matched, frames.len());
    assert!(m.slot_of.iter().all(Option::is_some));
    assert_eq!(m.slots.last().map(|s| s.period), Some(periods - 1));
    let drift = (m.line.b - 1.0) * 1e6;
    assert!((drift - ppm).abs() < 0.01, "{drift} ppm");
}

#[test]
fn fit_one_slot_per_period_follows_the_drift() {
    // the next period's frame lies within BAG/2 after the period: it must update the
    // running fit in the next step, not be dropped (1 ms BAG/2 reaches its limit sooner)
    let t = one_slot();
    for (periods, half, ppm) in [(400, 1_000_000, 100.0), (400, 1_000_000, -100.0)] {
        let frames = drifting(&t, periods, ppm);
        for known in [None, Some(periods)] {
            let m = run(&frames, &t, &[half], known, &Seed::Anchor);
            assert_healthy(&m, &frames, periods, ppm);
        }
    }
}

#[test]
fn fit_one_slot_per_period_6000_periods_at_100_ppm() {
    // BAG 128 ms, 6000 periods at +100 ppm (77 ms off by the end)
    let t = one_slot();
    let frames = drifting(&t, 6000, 100.0);
    for known in [None, Some(6000)] {
        let m = run(&frames, &t, &[PERIOD_NS / 2], known, &Seed::Anchor);
        assert_healthy(&m, &frames, 6000, 100.0);
    }
}

/// Two VLs at 0 and 64 ms, BAG 128 ms each.
fn two_vls() -> Vec<TemplateEntry> {
    [0, PERIOD_NS / 2]
        .into_iter()
        .zip(0u16..)
        .map(|(e_ns, i)| TemplateEntry {
            e_ns,
            entry: i,
            row: i,
        })
        .collect()
}

#[test]
fn fit_unknown_periods_cover_a_slow_clock_to_its_last_period() {
    // a clock far off the table: the unit-slope cover misses the last period
    let t = two_vls();
    let frames = drifting(&t, 3000, -900.0);
    let m = run(&frames, &t, &[PERIOD_NS / 2; 2], None, &Seed::Anchor);
    assert_healthy(&m, &frames, 3000, -900.0);
}

#[test]
fn fit_unknown_periods_25000_periods_at_minus_100_ppm() {
    // 25 000 periods at -100 ppm (320 ms, 2.5 periods, short)
    let t = two_vls();
    let frames = drifting(&t, 25_000, -100.0);
    let m = run(&frames, &t, &[PERIOD_NS / 2; 2], None, &Seed::Anchor);
    assert_healthy(&m, &frames, 25_000, -100.0);
}

#[test]
fn fit_rejects_an_implausible_slope() {
    // one VL at 0/8/60 us, arrivals 100/148/108 us (all within Lb 195 us), 40 periods:
    // the frames fit a negative slope, which must not be kept
    let t: Vec<TemplateEntry> = [0, 8_000, 60_000]
        .into_iter()
        .zip(0u16..)
        .map(|(e_ns, entry)| TemplateEntry {
            e_ns,
            entry,
            row: 0,
        })
        .collect();
    let frames: Vec<FrameIn> = [100_000, 108_000, 148_000]
        .into_iter()
        .map(|y| frame(y, Some(0)))
        .collect();
    for known in [None, Some(40)] {
        let m = run(&frames, &t, &[PERIOD_NS / 2], known, &Seed::Anchor);
        assert!(
            (m.line.b - 1.0).abs() <= MAX_DRIFT,
            "{known:?}: {:?}",
            m.line
        );
        assert!(m.slots.iter().all(|s| s.e_ns >= 0), "{known:?}");
        assert!(
            m.slots.windows(2).all(|w| w[0].e_ns <= w[1].e_ns),
            "{known:?}"
        );
        // no slot predicted before the capture's first period
        assert!(
            m.slots.iter().all(|s| m.line.at(f(s.e_ns)) >= 0.0),
            "{known:?}: {:?}",
            m.line
        );
        assert_eq!(m.matched, 3, "{known:?}");
        if known.is_some() {
            assert_eq!(m.slots.len(), 120);
        }
    }
}
