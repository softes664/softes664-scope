// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The slot of each frame: a frame belongs in the slot the base schedule sends it in, however early
//! or late it is sent.

use super::*;
use negatives::{forged, frame_at};
use scope_decode::frame::IP_PROTOCOL;
use trace::Starts;

/// IPv4 protocol number of UDP.
const UDP: u8 = 17;

/// One line for each frame of `run` that is not in its own slot, the one at its due time
/// ([`Planned::due_ns`]) in the table by `starts`, those of `planned`; not for one
/// [`renumbered_alone`].
pub(super) fn wrong(run: &Run, planned: &[Vec<&Planned>], starts: &Starts) -> Vec<String> {
    let all: Vec<&Planned> = planned.iter().flatten().copied().collect();
    let mut out = Vec::new();
    for (c, list) in planned.iter().enumerate() {
        for (p, f) in list.iter().zip(&run.channels[c].frames) {
            let Some(due) = p.due_ns.filter(|_| has_slot(p)) else {
                continue;
            };
            let got = f.slot.map(|s| starts.slot_ns(run, c, s));
            if got != Some(due) && !renumbered_alone(&all, p) {
                let got = got.map_or_else(|| "none".to_owned(), |ns| format!("{ns} ns"));
                out.push(format!(
                    "slot net {} VL {} SN {} planned {} ns: {got}  <- {due} ns",
                    p.net.name(),
                    p.vl,
                    p.sn(),
                    p.t_ns
                ));
            }
        }
    }
    out
}

/// Whether scope can give `p` a slot: it is a UDP frame and names its own VL.
fn has_slot(p: &Planned) -> bool {
    vl_of(p) == p.vl && p.bytes[IP_PROTOCOL] == [UDP]
}

/// Whether frames added to the VL of `p` on one network renumbered it there and not its copy, or
/// its copy and not it: each then carries the numbers of another frame's copy, and scope can take
/// the two, a BAG or more apart, for copies that strayed. `sent` are the frames of both networks.
fn renumbered_alone(sent: &[&Planned], p: &Planned) -> bool {
    let added = sent.iter().any(|q| q.vl == p.vl && q.due_ns.is_none());
    let copy = |q: &&Planned| (q.vl, q.due_ns) == (p.vl, p.due_ns) && q.net != p.net;
    added
        && sent
            .iter()
            .copied()
            .find(copy)
            .is_some_and(|q| q.sn() != p.sn())
}

#[test]
fn a_frame_in_the_slot_of_its_neighbour_fails() {
    // frame 21 of VL 17 and the one after it change their slots, and their lateness is told from
    // there; or frame 21 has none
    for vacate in [false, true] {
        let o = forged("FS-13", |run, planned| {
            let (c, i) = frame_at(planned, Net::A, 17, 21);
            let (_, j) = frame_at(planned, Net::A, 17, 22);
            let ch = &mut run.channels[c];
            let [own, next] = [i, j].map(|i| ch.frames[i as usize].slot.expect("a slot"));
            let slots = &mut ch.vls[usize::from(own.0)].slots;
            let moves = if vacate {
                vec![(i, own, None)]
            } else {
                vec![(i, own, Some(next)), (j, next, Some(own))]
            };
            for (i, from, to) in moves {
                slots[from.1 as usize].frame = None;
                let f = &mut ch.frames[i as usize];
                f.slot = to;
                f.late_ns = to.map(|to| f.t_ns - slots[to.1 as usize].t_ns);
                if let Some(to) = to {
                    slots[to.1 as usize].frame = Some(i);
                }
            }
        });
        let wrong = if vacate { 1 } else { 2 };
        assert_eq!(o.stray, wrong, "{:?}", o.lines);
        let of_slots = o.lines.iter().filter(|l| l.starts_with("slot net A VL 17"));
        assert_eq!(of_slots.count(), wrong, "{:?}", o.lines);
    }
}

#[test]
fn a_frame_is_excused_only_when_frames_added_on_one_network_renumbered_it() {
    let (vl, after_nth, ns) = (17, 20, 500_000);
    let extra = |net| Fault::Extra {
        net,
        vl,
        after_nth,
        ns,
    };
    let sn = Fault::SnFrom {
        net: Nets::A,
        vl,
        nth: 21,
        value: 119,
    };
    for (faults, excused) in [
        (vec![extra(Nets::A)], true),
        (vec![extra(Nets::Both)], false),
        (vec![sn], false),
    ] {
        let f = with_faults("FS-01", faults).scenario.frames().unwrap();
        let sent: Vec<&Planned> = f.planned.iter().collect();
        for p in &sent {
            let later = p.vl == vl && p.nth.is_some_and(|nth| nth > after_nth);
            let what = format!("net {} VL {} {:?}", p.net.name(), p.vl, p.nth);
            if p.due_ns.is_some() {
                assert_eq!(renumbered_alone(&sent, p), excused && later, "{what}");
            }
        }
    }
}
