// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! One network that changes its way as a whole or in one VL, and single copies that stray beside
//! that: every copy keeps its own slot and its twin, and lateness counts from the references of its
//! own channel.

use std::collections::BTreeSet;

use super::super::super::work::Work;
use super::super::reference::{
    Sent, assert_own_slots, late, other_kinds, run_of, three_vls, whole,
};
use super::*;
use crate::test_util::Random;

/// Periods of the runs: a bit over 2 s.
const PERIODS: u32 = 16;

/// First frame of each VL of [`three_vls`] from 400 ms on; that of VL 17 comes first.
fn from_400_ms(vl: u16) -> usize {
    [100, 50, 25][usize::from(vl - 17)]
}

/// First frame of each VL of [`three_vls`] from 1.424 s on, 1.024 s after [`from_400_ms`].
fn from_1424_ms(vl: u16) -> usize {
    [356, 178, 89][usize::from(vl - 17)]
}

/// `t` on A and B, channel `c` as `fault` makes it, with the offsets of the port clocks when
/// `clocks`.
fn one_net(t: &Table, c: usize, clocks: bool, fault: impl Fn(Sent) -> Sent) -> [Sent; 2] {
    let mut out = [SRC_NET_A, SRC_NET_B].map(|src| whole(t, PERIODS, src).clock(clocks));
    out[c] = fault(out[c].clone());
    out
}

/// Runs `fault` on one network, each of them, with and without the offsets of the port clocks and
/// the number of periods: every frame keeps its slot and its twin, the frames `want` names are late
/// there and no others, and beside the warnings of `but` there are none.
fn assert_on_one_net(
    what: &str,
    fault: impl Fn(Sent) -> Sent,
    want: impl Fn(u16, usize) -> bool,
    but: &[&str],
) {
    let t = three_vls(0x03);
    for (c, clocks, periods) in [0, 1].into_iter().flat_map(|c| {
        [
            (c, true, None),
            (c, true, Some(PERIODS)),
            (c, false, None),
            (c, false, Some(PERIODS)),
        ]
    }) {
        let channels = one_net(&t, c, clocks, &fault);
        let run = run_of(&t, &channels, periods);
        let what = format!("{what}, channel {c}, clocks {clocks}, periods {periods:?}");
        assert_own_slots(&run, &channels, &what);
        let of = channels[c].of.iter().filter(|f| want(f.0, f.1));
        let want: BTreeSet<_> = of.map(|f| (c, f.0, f.1)).collect();
        assert_eq!(late(&run, &channels), want, "{what}");
        let but = [&["late", "copy_skew"], but].concat();
        assert_eq!(other_kinds(&run, &but), BTreeSet::new(), "{what}");
    }
}

#[test]
fn copy_skew_of_a_network_on_another_way_is_late_once() {
    for by in [400_000, 2_200_000, 50 * MS] {
        let for_good = |s: Sent| s.moved(by, |vl, nth| nth >= from_400_ms(vl));
        let first = |vl, nth| (vl, nth) == (17, 100);
        assert_on_one_net(&format!("{by} ns for good"), for_good, first, &[]);
    }
    for by in [400_000, 2_200_000] {
        // the way back is to an earlier time
        let moved = |vl, nth| (from_400_ms(vl)..from_1424_ms(vl)).contains(&nth);
        let a_second = |s: Sent| s.moved(by, moved);
        let first = |vl, nth| (vl, nth) == (17, 100);
        assert_on_one_net(&format!("{by} ns for a second"), a_second, first, &[]);
    }
}

#[test]
fn copy_skew_of_one_vl_on_another_way_is_late_in_every_frame() {
    for vl in [17, 18, 19] {
        for by in [400_000, 2_200_000] {
            let what = format!("VL {vl} {by} ns later");
            let off = |v, nth| v == vl && nth >= from_400_ms(v);
            assert_on_one_net(&what, |s| s.moved(by, off), off, &[]);
        }
    }
}

#[test]
fn copy_skew_of_one_vl_on_another_way_throughout_keeps_its_slots() {
    // also by more than half a BAG, as the copies on the other network tell the slots
    let t = three_vls(0x03);
    for (vl, c) in [17, 18, 19].into_iter().flat_map(|vl| [(vl, 0), (vl, 1)]) {
        for by in [400_000, 2_200_000, 3 * MS] {
            let channels = one_net(&t, c, true, |s| s.moved(by, |v, _| v == vl));
            let run = run_of(&t, &channels, None);
            let what = format!("VL {vl} of channel {c} {by} ns later");
            assert_own_slots(&run, &channels, &what);
            let of_vl = channels[c].of.iter().filter(|f| f.0 == vl);
            let want: BTreeSet<_> = of_vl.map(|f| (c, f.0, f.1)).collect();
            assert_eq!(late(&run, &channels), want, "{what}");
        }
    }
}

#[test]
fn copy_skew_stray_copy_on_a_network_that_moved() {
    // VL 18 frame 30 strays before the network moves, frame 70 after it
    for (nth, by) in [30, 70]
        .into_iter()
        .flat_map(|nth| [900_000, 2_200_000, 6_200_000].map(|by| (nth, by)))
    {
        for step in [400_000, 2_200_000] {
            let what = format!("VL 18 frame {nth} {by} ns late, {step} ns later from 400 ms on");
            let fault = |s: Sent| {
                let s = s.moved(step, |vl, nth| nth >= from_400_ms(vl));
                s.one(18, nth, by)
            };
            let late = |vl, n| [(17, 100), (18, nth)].contains(&(vl, n));
            assert_on_one_net(&what, fault, late, &[]);
        }
    }
}

/// [`three_vls`] on both networks with longer frames: an allowed jitter of 196 us.
fn longer() -> Table {
    let mut t = three_vls(0x03);
    for vl in &mut t.vls {
        vl.lmax = 630;
    }
    t
}

#[test]
fn copy_skew_stray_copy_beside_a_network_that_moved_costs_no_other_frame_its_slot() {
    // most frames come after the move, so its skew is the usual one, and the copies of the network
    // that moved are told by the later ones; the stray copy is on the other network
    let t = three_vls(0x03);
    for c in [0, 1] {
        for (vl, nth, by) in [
            (17, 6, 6_300_000),
            (17, 42, 6_300_000),
            (17, 42, 3 * MS),
            (18, 20, -900_000),
            // the last one before the move
            (18, 49, 900_000),
        ] {
            for step in [2_200_000, 6_200_000] {
                let mut channels =
                    one_net(&t, c, true, |s| s.moved(step, |v, n| n >= from_400_ms(v)));
                channels[1 - c] = channels[1 - c].clone().one(vl, nth, by);
                let run = run_of(&t, &channels, None);
                let what = format!("channel {c} {step} ns later, VL {vl} frame {nth} {by} ns");
                assert_own_slots(&run, &channels, &what);
                let mut want = BTreeSet::from([(c, 17, 100)]);
                want.extend((by > 0).then_some((1 - c, vl, nth)));
                assert_eq!(late(&run, &channels), want, "{what}");
            }
        }
    }
}

#[test]
fn copy_skew_stray_copies_are_found_among_frames_with_jitter() {
    // the runs of one seed, not every possible one. An early copy is off by more than half a BAG of
    // VL 17: alone its SN would not give it its slot
    let t = longer();
    let mut random = Random(0x5eed_0664);
    for n in 0..240 {
        let jitter = [50_000, 100_000, 150_000][n % 3];
        let mut channels = [SRC_NET_A, SRC_NET_B].map(|src| whole(&t, 8, src).clock(true));
        for k in 0..channels[0].raw.stamps.len() {
            // of the End System, the same on both networks, or of each network
            let late = [0, 1].map(|_| random.within(0, jitter + 1));
            channels[0].raw.stamps[k] += late[0];
            channels[1].raw.stamps[k] += late[n / 3 % 2];
        }
        let moved = n / 6 % 2 == 1;
        let pick = |random: &mut Random, of: &[i64]| of[random.within(0, 4) as usize];
        let net = |random: &mut Random| random.within(0, 2) as usize;
        let mut want = BTreeSet::new();
        // not by a whole BAG: its copies would fit the slots both ways
        let step = pick(&mut random, &[400_000, 1_500_000, 2_200_000, 6_200_000]);
        let (c, block) = (net(&mut random), random.within(5, 50) as usize);
        if moved {
            let from = |vl: u16| block * [4, 2, 1][usize::from(vl - 17)];
            channels[c] = channels[c].clone().moved(step, |vl, nth| nth >= from(vl));
            want.insert((c, 17, from(17)));
        }
        let early = if moved { -900_000 } else { -2_200_000 };
        let by = pick(&mut random, &[early, 900_000, 2_200_000, 6_300_000]);
        let vl = [17, 18, 19][random.within(0, 3) as usize];
        // not at the move itself
        let nth = random.within(0, 64 >> (vl - 17)) as usize + if block < 25 { 130 } else { 8 };
        let nth = nth >> (vl - 17);
        let s = net(&mut random);
        channels[s] = channels[s].clone().one(vl, nth, by);
        want.extend((by > 0).then_some((s, vl, nth)));

        let run = run_of(&t, &channels, None);
        let what = format!(
            "run {n}: jitter {jitter}, channel {c} moved {moved} by {step} at block {block}, \
             VL {vl} frame {nth} of channel {s} {by} ns"
        );
        assert_own_slots(&run, &channels, &what);
        assert_eq!(late(&run, &channels), want, "{what}");
    }
}

#[test]
fn the_line_of_some_frames_goes_through_all_of_them() {
    // the runs of one seed, not every possible one, with up to 150 us of jitter; only the last of 8
    // periods has every frame. A line through that one alone is off at the other end of the run by
    // the slope its jitter gives
    let t = longer();
    let mut random = Random(0x5eed_0664);
    for n in 0..20 {
        let mut raw = whole(&t, 8, SRC_NET_A).raw;
        for stamp in &mut raw.stamps {
            *stamp += random.within(0, 150_001);
        }
        let stamps = raw.stamps.clone();
        let work = Work::parse(raw, None, Some(100), Some(&t));
        let template = work.template(&Meta::default(), &t);
        let only: Vec<u32> = (0..idx32(stamps.len()))
            .filter(|&k| stamps[k as usize] >= 7 * PERIOD || k % 8 != 0)
            .collect();
        let line = work.line_of(&only, &template, 100);
        for at in [0, 8 * PERIOD] {
            // the table repeats every 16 ms: which of its places that is, is left open
            let x = line.x_of(crate::fit::f(at + 75_000 - work.y_ref));
            let off = x - (x / 16e6).round() * 16e6;
            assert!(off.abs() < 30_000.0, "run {n}, at {at} ns: {off} ns off");
        }
    }
}
