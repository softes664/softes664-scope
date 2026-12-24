// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
use super::*;
use crate::query;

/// Errors of the two port clocks, ns.
const ERR_A: i64 = 200;
const ERR_B: i64 = 300;

pub(super) fn clock(error_ns: i64) -> ClockOffset {
    ClockOffset {
        offset_ns: 0,
        error_ns,
    }
}

/// 4 periods of [`two_vls`] on A and B, B `skew` ns after A, the offsets of both clocks known.
pub(super) fn a_and_b(skew: i64) -> Vec<RawChannel> {
    let t = two_vls(0x03);
    let mut a = frames_of(&t, 4, SRC_NET_A, 0, 0.0, 1, all);
    let mut b = frames_of(&t, 4, SRC_NET_B, skew, 0.0, 1, all);
    a.clock = Some(clock(ERR_A));
    b.clock = Some(clock(ERR_B));
    vec![a, b]
}

/// Frames of one channel of [`a_and_b`].
pub(super) const FRAMES: usize = 4 * 48;

pub(super) fn build(raw: Vec<RawChannel>) -> Run {
    Run::build(meta(), Some(two_vls(0x03)), raw)
}

/// `(pairs, pairs over the limit, max_ns)` of a measured run.
pub(super) fn measured(run: &Run) -> (usize, usize, Option<i64>) {
    match run.copy_skew {
        CopySkew::Measured { pairs, max_ns, .. } => {
            (pairs, run.count(WarningKind::CopySkew), max_ns)
        }
        other => panic!("not measured: {other:?}"),
    }
}

pub(super) fn skew_warnings(run: &Run) -> Vec<Warning> {
    let mut ws = run.warnings.clone();
    ws.retain(|w| w.kind == WarningKind::CopySkew);
    ws
}

/// The skew of every frame of channel `c`.
fn skews(run: &Run, c: usize) -> Vec<Option<i64>> {
    run.channels[c]
        .frames
        .iter()
        .map(|f| f.copy_skew_ns)
        .collect()
}

#[test]
fn copy_skew_is_b_minus_a_in_both_copies() {
    for skew in [3_500, 0, -3_500] {
        let run = build(a_and_b(skew));
        assert_eq!(
            run.copy_skew,
            CopySkew::Measured {
                channels: [0, 1],
                error_ns: ERR_A + ERR_B,
                pairs: FRAMES,
                max_ns: Some(skew),
            }
        );
        for c in 0..2 {
            assert_eq!(skews(&run, c), vec![Some(skew); FRAMES], "channel {c}");
        }
    }
}

#[test]
fn copy_skew_does_not_depend_on_the_order_of_the_interfaces() {
    for late in [0, 1] {
        let mut raw = a_and_b(3_500);
        raw[late].stamps[5] += 2_500_000;
        let run = build(raw.clone());
        assert_eq!(skew_warnings(&run).len(), 1);
        raw.reverse();
        assert_eq!(build(raw), run, "a late copy on channel {late}");
    }
}

#[test]
fn copy_skew_is_measured_on_the_common_clock() {
    let mut raw = a_and_b(3_500 + 2 * MS);
    raw[1].clock = Some(ClockOffset {
        offset_ns: 2 * MS,
        error_ns: ERR_B,
    });
    assert_eq!(measured(&build(raw)), (FRAMES, 0, Some(3_500)));
}

#[test]
fn copy_skew_max_is_the_pair_farthest_apart_in_either_direction() {
    let mut raw = a_and_b(3_500);
    raw[1].stamps[5] += 4_000;
    raw[1].stamps[9] -= 20_000;
    assert_eq!(measured(&build(raw)), (FRAMES, 0, Some(-16_500)));
}

#[test]
fn copy_skew_over_the_limit_warns_on_the_later_copy() {
    // the late copy is on channel `late`; both copies are frame 5 of their channel
    for (late, net, sign) in [(0, Net::A, -1), (1, Net::B, 1)] {
        let late_by = |ns: i64| {
            let mut raw = a_and_b(0);
            raw[late].stamps[5] += ns;
            build(raw)
        };
        let at_limit = late_by(MAX_COPY_SKEW_NS);
        assert_eq!(
            measured(&at_limit),
            (FRAMES, 0, Some(sign * MAX_COPY_SKEW_NS))
        );
        assert_eq!(skew_warnings(&at_limit), vec![], "{net:?} at the limit");

        let over = late_by(MAX_COPY_SKEW_NS + 1);
        assert_eq!(measured(&over), (FRAMES, 1, Some(sign * 500_001)));
        let t = over.channels[late].frames[5].t_ns;
        assert_eq!(
            skew_warnings(&over),
            vec![Warning {
                other: Some((1 - late, 5)),
                ..Warning::at(WarningKind::CopySkew, net, late, t, Some(5))
            }],
            "{net:?} over the limit"
        );
    }
}

#[test]
fn copy_skew_warnings_are_in_time_order_with_the_others() {
    let mut raw = a_and_b(0);
    raw[1].stamps[5] += 600_000;
    raw[1].stamps[90] += 600_000;
    let run = build(raw);
    assert_eq!(skew_warnings(&run).len(), 2);
    let timed: Vec<i64> = run
        .warnings
        .iter()
        .filter(|w| w.channel.is_some())
        .map(|w| w.t_ns)
        .collect();
    assert!(timed.is_sorted(), "{timed:?}");
}

#[test]
fn copy_skew_of_a_lost_copy_pairs_nothing() {
    let t = two_vls(0x03);
    let mut raw = a_and_b(3_500);
    raw[1] = frames_of(&t, 4, SRC_NET_B, 3_500, 0.0, 1, |p, k| (p, k) != (1, 7));
    raw[1].clock = Some(clock(ERR_B));
    let run = build(raw);
    assert_eq!(measured(&run), (FRAMES - 1, 0, Some(3_500)));
    let mut want = vec![Some(3_500); FRAMES];
    want[48 + 7] = None;
    assert_eq!(skews(&run, 0), want);
}

#[test]
fn copy_skew_pairs_copies_up_to_100_ms_apart() {
    for (apart, pairs) in [(100 * MS, FRAMES), (100 * MS + 1, FRAMES - 1)] {
        let mut raw = a_and_b(0);
        raw[1].stamps[5] += apart;
        assert_eq!(measured(&build(raw)).0, pairs, "{apart} ns");
    }
}

#[test]
fn copy_skew_of_a_repeated_frame_pairs_the_nearest_only() {
    for c in 0..2 {
        let mut raw = a_and_b(3_500);
        let bytes = raw[c].data[raw[c].ranges[5].clone()].to_vec();
        let again = raw[c].stamps[5] + 50 * MS;
        raw[c].push(again, &bytes);
        let run = build(raw);
        assert_eq!(measured(&run), (FRAMES, 0, Some(3_500)), "channel {c}");
        let unpaired = skews(&run, c).iter().filter(|s| s.is_none()).count();
        assert_eq!(unpaired, 1, "channel {c}");
    }
}

#[test]
fn copy_skew_needs_the_same_identification_and_fragment_offset() {
    // the first byte of each field in the frame: the IPv4 header starts at byte 14
    for (field, at) in [("identification", 14 + 4), ("fragment offset", 14 + 7)] {
        let mut raw = a_and_b(0);
        let range = raw[1].ranges[5].clone();
        let bytes = &mut raw[1].data[range];
        bytes[at] ^= 1;
        set_ip_checksum(bytes);
        assert_eq!(measured(&build(raw)).0, FRAMES - 1, "{field}");
    }
}

#[test]
fn copy_skew_never_pairs_two_sn_cycles() {
    // 8 periods of BAG 1 ms: 1024 frames, 4 SN cycles of 255 frames; B one whole cycle late, so
    // that each B frame is at the time of the A frame with its SN in the next cycle
    let entries: Vec<(u32, u16)> = (0..128).map(|k| (k * 1000, 0)).collect();
    let t = table(&[(0x10, 1, 0x03)], &entries);
    let with_running_id = |src, t0| {
        let mut raw = frames_of(&t, 8, src, t0, 0.0, 1, all);
        for i in 0..raw.ranges.len() {
            set_id(&mut raw, i, u16::try_from(i).unwrap());
        }
        raw.clock = Some(clock(0));
        raw
    };
    let run = |t0| {
        let raw = vec![
            with_running_id(SRC_NET_A, 0),
            with_running_id(SRC_NET_B, t0),
        ];
        Run::build(meta(), Some(t.clone()), raw)
    };
    assert_eq!(measured(&run(0)), (1024, 0, Some(0)));
    let late = run(255 * MS);
    assert_eq!(measured(&late), (0, 0, None));
    assert_eq!(skews(&late, 1), vec![None; 1024]);
}

#[test]
fn copy_skew_leaves_out_frames_sent_by_the_host() {
    let mut raw = a_and_b(0);
    let src = raw[1].ranges[0].start + 6;
    raw[1].mac = raw[1].data[src..src + 6].try_into().ok();
    let run = build(raw);
    assert!(run.channels[1].frames.iter().all(|f| f.from_host));
    assert_eq!(measured(&run), (0, 0, None));
}

#[test]
fn copy_skew_is_measured_on_the_vls_of_both_networks_only() {
    let mut t = two_vls(0x03);
    t.vls[1].networks = 0x01;
    let run = Run::build(meta(), Some(t), a_and_b(3_500));
    assert_eq!(measured(&run), (4 * 32, 0, Some(3_500)));
    for f in &run.channels[0].frames {
        assert_eq!(f.copy_skew_ns.is_some(), f.vl == 0x10, "VL {}", f.vl);
    }
}

#[test]
fn copy_skew_leaves_out_a_vl_the_table_does_not_send() {
    let received: fn(&mut Table) = |t| t.vls[1].dir = 0;
    let without_entries: fn(&mut Table) = |t| t.entries.retain(|e| e.vl != 1);
    for not_sent in [received, without_entries] {
        let mut raw = a_and_b(0);
        delay_vl(&mut raw[1], 0x20, 600_000);
        let mut t = two_vls(0x03);
        not_sent(&mut t);
        let run = Run::build(meta(), Some(t.clone()), raw.clone());
        assert_eq!(measured(&run), (4 * 32, 0, Some(0)));
        assert_eq!(skew_warnings(&run), vec![]);
        // the VL that is sent goes to A only: nothing to compare
        t.vls[0].networks = 0x01;
        let run = Run::build(meta(), Some(t), raw);
        assert_eq!(run.copy_skew, CopySkew::NotApplicable);
    }
}

/// The first `n` frames of `ch` as another capture port of its network.
fn poor_port(ch: &RawChannel, n: usize) -> RawChannel {
    let mut out = ch.clone();
    out.iface = "poor".to_owned();
    out.stamps.truncate(n);
    out.ranges.truncate(n);
    out.clock = Some(clock(1_000));
    out
}

#[test]
fn copy_skew_takes_the_channel_with_the_most_frames_of_each_network() {
    let all_of = |raw: Vec<RawChannel>| {
        let run = build(raw);
        let CopySkew::Measured { channels, .. } = run.copy_skew else {
            panic!("{:?}", run.copy_skew);
        };
        assert_eq!(measured(&run), (FRAMES, 1, Some(800_000)));
        channels.map(|c| run.channels[c].iface.clone())
    };
    let mut raw = a_and_b(0);
    raw[1].stamps[90] += 800_000;
    for n in [1, 60] {
        // a poor port of A, of B, and of both, each before the good one
        for (a, b) in [(true, false), (false, true), (true, true)] {
            let mut raw = raw.clone();
            let poor = [(a, poor_port(&raw[0], n)), (b, poor_port(&raw[1], n))];
            raw.splice(0..0, poor.into_iter().filter(|p| p.0).map(|p| p.1));
            assert_eq!(all_of(raw), ["eth0", "eth1"], "{n} frames, {a} {b}");
        }
    }
    // as many frames on two ports: the first one
    let mut equal = raw[0].clone();
    equal.iface = "eth2".to_owned();
    raw.insert(1, equal);
    assert_eq!(all_of(raw), ["eth0", "eth1"]);
}

#[test]
fn copy_skew_passes_over_an_idle_channel() {
    let mut raw = a_and_b(3_500);
    let mut idle = RawChannel::new("eth2", Some(Net::A));
    idle.clock = Some(clock(1_000));
    raw.insert(0, idle);
    let run = build(raw);
    assert_eq!(
        run.copy_skew,
        CopySkew::Measured {
            channels: [1, 2],
            error_ns: ERR_A + ERR_B,
            pairs: FRAMES,
            max_ns: Some(3_500),
        }
    );
    assert_eq!(skews(&run, 1), vec![Some(3_500); FRAMES]);
}

#[test]
fn copy_skew_of_a_dead_link_is_measured_without_pairs() {
    let mut raw = a_and_b(0);
    raw[1] = RawChannel::new("eth1", Some(Net::B));
    raw[1].clock = Some(clock(ERR_B));
    assert_eq!(measured(&build(raw)), (0, 0, None));
}

#[test]
fn copy_skew_is_not_measured_without_the_clock_offsets() {
    for known in [[false, false], [true, false], [false, true]] {
        for skew in [0, 2 * MS] {
            let mut raw = a_and_b(skew);
            for (r, known) in raw.iter_mut().zip(known) {
                r.clock = r.clock.filter(|_| known);
            }
            let run = build(raw);
            assert_eq!(run.copy_skew, CopySkew::NoClocks, "{known:?}");
            assert_eq!(skew_warnings(&run), vec![], "{known:?}");
            assert_eq!(skews(&run, 0), vec![None; FRAMES], "{known:?}");
        }
    }
}

#[test]
fn copy_skew_is_not_applicable_without_two_networks() {
    let with_clocks = || a_and_b(2 * MS);
    let no_clocks = || {
        let mut raw = with_clocks();
        for r in &mut raw {
            r.clock = None;
        }
        raw
    };
    for raw in [with_clocks(), no_clocks()] {
        let one_network = build(vec![raw[0].clone()]);
        let no_table = Run::build(meta(), None, raw.clone());
        let vls_on_a_only = Run::build(meta(), Some(two_vls(0x01)), raw);
        for run in [one_network, no_table, vls_on_a_only] {
            assert_eq!(run.copy_skew, CopySkew::NotApplicable);
            assert_eq!(skew_warnings(&run), vec![]);
            assert_eq!(skews(&run, 0), vec![None; FRAMES]);
        }
    }
    assert_eq!(build(vec![]).copy_skew, CopySkew::NotApplicable);
}

#[test]
fn copy_skew_query_finds_the_later_copy() {
    let mut raw = a_and_b(0);
    raw[1].stamps[5] += 600_000;
    let run = build(raw);
    let q = query::parse("warn copy_skew").expect("a key of `warn`");
    let t_ns = run.channels[1].frames[5].t_ns;
    assert_eq!(
        query::find(&run, &q).expect("finds"),
        vec![query::Target::Frame {
            channel: 1,
            frame: 5,
            t_ns,
        }]
    );
}
