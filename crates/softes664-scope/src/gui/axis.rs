// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! Time axis: a 1-2-5 tick step for the visible span and the tick labels.
//!
//! At a span of 2 ms and more the labels are times in ms with the decimals the step needs
//! (`12.4 ms`); under 2 ms they are offsets from a base time shown once at the left
//! (`@ 12.402 000 ms`, then `200 us`), so long numbers are not repeated at every tick.

use scope_core::text;

/// Wanted distance between ticks, px.
pub const TARGET_TICK_PX: f32 = 150.0;

/// Spans below this use the base + offset labels.
pub const BASE_MODE_SPAN_NS: i64 = 2_000_000;

const NS_PER_MS: i64 = 1_000_000;
const NS_PER_US: i64 = 1_000;

/// One tick of the axis.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tick {
    pub t_ns: i64,
    pub label: String,
}

/// Ticks of the visible window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Axis {
    pub step_ns: i64,
    /// Base time of the offset labels (span under 2 ms), else `None`.
    pub base_ns: Option<i64>,
    pub ticks: Vec<Tick>,
}

impl Axis {
    /// Text of the left column above the rows: the base time, or what time 0 is.
    #[must_use]
    pub fn base_label(&self, origin: &str) -> String {
        match self.base_ns {
            Some(b) => format!("@ {}", fmt_ms_grouped(b)),
            None => origin.to_owned(),
        }
    }
}

/// Most ticks of one view, whatever the span or width (a corrupt run can span ~2^63 ns).
pub const MAX_TICKS: usize = 1024;

/// Tick step, ns: the smallest of 1, 2, 5 × 10^k ns that gives ticks at least
/// [`TARGET_TICK_PX`] apart (at least 2, at most [`MAX_TICKS`] ticks per view).
#[must_use]
pub fn tick_step(span_ns: i64, width_px: f32) -> i64 {
    let ticks = if width_px.is_finite() && width_px > 0.0 {
        f64::from((width_px / TARGET_TICK_PX).floor().max(2.0)).min(MAX_TICKS as f64 - 1.0)
    } else {
        2.0
    };
    let raw = (span_ns.max(1) as f64 / ticks).max(1.0);
    let mut p: i64 = 1;
    while (p as f64) * 10.0 <= raw {
        p *= 10;
    }
    [1, 2, 5, 10]
        .into_iter()
        .filter_map(|m| p.checked_mul(m))
        .find(|&s| s as f64 >= raw)
        .unwrap_or(i64::MAX)
}

/// The axis of the window `[v0_ns, v0_ns + span_ns]` drawn `width_px` wide (at most
/// [`MAX_TICKS`] ticks; times past the i64 range are left out).
#[must_use]
pub fn axis(v0_ns: i64, span_ns: i64, width_px: f32) -> Axis {
    let step = tick_step(span_ns, width_px);
    let rem = v0_ns.rem_euclid(step);
    let floor = v0_ns.saturating_sub(rem);
    let base = (span_ns < BASE_MODE_SPAN_NS).then_some(floor);
    let first = if rem == 0 {
        Some(v0_ns)
    } else {
        v0_ns.checked_add(step - rem)
    };
    let end = v0_ns.saturating_add(span_ns.max(0));
    let mut ticks = Vec::new();
    let mut next = first;
    while let Some(t) = next
        && t <= end
        && ticks.len() < MAX_TICKS
    {
        let label = match base {
            Some(b) => offset_label(t.saturating_sub(b), step),
            None => ms_label(t, step),
        };
        ticks.push(Tick { t_ns: t, label });
        next = t.checked_add(step);
    }
    Axis {
        step_ns: step,
        base_ns: base,
        ticks,
    }
}

/// Where the labels of the ticks stand between `left` and `right`, px: the middle of each of
/// `labels`, given as the place of its tick and its width, in the order of the ticks.
///
/// A label that would be cut at an edge moves inside just as far as it needs, the others stay on
/// their ticks. A moved label is left out (`None`) when it would then be nearer than `gap` to the
/// one beside it, or when it is wider than the room.
#[must_use]
pub fn label_places(
    labels: &[(f32, f32)],
    (left, right): (f32, f32),
    gap: f32,
) -> Vec<Option<f32>> {
    let is_cut = |&(x, w): &(f32, f32)| x - w / 2.0 < left || x + w / 2.0 > right;
    let mut places: Vec<Option<f32>> = labels.iter().map(|l| (!is_cut(l)).then_some(l.0)).collect();
    for (i, label) in labels.iter().enumerate().filter(|(_, l)| is_cut(l)) {
        let (x, w) = *label;
        if w > right - left {
            continue;
        }
        let x = x.max(left + w / 2.0).min(right - w / 2.0);
        let free = labels.iter().zip(&places).all(|(&(_, other), at)| {
            at.is_none_or(|at| (at - x).abs() >= f32::midpoint(w, other) + gap)
        });
        places[i] = free.then_some(x);
    }
    places
}

/// Decimals of ms that a step needs (0 for whole ms, 3 for 1 us, 6 for 1 ns).
fn ms_decimals(step_ns: i64) -> usize {
    let mut dec = 0;
    while dec < 6 && step_ns % 10_i64.pow(6 - dec as u32) != 0 {
        dec += 1;
    }
    dec
}

/// `t` in ms with `dec` decimals, by integer arithmetic (no `-0.0`, sign U+2212).
pub fn fixed_ms(t_ns: i64, dec: usize) -> String {
    let sign = text::sign(t_ns < 0);
    let a = t_ns.unsigned_abs();
    let whole = a / NS_PER_MS as u64;
    if dec == 0 {
        return format!("{sign}{whole}");
    }
    let frac = (a % NS_PER_MS as u64) / 10_u64.pow(6 - dec as u32);
    format!("{sign}{whole}.{frac:0dec$}")
}

/// Absolute label: `12.4 ms`.
fn ms_label(t_ns: i64, step_ns: i64) -> String {
    format!("{} ms", fixed_ms(t_ns, ms_decimals(step_ns)))
}

/// Offset label in the unit of the step: `200 us`, `−500 ns`.
fn offset_label(d_ns: i64, step_ns: i64) -> String {
    let (div, unit) = if step_ns >= NS_PER_MS {
        (NS_PER_MS, "ms")
    } else if step_ns >= NS_PER_US {
        (NS_PER_US, "us")
    } else {
        (1, "ns")
    };
    let sign = text::sign(d_ns < 0);
    let a = d_ns.unsigned_abs();
    let div = div as u64;
    if a.is_multiple_of(div) {
        format!("{sign}{} {unit}", a / div)
    } else {
        // a step of 1/2/5 × 10^k is a whole number of its unit; kept for safety
        format!("{sign}{:.3} {unit}", a as f64 / div as f64)
    }
}

/// `12.402 000 ms`: ms with 6 decimals, grouped by 3.
#[must_use]
pub fn fmt_ms_grouped(t_ns: i64) -> String {
    let s = fixed_ms(t_ns, 6);
    let (head, frac) = s.split_at(s.len() - 6);
    format!("{head}{} {} ms", &frac[..3], &frac[3..])
}

#[cfg(test)]
mod tests {
    use super::*;

    const W: f32 = 1270.0;

    #[test]
    fn axis_step_for_spans_2_us_to_5_s() {
        // 1270 px → 8 ticks wanted
        let spans = [
            2_000,
            10_000,
            100_000,
            1_000_000,
            2_000_000,
            20_000_000,
            128_000_000,
            1_000_000_000,
            5_000_000_000,
        ];
        for span in spans {
            let step = tick_step(span, W);
            let mut m = step;
            while m % 10 == 0 {
                m /= 10;
            }
            assert!([1, 2, 5].contains(&m), "span {span}: step {step} not 1-2-5");
            let n = span / step;
            assert!(
                (4..=8).contains(&n),
                "span {span}: step {step} gives {n} ticks"
            );
        }
        assert_eq!(tick_step(2_000, W), 500);
        assert_eq!(tick_step(5_000_000_000, W), 1_000_000_000);
        assert_eq!(tick_step(20_000_000, W), 5_000_000);
    }

    #[test]
    fn axis_step_more_ticks_on_wider_view() {
        assert!(tick_step(1_000_000, 3_000.0) < tick_step(1_000_000, 600.0));
        // a bad width falls back to 2 ticks
        assert_eq!(tick_step(1_000_000, 0.0), 500_000);
        assert_eq!(tick_step(1_000_000, f32::NAN), 500_000);
        // tiny spans never give a zero step
        assert_eq!(tick_step(1, W), 1);
        assert_eq!(tick_step(0, W), 1);
    }

    #[test]
    fn axis_ticks_inside_window_and_aligned() {
        let a = axis(1_234_567, 20_000_000, W);
        assert_eq!(a.step_ns, 5_000_000);
        assert!(a.base_ns.is_none());
        let ts: Vec<i64> = a.ticks.iter().map(|t| t.t_ns).collect();
        assert_eq!(ts, vec![5_000_000, 10_000_000, 15_000_000, 20_000_000]);
        assert_eq!(a.ticks[0].label, "5 ms");
        // a tick exactly at v0 is kept
        assert_eq!(axis(0, 20_000_000, W).ticks[0].t_ns, 0);
    }

    #[test]
    fn axis_labels_with_needed_decimals() {
        assert_eq!(ms_label(12_400_000, 200_000), "12.4 ms");
        assert_eq!(ms_label(12_250_000, 250_000), "12.25 ms");
        assert_eq!(ms_label(12_000_000, 1_000_000), "12 ms");
        assert_eq!(ms_label(-1_500_000, 500_000), "\u{2212}1.5 ms");
        assert_eq!(ms_label(0, 500_000), "0.0 ms");
    }

    #[test]
    fn axis_base_mode_switch_at_2_ms() {
        let at = axis(12_402_000, BASE_MODE_SPAN_NS, W);
        assert!(at.base_ns.is_none());
        assert!(at.ticks.iter().all(|t| t.label.ends_with(" ms")));
        let under = axis(12_402_000, BASE_MODE_SPAN_NS - 1, W);
        assert_eq!(under.step_ns, 500_000);
        assert_eq!(under.base_ns, Some(12_000_000));
        assert!(under.ticks.iter().all(|t| !t.label.contains('+')));
        assert_eq!(under.base_label("x"), "@ 12.000 000 ms");
        assert_eq!(at.base_label("from first slot"), "from first slot");
    }

    #[test]
    fn axis_offset_labels() {
        let a = axis(12_402_000, 1_000_000, W);
        assert_eq!(a.step_ns, 200_000);
        assert_eq!(a.base_ns, Some(12_400_000));
        assert_eq!(a.ticks[0].label, "200 us");
        let a = axis(7_000_100, 2_000, W);
        assert_eq!(a.step_ns, 500);
        assert_eq!(a.ticks[0].label, "500 ns");
        assert_eq!(offset_label(1_000_000, 1_000_000), "1 ms");
        assert_eq!(offset_label(-200_000, 200_000), "−200 us");
        assert_eq!(offset_label(0, 1_000), "0 us");
    }

    #[test]
    fn axis_labels_at_most_12_chars() {
        let spans = [
            2_000,
            5_000,
            20_000,
            100_000,
            1_000_000,
            1_999_999,
            2_000_000,
            10_000_000,
            128_000_000,
            1_000_000_000,
            5_000_000_000,
            600_000_000_000,
        ];
        let starts = [-1_000_000_000, 0, 12_402_123, 599_000_000_000];
        for &w in &[600.0, 1270.0, 1920.0, 3840.0] {
            for &span in &spans {
                for &v0 in &starts {
                    for t in axis(v0, span, w).ticks {
                        assert!(
                            t.label.chars().count() <= 12,
                            "w={w} span={span} v0={v0}: {:?}",
                            t.label
                        );
                    }
                }
            }
        }
    }

    /// The places of labels 30 px wide on ticks at `ticks`, between 0 and 200 px, 5 px apart.
    fn places(ticks: &[f32]) -> Vec<Option<f32>> {
        let labels: Vec<_> = ticks.iter().map(|&x| (x, 30.0)).collect();
        label_places(&labels, (0.0, 200.0), 5.0)
    }

    #[test]
    fn labels_that_are_not_cut_stay_on_their_ticks() {
        let on_ticks = [15.0, 100.0, 185.0];
        assert_eq!(places(&on_ticks), on_ticks.map(Some));
        // also when they are near each other
        assert_eq!(places(&[90.0, 100.0]), [Some(90.0), Some(100.0)]);
        assert_eq!(places(&[]), []);
    }

    #[test]
    fn a_cut_label_moves_inside_as_far_as_it_needs() {
        let got = places(&[0.0, 100.0, 200.0]);
        assert_eq!(got, [Some(15.0), Some(100.0), Some(185.0)]);
        assert_eq!(places(&[14.0, 186.5]), [Some(15.0), Some(185.0)]);
    }

    #[test]
    fn a_moved_label_is_left_out_without_room_beside_the_next_one() {
        assert_eq!(places(&[150.0, 200.0]), [Some(150.0), Some(185.0)]);
        assert_eq!(places(&[151.0, 200.0]), [Some(151.0), None]);
        assert_eq!(places(&[0.0, 49.0]), [None, Some(49.0)]);
        // of two moved labels the first stays
        let two = [(0.0, 30.0), (40.0, 30.0)];
        assert_eq!(label_places(&two, (0.0, 40.0), 5.0), [Some(15.0), None]);
    }

    #[test]
    fn a_label_wider_than_the_room_is_left_out() {
        assert_eq!(label_places(&[(10.0, 30.0)], (0.0, 20.0), 5.0), [None]);
        assert_eq!(label_places(&[(10.0, 30.0)], (20.0, 0.0), 5.0), [None]);
    }

    #[test]
    fn axis_grouped_ms() {
        assert_eq!(fmt_ms_grouped(12_402_000), "12.402 000 ms");
        assert_eq!(fmt_ms_grouped(1), "0.000 001 ms");
        assert_eq!(fmt_ms_grouped(-2_500_000), "\u{2212}2.500 000 ms");
    }

    #[test]
    fn axis_of_a_huge_span_stays_bounded() {
        // a run ending at i64::MAX (a corrupt Lb): "Fit all" shows all of it
        for (v0, span) in [
            (0, i64::MAX),
            (i64::MIN, i64::MAX),
            (-(1 << 61), i64::MAX),
            (i64::MAX - 1_000, 1_000),
            (i64::MAX - 5, 3_000_000),
            (i64::MIN, 1_000),
        ] {
            for w in [W, 1e9, f32::MAX] {
                let ax = axis(v0, span, w);
                assert!(ax.step_ns > 0, "{v0} {span} {w}");
                assert!(ax.ticks.len() <= MAX_TICKS, "{v0} {span} {w}");
                assert!(ax.ticks.windows(2).all(|t| t[0].t_ns < t[1].t_ns));
            }
        }
        assert!(tick_step(i64::MAX, W) >= i64::MAX / 8);
        assert!(
            !axis(0, i64::MAX, W).ticks.is_empty(),
            "no ticks for the full i64 range"
        );
    }
}
