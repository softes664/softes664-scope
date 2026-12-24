// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! Copies off their usual skew on channels whose board left out slots.

use super::*;

/// [`one_vl`] on both networks, B [`DELAY`] after A, without frames for the slots `left_out` of the
/// run: the SN does not count them.
fn with_left_out(left_out: &[usize]) -> Vec<RawChannel> {
    [(SRC_NET_A, 0), (SRC_NET_B, DELAY)]
        .map(|(src, t0)| {
            let mut raw = RawChannel::new("eth", None);
            let sent = (0..512i64).zip(0usize..);
            let sent = sent.filter(|(_, k)| !left_out.contains(k));
            for (n, (ms, _)) in sent.enumerate() {
                let sn = u8::try_from(n % 255 + 1).unwrap();
                raw.push(t0 + ms * MS, &frame(0x10, src, sn));
            }
            raw.clock = Some(clock(0));
            raw
        })
        .into()
}

#[test]
fn copy_skew_of_a_network_off_at_an_end_is_told_where_the_board_left_out_slots() {
    // slots left out inside the stretch that is off, which reaches an end of the capture: the SNs
    // do not count them
    let t = one_vl();
    let raw = with_left_out(&[50, 51, 400, 401]);
    let good = build_run(&t, raw.clone(), None);
    let n = raw[0].stamps.len();
    for c in [0, 1] {
        for off in [0..150, 350..n] {
            for by in [-2 * MS, -900_000, 900_000, 2 * MS] {
                let what = format!("frames {off:?} of channel {c} off by {by} ns");
                let mut raw = raw.clone();
                for s in &mut raw[c].stamps[off.clone()] {
                    *s += by;
                }
                let run = build_run(&t, raw, None);
                assert_untouched(&run, &good, 1 - c, &what);
                let slots = |run: &Run| placed(run, c).into_iter().map(|p| (p.0, p.1));
                assert!(slots(&run).eq(slots(&good)), "{what}");
            }
        }
    }
}

#[test]
fn copy_skew_stray_copy_is_told_where_the_board_left_out_slots() {
    let t = one_vl();
    let raw = with_left_out(&[50, 120]);
    let good = build_run(&t, raw.clone(), None);
    assert_eq!(good.count(WarningKind::Missing), 4);
    assert_eq!(good.warnings.len(), 4);
    for c in [0, 1] {
        for k in [3, 52, 119, 300] {
            let mut raw = raw.clone();
            raw[c].stamps[k] += 800_000;
            let run = build_run(&t, raw, None);
            let what = format!("frame {k} of channel {c}");
            assert_untouched(&run, &good, 1 - c, &what);
            assert_eq!(run.count(WarningKind::Late), 1, "{what}");
            assert_eq!(run.count(WarningKind::CopySkew), 1, "{what}");
            assert_eq!(run.warnings.len(), good.warnings.len() + 2, "{what}");
        }
    }
}
