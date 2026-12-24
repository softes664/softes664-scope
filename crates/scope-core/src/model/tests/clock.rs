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
        error_ns: 0,
    }
}

/// 4 periods of [`two_vls`] on A and B, B's port clock `ahead` ns ahead; no offsets given.
fn a_and_b(ahead: i64) -> Vec<RawChannel> {
    let t = two_vls(0x03);
    vec![
        frames_of(&t, 4, SRC_NET_A, 0, 0.0, 1, all),
        frames_of(&t, 4, SRC_NET_B, DELAY + ahead, 0.0, 1, all),
    ]
}

fn build(raw: Vec<RawChannel>) -> Run {
    Run::build(meta(), Some(two_vls(0x03)), raw)
}

/// An ARP frame from `src`.
fn arp(src: [u8; 6]) -> Vec<u8> {
    let mut f = vec![0xff; 6];
    f.extend_from_slice(&src);
    f.extend_from_slice(&[0x08, 0x06]);
    f.resize(60, 0);
    f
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
    let mut run = build(raw);
    // the skew of the copies is measured with the offsets only (`skew.rs`); all else is the same
    for f in run.channels.iter_mut().flat_map(|c| &mut c.frames) {
        assert_eq!(f.copy_skew_ns.take(), Some(DELAY));
    }
    assert_eq!(run.channels[0], same_clock.channels[0]);
    assert_eq!(run.channels[1].frames, same_clock.channels[1].frames);
    assert_eq!(run.channels[1].vls, same_clock.channels[1].vls);
    assert_eq!(run.channels[1].frames[0].t_ns, DELAY);
    assert_eq!(run.warnings, same_clock.warnings);
    assert_invariant(&run);
}

#[test]
fn clock_offset_leaves_the_fit_on_the_ports_own_clock() {
    let mut raw = a_and_b(AHEAD);
    raw[0].clock = Some(clock(0));
    raw[1].clock = Some(clock(AHEAD));
    let run = build(raw);
    let offset = |c: usize| run.channels[c].fit.expect("a fit").offset_ns;
    assert_eq!(offset(0), 0);
    assert_eq!(offset(1), DELAY + AHEAD);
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
        assert_eq!(run.count(WarningKind::StampsDropped { n: 1 }), 1);
    }
}

#[test]
fn clock_offset_out_of_range_drops_the_frames_without_wrapping() {
    for offset in [i64::MAX, i64::MAX - 1, i64::MIN] {
        // B's stamps on both sides of 0, so one of them would wrap with either sign
        let mut raw = a_and_b(-200 * MS);
        let n = raw[1].stamps.len() as u64;
        raw[0].clock = Some(clock(0));
        raw[1].clock = Some(clock(offset));
        let run = build(raw);
        assert_eq!(
            run.count(WarningKind::StampsDropped { n }),
            1,
            "offset {offset}"
        );
        assert!(run.channels[1].frames.is_empty(), "offset {offset}");
        assert!(!run.channels[0].frames.is_empty(), "offset {offset}");
    }
}
