// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! Which frames of two channels are the two copies of one frame.

use std::collections::{HashMap, HashSet};
use std::hash::Hash;

use super::{COPY_WINDOW_NS, Pair, has_copy, nearest_in_time};
use crate::model::Frame;

/// What the two copies of a frame share: VL, SN, IPv4 identification and fragment offset. The
/// identification tells apart two frames with the same SN from different SN cycles.
type CopyKey = (u16, u8, u16, u16);

/// What the two copies of a frame share when their SNs differ: VL, IPv4 identification and
/// fragment offset.
type IdKey = (u16, u16, u16);

/// The frames of `a` and `b` (the frames of two channels in time order) that are each other's
/// nearest of the same [`CopyKey`], at most [`COPY_WINDOW_NS`] apart; then, of the frames still
/// without a pair on both sides, those that are each other's nearest of the same [`IdKey`], of
/// one captured length and less than half the BAG of their VL apart (`by_sn` false). `bags` are
/// the BAGs, ns, of the VLs sent on both networks. In the order of A.
pub(super) fn pair_copies(a: &[Frame], b: &[Frame], bags: &HashMap<u16, i64>) -> Vec<Pair> {
    let copy = |_: u32, f: &Frame| has_copy(f, bags);
    let sn_pass = Pass {
        key: copy_key,
        accept: &|_, _, skew_ns| skew_ns.abs() <= COPY_WINDOW_NS,
        by_sn: true,
    };
    let mut out = pair_by(a, &copy, b, &copy, &sn_pass);
    let (in_a, in_b): (HashSet<u32>, HashSet<u32>) = out.iter().map(|p| (p.a, p.b)).unzip();
    let free_a = |i: u32, f: &Frame| has_copy(f, bags) && !in_a.contains(&i);
    let free_b = |j: u32, f: &Frame| has_copy(f, bags) && !in_b.contains(&j);
    // a sender may give neighbouring frames of a VL one identification; copies of one frame are
    // far closer than a BAG
    let id_pass = Pass {
        key: id_key,
        accept: &|fa, fb, skew_ns| {
            fa.captured == fb.captured
                && bags.get(&fa.vl).is_some_and(|bag| skew_ns.abs() < bag / 2)
        },
        by_sn: false,
    };
    out.extend(pair_by(a, &free_a, b, &free_b, &id_pass));
    out.sort_unstable_by_key(|p| p.a);
    out
}

/// One pairing pass: what the copies share, which nearest frames are a pair, and what its pairs
/// are marked.
struct Pass<'a, K> {
    /// What two copies share.
    key: fn(&Frame) -> K,
    /// Whether two nearest frames of one key, of A and of B, B − A ns apart, are a pair.
    accept: &'a dyn Fn(&Frame, &Frame, i64) -> bool,
    /// The `by_sn` of the pass's pairs.
    by_sn: bool,
}

/// The frames of `a` and `b` (the frames of two channels in time order) that `take_a` and
/// `take_b` let be paired (by place and frame), each other's nearest of the same key of `pass`
/// and that it accepts; in the order of A.
fn pair_by<K: Eq + Hash>(
    a: &[Frame],
    take_a: &dyn Fn(u32, &Frame) -> bool,
    b: &[Frame],
    take_b: &dyn Fn(u32, &Frame) -> bool,
    pass: &Pass<'_, K>,
) -> Vec<Pair> {
    let key = pass.key;
    let (in_a, in_b) = (by_key(a, take_a, key), by_key(b, take_b, key));
    let mut out = Vec::new();
    for (i, fa) in (0u32..).zip(a).filter(|&(i, f)| take_a(i, f)) {
        let Some(j) = nearest(&in_b, b, fa, key) else {
            continue;
        };
        let fb = &b[j as usize];
        let skew_ns = fb.t_ns - fa.t_ns;
        if (pass.accept)(fa, fb, skew_ns) && nearest(&in_a, a, fb, key) == Some(i) {
            out.push(Pair {
                a: i,
                b: j,
                skew_ns,
                by_sn: pass.by_sn,
            });
        }
    }
    out
}

fn copy_key(f: &Frame) -> CopyKey {
    (f.vl, f.sn, f.ip_id, f.frag_off)
}

fn id_key(f: &Frame) -> IdKey {
    (f.vl, f.ip_id, f.frag_off)
}

/// The frames that `take` (by place and frame) by their `key`, in time order.
fn by_key<K: Eq + Hash>(
    frames: &[Frame],
    take: &dyn Fn(u32, &Frame) -> bool,
    key: fn(&Frame) -> K,
) -> HashMap<K, Vec<u32>> {
    let mut out: HashMap<K, Vec<u32>> = HashMap::new();
    for (i, f) in (0u32..).zip(frames).filter(|&(i, f)| take(i, f)) {
        out.entry(key(f)).or_default().push(i);
    }
    out
}

/// The frame of `frames` (`index` is its [`by_key`]) with the `key` of `f` nearest to it in time,
/// the earlier of two equally near.
fn nearest<K: Eq + Hash>(
    index: &HashMap<K, Vec<u32>>,
    frames: &[Frame],
    f: &Frame,
    key: fn(&Frame) -> K,
) -> Option<u32> {
    let same = index.get(&key(f))?;
    nearest_in_time(same, f.t_ns, |&i| frames[i as usize].t_ns).copied()
}
