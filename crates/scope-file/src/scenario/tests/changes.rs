// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The faults that a table with several ports, sub-VLs and networks matters to, `repeat`, `silent`,
//! `bytes`, `message` and a `restart` with lost frames; most of them on [`mixed`].

use scope_decode::bytes::{be16, be32};
use scope_decode::frame::{IP_CHECKSUM, IP_TOTAL_LEN, IP_TTL, UDP_CHECKSUM, UDP_LENGTH};

use super::*;
use crate::test_table::{Records, mixed};

const VL33: u16 = 33;
const VL34: u16 = 34;
const VL291: u16 = 291;
/// Indices of the ports of [`mixed`] in its table.
const SAMPLING: usize = 0;
const UNICAST: usize = 1;
const LONG: usize = 2;
const SHORT: usize = 3;
const ONLY_A: usize = 4;
const ONLY_B: usize = 5;

/// The scenario of `periods` periods of `records` at 100 Mb/s with `faults`, its messages numbered.
fn of(records: &Records, periods: u32, faults: Vec<Fault>) -> Scenario {
    Scenario {
        table: records.table(100),
        periods,
        data: Data::Numbered,
        faults,
    }
}

/// The frames of `periods` periods of [`mixed`] with `faults`.
fn run_mixed(periods: u32, faults: Vec<Fault>) -> Frames {
    of(&mixed(), periods, faults).frames().unwrap()
}

/// Checks that `faults` leave no frames of 4 periods of the synth table because of `cause`, which the
/// error tells apart from the number of the fault.
fn refused(faults: Vec<Fault>, cause: Cause) {
    let fault = faults.len() - 1;
    let e = err_of(faults);
    assert_eq!(e, ScenarioError::Fault { fault, cause });
    assert_eq!(e.to_string(), format!("faults[{fault}]: {cause}"));
}

fn err_of(faults: Vec<Fault>) -> ScenarioError {
    scenario(4, faults).frames().unwrap_err()
}

/// The frames that `f` touched, as errors name them, with what was done to them.
fn touched(f: &Frames) -> Vec<(Net, u16, u8, i64, Change)> {
    let touched = f.touched.iter();
    touched
        .map(|t| (t.net, t.vl, t.sn, t.t_ns, t.change))
        .collect()
}

fn repeat(net: Nets, vl: u16, nth: u32, count: u32, ns: i64) -> Fault {
    Fault::Repeat {
        net,
        vl,
        nth,
        count,
        ns,
    }
}

#[test]
fn repeat_sends_the_same_bytes_again() {
    let base = base4();
    let bad = Fault::FcsBad {
        net: Nets::A,
        vl: VL17,
        nth: 21,
    };
    for (nets, of_nets) in [
        (Nets::A, &[Net::A][..]),
        (Nets::Both, &[Net::A, Net::B][..]),
    ] {
        let got = run(vec![bad.clone(), repeat(nets, VL17, 20, 2, 500_000)]);
        assert_rest_same(&base, &got.planned, &[(Net::A, VL17, 21)]);
        let added: Vec<_> = got.planned.iter().filter(|p| p.nth.is_none()).collect();
        let mut want = Vec::new();
        for &net in of_nets {
            for nth in [20, 21] {
                let first = get(&got.planned, net, VL17, nth);
                want.push(Planned {
                    t_ns: first.t_ns + 500_000,
                    nth: None,
                    due_ns: None,
                    ..first.clone()
                });
            }
        }
        assert_eq!(added, want.iter().collect::<Vec<_>>());
        assert_eq!(added.iter().filter(|p| p.bad_fcs).count(), 1);
        assert_eq!(got.planned.len(), base.len() + want.len());
        let by_repeat: Vec<_> = want
            .iter()
            .map(|p| (p.net, p.vl, p.sn(), p.t_ns, Change::Added))
            .collect();
        assert_eq!(touched(&got)[1..], by_repeat);
    }
}

#[test]
fn repeat_is_refused_past_the_latest_time_or_on_another_frame() {
    let far = repeat(Nets::A, VL17, 20, 1, i64::MAX);
    refused(vec![far], Cause::Field("ns"));
    refused(vec![repeat(Nets::A, VL17, 20, 0, 1)], Cause::Field("count"));
    let (net, vl, nth) = (Net::A, VL17, 64);
    refused(
        vec![repeat(Nets::A, VL17, 63, 2, 500_000)],
        Cause::NoFrame { net, vl, nth },
    );
    // VL 17's frame 20 is at 162 ms: both frames are named, the second one without a place
    let e = err_of(vec![repeat(Nets::A, VL17, 20, 1, 1_000)]);
    let named = |nth, t_ns| Named { vl, nth, t_ns };
    let (first, next) = (named(Some(20), 162_000_000), named(None, 162_001_000));
    assert_eq!(e, ScenarioError::Overlap { net, first, next });
    let text = e.to_string();
    assert!(text.contains("frame 20 of VL 17 at 162000000 ns"), "{text}");
    assert!(text.contains("a frame of VL 17 at 162001000 ns"), "{text}");
}

fn silent(net: Nets, from_ns: i64, to_ns: i64) -> Fault {
    Fault::Silent {
        net,
        from_ns,
        to_ns,
    }
}

#[test]
fn silent_leaves_out_the_frames_that_begin_in_its_time() {
    let base = base4();
    // frames of VL 19 are at 160 and 164 ms, frame 20 of VL 17 between them
    for (from_ns, to_ns, gone) in [
        (
            160_000_000,
            164_000_000,
            &[(VL19, 40), (VL17, 20), (VL18, 10)][..],
        ),
        (160_000_001, 162_000_000, &[]),
        (160_000_001, 162_000_001, &[(VL17, 20)]),
        (0, 1, &[(VL19, 0)]),
    ] {
        for (nets, of_nets) in [
            (Nets::B, &[Net::B][..]),
            (Nets::Both, &[Net::A, Net::B][..]),
        ] {
            let got = run(vec![silent(nets, from_ns, to_ns)]);
            let gone: Vec<_> = of_nets
                .iter()
                .flat_map(|&net| gone.iter().map(move |&(vl, nth)| (net, vl, nth)))
                .collect();
            assert_rest_same(&base, &got.planned, &gone);
            assert_eq!(got.planned.len(), base.len() - gone.len());
            let mut want: Vec<_> = gone
                .iter()
                .map(|&(net, vl, nth)| {
                    let p = get(&base, net, vl, nth);
                    (net, vl, p.sn(), p.t_ns, Change::Removed)
                })
                .collect();
            want.sort_by_key(|&(net, _, _, t_ns, _)| (t_ns, net));
            assert_eq!(touched(&got), want);
        }
    }
}

#[test]
fn silent_is_refused_outside_the_run() {
    let end = 4 * PERIOD_NS;
    refused(vec![silent(Nets::A, -1, 5)], Cause::Field("from_ns"));
    for (from_ns, to_ns) in [(5, 5), (5, 4), (0, end + 1), (end, end + 1)] {
        refused(vec![silent(Nets::A, from_ns, to_ns)], Cause::Field("to_ns"));
    }
    let all = run(vec![silent(Nets::A, 0, end)]);
    assert!(all.planned.iter().all(|p| p.net == Net::B));
    assert_eq!(all.planned.len(), 4 * 56);
}

/// `hex` written at `at` of the frames `nth..nth + count` of VL 17 on network A.
fn bytes(nth: u32, count: u32, at: u16, hex: &[u8], keep_checksum: bool) -> Fault {
    Fault::Bytes(Bytes {
        net: Nets::A,
        vl: VL17,
        nth,
        count,
        at,
        hex: hex.to_vec(),
        keep_checksum,
    })
}

#[test]
fn bytes_are_written_and_the_header_checksum_made_anew() {
    let ttl = IP_TTL.start as u16;
    let (b, g) = edited_a(bytes(20, 1, ttl, &[0x55], false), VL17, 20);
    assert_eq!(g.bytes[IP_TTL.start], 0x55);
    assert!(ip_valid(&g));
    let changed = diff(&b.bytes, &g.bytes);
    assert!(changed.contains(&IP_TTL.start));
    assert!(
        changed
            .iter()
            .all(|i| IP_CHECKSUM.contains(i) || IP_TTL.contains(i))
    );
    // kept, it no longer fits the header
    let (b, g) = edited_a(bytes(20, 1, ttl, &[0x55], true), VL17, 20);
    assert_eq!(diff(&b.bytes, &g.bytes), [IP_TTL.start]);
    assert!(!ip_valid(&g));
    // written over it: 24 and 25 themselves, and the byte on each side
    let (b, g) = edited_a(bytes(20, 1, 23, &[1, 2, 3, 4], true), VL17, 20);
    assert_eq!(g.bytes[23..27], [1, 2, 3, 4]);
    assert_eq!(diff(&b.bytes, &g.bytes), [23, 24, 25, 26]);
    // outside the header it is as it was
    let udp = UDP_CHECKSUM.start as u16;
    let (b, g) = edited_a(bytes(20, 1, udp, &[0x12, 0x34], false), VL17, 20);
    assert_eq!(
        diff(&b.bytes, &g.bytes),
        UDP_CHECKSUM.collect::<Vec<usize>>()
    );
    assert!(ip_valid(&g));
}

#[test]
fn bytes_go_into_each_frame_of_the_range_up_to_its_last_byte() {
    let base = base4();
    let len = get(&base, Net::A, VL17, 20).bytes.len();
    let last = u16::try_from(len - 1).unwrap();
    let got = run(vec![bytes(20, 3, last, &[7], false)]);
    let changed = [20, 21, 22].map(|nth| (Net::A, VL17, nth));
    assert_rest_same(&base, &got.planned, &changed);
    for (net, vl, nth) in changed {
        let (was, now) = (get(&base, net, vl, nth), get(&got.planned, net, vl, nth));
        assert_eq!(diff(&was.bytes, &now.bytes), [len - 1]);
        assert_eq!((now.sn(), now.t_ns), (7, was.t_ns));
    }
    assert_eq!(got.touched.len(), 3);
    // the FCS after it is out of reach
    let (net, t_ns) = (Net::A, 162_000_000);
    let frame = Named {
        vl: VL17,
        nth: Some(20),
        t_ns,
    };
    for (at, hex) in [(last, &[7, 8][..]), (last + 1, &[8]), (u16::MAX, &[8])] {
        refused(
            vec![bytes(20, 1, at, hex, false)],
            Cause::PastEnd { net, frame, len },
        );
    }
}

#[test]
fn bytes_on_the_header_checksum_need_the_word_to_keep_it() {
    for (at, hex) in [(24, &[0][..]), (25, &[0]), (20, &[0; 5]), (23, &[0; 9])] {
        refused(vec![bytes(20, 1, at, hex, false)], Cause::OnChecksum);
    }
    for (at, hex) in [(22, &[0; 2][..]), (26, &[0; 2])] {
        run(vec![bytes(20, 1, at, hex, false)]);
    }
    refused(vec![bytes(20, 1, 50, &[], false)], Cause::Field("hex"));
    refused(vec![bytes(20, 0, 50, &[1], false)], Cause::Field("count"));
}

fn message(net: Nets, vl: u16, nth: u32, count: u32, len: u16) -> Fault {
    Fault::Message {
        net,
        vl,
        nth,
        count,
        len,
    }
}

#[test]
fn a_message_of_two_frames_gets_another_length() {
    let base = base4();
    let got = run(vec![message(Nets::Both, VL19, 40, 3, 2400)]);
    // the messages that begin at frames 40 and 42, the last frame of the second behind the range
    let changed: Vec<_> = [Net::A, Net::B]
        .iter()
        .flat_map(|&net| (40..44).map(move |nth| (net, VL19, nth)))
        .collect();
    assert_rest_same(&base, &got.planned, &changed);
    assert_eq!(got.planned.len(), base.len());
    assert_eq!(got.touched.len(), changed.len());
    assert!(got.touched.iter().all(|t| t.change == Change::Changed));
    for &(net, vl, nth) in &changed {
        let (was, now) = (get(&base, net, vl, nth), get(&got.planned, net, vl, nth));
        assert_eq!(
            (now.t_ns, now.sn(), now.ip_id(), now.message),
            (was.t_ns, was.sn(), was.ip_id(), was.message)
        );
        assert_eq!(now.bytes[6..12], was.bytes[6..12]);
        assert!(ip_valid(now));
        let field = |range: Range<usize>| be16(&now.bytes, range.start).unwrap();
        if nth % 2 == 0 {
            // Lmax 1518 takes 1472 bytes of the 2408 with the UDP header
            assert_eq!(field(IP_TOTAL_LEN), 20 + 1472);
            assert_eq!(field(UDP_LENGTH), 2408);
            assert_eq!(now.bytes.len(), was.bytes.len());
        } else {
            assert_eq!(field(IP_TOTAL_LEN), 20 + 936);
            assert_eq!(now.bytes.len(), 14 + 20 + 936 + 1);
        }
    }
}

/// Checks that `len` for the message of `port` that begins at frame `nth` of VL `vl` changes on each of
/// `nets` the frames `changed` alone, to those of a table that has this length for every message of the
/// port.
fn changed_as_by_the_table(
    (periods, port, len): (u32, usize, u16),
    (vl, nth): (u16, u32),
    (nets, of_nets): (Nets, &[Net]),
    changed: &[u32],
) {
    let base = run_mixed(periods, vec![]).planned;
    let got = run_mixed(periods, vec![message(nets, vl, nth, 1, len)]).planned;
    let mut other = mixed();
    other.ports[port].max_msg = len;
    let other = of(&other, periods, vec![]).frames().unwrap().planned;
    let changed: Vec<_> = of_nets
        .iter()
        .flat_map(|&net| changed.iter().map(move |&nth| (net, vl, nth)))
        .collect();
    assert_eq!(got.len(), base.len());
    assert_rest_same(&base, &got, &changed);
    for (net, vl, nth) in changed {
        let now = get(&got, net, vl, nth);
        assert_eq!(now, get(&other, net, vl, nth), "{net:?} VL {vl} nth {nth}");
        assert_ne!(now, get(&base, net, vl, nth), "{net:?} VL {vl} nth {nth}");
    }
}

#[test]
fn a_message_between_the_frames_of_another_sub_vl_gets_another_length() {
    // VL 33 sends the message of LONG in frames 0, 2 and 4, those of the other sub-VL between them
    let both = (Nets::Both, &[Net::A, Net::B][..]);
    for len in [169, 180, 256] {
        changed_as_by_the_table((1, LONG, len), (VL33, 0), both, &[0, 2, 4]);
    }
    // UNICAST in frames 3 and 5, SHORT in frame 6 alone
    changed_as_by_the_table((1, UNICAST, 82), (VL33, 3), both, &[3, 5]);
    changed_as_by_the_table((1, SHORT, 1), (VL33, 6), both, &[6]);
}

#[test]
fn a_message_of_a_vl_on_one_network_gets_another_length() {
    changed_as_by_the_table((1, ONLY_A, 3), (VL34, 2), (Nets::A, &[Net::A]), &[2]);
    // six frames, four in a period
    let on_b = (Nets::B, &[Net::B][..]);
    changed_as_by_the_table((2, ONLY_B, 7400), (VL291, 0), on_b, &[0, 1, 2, 3, 4, 5]);
    // the traffic ends before its last frame, and still all six count
    changed_as_by_the_table((2, ONLY_B, 7400), (VL291, 6), on_b, &[6, 7]);
    let short = of(&mixed(), 2, vec![message(Nets::B, VL291, 6, 1, 1500)]);
    let cause = Cause::OtherFrameCount {
        vl: VL291,
        has: 6,
        needs: 2,
    };
    assert_eq!(short.frames(), Err(cause.of(0)));
    // the network that does not carry the VL has no such frame
    let both = of(&mixed(), 2, vec![message(Nets::Both, VL291, 0, 1, 7400)]);
    let (net, vl, nth) = (Net::A, VL291, 0);
    assert_eq!(both.frames(), Err(Cause::NoFrame { net, vl, nth }.of(0)));
}

#[test]
fn a_message_is_refused_with_another_number_of_frames_or_where_none_begins() {
    let long = |nth, count, len| vec![message(Nets::Both, VL19, nth, count, len)];
    // Lmax 1518: one frame up to 1471 bytes, two up to 2936
    for len in [1472, 2936] {
        run(long(40, 1, len));
    }
    for (len, needs) in [(1471, 1), (2937, 3), (8192, 6)] {
        let (vl, has) = (VL19, 2);
        refused(long(40, 1, len), Cause::OtherFrameCount { vl, has, needs });
    }
    for len in [0, 8193, u16::MAX] {
        refused(long(40, 1, len), Cause::Field("len"));
    }
    refused(long(40, 0, 2400), Cause::Field("count"));
    let (net, vl) = (Net::A, VL19);
    refused(long(41, 2, 2400), Cause::NoMessage { net, vl, nth: 41 });
    refused(long(126, 3, 2400), Cause::NoFrame { net, vl, nth: 128 });
}

/// A `restart` of [`mixed`] 17 ms after the begin, 3 ms without frames, that loses `lost`.
fn restart(lost: Option<(Net, u32)>) -> Fault {
    Fault::Restart {
        at_ns: 17_000_000,
        gap_ns: 3_000_000,
        lost_net: lost.map(|(net, _)| net),
        lost: lost.map(|(_, lost)| lost),
    }
}

/// The first message of each port that `frames` have in run `run`: its number, by its frame and by
/// what the frame holds, and the SN and the IPv4 identification of that frame.
fn first_messages(frames: &[Planned], run: u32) -> Vec<(u32, u32, u8, u16)> {
    let of_port = |port| {
        let mut frames = frames.iter();
        let first = frames.find(|p| p.run == run && p.message.port == Some(port))?;
        assert_eq!(first.message.at, 0);
        let held = be32(&first.bytes, ETH_HDR + IP_HDR + UDP_HDR).unwrap();
        Some((first.message.n, held, first.sn(), first.ip_id()))
    };
    (0..6).filter_map(of_port).collect()
}

#[test]
fn the_messages_of_each_port_are_numbered_on_over_a_restart() {
    let got = run_mixed(1, vec![restart(None)]).planned;
    // sent before it: VL 33 the first two of three frames of LONG and one SAMPLING between them, VL 34
    // one ONLY_A, VL 291 the first of six frames of ONLY_B
    let before: Vec<_> = got
        .iter()
        .filter(|p| p.run == 0 && (p.net == Net::A || p.vl == VL291))
        .map(|p| (p.message.port.unwrap(), p.message.at))
        .collect();
    assert_eq!(
        before,
        [
            (LONG, 0),
            (ONLY_A, 0),
            (SAMPLING, 0),
            (LONG, 88),
            (ONLY_B, 0)
        ]
    );
    let as_at_first = |n: [u32; 6]| {
        let first = [(1, 1), (3, 2), (0, 0), (6, 3), (0, 0), (0, 0)];
        let both = n.iter().zip(first);
        both.map(|(&n, (sn, ip_id))| (n, n, sn, ip_id))
            .collect::<Vec<_>>()
    };
    // UNICAST and SHORT had sent none
    assert_eq!(first_messages(&got, 1), as_at_first([2, 1, 2, 1, 2, 2]));
    // a second restart goes on after the first one, which began at 20 ms
    let second = Fault::Restart {
        at_ns: 37_000_000,
        gap_ns: 3_000_000,
        lost_net: None,
        lost: None,
    };
    let got = run_mixed(1, vec![restart(None), second]).planned;
    assert_eq!(first_messages(&got, 2), as_at_first([3, 1, 3, 1, 3, 3]));
}

#[test]
fn a_restart_loses_the_first_frames_of_each_vl_on_one_network() {
    let whole = run_mixed(1, vec![restart(None)]);
    // VL 34 is on A alone, VL 291 on B alone
    for (net, vls) in [(Net::A, [VL33, VL34]), (Net::B, [VL33, VL291])] {
        let got = run_mixed(1, vec![restart(Some((net, 2)))]);
        let of_vl = |vl| {
            let again = whole.planned.iter();
            again.filter(move |p| (p.net, p.vl, p.run) == (net, vl, 1))
        };
        let lost: Vec<_> = vls.iter().flat_map(|&vl| of_vl(vl).take(2)).collect();
        let left: Vec<_> = whole.planned.iter().filter(|p| !lost.contains(p)).collect();
        assert_eq!(got.planned.iter().collect::<Vec<_>>(), left, "{net:?}");
        assert_eq!(got.planned.len(), whole.planned.len() - 4);
        // each is told as it would have been sent
        for p in lost {
            let told = (net, p.vl, p.sn(), p.t_ns, Change::Removed);
            assert!(touched(&got).contains(&told), "{told:?}");
        }
        assert_eq!(got.touched.len(), whole.touched.len());
    }
}

#[test]
fn the_lost_frames_of_a_restart_have_their_range() {
    let of_lost = |fault| of(&mixed(), 1, vec![fault]).frames();
    // the fewest on A has VL 34 with 8 frames in a period, on B VL 291 with 4
    for (net, most) in [(Net::A, 8), (Net::B, 4)] {
        assert!(of_lost(restart(Some((net, 1)))).is_ok());
        assert!(of_lost(restart(Some((net, most)))).is_ok());
        for lost in [0, most + 1, u32::MAX] {
            let e = of_lost(restart(Some((net, lost))));
            assert_eq!(e, Err(Cause::Field("lost").of(0)), "{net:?} {lost}");
        }
    }
    for (lost_net, lost) in [(Some(Net::A), None), (None, Some(1))] {
        let half = Fault::Restart {
            at_ns: 0,
            gap_ns: 0,
            lost_net,
            lost,
        };
        refused(vec![half], Cause::HalfLost);
    }
    // no VL is sent on B
    let mut faults: Vec<_> = [VL17, VL18, VL19]
        .map(|vl| Fault::VlNetworks {
            vl,
            networks: NETWORK_A,
        })
        .into();
    faults.push(restart(Some((Net::B, 1))));
    refused(faults, Cause::Field("lost_net"));
}
