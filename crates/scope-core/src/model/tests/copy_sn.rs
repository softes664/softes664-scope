// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
use super::skew::{FRAMES, a_and_b, build, clock, measured};
use super::stray::{DELAY, assert_late_copy_differs, build_run, on_schedule, one_vl};
use super::*;

/// Sets the SN (the last captured byte) of frame `i` of `raw`.
fn set_sn(raw: &mut RawChannel, i: usize, sn: u8) {
    let end = raw.ranges[i].end;
    raw.data[end - 1] = sn;
}

/// The SN of frame `i` of `raw`.
fn sn_at(raw: &RawChannel, i: usize) -> u8 {
    raw.data[raw.ranges[i].end - 1]
}

/// Index in `raw` of the `n`th frame of VL `vl` (below 256).
fn nth_of(raw: &RawChannel, vl: u8, n: usize) -> usize {
    let of_vl = raw
        .ranges
        .iter()
        .enumerate()
        .filter(|(_, r)| raw.data[r.start + 5] == vl);
    of_vl.map(|(i, _)| i).nth(n).expect("the frame")
}

/// Index in `raw` of the `n`th frame of VL 16.
fn vl16(raw: &RawChannel, n: usize) -> usize {
    nth_of(raw, 0x10, n)
}

/// Adds 100 to the SN of VL `vl`'s frames of `raw` from its frame `from` on; the index of that
/// frame.
fn jump_from(raw: &mut RawChannel, vl: u8, from: usize) -> usize {
    let first = nth_of(raw, vl, from);
    let of_vl: Vec<usize> = (first..raw.ranges.len())
        .filter(|&i| raw.data[raw.ranges[i].start + 5] == vl)
        .collect();
    for i in of_vl {
        let sn = sn_at(raw, i);
        set_sn(raw, i, sn.wrapping_add(100));
    }
    first
}

fn copy_sn_warnings(run: &Run) -> Vec<Warning> {
    let mut ws = run.warnings.clone();
    ws.retain(|w| w.kind == WarningKind::CopySnDiffers);
    ws
}

/// A `CopySnDiffers` on frame `i` of channel `c` of `run`, naming frame `o` of the other channel.
fn differs(run: &Run, c: usize, i: usize, o: usize) -> Warning {
    let net = run.channels[c].net;
    let t = run.channels[c].frames[i].t_ns;
    Warning {
        other: Some((1 - c, idx32(o))),
        ..Warning::at(WarningKind::CopySnDiffers, net, c, t, Some(idx32(i)))
    }
}

/// [`a_and_b`] with VL 16's frame `n` on A given the SN of its frame `n - 1`.
fn repeated_on_a(skew: i64, n: usize) -> (Vec<RawChannel>, usize) {
    let mut raw = a_and_b(skew);
    let i = repeat_sn(&mut raw[0], n);
    assert_ne!(sn_at(&raw[0], i), sn_at(&raw[1], i));
    (raw, i)
}

/// Gives VL 16's frame `n` of `raw` the SN of its frame `n - 1`, which integrity checking
/// rejects; its index.
fn repeat_sn(raw: &mut RawChannel, n: usize) -> usize {
    let i = vl16(raw, n);
    let prev = sn_at(raw, vl16(raw, n - 1));
    set_sn(raw, i, prev);
    i
}

/// The `(channel, frame)` of each SN warning of `run`.
fn sn_warned(run: &Run) -> Vec<(Option<usize>, Option<u32>)> {
    let ws = run.warnings.iter().filter(|w| is_sn_warning(w.kind));
    ws.map(|w| (w.channel, w.frame)).collect()
}

#[test]
fn copy_sn_differs_pairs_the_copies_by_identification() {
    let (raw, i) = repeated_on_a(0, 21);
    let run = build(raw);
    assert_eq!(measured(&run), (FRAMES, 0, Some(0)));
    assert_eq!(run.channels[0].frames[i].copy_skew_ns, Some(0));
    assert_eq!(run.channels[1].frames[i].copy_skew_ns, Some(0));
    assert_eq!(copy_sn_warnings(&run).len(), 1);
}

#[test]
fn copy_sn_differs_is_on_the_copy_without_an_sn_warning_of_its_own() {
    // A's copy repeats the SN before it: at the same time, and with B 100 us later
    for skew in [0, 100_000] {
        let (raw, i) = repeated_on_a(skew, 21);
        let run = build(raw);
        assert_eq!(sn_warned(&run), [(Some(0), Some(idx32(i)))], "{skew} ns");
        assert_eq!(
            copy_sn_warnings(&run),
            [differs(&run, 1, i, i)],
            "{skew} ns"
        );
    }
    // B's copy repeats it and is the later one
    let mut raw = a_and_b(100_000);
    let i = repeat_sn(&mut raw[1], 21);
    let run = build(raw);
    assert_eq!(sn_warned(&run), [(Some(1), Some(idx32(i)))]);
    assert_eq!(copy_sn_warnings(&run), [differs(&run, 0, i, i)]);
}

#[test]
fn copy_sn_differs_is_on_the_later_copy_when_both_have_an_sn_warning() {
    // A's copy repeats the SN before it, B's jumps by 100: both rejected
    for (skew, c) in [(0, 0), (100_000, 1)] {
        let (mut raw, i) = repeated_on_a(skew, 21);
        let sn = sn_at(&raw[1], i);
        set_sn(&mut raw[1], i, sn + 100);
        let run = build(raw);
        let both = [(Some(0), Some(idx32(i))), (Some(1), Some(idx32(i)))];
        assert!(
            both.iter().all(|w| sn_warned(&run).contains(w)),
            "{skew} ns"
        );
        assert_eq!(
            copy_sn_warnings(&run),
            [differs(&run, c, i, i)],
            "{skew} ns"
        );
    }
}

#[test]
fn copy_sn_differs_is_on_the_later_copy_when_neither_has_an_sn_warning() {
    // two SNs swapped on A (19, 21, 20, 22): the first pair, frame 20, is in the window on both
    // networks; on A at the same time, else on the later copy
    for (skew, c) in [(0, 0), (100_000, 1)] {
        let mut raw = a_and_b(skew);
        let (i, j) = (vl16(&raw[0], 20), vl16(&raw[0], 21));
        let (si, sj) = (sn_at(&raw[0], i), sn_at(&raw[0], j));
        set_sn(&mut raw[0], i, sj);
        set_sn(&mut raw[0], j, si);
        let run = build(raw);
        assert_eq!(sn_warned(&run), [(Some(0), Some(idx32(j)))], "{skew} ns");
        assert_eq!(
            copy_sn_warnings(&run),
            [differs(&run, c, i, i)],
            "{skew} ns"
        );
    }
}

#[test]
fn copy_sn_differs_once_for_a_stretch_of_pairs() {
    // the SN of VL 16 on A jumps by 100 from frame 20 on: every later pair differs
    let mut jump = a_and_b(0);
    for n in 20..4 * 32 {
        let i = vl16(&jump[0], n);
        let sn = sn_at(&jump[0], i);
        set_sn(&mut jump[0], i, sn + 100);
    }
    // two SNs swapped on A
    let mut swap = a_and_b(0);
    let (i, j) = (vl16(&swap[0], 20), vl16(&swap[0], 21));
    let (si, sj) = (sn_at(&swap[0], i), sn_at(&swap[0], j));
    set_sn(&mut swap[0], i, sj);
    set_sn(&mut swap[0], j, si);
    let first = vl16(&swap[0], 20);
    // the jump's first frame on A is rejected, the swap's is in the window
    for (what, raw, c) in [("jump", jump, 1), ("swap", swap, 0)] {
        let run = build(raw);
        assert_eq!(measured(&run).0, FRAMES, "{what}");
        assert_eq!(
            copy_sn_warnings(&run),
            [differs(&run, c, first, first)],
            "{what}"
        );
    }
}

#[test]
fn a_stretch_goes_on_across_a_frame_without_a_copy() {
    // the SN of VL 16 on A jumps by 100 from frame 20 on; B loses its copy of frame 25
    let mut raw = a_and_b(0);
    let first = jump_from(&mut raw[0], 0x10, 20);
    let lost = vl16(&raw[1], 25);
    raw[1].stamps.remove(lost);
    raw[1].ranges.remove(lost);
    let run = build(raw);
    assert_eq!(measured(&run).0, FRAMES - 1);
    assert_eq!(copy_sn_warnings(&run), [differs(&run, 1, first, first)]);
}

#[test]
fn each_vl_has_its_own_stretch() {
    // VL 16 on A jumps from its frame 20 on, VL 32 from its frame 10 on
    let mut raw = a_and_b(0);
    let (i, j) = (
        jump_from(&mut raw[0], 0x10, 20),
        jump_from(&mut raw[0], 0x20, 10),
    );
    let run = build(raw);
    let mut want = vec![differs(&run, 1, i, i), differs(&run, 1, j, j)];
    want.sort_by_key(|w| w.t_ns);
    assert_eq!(copy_sn_warnings(&run), want);
}

#[test]
fn a_pair_by_identification_with_equal_sns_gives_no_warning() {
    // VL 16's frames 20 to 22: A's 21 and B's 21 and 22 carry frame 20's SN and identification
    // (k), B's 20 another. A's 21 and B's 21 pair by SN; A's 20 and B's 22, both k but each
    // nearer to another k frame, are left over and pair by identification, with equal SNs.
    let mut raw = a_and_b(0);
    let n: Vec<usize> = (20..23).map(|k| vl16(&raw[0], k)).collect();
    let (sn, id) = (sn_at(&raw[0], n[0]), id_at(&raw[0], n[0]));
    for (r, i) in [(0, n[1]), (1, n[1]), (1, n[2])] {
        set_sn(&mut raw[r], i, sn);
        set_id(&mut raw[r], i, id);
    }
    set_sn(&mut raw[1], n[0], 200);
    set_id(&mut raw[1], n[0], 9_999);
    // A's 20 and B's 22 are 8 ms apart: a BAG of 32 ms lets them pair (VL 16's frames come
    // closer than that); with frames a BAG apart, two left over with one key are half a BAG apart
    let mut t = two_vls(0x03);
    t.vls[0].bag_ms = 32;
    let run = Run::build(meta(), Some(t), raw);
    let (a, b) = (&run.channels[0].frames, &run.channels[1].frames);
    assert_eq!(a[n[0]].copy_skew_ns, Some(b[n[2]].t_ns - a[n[0]].t_ns));
    assert_eq!(a[n[1]].copy_skew_ns, Some(0));
    assert_eq!(copy_sn_warnings(&run), []);
}

#[test]
fn copy_sn_differs_twice_for_two_stretches() {
    // frames 20 and 22 of VL 16 on A off by 50, each rejected on A; frame 21 agrees, and VL 32's
    // frames between them belong to another VL
    let mut raw = a_and_b(0);
    let at: Vec<usize> = [20, 22].iter().map(|&n| vl16(&raw[0], n)).collect();
    for &i in &at {
        let sn = sn_at(&raw[0], i);
        set_sn(&mut raw[0], i, sn + 50);
    }
    let run = build(raw);
    assert_eq!(
        copy_sn_warnings(&run),
        [
            differs(&run, 1, at[0], at[0]),
            differs(&run, 1, at[1], at[1])
        ]
    );
}

#[test]
fn copy_sn_differs_never_in_a_clean_run() {
    let run = build(a_and_b(3_500));
    assert_eq!(measured(&run), (FRAMES, 0, Some(3_500)));
    for ch in &run.channels {
        assert!(ch.frames.iter().all(|f| f.copy_skew_ns == Some(3_500)));
    }
    assert_eq!(copy_sn_warnings(&run), []);
}

#[test]
fn a_pair_by_identification_is_less_than_half_the_bag_apart() {
    // VL 16 has a BAG of 4 ms: its copies pair by identification up to 2 ms apart, exclusive
    for (apart, pairs, warned) in [(2 * MS - 1, FRAMES, 1), (2 * MS, FRAMES - 1, 0)] {
        let (mut raw, i) = repeated_on_a(0, 21);
        raw[1].stamps[i] += apart;
        let run = build(raw);
        assert_eq!(measured(&run).0, pairs, "{apart} ns");
        assert_eq!(copy_sn_warnings(&run).len(), warned, "{apart} ns");
    }
}

/// Gives frame `i` of `raw` `len` captured bytes, its payload longer, its SN still the last byte.
fn set_len(raw: &mut RawChannel, i: usize, len: usize) {
    let mut bytes = raw.data[raw.ranges[i].clone()].to_vec();
    let sn = bytes.pop().expect("a byte");
    bytes.resize(len - 1, 0xAA);
    bytes.push(sn);
    // the IPv4 total length (header to SN) and the UDP length follow
    for (at, header) in [(16, 14), (38, 34)] {
        let length = u16::try_from(len - 1 - header).expect("a length");
        bytes[at..at + 2].copy_from_slice(&length.to_be_bytes());
    }
    set_ip_checksum(&mut bytes);
    let start = raw.data.len();
    raw.data.extend_from_slice(&bytes);
    raw.ranges[i] = start..raw.data.len();
}

#[test]
fn a_pair_by_identification_has_one_captured_length() {
    let (mut raw, i) = repeated_on_a(0, 21);
    set_len(&mut raw[1], i, 64);
    let run = build(raw);
    assert_eq!(run.channels[1].frames[i].captured, 64);
    assert_eq!(measured(&run).0, FRAMES - 1);
    assert_eq!(run.channels[0].frames[i].copy_skew_ns, None);
    assert_eq!(copy_sn_warnings(&run), []);
}

#[test]
fn copies_are_not_paired_by_identification_without_a_table() {
    let (raw, i) = repeated_on_a(0, 21);
    let run = Run::build(meta(), None, raw);
    assert_eq!(run.copy_skew, CopySkew::NotApplicable);
    assert_eq!(run.channels[0].frames[i].copy_skew_ns, None);
    assert_eq!(copy_sn_warnings(&run), []);
}

#[test]
fn neighbouring_frames_that_share_an_identification_are_not_paired() {
    // as the board sends: VL 16's frames 2m and 2m + 1 carry one identification; B loses frame
    // 20 and A frame 21, so A's 20 and B's 21 are left over, one BAG apart
    let mut raw = a_and_b(3_500);
    for r in &mut raw {
        share_ids(r, 0x10);
    }
    for (r, n) in [(1, 20), (0, 21)] {
        let lost = vl16(&raw[r], n);
        raw[r].stamps.remove(lost);
        raw[r].ranges.remove(lost);
    }
    let run = build(raw);
    assert_eq!(measured(&run), (FRAMES - 2, 0, Some(3_500)));
    assert_eq!(copy_sn_warnings(&run), []);
    assert_eq!(run.count(WarningKind::CopyMissing), 2);
}

/// [`a_and_b`] with VL 16's frames sharing identifications as the board sends them
/// ([`share_ids`]), and A's frames of VL 16 from `from` on (as many as `sns`) given `sns`, each
/// added to the frame's SN; the index of A's frame `from`.
fn shared_ids_with_sns(skew: i64, from: usize, sns: &[i16]) -> (Vec<RawChannel>, usize) {
    let mut raw = a_and_b(skew);
    for r in &mut raw {
        share_ids(r, 0x10);
    }
    for (n, by) in (from..).zip(sns) {
        let i = vl16(&raw[0], n);
        let sn = i16::from(sn_at(&raw[0], i)) + by;
        set_sn(&mut raw[0], i, u8::try_from(sn).unwrap());
    }
    let first = vl16(&raw[0], from);
    (raw, first)
}

#[test]
fn an_sn_swap_inside_a_shared_identification_pairs_the_copies_a_bag_apart() {
    // A's frames 20 and 21 of VL 16 carry one identification and swap their SNs: each has the SN
    // and identification of the other's copy on B, a BAG away, and pairs with it by SN. The swap
    // shows as copy_skew a BAG apart, not as copy_sn_differs; the SN check still rejects A's
    // frame 21, and A's frame 21 is matched as a stray copy
    for skew in [0, 3_500] {
        let (raw, i) = shared_ids_with_sns(skew, 20, &[1, -1]);
        let j = vl16(&raw[0], 21);
        assert_eq!(id_at(&raw[0], i), id_at(&raw[0], j));
        let run = build(raw);
        assert_eq!(
            kinds(&run),
            [("copy_skew", 2), ("late", 1), ("sn_rejected", 1)],
            "{skew} ns"
        );
        assert_eq!(measured(&run).0, FRAMES, "{skew} ns");
        let a = &run.channels[0].frames;
        assert_eq!(a[i].copy_skew_ns, Some(4_000_000 + skew), "{skew} ns");
        assert_eq!(a[j].copy_skew_ns, Some(skew - 4_000_000), "{skew} ns");
        assert_eq!(sn_warned(&run), [(Some(0), Some(idx32(j)))], "{skew} ns");
        let late = run.warnings.iter().find(|w| w.kind == WarningKind::Late);
        assert_eq!(
            late.map(|w| (w.channel, w.frame)),
            Some((Some(0), Some(idx32(j))))
        );
        assert_eq!(copy_sn_warnings(&run), [], "{skew} ns");
    }
}

#[test]
fn sns_one_ahead_on_one_network_with_shared_identifications_pair_copies_a_bag_apart() {
    // A's SNs of VL 16 one ahead from frame 20 to 29: frame 2m carries the SN and identification
    // of B's frame 2m + 1, a BAG away, and pairs with it by SN; frame 2m + 1 has no copy. The
    // shift shows as copy_skew a BAG apart, not as copy_sn_differs; the SN check rejects A's
    // frame 30, which steps back to frame 29's SN
    for skew in [0, 3_500] {
        let (raw, _) = shared_ids_with_sns(skew, 20, &[1; 10]);
        let a: Vec<usize> = (20..31).map(|n| vl16(&raw[0], n)).collect();
        let run = build(raw);
        assert_eq!(
            kinds(&run),
            [
                ("copy_missing", 1),
                ("copy_skew", 5),
                ("sn_rejected", 1),
                ("unmatched", 1)
            ],
            "{skew} ns"
        );
        assert_eq!(
            measured(&run),
            (FRAMES - 5, 5, Some(4_000_000 + skew)),
            "{skew} ns"
        );
        for (m, &i) in a[..10].iter().enumerate() {
            let want = (m % 2 == 0).then_some(4_000_000 + skew);
            assert_eq!(run.channels[0].frames[i].copy_skew_ns, want, "{skew} ns");
        }
        assert_eq!(
            sn_warned(&run),
            [(Some(0), Some(idx32(a[10])))],
            "{skew} ns"
        );
        assert_eq!(copy_sn_warnings(&run), [], "{skew} ns");
    }
}

#[test]
fn an_sn_swap_inside_a_shared_identification_is_not_paired_without_a_table() {
    // no table, no BAG: nothing is paired, as before the pairing by identification
    let (raw, i) = shared_ids_with_sns(0, 20, &[1, -1]);
    let run = Run::build(meta(), None, raw);
    assert_eq!(run.copy_skew, CopySkew::NotApplicable);
    assert_eq!(run.channels[0].frames[i].copy_skew_ns, None);
    assert_eq!(run.count(WarningKind::CopySkew), 0);
    assert_eq!(copy_sn_warnings(&run), []);
}

#[test]
fn copy_skew_stray_copy_keeps_its_slot_with_shared_identifications() {
    // as the board sends, VL 16's frames 2m and 2m + 1 carry one identification: a copy more than
    // half the BAG (2 ms) late pairs with its twin by SN, which matches it as a stray copy, and
    // not with its neighbour's copy by identification
    let t = two_vls(0x03);
    let mut raw = on_schedule(&t, DELAY);
    for r in &mut raw {
        share_ids(r, 0x10);
    }
    for c in 0..2 {
        // VL 16's frames 0 to 2 and 32
        for k in [0, 2, 3, 48] {
            let r = &raw[c];
            let next_sn = r.data[r.ranges[k].end - 1] + 1;
            for by in [2_500_000, 5_500_000] {
                let psn = (by == 5_500_000).then_some(next_sn);
                assert_late_copy_differs(&t, &raw, None, (c, k, by), psn);
            }
        }
    }
}

/// The warnings of `run`, counted by kind, in the order of their keys.
fn kinds(run: &Run) -> Vec<(&'static str, usize)> {
    let mut by_kind = std::collections::BTreeMap::new();
    for w in &run.warnings {
        *by_kind.entry(w.kind.key()).or_insert(0) += 1;
    }
    by_kind.into_iter().collect()
}

#[test]
fn a_stretch_of_late_copies_with_shared_identifications_pairs_each_with_its_twin() {
    // one VL of BAG 1 ms, frames 2m and 2m + 1 with one identification as the board sends them;
    // B's frames 100 to 109 0.6 ms late, past half the BAG: each pairs with its own copy by SN,
    // not with its neighbour's copy by identification
    let t = one_vl();
    let mut raw = on_schedule(&t, DELAY);
    for r in &mut raw {
        share_ids(r, 0x10);
    }
    for stamp in &mut raw[1].stamps[100..110] {
        *stamp += 600_000;
    }
    let run = build_run(&t, raw, None);
    // the only VL of the channel moved: its first late frame is the new reference
    assert_eq!(kinds(&run), [("copy_skew", 10), ("late", 1)]);
    assert_eq!(measured(&run), (4 * 128, 10, Some(DELAY + 600_000)));
}

#[test]
fn a_stretch_of_late_copies_of_a_vl_with_shared_identifications_pairs_each_with_its_twin() {
    // VL 16 (BAG 4 ms) with shared identifications, B's frames 20 to 29 2.5 ms late
    let mut raw = a_and_b(0);
    for r in &mut raw {
        share_ids(r, 0x10);
    }
    for n in 20..30 {
        let i = vl16(&raw[1], n);
        raw[1].stamps[i] += 2_500_000;
    }
    let run = build(raw);
    assert_eq!(kinds(&run), [("copy_skew", 10), ("late", 10)]);
    assert_eq!(measured(&run), (FRAMES, 10, Some(2_500_000)));
}

#[test]
fn copy_sn_differs_is_not_measured_without_the_clock_offsets() {
    let (mut raw, i) = repeated_on_a(0, 21);
    for r in &mut raw {
        r.clock = None;
    }
    let run = build(raw);
    assert_eq!(run.copy_skew, CopySkew::NoClocks);
    assert_eq!(run.channels[0].frames[i].copy_skew_ns, None);
    assert_eq!(copy_sn_warnings(&run), []);
    // the SN check needs no clocks: A's repeated SN is still rejected
    assert_eq!(sn_warned(&run), [(Some(0), Some(idx32(i)))]);
}

#[test]
fn copy_sn_pairs_by_sn_first() {
    // A's frame 20 has its copy on B 4.5 ms later, and a frame of B with its identification but
    // another SN 0.5 ms nearer: B's frame 21, given frame 20's identification, as is A's frame
    // 21, with an SN of its own on each network. The SN pairs A's and B's frame 20; frame 21
    // pairs by identification.
    let mut raw = a_and_b(0);
    let (n20, n21) = (vl16(&raw[0], 20), vl16(&raw[0], 21));
    let id = u16::from(sn_at(&raw[0], n20));
    raw[1].stamps[n20] += 4_500_000;
    for (r, sn) in raw.iter_mut().zip([200, 201]) {
        set_id(r, n21, id);
        set_sn(r, n21, sn);
    }
    let run = build(raw);
    let at = |c: usize, sn: u8| {
        let frames = &run.channels[c].frames;
        let i = frames.iter().position(|f| (f.vl, f.sn) == (0x10, sn));
        i.expect("the frame")
    };
    let sn20 = run.channels[0].frames[n20].sn;
    assert_eq!(run.channels[0].frames[n20].copy_skew_ns, Some(4_500_000));
    assert_eq!(
        run.channels[1].frames[at(1, sn20)].copy_skew_ns,
        Some(4_500_000)
    );
    let (a21, b21) = (at(0, 200), at(1, 201));
    assert_eq!(run.channels[0].frames[a21].copy_skew_ns, Some(0));
    assert_eq!(copy_sn_warnings(&run), [differs(&run, 0, a21, b21)]);
}

/// One VL sent every 1 ms on both networks, 4 periods, every frame on its schedule, the offsets
/// of both clocks known; B 3.5 us after A. Its BAG is 2 ms, so that copies 0.9 ms apart can pair
/// by identification.
fn every_1ms() -> (Table, Vec<RawChannel>) {
    let entries: Vec<(u32, u16)> = (0..128).map(|k| (k * 1000, 0)).collect();
    let t = table(&[(0x10, 2, 0x03)], &entries);
    let raw = [(SRC_NET_A, 0), (SRC_NET_B, 3_500)].map(|(src, t0)| {
        let mut raw = frames_of(&t, 4, src, t0, 20.0, 1, all);
        raw.clock = Some(clock(0));
        raw
    });
    (t, raw.into())
}

#[test]
fn a_far_apart_pair_by_identification_warns_and_stays_where_it_is() {
    // B's frame K 900 us late; A's frame K paired with it by SN, by identification only, or
    // not at all
    const K: usize = 2 * 128 + 7;
    let meta = Meta {
        lb_a_ns: Some(38_000),
        lb_b_ns: Some(38_000),
        ..Meta::default()
    };
    let (t, on_time) = every_1ms();
    let run_with = |edit: &dyn Fn(&mut RawChannel)| {
        let mut raw = on_time.clone();
        raw[1].stamps[K] += 900_000;
        edit(&mut raw[0]);
        Run::build(meta.clone(), Some(t.clone()), raw)
    };
    let own = Run::build(meta.clone(), Some(t.clone()), on_time.clone()).channels[1].frames[K].slot;
    assert!(own.is_some());
    let by_sn = run_with(&|_| {});
    let by_id = run_with(&|a| set_sn(a, K, sn_at(a, K - 1)));
    let none = run_with(&|a| {
        set_sn(a, K, sn_at(a, K - 1));
        set_id(a, K, 9_999);
    });
    // the frame stays at K: the next one is 100 us after it
    let b = |run: &Run| run.channels[1].frames[K].slot;
    assert_eq!(by_id.channels[1].frames[K].copy_skew_ns, Some(903_500));
    let skew = |run: &Run| {
        let ws = run
            .warnings
            .iter()
            .filter(|w| w.kind == WarningKind::CopySkew);
        ws.map(|w| (w.channel, w.frame, w.other))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        skew(&by_id),
        [(Some(1), Some(idx32(K)), Some((0, idx32(K))))]
    );
    assert_eq!(copy_sn_warnings(&by_id), [differs(&by_id, 1, K, K)]);
    // its SN tells its slot, whatever it pairs with
    for (run, what) in [
        (&by_sn, "by SN"),
        (&by_id, "by identification"),
        (&none, "no pair"),
    ] {
        assert_eq!(b(run), own, "{what}");
    }
}

#[test]
fn a_stray_copy_paired_by_identification_moves_no_other_frame() {
    // B's copy of frame K is 300 us early, on time for no slot, and A's copy has another SN: they
    // pair by identification alone. B's copy is the stray one, matched at its twin's time; it
    // neither tilts B's line nor makes B's other frames late
    const K: usize = 200;
    let t = one_vl();
    let mut raw = on_schedule(&t, DELAY);
    raw[1].stamps[K] -= 300_000;
    let sn = sn_at(&raw[0], K);
    set_sn(&mut raw[0], K, sn.wrapping_add(100));
    let run = build_run(&t, raw.clone(), None);
    assert_eq!(
        run.channels[1].frames[K].copy_skew_ns,
        Some(DELAY - 300_000)
    );
    assert_eq!(copy_sn_warnings(&run).len(), 1);
    let late = run.warnings.iter().filter(|w| w.kind == WarningKind::Late);
    assert_eq!(late.count(), 0, "{:?}", run.warnings);
    let [a, b] = [0, 1].map(|c: usize| run.channels[c].fit.expect("a fit"));
    assert_eq!(a.spread_ns, b.spread_ns);
    assert!((a.drift_ppm - b.drift_ppm).abs() < 1e-6, "{a:?} {b:?}");
    // B's copy is in the slot of its twin
    assert_eq!(
        run.channels[1].frames[K].slot,
        run.channels[0].frames[K].slot
    );
}
