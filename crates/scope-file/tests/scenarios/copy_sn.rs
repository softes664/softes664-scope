// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The rules of the trace for copies paired by IPv4 identification alone, written here apart from
//! scope's own pairing: such a pair is two frames on the two networks with the same VL,
//! identification and fragment offset, neither with a copy by SN, each the other's nearest, of
//! one length and less than half their VL's BAG apart; a `copy_sn_differs` is on such a pair
//! whose SNs differ, the first of its stretch, on its copy without an SN warning of its own.

use super::*;
use scope_core::model::COPY_WINDOW_NS;
use scope_core::table::{self, DIR_TX};
use trace::copy_key;

/// The BAG, ns, of each VL a table sends on both networks.
type Bags = BTreeMap<u16, i64>;

/// The frames of a run as planned, and the BAGs of its VLs on both networks.
pub(super) struct Sent<'a> {
    /// The planned frames of every channel.
    pub(super) frames: Vec<&'a Planned>,
    /// The BAGs ([`bags`]).
    bags: Bags,
}

impl<'a> Sent<'a> {
    /// The frames `frames`, and the BAGs of the scenario's table `table`.
    pub(super) fn new(frames: Vec<&'a Planned>, table: &[u8]) -> Self {
        Self {
            frames,
            bags: bags(table),
        }
    }
}

/// The BAG, ns, of each VL with a TX entry in the scenario's table `bytes` that goes on both
/// networks (the shortest of a VL listed twice).
fn bags(bytes: &[u8]) -> Bags {
    let t = table::parse(bytes).expect("the scenario's table");
    let mut out = Bags::new();
    for e in t.entries.iter().filter(|e| e.is_tx()) {
        let Some(v) = t.vls.get(usize::from(e.vl)) else {
            continue;
        };
        if v.dir == DIR_TX && v.on_both() {
            let bag = v.bag_ns();
            let least = out.entry(v.vl_id).or_insert(bag);
            *least = (*least).min(bag);
        }
    }
    out
}

/// VL (destination MAC), IPv4 identification and fragment offset.
fn id_key(p: &Planned) -> (u16, u16, u16) {
    let (vl, _, id, offset) = copy_key(p);
    (vl, id, offset)
}

/// Whether `p` has a frame of `sent` on the other network with its [`copy_key`] at most
/// [`COPY_WINDOW_NS`] away: scope pairs it by SN first.
fn has_sn_copy(sent: &[&Planned], p: &Planned) -> bool {
    let key = copy_key(p);
    sent.iter()
        .any(|q| q.net != p.net && copy_key(q) == key && (q.t_ns - p.t_ns).abs() <= COPY_WINDOW_NS)
}

/// The frame of `sent` on the other network with `p`'s [`id_key`] nearest in planned time, of
/// those `taken`; the earlier of two equally near.
fn nearest_by_id<'a>(
    sent: &[&'a Planned],
    p: &Planned,
    taken: impl Fn(&Planned) -> bool,
) -> Option<&'a Planned> {
    let key = id_key(p);
    let same = sent
        .iter()
        .filter(|q| q.net != p.net && id_key(q) == key && taken(q));
    same.min_by_key(|q| (q.t_ns.abs_diff(p.t_ns), q.t_ns))
        .copied()
}

/// Whether `p` and `o` are copies paired by identification alone: on the two networks, with the
/// same [`id_key`], of one length, less than half the BAG of their VL in `sent` apart, neither
/// with a copy by SN ([`has_sn_copy`]), and each the other's nearest of the frames without one.
pub(super) fn id_paired(sent: &Sent<'_>, p: &Planned, o: &Planned) -> bool {
    let (bags, sent) = (&sent.bags, sent.frames.as_slice());
    let free = |q: &Planned| !has_sn_copy(sent, q);
    let is = |a: Option<&Planned>, b: &Planned| a.is_some_and(|a| std::ptr::eq(a, b));
    let bag = bags.get(&id_key(p).0);
    o.net != p.net
        && id_key(o) == id_key(p)
        && o.bytes.len() == p.bytes.len()
        && bag.is_some_and(|bag| (o.t_ns - p.t_ns).abs() < bag / 2)
        && free(p)
        && free(o)
        && is(nearest_by_id(sent, p, free), o)
        && is(nearest_by_id(sent, o, free), p)
}

/// Whether `copy_sn_differs` warning `w` on planned frame `p`, naming `o`, holds: the two are
/// paired by identification ([`id_paired`]) and their SNs differ; `w` is on the copy without an
/// SN warning of its own ([`sn::warned`], by each copy's predecessor on its channel in `planned`)
/// when exactly one has one, else on the later of them on the run's axis, or on A when they are
/// at the same time; and theirs is the first pair of its stretch ([`first_of_stretch`]).
pub(super) fn holds(
    run: &Run,
    planned: &[Vec<&Planned>],
    sent: &Sent<'_>,
    w: &Warning,
    p: &Planned,
    o: &Planned,
) -> bool {
    let at = |(c, i): (usize, u32)| run.channels[c].frames[i as usize].t_ns;
    let warned =
        |(c, i): (usize, u32), q: &Planned| sn::warned(q, sn::predecessor(run, planned, c, i));
    let place = w.other.zip(w.channel.zip(w.frame));
    let on_its_copy = place.is_some_and(|(o_at, p_at)| match (warned(p_at, p), warned(o_at, o)) {
        (false, true) => true,
        (true, false) => false,
        _ => match at(o_at).cmp(&at(p_at)) {
            std::cmp::Ordering::Less => true,
            std::cmp::Ordering::Equal => p.net == Net::A,
            std::cmp::Ordering::Greater => false,
        },
    });
    let a = if p.net == Net::A { p } else { o };
    id_paired(sent, p, o) && p.sn() != o.sn() && on_its_copy && first_of_stretch(sent, a)
}

/// Whether the pair of `a`, a frame on A, is the first of its stretch: the last of A's frames of
/// its VL before it that has a copy on B (by SN, [`has_sn_copy`], or by identification,
/// [`id_paired`]) has one with its SN, or there is none. A frame without a copy does not end a
/// stretch, as scope's stretches run over the pairs alone.
fn first_of_stretch(sent: &Sent<'_>, a: &Planned) -> bool {
    let vl = id_key(a).0;
    let mut before: Vec<&Planned> = sent
        .frames
        .iter()
        .copied()
        .filter(|q| q.net == Net::A && id_key(q).0 == vl && q.t_ns < a.t_ns)
        .collect();
    before.sort_by_key(|q| std::cmp::Reverse(q.t_ns));
    before
        .into_iter()
        .find_map(|prev| {
            if has_sn_copy(&sent.frames, prev) {
                return Some(true);
            }
            let copy = sent.frames.iter().find(|o| id_paired(sent, prev, o));
            copy.map(|o| o.sn() == prev.sn())
        })
        .unwrap_or(true)
}
