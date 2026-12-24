// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! Forged negatives: a warning traced to the wrong fault, or changed after scope made it, must
//! fail the check.

use super::*;
use catalogue::{check, check_with};
use trace::{Outcome, line_up, trace};

#[test]
fn a_warning_on_an_untouched_frame_fails_attribution() {
    // FS-02's drop on B gives the capture; the frames touched are recorded for the same drop on A
    let e = by_id("FS-02");
    let mut on_a = e.clone();
    on_a.scenario.faults = vec![Fault::Drop {
        net: Nets::A,
        vl: 17,
        nth: 20,
        count: 1,
    }];
    assert!(check(&e).is_ok());
    let err = check_with(&e, &on_a).unwrap_err();
    assert!(err.contains("not explained by the fault: 1"), "{err}");
    assert!(err.contains("copy_missing net B"), "{err}");
}

#[test]
fn a_frame_warning_needs_its_own_network_vl_and_frame() {
    // FS-09's capture (VL 17's frame 20 late on A) against the same shift elsewhere
    let e = by_id("FS-09");
    let shift = |net, vl, nth| Fault::Shift {
        net,
        vl,
        nth,
        ns: 220_000,
    };
    for (net, vl, nth) in [(Nets::B, 17, 20), (Nets::A, 17, 21), (Nets::A, 18, 10)] {
        let other = with_faults("FS-09", vec![shift(net, vl, nth)]);
        let err = check_with(&e, &other).unwrap_err();
        assert!(err.contains("not explained by the fault: 1"), "{err}");
        assert!(err.contains("late net A"), "{err}");
    }
}

#[test]
fn a_renumbered_frame_explains_no_warning() {
    // FS-10's added frame renumbers VL 17's later frames; one of them made late is not its doing
    let e = by_id("FS-10");
    let mut more = e.clone();
    more.scenario.faults.push(Fault::Shift {
        net: Nets::A,
        vl: 17,
        nth: 30,
        ns: 220_000,
    });
    let err = check_with(&more, &e).unwrap_err();
    assert!(err.contains("not explained by the fault: 1"), "{err}");
    assert!(err.contains("late net A"), "{err}");
}

/// FS-10 with its extra frame on A only: A's added frame and later VL 17 frames carry the
/// numbers of B's next frame, so each pairs with it, a BAG later (`copy_skew` on B, 43). Scope
/// matches them at their twins' times: the added frame fills frame 21's slot and so on, and A's
/// last frame (63) is left without one (`unmatched`).
fn extra_on_a() -> Entry {
    let mut e = with_faults(
        "FS-10",
        vec![Fault::Extra {
            net: Nets::A,
            vl: 17,
            after_nth: 20,
            ns: 500_000,
        }],
    );
    e.scope = Some(BTreeMap::from([
        ("copy_skew".to_owned(), 43),
        ("unmatched".to_owned(), 1),
    ]));
    e
}

#[test]
fn an_extra_frame_on_one_network_traces_to_its_renumbered_frames() {
    check(&extra_on_a()).unwrap();
}

#[test]
fn a_copy_skew_needs_one_of_its_copies_touched() {
    // FS-06's skew (VL 18's frame 10 moved on B) against frames of VL 18 renumbered and added
    // on A from frame 11 on, and against the same shift of frame 11
    let e = by_id("FS-06");
    let others = [
        Fault::Extra {
            net: Nets::A,
            vl: 18,
            after_nth: 10,
            ns: 500_000,
        },
        Fault::Shift {
            net: Nets::B,
            vl: 18,
            nth: 11,
            ns: -600_000,
        },
    ];
    for f in others {
        let other = with_faults("FS-06", vec![f]);
        let err = check_with(&e, &other).unwrap_err();
        assert!(err.contains("not explained by the fault: 1"), "{err}");
        assert!(err.contains("copy_skew net A"), "{err}");
    }
}

/// Scenario `id`'s capture traced to its own faults after `edit` changed what scope made of it
/// (`edit` gets the run and each channel's planned frames); the capture as read is checked to pass
/// first.
pub(super) fn forged(id: &str, edit: impl FnOnce(&mut Run, &[Vec<&Planned>])) -> Outcome {
    forged_entry(&by_id(id), edit)
}

/// [`forged`] on scenario `e`.
pub(super) fn forged_entry(e: &Entry, edit: impl FnOnce(&mut Run, &[Vec<&Planned>])) -> Outcome {
    let f = e.scenario.frames().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let mut run = open_capture(dir.path(), e, &f);
    assert_eq!(trace(&run, &f, &f.touched).stray, 0, "{}", e.id);
    let planned = line_up(&run, &f.planned).planned;
    edit(&mut run, &planned);
    trace(&run, &f, &f.touched)
}

/// `(channel, frame)` of the frame `nth` of VL `vl` on network `net`.
pub(super) fn frame_at(planned: &[Vec<&Planned>], net: Net, vl: u16, nth: u32) -> (usize, u32) {
    for (c, list) in planned.iter().enumerate() {
        let at = list
            .iter()
            .position(|p| (p.net, p.vl, p.nth) == (net, vl, Some(nth)));
        if let Some(i) = at {
            return (c, u32::try_from(i).unwrap());
        }
    }
    panic!("no frame {nth} of VL {vl} on {net:?}");
}

#[test]
fn only_an_incomplete_message_is_traced_to_another_fragment() {
    // FS-34's late last fragment (frame 41 of VL 19) named on the message's first one instead
    let o = forged("FS-34", |run, planned| {
        for w in &mut run.warnings {
            let net = w.net.unwrap();
            let (c, i) = frame_at(planned, net, 19, 40);
            let (_, last) = frame_at(planned, net, 19, 41);
            assert_eq!((w.kind, w.frame), (WarningKind::Late, Some(last)));
            w.frame = Some(i);
            w.t_ns = run.channels[c].frames[i as usize].t_ns;
        }
    });
    // and the two the last fragments lack now
    assert_eq!(o.stray, 4, "{:?}", o.lines);
    let marks = |end: &str| o.lines.iter().filter(|l| l.ends_with(end)).count();
    assert_eq!((marks("<- not explained"), marks("<- missing")), (2, 2));
}

#[test]
fn a_warning_names_the_network_and_time_of_its_slot_or_frame() {
    // FS-02's copy_missing (a slot on B) said on A, or a BAG later; FS-09's late frame a BAG later
    const BAG_NS: i64 = 8_000_000;
    type Forge = fn(&mut Warning);
    let edits: [(&str, Forge); 3] = [
        ("FS-02", |w| w.net = Some(Net::A)),
        ("FS-02", |w| w.t_ns += BAG_NS),
        ("FS-09", |w| w.t_ns += BAG_NS),
    ];
    for (id, edit) in edits {
        let o = forged(id, |run, _| edit(&mut run.warnings[0]));
        assert_eq!(o.stray, 1, "{id}: {:?}", o.lines);
    }
}

#[test]
fn a_renumbered_frame_left_without_a_slot_needs_a_stray_copy() {
    // the copies of the renumbered frames still pair at their own times on both networks, so
    // scope has no stray copy to match away: a later frame it left unmatched is not explained
    for (id, vl, nth) in [("FS-10", 17, 30), ("FS-37", 19, 50), ("FS-38", 17, 30)] {
        let o = forged(id, |run, planned| {
            let (c, i) = frame_at(planned, Net::A, vl, nth);
            let frame = &mut run.channels[c].frames[i as usize];
            frame.slot = None;
            run.warnings.push(Warning {
                kind: WarningKind::Unmatched,
                net: Some(Net::A),
                channel: Some(c),
                t_ns: frame.t_ns,
                frame: Some(i),
                slot: None,
                other: None,
            });
        });
        // and the frame is not in its own slot
        assert_eq!(o.stray, 2, "{id}: {:?}", o.lines);
        let unexplained = |l: &&String| l.ends_with("<- not explained");
        assert_eq!(o.lines.iter().filter(unexplained).count(), 1, "{id}");
    }
}

#[test]
fn a_copy_skew_names_the_pair_scope_made_and_sits_on_the_later_copy() {
    // FS-06: B's frame 10 of VL 18 moved earlier, the skew on A's copy, B's named as the other
    type Forge = fn(&mut Run, &[Vec<&Planned>]);
    let edits: [Forge; 2] = [
        // on an untouched frame of A, B's touched copy kept as the other
        |run, planned| {
            let (c, i) = frame_at(planned, Net::A, 17, 20);
            let w = &mut run.warnings[0];
            w.frame = Some(i);
            w.t_ns = run.channels[c].frames[i as usize].t_ns;
        },
        // on B's copy, the earlier one, with A's as the other
        |run, _| {
            let w = &mut run.warnings[0];
            let (c, i) = (w.channel.unwrap(), w.frame.unwrap());
            let (oc, oi) = w.other.unwrap();
            w.net = Some(Net::B);
            w.channel = Some(oc);
            w.frame = Some(oi);
            w.t_ns = run.channels[oc].frames[oi as usize].t_ns;
            w.other = Some((c, i));
        },
    ];
    for edit in edits {
        let o = forged("FS-06", |run, planned| {
            assert_eq!(run.warnings.len(), 1);
            assert_eq!(run.warnings[0].kind, WarningKind::CopySkew);
            edit(run, planned);
        });
        assert_eq!(o.stray, 1, "{:?}", o.lines);
    }
}

#[test]
fn two_warnings_of_a_kind_on_one_frame_fail() {
    // FS-34's late last fragment on A said twice, B's left out: the counts still match
    let o = forged("FS-34", |run, _| {
        let a = run.warnings.iter().position(|w| w.net == Some(Net::A));
        let b = run.warnings.iter().position(|w| w.net == Some(Net::B));
        let (a, b) = (a.unwrap(), b.unwrap());
        run.warnings[b] = run.warnings[a];
    });
    // the second one, and the one B's frame lacks
    assert_eq!(o.stray, 2, "{:?}", o.lines);
    let second = |l: &&String| l.ends_with("<- a second one on its frame or slot");
    assert_eq!(o.lines.iter().filter(second).count(), 1, "{:?}", o.lines);
}

#[test]
fn a_frame_or_slot_warning_without_its_frame_or_slot_fails() {
    // FS-09's late frame and FS-02's copy_missing slot each left out of its warning
    type Forge = fn(&mut Warning);
    // (FS-09's frame then lacks its warning too)
    let edits: [(&str, usize, Forge); 2] = [
        ("FS-09", 2, |w| w.frame = None),
        ("FS-02", 1, |w| w.slot = None),
    ];
    for (id, n, edit) in edits {
        let o = forged(id, |run, _| edit(&mut run.warnings[0]));
        assert_eq!(o.stray, n, "{id}: {:?}", o.lines);
    }
}

#[test]
fn a_copy_missing_names_the_copy_in_its_slot_s_place() {
    // FS-02's empty slot on B (VL 17, frame 20) with a copy out of the run, or A's next frame
    type Forge = fn(&mut Warning, &[Vec<&Planned>]);
    let edits: [Forge; 2] = [
        |w, _| w.other = Some((usize::MAX, u32::MAX)),
        |w, planned| w.other = Some(frame_at(planned, Net::A, 17, 21)),
    ];
    for edit in edits {
        let o = forged("FS-02", |run, planned| {
            assert_eq!(run.warnings[0].kind, WarningKind::CopyMissing);
            edit(&mut run.warnings[0], planned);
        });
        assert_eq!(o.stray, 1, "{:?}", o.lines);
    }
}

#[test]
fn an_unmatched_renumbered_frame_lacks_the_slot_its_shift_gives() {
    // the extra frame on A: the unmatched warning moved from frame 63 to frame 30, which scope
    // matched to the slot its shift gives
    let o = forged_entry(&extra_on_a(), |run, planned| {
        let (c, last) = frame_at(planned, Net::A, 17, 63);
        let (_, i) = frame_at(planned, Net::A, 17, 30);
        let unmatched = |w: &&mut Warning| w.kind == WarningKind::Unmatched;
        let w = run.warnings.iter_mut().find(unmatched).unwrap();
        assert_eq!(w.frame, Some(last));
        w.frame = Some(i);
        w.t_ns = run.channels[c].frames[i as usize].t_ns;
    });
    assert_eq!(o.stray, 1, "{:?}", o.lines);
}

#[test]
fn an_incomplete_message_is_traced_within_one_message_only() {
    // FS-32 over 4,100 periods, so VL 19's IPv4 identification wraps: the incomplete message
    // (frame 40, identification 20) moved to frame 131,112, the next message with that number
    let mut e = by_id("FS-32");
    e.scenario.periods = 4_100;
    let o = forged_entry(&e, |run, planned| {
        let (c, first) = frame_at(planned, Net::A, 19, 40);
        let (_, i) = frame_at(planned, Net::A, 19, 131_112);
        assert_eq!(
            planned[c][i as usize].ip_id(),
            planned[c][first as usize].ip_id()
        );
        let incomplete = |w: &&mut Warning| w.kind == WarningKind::IncompleteMessage;
        let w = run.warnings.iter_mut().find(incomplete).unwrap();
        assert_eq!(w.frame, Some(first));
        w.frame = Some(i);
        w.t_ns = run.channels[c].frames[i as usize].t_ns;
    });
    assert_eq!(o.stray, 1, "{:?}", o.lines);
}

/// The SN warning of `run`, the only one: its index.
fn sn_warning(run: &Run) -> usize {
    let sn = |w: &Warning| {
        matches!(
            w.kind,
            WarningKind::SnRejected { .. } | WarningKind::SnRestart
        )
    };
    let at: Vec<usize> = (0..run.warnings.len())
        .filter(|&k| sn(&run.warnings[k]))
        .collect();
    assert_eq!(at.len(), 1, "{:?}", run.warnings);
    at[0]
}

/// Moves warning `k` of `run` to frame `nth` of VL 17 on A.
fn move_to(run: &mut Run, planned: &[Vec<&Planned>], k: usize, nth: u32) {
    let (c, i) = frame_at(planned, Net::A, 17, nth);
    let w = &mut run.warnings[k];
    w.channel = Some(c);
    w.frame = Some(i);
    w.t_ns = run.channels[c].frames[i as usize].t_ns;
}

#[test]
fn an_sn_rejected_needs_its_frame_touched_or_a_frame_removed_before_it() {
    // FS-18's repeated SN (frame 21 on A) against the same fault on frame 30
    let e = by_id("FS-18");
    check(&e).unwrap();
    let other = with_faults(
        "FS-18",
        vec![Fault::Sn {
            net: Nets::A,
            vl: 17,
            nth: 30,
            value: 29,
        }],
    );
    // its copy_sn_differs on B's copy of that frame is not explained either
    let err = check_with(&e, &other).unwrap_err();
    assert!(err.contains("not explained by the fault: 2"), "{err}");
    let line = err.lines().find(|l| l.contains("sn_rejected net A"));
    assert!(
        line.is_some_and(|l| l.ends_with("<- not explained")),
        "{err}"
    );
    // FS-17's two frames lost on A against two lost later: frame 22 follows no lost frame
    let e = by_id("FS-17");
    check(&e).unwrap();
    let mut later = e.clone();
    later.scenario.faults = vec![Fault::Drop {
        net: Nets::A,
        vl: 17,
        nth: 40,
        count: 2,
    }];
    let err = check_with(&e, &later).unwrap_err();
    let line = err.lines().find(|l| l.contains("sn_rejected net A"));
    assert!(
        line.is_some_and(|l| l.ends_with("<- not explained")),
        "{err}"
    );
}

#[test]
fn an_sn_rejected_moved_to_a_frame_in_the_window_fails() {
    // FS-23's swap on A gives SNs 19, 21, 20, 22: the warning is on frame 21 (20 after 21);
    // frame 20 is touched too, but 21 after 19 is in the window
    let o = forged("FS-23", |run, planned| {
        let k = sn_warning(run);
        assert_eq!(run.warnings[k].kind, WarningKind::SnRejected { psn: 21 });
        assert_eq!(
            (run.warnings[k].channel, run.warnings[k].frame),
            Some(frame_at(planned, Net::A, 17, 21)).unzip()
        );
        move_to(run, planned, k, 20);
    });
    assert_eq!(o.stray, 1, "{:?}", o.lines);
}

#[test]
fn an_sn_warning_must_be_true_of_its_frame_and_its_predecessor() {
    // FS-18's repeated SN 20 on frame 21 of A: another PSN, or called a restart
    type Forge = fn(&mut Warning);
    let edits: [Forge; 2] = [
        |w| w.kind = WarningKind::SnRejected { psn: 19 },
        |w| w.kind = WarningKind::SnRestart,
    ];
    for edit in edits {
        let o = forged("FS-18", |run, _| {
            let k = sn_warning(run);
            assert_eq!(run.warnings[k].kind, WarningKind::SnRejected { psn: 20 });
            edit(&mut run.warnings[k]);
        });
        assert_eq!(o.stray, 1, "{:?}", o.lines);
    }
}

#[test]
fn an_sn_warning_on_the_first_frame_of_its_vl_fails() {
    // VL 17's first frame on A given SN 255 (the next, 1, is in its window): scope warns
    // nothing; a warning forged on that touched frame has no predecessor
    let e = with_faults(
        "FS-18",
        vec![Fault::Sn {
            net: Nets::A,
            vl: 17,
            nth: 0,
            value: 255,
        }],
    );
    for kind in [WarningKind::SnRejected { psn: 0 }, WarningKind::SnRestart] {
        let o = forged_entry(&e, |run, planned| {
            let (c, i) = frame_at(planned, Net::A, 17, 0);
            let t_ns = run.channels[c].frames[i as usize].t_ns;
            run.warnings
                .push(Warning::at(kind, Net::A, c, t_ns, Some(i)));
        });
        assert_eq!(o.stray, 1, "{kind:?}: {:?}", o.lines);
    }
}

/// The `copy_sn_differs` warning of `run`, the only one: its index.
fn copy_sn_warning(run: &Run) -> usize {
    let at: Vec<usize> = (0..run.warnings.len())
        .filter(|&k| run.warnings[k].kind == WarningKind::CopySnDiffers)
        .collect();
    assert_eq!(at.len(), 1, "{:?}", run.warnings);
    at[0]
}

/// Puts warning `k` of `run` on frame `nth` of VL 17 on `net`, naming frame `other_nth` of VL 17
/// on the other network.
fn put_on(
    run: &mut Run,
    planned: &[Vec<&Planned>],
    k: usize,
    (net, nth): (Net, u32),
    other_nth: u32,
) {
    let other_net = if net == Net::A { Net::B } else { Net::A };
    let (c, i) = frame_at(planned, net, 17, nth);
    let w = &mut run.warnings[k];
    w.net = Some(net);
    w.channel = Some(c);
    w.frame = Some(i);
    w.t_ns = run.channels[c].frames[i as usize].t_ns;
    w.other = Some(frame_at(planned, other_net, 17, other_nth));
}

#[test]
fn a_copy_sn_differs_names_the_first_pair_of_its_stretch_by_identification() {
    // FS-23's swap on A: pairs 20 and 21 (by identification) differ, the warning on A's frame 20
    // naming B's frame 20 (neither copy of pair 20 has an SN warning, and they are at the same
    // time); moved to pair 21, it is on B's copy, as A's frame 21 has an SN warning of its own
    type Forge = fn(&mut Run, &[Vec<&Planned>], usize);
    let edits: [(&str, Forge); 4] = [
        ("without the other copy", |run, _, k| {
            run.warnings[k].other = None;
        }),
        ("another frame of B as the other copy", |run, planned, k| {
            run.warnings[k].other = Some(frame_at(planned, Net::B, 17, 22));
        }),
        ("on the second pair of the stretch", |run, planned, k| {
            put_on(run, planned, k, (Net::B, 21), 21);
        }),
        ("on B, the copies at the same time", |run, planned, k| {
            put_on(run, planned, k, (Net::B, 20), 20);
        }),
    ];
    for (what, edit) in edits {
        let o = forged("FS-23", |run, planned| {
            let k = copy_sn_warning(run);
            let here = (run.warnings[k].channel, run.warnings[k].frame);
            assert_eq!(here, Some(frame_at(planned, Net::A, 17, 20)).unzip());
            assert_eq!(
                run.warnings[k].other,
                Some(frame_at(planned, Net::B, 17, 20))
            );
            edit(run, planned, k);
        });
        assert_eq!(o.stray, 1, "{what}: {:?}", o.lines);
    }
}

#[test]
fn a_copy_sn_differs_is_not_on_the_copy_with_an_sn_warning_of_its_own() {
    // the copies are at the same time; A's copy of the stretch's first pair has an SN warning
    // (FS-18's repeat, FS-19's jump, FS-21's restart), B's has none: the warning is on B
    for (id, nth) in [("FS-18", 21), ("FS-19", 20), ("FS-21", 20)] {
        let o = forged(id, |run, planned| {
            let k = copy_sn_warning(run);
            let here = (run.warnings[k].channel, run.warnings[k].frame);
            assert_eq!(
                here,
                Some(frame_at(planned, Net::B, 17, nth)).unzip(),
                "{id}"
            );
            assert_eq!(
                run.warnings[k].other,
                Some(frame_at(planned, Net::A, 17, nth)),
                "{id}"
            );
            put_on(run, planned, k, (Net::A, nth), nth);
        });
        assert_eq!(o.stray, 1, "{id}: {:?}", o.lines);
    }
}

#[test]
fn a_copy_sn_differs_after_a_lost_copy_inside_its_stretch_fails() {
    // FS-19's jump on A with B's frame 25 lost: the stretch runs on across A's frame 25, which
    // has no copy, so pair 26 is not the first of it
    let mut e = by_id("FS-19");
    e.scenario.faults.push(Fault::Drop {
        net: Nets::B,
        vl: 17,
        nth: 25,
        count: 1,
    });
    let o = forged_entry(&e, |run, planned| {
        let k = copy_sn_warning(run);
        put_on(run, planned, k, (Net::A, 26), 26);
    });
    assert_eq!(o.stray, 1, "{:?}", o.lines);
}

#[test]
fn a_copy_sn_differs_on_copies_with_equal_sns_fails() {
    // FS-22's restart on both networks: frame 20 carries SN 0 on A and on B, both touched. Two
    // copies with equal SNs and one identification are copies by SN, so the warning fails as one
    // on a pair by SN (the same rule as the next test); no fault gives a pair by identification
    // alone with equal SNs
    let o = forged("FS-22", |run, planned| {
        let (c, i) = frame_at(planned, Net::A, 17, 20);
        let t_ns = run.channels[c].frames[i as usize].t_ns;
        run.warnings.push(Warning {
            other: Some(frame_at(planned, Net::B, 17, 20)),
            ..Warning::at(WarningKind::CopySnDiffers, Net::A, c, t_ns, Some(i))
        });
    });
    assert_eq!(o.stray, 1, "{:?}", o.lines);
}

#[test]
fn a_copy_sn_differs_needs_copies_without_a_copy_by_sn() {
    // FS-18's repeated SN 20 on A's frame 21 (identification 21), paired with B's frame 21 by
    // identification; B's frame 22 given SN 20 and identification 21 in the capture and the plan
    // is a copy of A's frame 21 by SN, which scope would have paired first
    let e = by_id("FS-18");
    let mut f = e.scenario.frames().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let mut run = open_capture(dir.path(), &e, &f);
    assert_eq!(trace(&run, &f, &f.touched).stray, 0);
    let (c, i, a21) = {
        let planned = line_up(&run, &f.planned).planned;
        let (c, i) = frame_at(&planned, Net::B, 17, 22);
        let (ac, ai) = frame_at(&planned, Net::A, 17, 21);
        (c, i, planned[ac][ai as usize].bytes.clone())
    };
    let b22 = |p: &Planned| (p.net, p.vl, p.nth) == (Net::B, 17, Some(22));
    let p = f.planned.iter_mut().find(|p| b22(p)).unwrap();
    let id = ETH_HDR + 4..ETH_HDR + 6;
    p.bytes[id.clone()].copy_from_slice(&a21[id.clone()]);
    checks::set_checksum(&mut p.bytes);
    *p.bytes.last_mut().unwrap() = *a21.last().unwrap();
    let bytes = run.channels[c].frames[i as usize].bytes.clone();
    run.channels[c].data[bytes].copy_from_slice(&p.bytes);
    let o = trace(&run, &f, &f.touched);
    assert_eq!(o.stray, 1, "{:?}", o.lines);
    let line = o.lines.iter().find(|l| l.starts_with("copy_sn_differs"));
    assert!(
        line.is_some_and(|l| l.ends_with("<- not explained")),
        "{:?}",
        o.lines
    );
}

/// FS-18 (A's frame 21 of VL 17 repeats SN 20) with `fault` too.
fn fs18_with(fault: Fault) -> Entry {
    let mut e = by_id("FS-18");
    e.scenario.faults.push(fault);
    e
}

/// Pushes into `run` a `copy_sn_differs` on B's frame 21 of VL 17, naming A's frame 21.
fn push_differs_21(run: &mut Run, planned: &[Vec<&Planned>]) {
    let (c, i) = frame_at(planned, Net::B, 17, 21);
    let t_ns = run.channels[c].frames[i as usize].t_ns;
    run.warnings.push(Warning {
        other: Some(frame_at(planned, Net::A, 17, 21)),
        ..Warning::at(WarningKind::CopySnDiffers, Net::B, c, t_ns, Some(i))
    });
}

#[test]
fn a_copy_sn_differs_needs_copies_less_than_half_the_bag_apart() {
    // FS-18 with B's frame 21 moved later; VL 17's BAG is 8 ms. Just under 4 ms the copies pair
    // by identification and the trace accepts scope's warning; at 4 ms scope does not pair them,
    // and the warning forged on them fails
    let shifted = |ns| {
        fs18_with(Fault::Shift {
            net: Nets::B,
            vl: 17,
            nth: 21,
            ns,
        })
    };
    let under = forged_entry(&shifted(3_999_999), |run, _| {
        copy_sn_warning(run);
    });
    assert_eq!(under.stray, 0, "{:?}", under.lines);
    let at = forged_entry(&shifted(4_000_000), |run, planned| {
        assert_eq!(run.count(WarningKind::CopySnDiffers), 0);
        push_differs_21(run, planned);
    });
    assert_eq!(at.stray, 1, "{:?}", at.lines);
}

#[test]
fn a_copy_sn_differs_needs_copies_of_one_length() {
    // FS-18 with B's frame 21 padded to 100 bytes: scope does not pair it with A's frame 21 by
    // identification, and the warning forged on them fails
    let e = fs18_with(Fault::Length {
        net: Nets::B,
        vl: 17,
        nth: 21,
        len: 100,
    });
    let o = forged_entry(&e, |run, planned| {
        let len = |at: (usize, u32)| planned[at.0][at.1 as usize].bytes.len();
        let (a, b) = (
            frame_at(planned, Net::A, 17, 21),
            frame_at(planned, Net::B, 17, 21),
        );
        assert_ne!(len(a), len(b));
        assert_eq!(run.count(WarningKind::CopySnDiffers), 0);
        push_differs_21(run, planned);
    });
    assert_eq!(o.stray, 1, "{:?}", o.lines);
}

#[test]
fn an_sn_predecessor_is_of_the_frame_s_own_network_on_a_mixed_port() {
    // FS-12: A's frame 20 of VL 17 names B in its source MAC; on port A, frame 21's predecessor is
    // frame 19, and the stray frame, the first of B there, has none
    let e = by_id("FS-12");
    let f = e.scenario.frames().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let run = open_capture(dir.path(), &e, &f);
    let planned = line_up(&run, &f.planned).planned;
    let (c, stray) = frame_at(&planned, Net::A, 17, 20);
    let (_, after) = frame_at(&planned, Net::A, 17, 21);
    let prev = sn::predecessor(&run, &planned, c, after).expect("a predecessor");
    assert_eq!(prev.nth, Some(19));
    assert!(sn::predecessor(&run, &planned, c, stray).is_none());
}

#[test]
fn a_copy_skew_on_a_pair_by_identification_names_that_pair() {
    // VL 18's frame 11 on A given SN 10, and B's frame 11 600 us late: A's frame 11 pairs with
    // it by identification alone, and the copy_skew sits on B's, naming A's
    let e = with_faults(
        "FS-06",
        vec![
            Fault::Sn {
                net: Nets::A,
                vl: 18,
                nth: 11,
                value: 10,
            },
            Fault::Shift {
                net: Nets::B,
                vl: 18,
                nth: 11,
                ns: 600_000,
            },
        ],
    );
    let o = forged_entry(&e, |run, planned| {
        let skew: Vec<usize> = (0..run.warnings.len())
            .filter(|&k| run.warnings[k].kind == WarningKind::CopySkew)
            .collect();
        assert_eq!(skew.len(), 1, "{:?}", run.warnings);
        let (a11, b11) = (
            frame_at(planned, Net::A, 18, 11),
            frame_at(planned, Net::B, 18, 11),
        );
        let w = &mut run.warnings[skew[0]];
        assert_eq!((w.channel, w.frame), Some(b11).unzip());
        assert_eq!(w.other, Some(a11));
        w.other = Some(frame_at(planned, Net::A, 18, 10));
    });
    assert_eq!(o.stray, 1, "{:?}", o.lines);
}

#[test]
fn an_sn_warning_is_explained_only_by_a_fault_on_its_network_and_vl_before_it() {
    // FS-17's two frames lost on A against two lost before its predecessor (frame 19)
    let e = by_id("FS-17");
    let mut earlier = e.clone();
    earlier.scenario.faults = vec![Fault::Drop {
        net: Nets::A,
        vl: 17,
        nth: 5,
        count: 2,
    }];
    // FS-18's repeated SN on A's frame 21 against the same fault on B's frame 21
    let on_b = with_faults(
        "FS-18",
        vec![Fault::Sn {
            net: Nets::B,
            vl: 17,
            nth: 21,
            value: 20,
        }],
    );
    for (e, other) in [(e, earlier), (by_id("FS-18"), on_b)] {
        let err = check_with(&e, &other).unwrap_err();
        let line = err.lines().find(|l| l.contains("sn_rejected net A"));
        assert!(
            line.is_some_and(|l| l.ends_with("<- not explained")),
            "{}: {err}",
            e.id
        );
    }
}
