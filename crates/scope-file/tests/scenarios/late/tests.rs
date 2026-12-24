// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
use super::*;
use negatives::{forged, frame_at};
use scope_core::{jitter, table};

const MS: i64 = 1_000_000;

/// The table of scenario `e`.
fn table_of(e: &Entry) -> Table {
    table::parse(&e.scenario.frames().unwrap().table).unwrap()
}

/// The limits scope computes from `t`.
fn of_scope(t: &Table) -> Limits {
    [Net::A, Net::B].map(|net| {
        jitter::allowed_jitter_ns(t, net).map(|ns| u64::try_from(ns).expect("a limit above 0"))
    })
}

#[test]
fn scope_allows_what_every_scenario_s_table_does() {
    for e in catalogue() {
        let t = table_of(&e);
        assert_eq!(of_scope(&t), limits(&t), "{}", e.id);
        // no scenario's table reaches the 500 us, needs rounding, lacks a speed or receives
        for speed_mbps in [10, 97, 1000, 0] {
            let t = Table {
                speed_mbps,
                ..t.clone()
            };
            assert_eq!(of_scope(&t), limits(&t), "{} at {speed_mbps} Mb/s", e.id);
        }
        let mut receives = t;
        receives.vls[0].dir = 2;
        let [all, one_less] = [table_of(&e), receives].map(|t| (of_scope(&t), limits(&t)));
        assert_eq!(one_less.0, one_less.1, "{} with a receive VL", e.id);
        assert_ne!(all.1, one_less.1, "{}", e.id);
    }
}

#[test]
fn the_limits_of_known_tables() {
    // VLs of Lmax 128, 256 and 1518 at 100 Mb/s; FS-35 sends VL 17 (Lmax 128) on A only
    let t = table_of(&by_id("FS-01"));
    assert_eq!(limits(&t), [Some(196_960); 2]);
    let one = limits(&table_of(&by_id("FS-35")));
    assert_eq!(one, [Some(196_960), Some(196_960 - 148 * 80)]);
    let at = |speed_mbps| {
        limits(&Table {
            speed_mbps,
            ..t.clone()
        })
    };
    assert_eq!(at(10), [Some(500_000); 2]);
    // 15,696,000 / 97 = 161,814.4
    assert_eq!(at(97), [Some(201_814); 2]);
    assert_eq!(at(0), [None; 2]);
}

#[test]
fn a_frame_just_inside_the_limit_is_on_time_and_one_just_over_it_late() {
    // FS-09's frame moved less far; the limit is 196,960 ns. Scope fits its line to the frames on
    // time, so a frame just inside the limit tilts it by a few us at the ends of so short a
    // capture: only the warnings are compared then, not the values
    for (ns, warned) in [(193_000, false), (196_900, false), (197_000, true)] {
        let (net, vl, nth) = (Nets::A, 17, 20);
        let e = with_faults("FS-09", vec![Fault::Shift { net, vl, nth, ns }]);
        let f = e.scenario.frames().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let o = trace::trace(&open_capture(dir.path(), &e, &f), &f, &f.touched);
        let late = warned.then(|| ("late".to_owned(), 1));
        assert_eq!(o.counts, late.into_iter().collect(), "{ns} ns");
        let values = o.lines.iter().filter(|l| l.starts_with("late_ns "));
        let values = values.count();
        assert_eq!(o.stray, values, "{ns} ns: {:?}", o.lines);
        assert!(!warned || values == 0, "{ns} ns: {:?}", o.lines);
    }
}

#[test]
fn a_late_frame_without_its_warning_fails() {
    for (id, n) in [("FS-09", 1), ("FS-34", 2)] {
        let o = forged(id, |run, _| {
            assert_eq!(run.warnings.len(), n, "{id}");
            run.warnings.clear();
        });
        assert_eq!(o.stray, n, "{id}: {:?}", o.lines);
        for line in &o.lines {
            assert!(line.starts_with("late net "), "{line}");
            assert!(line.ends_with("<- missing"), "{line}");
        }
    }
}

#[test]
fn a_late_warning_on_a_frame_on_time_fails() {
    // frame 20 of VL 17 on A, touched by FS-13's fault but sent at its time
    let o = forged("FS-13", |run, planned| {
        let (c, i) = frame_at(planned, Net::A, 17, 20);
        let t_ns = run.channels[c].frames[i as usize].t_ns;
        let late = Warning::at(WarningKind::Late, Net::A, c, t_ns, Some(i));
        run.warnings.push(late);
    });
    assert_eq!(o.stray, 1, "{:?}", o.lines);
    let line = o.lines.iter().find(|l| l.starts_with("late net A"));
    assert!(line.is_some_and(|l| l.ends_with("<- not explained")));
}

#[test]
fn lateness_counted_from_a_wrong_zero_fails_with_its_warnings() {
    // every frame 1 us later, so a fault touched each; scope then reads them all 400 us late
    let all_moved = [17, 18, 19].map(|vl| Fault::ShiftFrom {
        net: Nets::Both,
        vl,
        nth: 0,
        ns: 1_000,
    });
    let e = with_faults("FS-01", all_moved.into());
    let mut n = 0;
    let o = negatives::forged_entry(&e, |run, planned| {
        for (c, list) in planned.iter().enumerate() {
            for (p, i) in list.iter().zip(0u32..) {
                let f = &mut run.channels[c].frames[i as usize];
                *f.late_ns.as_mut().expect("a slot") += 400_000;
                let late = Warning::at(WarningKind::Late, p.net, c, f.t_ns, Some(i));
                run.warnings.push(late);
                n += 1;
            }
        }
    });
    assert_eq!(n, 2 * 224);
    // the warnings and the values
    assert_eq!(o.stray, 2 * n, "{:?}", o.lines.first());
}

#[test]
fn a_lateness_off_by_more_than_a_us_fails_without_a_warning() {
    for (by, stray) in [
        (900, 0),
        (-900, 0),
        (1_100, 1),
        (-1_100, 1),
        (-4_000_000, 1),
    ] {
        let o = forged("FS-13", |run, planned| {
            let (c, i) = frame_at(planned, Net::A, 17, 21);
            let late = &mut run.channels[c].frames[i as usize].late_ns;
            *late.as_mut().expect("a slot") += by;
        });
        assert_eq!(o.stray, stray, "{by} ns: {:?}", o.lines);
        let values = o
            .lines
            .iter()
            .filter(|l| l.starts_with("late_ns net A VL 17"));
        assert_eq!(values.count(), stray, "{by} ns: {:?}", o.lines);
    }
}

/// An allowed jitter of 197 us.
const J: i64 = 197_000;

/// The lateness, ns, of frames that arrive at `at_us`, each given with its VL and due time.
fn lateness_at(frames: &[(u16, i64, i64)]) -> Vec<i64> {
    let mut seen: Vec<Seen> = frames
        .iter()
        .map(|&(vl, due_us, at_us)| Seen {
            vl,
            due_ns: due_us * 1_000,
            t_ns: at_us * 1_000,
        })
        .collect();
    seen.sort_by_key(|f| f.due_ns);
    lateness(&seen, J)
}

/// The times, ms, at which the late ones of `frames` arrive: VL, due and arrival, ms.
fn late_at_ms(frames: &[(u16, i64, i64)]) -> Vec<(u16, i64)> {
    let us: Vec<_> = frames
        .iter()
        .map(|&(vl, due, at)| (vl, due * 1_000, at * 1_000))
        .collect();
    let mut by_due = frames.to_vec();
    by_due.sort_by_key(|f| f.1);
    let late = by_due.iter().zip(lateness_at(&us));
    late.filter(|&(_, ns)| ns > J)
        .map(|(&(vl, _, at), _)| (vl, at))
        .collect()
}

/// The frames of VL `vl`, due every 4 ms from `first` on, that arrive at `at`, ms.
fn every_4_ms(vl: u16, first: i64, at: [i64; 5]) -> Vec<(u16, i64, i64)> {
    (0..)
        .zip(at)
        .map(|(k, at)| (vl, first + 4 * k, at))
        .collect()
}

#[test]
fn one_vl_held_up_once_moved_and_with_a_frame_lost() {
    let late = |at| late_at_ms(&every_4_ms(17, 1, at));
    assert_eq!(late([1, 5, 11, 13, 17]), [(17, 11)]);
    assert_eq!(late([1, 5, 11, 15, 19]), [(17, 11)]);
    assert_eq!(
        late_at_ms(&[(17, 1, 1), (17, 5, 5), (17, 13, 13), (17, 17, 17)]),
        []
    );
}

#[test]
fn a_channel_that_moved_is_late_once_and_a_vl_that_moved_alone_in_every_frame() {
    let both = |at17, at18| {
        let mut all = every_4_ms(17, 1, at17);
        all.extend(every_4_ms(18, 2, at18));
        late_at_ms(&all)
    };
    let channel = both([1, 5, 11, 15, 19], [2, 6, 12, 16, 20]);
    assert_eq!(channel, [(17, 11)]);
    let alone = both([1, 5, 9, 13, 17], [2, 6, 12, 16, 20]);
    assert_eq!(alone, [(18, 12), (18, 16), (18, 20)]);
}

#[test]
fn a_frame_is_late_past_the_allowed_jitter_and_not_at_it() {
    // VL 17 every 4 ms, its third frame later
    let ns = |by: i64| {
        let seen = [0, 0, by, 0, 0]
            .into_iter()
            .zip(0i64..)
            .map(|(by, k)| Seen {
                vl: 17,
                due_ns: k * 4 * MS,
                t_ns: k * 4 * MS + by,
            });
        lateness(&seen.collect::<Vec<_>>(), J)
    };
    assert_eq!(ns(J), [0, 0, J, 0, 0]);
    assert_eq!(ns(J + 1), [0, 0, J + 1, 0, 0]);
}

#[test]
fn a_first_frame_held_up_does_not_begin_the_reference() {
    let first = [(17, 1, 3), (18, 2, 2), (17, 5, 5), (18, 6, 6), (17, 9, 9)];
    assert_eq!(late_at_ms(&first), [(17, 3)]);
}

/// How late the frames of one VL are, us, that is off its slots by `off_us` one after the other.
fn one_vl_off(off_us: &[i64]) -> Vec<i64> {
    let frames = (0..).zip(off_us);
    let frames: Vec<_> = frames
        .map(|(k, off)| (17, 4_000 * k, 4_000 * k + off))
        .collect();
    let late = lateness_at(&frames);
    late.into_iter().map(|ns| ns / 1_000).collect()
}

#[test]
fn an_early_first_frame_makes_no_other_late() {
    // VLs of 4, 8 and 16 ms, up to 60 us late; with the first frame 160 us early they span 220 us
    let mut frames = Vec::new();
    for (vl, bag, first) in [(19, 4_000, 0), (17, 8_000, 2_000), (18, 16_000, 3_000)] {
        let due = (0i64..).map(|k| first + k * bag);
        let due = due.take_while(|&due| due < 128_000);
        frames.extend(
            due.zip([0, 20, 60, 40].into_iter().cycle())
                .map(|(due, by)| (vl, due, due + by)),
        );
    }
    frames[0].2 -= 160;
    let late = lateness_at(&frames);
    assert_eq!(late[0], -160_000);
    assert!(
        late[1..].iter().all(|ns| (0..=60_000).contains(ns)),
        "{late:?}"
    );
}

#[test]
fn two_vls_that_moved_do_not_take_the_reference_from_the_one_that_keeps_it() {
    // VLs 18 and 19 move soon after the start: nearly all their frames are at the new place, and
    // theirs are the last ones
    let mut frames = Vec::new();
    for (vl, by) in [(17, 0), (18, 2_200), (19, 2_200)] {
        frames.extend((0..40).map(|k| {
            let due = 4_000 * k + i64::from(vl - 17) * 1_000;
            (vl, due, due + if k < 2 { 0 } else { by })
        }));
    }
    frames.sort_by_key(|f| f.1);
    for ((vl, due, at), late) in frames.iter().zip(lateness_at(&frames)) {
        assert_eq!(late, (at - due) * 1_000, "VL {vl} due at {due} us");
    }
}

/// Frames of VLs 19, 17 and 18 (4, 8 and 16 ms) for 128 ms, in the order of the table, each `by`
/// of its VL and due time (us) off its slot.
fn three_vls(by: impl Fn(u16, i64) -> i64) -> Vec<(u16, i64, i64)> {
    let mut frames = Vec::new();
    for (vl, bag, first) in [(19, 4_000, 0), (17, 8_000, 2_000), (18, 16_000, 3_000)] {
        let due = (0..128_000 / bag).map(|k| first + k * bag);
        frames.extend(due.map(|due| (vl, due, due + by(vl, due))));
    }
    frames.sort_by_key(|f| f.1);
    frames
}

/// VL and due time, us, of the late ones of `frames`.
fn late_of(frames: &[(u16, i64, i64)]) -> Vec<(u16, i64)> {
    let late = frames.iter().zip(lateness_at(frames));
    late.filter(|&(_, ns)| ns > J)
        .map(|(f, _)| (f.0, f.1))
        .collect()
}

#[test]
fn a_channel_moves_while_one_vl_is_always_later() {
    // a frame of VL 17 is the first at the new place
    let moved = |due| if due >= 58_000 { 2_000 } else { 0 };
    let frames = three_vls(|vl, due| moved(due) + if vl == 19 { 300 } else { 0 });
    let due = frames.iter().map(|f| (f.0, f.1));
    let want = due.filter(|&f| f.0 == 19 || f == (17, 58_000));
    assert_eq!(late_of(&frames), want.collect::<Vec<_>>());
}

#[test]
fn a_channel_moves_while_the_vl_always_later_is_the_first_at_the_new_place() {
    // VL 19 is due at 60 ms, the others after it; its frame before is out of time too, but far away
    let moved = |due| if due >= 59_000 { 2_000 } else { 0 };
    let frames = three_vls(|vl, due| moved(due) + if vl == 19 { 300 } else { 0 });
    let due = frames.iter().map(|f| (f.0, f.1));
    let want = due.filter(|&f| f.0 == 19);
    assert_eq!(late_of(&frames), want.collect::<Vec<_>>());
}

#[test]
fn a_vl_whose_last_frame_still_comes_at_the_old_place_holds_the_reference() {
    // the others move; its last frame comes after the first one of each other VL at the new place
    for stays in [17, 18, 19] {
        let moved = |vl, due| vl != stays && due >= 58_000;
        let mut frames = three_vls(|vl, due| if moved(vl, due) { 2_000 } else { 0 });
        let first_of = |vl| frames.iter().find(|f| f.0 == vl && moved(vl, f.1));
        let others = [17, 18, 19].into_iter().filter(|&vl| vl != stays);
        let first = others.filter_map(first_of).map(|f| f.1).max().unwrap();
        let last = frames
            .iter()
            .find(|f| f.0 == stays && f.1 > first)
            .unwrap()
            .1;
        frames.retain(|f| f.0 != stays || f.1 <= last);
        let due = frames.iter().map(|f| (f.0, f.1));
        let want = due.filter(|&(vl, due)| moved(vl, due));
        assert_eq!(late_of(&frames), want.collect::<Vec<_>>(), "VL {stays}");
    }
}

#[test]
fn vls_that_moved_alone_stay_late_when_the_one_at_the_old_place_stops() {
    let moved = |vl, due| vl != 18 && due >= 30_000;
    let mut frames = three_vls(|vl, due| if moved(vl, due) { 2_200 } else { 0 });
    frames.retain(|f| f.0 != 18 || f.1 < 64_000);
    let due = frames.iter().map(|f| (f.0, f.1));
    let want = due.filter(|&(vl, due)| moved(vl, due));
    assert_eq!(late_of(&frames), want.collect::<Vec<_>>());
}

#[test]
fn the_first_frame_of_a_vl_does_not_move_the_reference() {
    // the channel moves, then VL 18 sends its first frame, then VL 19 its first at the new place
    let mut frames = three_vls(|_, due| if due >= 17_000 { 2_000 } else { 0 });
    frames.retain(|f| f.0 == 19 || f.0 == 18 && f.1 > 3_000);
    assert_eq!(late_of(&frames), [(18, 19_000), (19, 20_000)]);
}

#[test]
fn each_vl_has_one_vote_for_the_zero() {
    // VL 17 has four frames for each one of VL 18, half of them 250 us late; counted by frames
    // they would put the zero 100 us after VL 18
    let mut frames = Vec::new();
    for k in 0..41 {
        let due = 4_000 * k;
        frames.push((17, due, due + if k % 2 == 0 { 100 } else { 250 }));
        if k % 4 == 0 {
            frames.push((18, due + 1_000, due + 1_000));
        }
    }
    for ((vl, due, at), late) in frames.iter().zip(lateness_at(&frames)) {
        assert_eq!(late, (at - due) * 1_000, "VL {vl} due at {due} us");
    }
}

#[test]
fn the_frame_that_moves_the_reference_has_no_vote_for_the_one_it_leaves() {
    // with the fourth frame's vote the zero would be 100 us, and neither it nor the first late
    let late = one_vl_off(&[210, 0, 100, 290, 290, 290]);
    assert_eq!(late, [210, 0, 100, 290, 0, 0]);
}

#[test]
fn a_channel_that_drifts_away_in_small_steps_is_late_once() {
    let late = one_vl_off(&[0, 50, 100, 150, 200, 250, 300, 350, 400, 450]);
    assert_eq!(late, [0, 50, 100, 150, 200, 0, 50, 100, 150, 0]);
}

/// FS-01 with `faults`: the frames sent on each network and how late each of them is.
fn judged(faults: Vec<Fault>) -> [Vec<(Planned, Option<i64>)>; 2] {
    let f = with_faults("FS-01", faults).scenario.frames().unwrap();
    let allowed = limits(&table::parse(&f.table).unwrap());
    [Net::A, Net::B].map(|net| {
        let sent = trace::sent_on(&f.planned, net);
        let late = Judged::new(std::slice::from_ref(&sent), &allowed)
            .late_ns
            .remove(0);
        sent.into_iter().cloned().zip(late).collect()
    })
}

/// VL, place in the base schedule and lateness, ns, of the frames of `net` more than `J` late.
fn late_ones(net: &[(Planned, Option<i64>)]) -> Vec<(u16, Option<u32>, i64)> {
    let late = net.iter().filter_map(|(p, ns)| Some((p.vl, p.nth, (*ns)?)));
    late.filter(|&(_, _, ns)| ns > J).collect()
}

fn shift(net: Nets, vl: u16, nth: u32, ns: i64) -> Fault {
    Fault::Shift { net, vl, nth, ns }
}

#[test]
fn two_frames_held_up_one_after_the_other_are_late_while_the_other_vls_keep_the_reference() {
    let both = [41, 42].map(|nth| shift(Nets::A, 19, nth, 2_200_000));
    let [a, b] = judged(both.into());
    let want = [41, 42].map(|nth| (19, Some(nth), 2_200_000));
    assert_eq!(late_ones(&a), want);
    assert_eq!(late_ones(&b), []);
    // and nothing else moves
    assert_eq!(a.iter().filter(|(_, ns)| *ns != Some(0)).count(), 2);
}

#[test]
fn an_early_frame_makes_no_other_late() {
    // 0.1 ms early it keeps the reference and is its zero; 0.4 ms early it does not
    for (ns, early, others) in [(-100_000, 0, 100_000), (-400_000, -400_000, 0)] {
        let [a, b] = judged(vec![shift(Nets::B, 18, 10, ns)]);
        assert!(a.iter().all(|(_, late)| *late == Some(0)));
        for (p, late) in &b {
            let own = (p.vl, p.nth) == (18, Some(10));
            assert_eq!(
                *late,
                Some(if own { early } else { others }),
                "{ns}: VL {} {:?}",
                p.vl,
                p.nth
            );
        }
    }
}

#[test]
fn a_restart_begins_a_reference_of_its_own() {
    // all 1.5 ms earlier from the second period on: the first frame after the restart, on time
    // again, would be late by the reference before it
    let early = [(17, 16), (18, 8), (19, 32)].map(|(vl, nth)| Fault::ShiftFrom {
        net: Nets::Both,
        vl,
        nth,
        ns: -1_500_000,
    });
    let restart = Fault::Restart {
        at_ns: 254 * MS,
        gap_ns: 107 * MS,
    };
    let faults = early.into_iter().chain([restart]).collect();
    for net in judged(faults) {
        assert_eq!(late_ones(&net), []);
        assert!(net.iter().any(|(p, _)| p.run == 1));
    }
}

#[test]
fn a_frame_that_is_never_due_or_names_another_vl_is_not_judged() {
    let (net, vl) = (Nets::A, 17);
    let extra = Fault::Extra {
        net,
        vl,
        after_nth: 20,
        ns: 500_000,
    };
    let other_vl = Fault::DstVl {
        net,
        vl,
        nth: 30,
        to: 99,
    };
    let [a, _] = judged(vec![extra, other_vl]);
    let none = a.iter().filter(|(_, ns)| ns.is_none());
    let none: Vec<_> = none.map(|(p, _)| p.nth).collect();
    assert_eq!(none, [None, Some(30)]);
}

#[test]
fn the_start_of_a_run_whose_first_frames_were_lost_is_where_its_table_begins() {
    // FS-45 with the first frames after its restart lost on both networks, as a bench capture may
    let e = by_id("FS-45");
    let f = e.scenario.frames().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let run = open_capture(dir.path(), &e, &f);
    let planned = trace::line_up(&run, &f.planned).planned;
    let whole = Starts::new(&planned, run.table.as_ref());
    let of_run_1 = planned.iter().flatten().filter(|p| p.run == 1);
    let mut after: Vec<i64> = of_run_1.filter_map(|p| p.due_ns).collect();
    after.sort_unstable();
    after.dedup();
    for (lost, &from) in after.iter().enumerate().take(4).skip(1) {
        let kept = |p: &&&Planned| p.run != 1 || p.due_ns.is_some_and(|t| t >= from);
        let part: Vec<Vec<&Planned>> = planned
            .iter()
            .map(|ch| ch.iter().filter(kept).copied().collect())
            .collect();
        let starts = Starts::new(&part, run.table.as_ref());
        for (c, ch) in run.channels.iter().enumerate() {
            for (row, vl) in (0u16..).zip(&ch.vls) {
                for k in 0..u32::try_from(vl.slots.len()).unwrap() {
                    let [got, want] = [&starts, &whole].map(|s| s.slot_ns(&run, c, (row, k)));
                    assert_eq!(
                        got, want,
                        "{lost} lost: channel {c}, VL {}, slot {k}",
                        vl.vl_id
                    );
                }
            }
        }
    }
}
