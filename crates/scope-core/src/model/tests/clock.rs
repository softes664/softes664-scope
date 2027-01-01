// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
use super::*;

/// B's real delay after A, ns.
const DELAY: i64 = 30_000;
/// B's port clock minus A's, ns.
const AHEAD: i64 = 3 * MS;

const HOST: [u8; 6] = [0x02, 0x11, 0x22, 0x33, 0x44, 0x55];

fn clock(offset_ns: i64) -> ClockOffset {
    ClockOffset {
        offset_ns,
        error_ns: Some(0),
    }
}

/// 4 periods of [`two_vls`] on A and B, B's port clock `ahead` ns ahead; no offsets given.
fn a_and_b(ahead: i64) -> Vec<RawChannel> {
    let t = two_vls(0x03);
    vec![
        frames_of(&t, 4, SRC_NET_A, 0, all),
        frames_of(&t, 4, SRC_NET_B, DELAY + ahead, all),
    ]
}

fn build(raw: Vec<RawChannel>) -> Run {
    Run::build(meta(), Some(two_vls(0x03)), raw)
}

fn left_out(n: u64) -> Fact {
    Fact::of_run(FactKind::StampsDropped { n })
}

/// Time of the only ARP frame on B, ns.
fn arp_time(run: &Run) -> i64 {
    let arps: Vec<&Frame> = run.channels[1]
        .frames
        .iter()
        .filter(|f| f.kind == FrameKind::Other(Proto::Arp))
        .collect();
    assert_eq!(arps.len(), 1);
    arps[0].t_ns
}

#[test]
fn clock_offset_puts_both_channels_on_one_time_base() {
    let same_clock = build(a_and_b(0));
    let mut raw = a_and_b(AHEAD);
    raw[0].clock = Some(clock(0));
    raw[1].clock = Some(clock(AHEAD));
    let run = build(raw);
    assert_eq!(run.channels[0], same_clock.channels[0]);
    assert_eq!(run.channels[1].frames, same_clock.channels[1].frames);
    assert_eq!(run.channels[1].vls, same_clock.channels[1].vls);
    assert_eq!(run.channels[1].frames[0].t_ns, DELAY);
    let apart = FactKind::ClocksApart;
    assert_eq!(same_clock.facts, [Fact::of_run(apart)]);
    assert_eq!(run.facts, []);
    assert_eq!(same_clock.aligned, None);
    assert_eq!(run.aligned, Some(Aligned { error_ns: Some(0) }));
}

#[test]
fn clock_offset_of_only_one_channel_is_not_used() {
    let plain = build(a_and_b(AHEAD));
    assert_eq!(plain.channels[1].frames[0].t_ns, DELAY + AHEAD);
    for c in 0..2 {
        let mut raw = a_and_b(AHEAD);
        raw[c].clock = Some(clock(AHEAD));
        assert_eq!(build(raw), plain, "only channel {c} has an offset");
    }
}

#[test]
fn clock_offset_does_not_move_frames_sent_by_the_host() {
    let with_mac = |mac| {
        let mut raw = a_and_b(AHEAD);
        raw[0].clock = Some(clock(0));
        raw[1].clock = Some(clock(AHEAD));
        raw[1].mac = mac;
        raw[1].push(50 * MS, &arp(HOST));
        build(raw)
    };
    let known = with_mac(Some(HOST));
    assert_eq!(arp_time(&known), 50 * MS);
    assert_eq!(known.channels[1].frames[0].t_ns, DELAY, "the board's frame");
    // without the port's MAC no frame is known as the host's
    assert_eq!(arp_time(&with_mac(None)), 50 * MS - AHEAD);
}

#[test]
fn clock_offset_does_not_wrap_a_corrupt_stamp_into_range() {
    // i64::MAX − i64::MIN wraps to −1, a plausible time
    for (stamp, offset) in [(i64::MAX, i64::MIN), (i64::MIN, i64::MAX)] {
        let mut raw = a_and_b(0);
        raw[0].clock = Some(clock(0));
        raw[1].clock = Some(clock(offset));
        raw[1].stamps = vec![stamp];
        raw[1].ranges.truncate(1);
        let run = build(raw);
        assert!(run.channels[1].frames.is_empty(), "{stamp} − {offset}");
        assert_eq!(run.facts, [left_out(1)]);
    }
}

#[test]
fn an_offset_that_moves_a_frame_to_an_impossible_time_is_none() {
    // the stamps of a capture of 2026, and an offset by a note with a digit too many
    let now = 1_798_280_100_000_000_000;
    // B's stamps on both sides of 0, so one of them would wrap with either sign
    for (ahead, offsets) in [
        (-200 * MS, &[i64::MAX, i64::MAX - 1, i64::MIN][..]),
        (now, &[4_500_000_000_000_000_000]),
    ] {
        let plain = build(a_and_b(ahead));
        for &offset in offsets {
            let mut raw = a_and_b(ahead);
            raw[0].clock = Some(clock(0));
            raw[1].clock = Some(clock(offset));
            assert_eq!(build(raw), plain, "offset {offset}");
        }
        assert_eq!(plain.facts, [Fact::of_run(FactKind::ClocksApart)]);
        assert_eq!(plain.aligned, None);
    }
}

#[test]
fn an_offset_is_used_whatever_its_error_and_the_error_is_told() {
    let with_errors = |errors: [Option<i64>; 2]| {
        let mut raw = a_and_b(AHEAD);
        for (r, (offset_ns, error_ns)) in raw.iter_mut().zip([0, AHEAD].into_iter().zip(errors)) {
            r.clock = Some(ClockOffset {
                offset_ns,
                error_ns,
            });
        }
        build(raw)
    };
    for (errors, largest, text) in [
        ([Some(0), Some(120)], Some(120), "aligned ± 120 ns"),
        ([Some(9), Some(7)], Some(9), "aligned ± 9 ns"),
        (
            [Some(0), Some(3 * PERIOD)],
            Some(3 * PERIOD),
            "aligned ± 384.000 000 ms",
        ),
        ([Some(0), None], None, "aligned, error unknown"),
    ] {
        let run = with_errors(errors);
        assert_eq!(run.channels[1].frames[0].t_ns, DELAY, "{text}");
        assert_eq!(run.facts, [], "{text}");
        assert_eq!(run.aligned, Some(Aligned { error_ns: largest }));
        assert_eq!(run.aligned.unwrap().to_string(), text);
    }
}

#[test]
fn clocks_are_told_only_where_a_and_b_have_frames() {
    let mut raw = a_and_b(AHEAD);
    raw[1] = RawChannel::new("eth1", Some(Net::B));
    raw[0].clock = Some(clock(0));
    raw[1].clock = Some(clock(AHEAD));
    let run = build(raw);
    assert_eq!((run.aligned, run.facts), (None, vec![]));
}
